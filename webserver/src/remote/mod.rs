//! 远程访问（手机扫码访问本机 SuperTool，不依赖 VPN）。
//!
//! 对照参考实现 `@linxin666/dsh-remote-web-ui`（MIT）做**机制同构移植**，而非逐行翻译。
//!
//! 模块划分：
//! - [`pairing`] 配对状态机（纯逻辑，注入 clock/random，可单测）
//! - [`devices`] 设备注册表持久化（`~/.supertool/remote-devices.json`）
//! - [`gate`]    访问门控中间件（回环放行 / 配对放行 / 其余拦截）
//! - [`routes`]  配对路由族 `/pair/*` + 管理 API `/api/remote/*`
//! - [`tunnel`]  cloudflared 子进程管理（RAII 清理）
//! - [`tunnel_config`] 命名隧道（固定公网地址）配置
//!
//! 安全模型：**配对是外层门控，JWT 是内层认证**。两者叠加——配对只做"准入"，
//! 进入后仍需 JWT 登录（沿用现有账号体系）。

pub mod devices;
pub mod gate;
pub mod pairing;
pub mod routes;
pub mod tunnel;
pub mod tunnel_config;

use std::sync::Arc;

use crate::state::AppState;
use pairing::PairingService;

/// 远程访问共享句柄：门控中间件、配对路由与隧道管理器共用一个实例。
pub struct RemoteAccess {
    /// 配对状态机（内部可变性由 `Mutex` 提供，门控在热路径上加锁一次）。
    pub pairing: std::sync::Mutex<PairingService>,
    /// 隧道管理器（cloudflared 生命周期 + RAII 清理）。
    pub tunnel: Arc<tunnel::TunnelManager>,
    /// 设备注册表文件路径（None 表示仅内存）。
    pub devices_file: Option<std::path::PathBuf>,
    /// 命名隧道（固定地址）配置文件路径。
    tunnel_config_file: std::path::PathBuf,
    /// 当前隧道配置（内存缓存；由 `save_tunnel_config` 与启动时载入更新）。
    tunnel_config: std::sync::Mutex<tunnel_config::RemoteTunnelConfig>,
}

impl RemoteAccess {
    /// 构造远程访问句柄：载入持久化设备表、启动空闲清扫任务。
    pub fn new(state: &Arc<AppState>) -> Arc<Self> {
        let devices_file = Some(devices::default_devices_file(&state.data_dir));
        let mut service = PairingService::new(
            pairing::PairingConfig::default(),
            Box::new(pairing::SystemClock),
        );
        // 载入持久化的设备会话（缺失/损坏文件容错为空表）
        if let Some(file) = devices_file.as_deref() {
            let saved = devices::load(file);
            if !saved.is_empty() {
                service.load_devices(saved);
            }
        }
        // 局域网基址：由上层在绑定已知后注入（见 `set_lan_bases_from_state`）
        let tunnel_config_file = tunnel_config::default_config_file(&state.data_dir);
        let loaded_cfg = tunnel_config::load(&tunnel_config_file);
        if loaded_cfg.enabled {
            tracing::info!(
                "[远程访问] 已启用命名隧道（固定地址 {}）",
                loaded_cfg.public_url
            );
        }
        let handle = Arc::new(Self {
            pairing: std::sync::Mutex::new(service),
            tunnel: Arc::new(tunnel::TunnelManager::new()),
            devices_file,
            tunnel_config_file,
            tunnel_config: std::sync::Mutex::new(loaded_cfg),
        });
        Self::spawn_sweeper(&handle);
        handle
    }

    /// 当前隧道配置快照（用于状态接口展示与决策）。
    pub fn tunnel_config(&self) -> tunnel_config::RemoteTunnelConfig {
        self.tunnel_config
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|e| e.into_inner().clone())
    }

    /// 保存隧道配置并落盘；返回 `Err` 表示校验失败或写盘失败。
    ///
    /// 校验在**写入前**做：配置非法（开了命名隧道但 token/地址缺失）时直接拒绝，
    /// 避免存入一个「看起来开了但用不了」的状态。
    pub fn save_tunnel_config(
        &self,
        cfg: tunnel_config::RemoteTunnelConfig,
    ) -> Result<(), String> {
        // 用与运行时相同的判定，保证「能存进去的」就是「能跑起来的」
        if let Err(why) = tunnel_config::resolve_mode(&cfg) {
            return Err(why.to_string());
        }
        if !tunnel_config::save(&self.tunnel_config_file, &cfg) {
            return Err("配置写入失败（请检查数据目录权限）".to_string());
        }
        let mut guard = self
            .tunnel_config
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = cfg;
        Ok(())
    }

    /// 依据当前配置与「用户是否要求开隧道」决定运行目标。
    ///
    /// 优先级（对照 dsh `tunnelPlanOf`）：**命名隧道优先** —— 用户配了 token
    /// 就是想要固定地址，不该被快速隧道覆盖；`auto_tunnel` 仅在未配置命名隧道时
    /// 才退化为快速隧道。
    pub fn resolve_tunnel_target(
        &self,
        port: u16,
        auto_tunnel: bool,
    ) -> Option<tunnel::TunnelTarget> {
        match tunnel_config::resolve_mode(&self.tunnel_config()) {
            // 命名隧道：地址固定，端口无关（地址在 CF 侧配到该隧道的 ingress）
            Ok(tunnel_config::TunnelMode::Named) => {
                let cfg = self.tunnel_config();
                Some(tunnel::TunnelTarget::Named {
                    token: cfg.token,
                    public_url: cfg.public_url,
                })
            }
            Ok(tunnel_config::TunnelMode::Off) | Err(_) => {
                if auto_tunnel {
                    Some(tunnel::TunnelTarget::Quick {
                        target_url: format!("http://127.0.0.1:{}", port),
                    })
                } else {
                    None
                }
            }
            // Quick 模式当前不是持久化选项（仅由 auto_tunnel 触发），保留分支以穷尽匹配
            Ok(tunnel_config::TunnelMode::Quick) => Some(tunnel::TunnelTarget::Quick {
                target_url: format!("http://127.0.0.1:{}", port),
            }),
        }
    }

    /// 周期清扫：清空闲会话、刷 `last_seen_at`，需要时落盘。
    fn spawn_sweeper(handle: &Arc<Self>) {
        let weak = Arc::downgrade(handle);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(std::time::Duration::from_secs(60));
            ticker.tick().await; // 首个 tick 立即触发，跳过
            loop {
                ticker.tick().await;
                let Some(h) = weak.upgrade() else { break };
                let (need_persist, devices) = {
                    let mut svc = match h.pairing.lock() {
                        Ok(s) => s,
                        Err(_) => break,
                    };
                    let need = svc.sweep();
                    (need, svc.devices_export())
                };
                if need_persist {
                    if let Some(file) = h.devices_file.as_deref() {
                        devices::save(file, &devices);
                    }
                }
            }
        });
    }

    /// 原子地执行一次配对状态机操作并返回结果（句柄锁失败时给默认值）。
    pub fn with_pairing<T>(&self, f: impl FnOnce(&mut PairingService) -> T) -> Option<T> {
        let mut svc = self.pairing.lock().ok()?;
        Some(f(&mut svc))
    }

    /// 设备表变更后落盘（accept/revoke/stop 的持久化边界）。
    pub fn persist_devices(&self) {
        let Some(file) = self.devices_file.as_deref() else { return };
        if let Some(devices) = self.with_pairing(|svc| svc.devices_export()) {
            devices::save(file, &devices);
        }
    }

    /// 依据服务实际绑定注入局域网基址（回环绑定时为空 → 面板提示需开局域网）。
    pub fn set_lan_bases(&self, entries: Vec<(String, String)>) {
        let _ = self.with_pairing(|svc| svc.set_lan_bases(entries));
    }

    /// 隧道 URL 变化时更新公网基址（二维码与门控信任随之刷新）。
    pub fn set_public_base_url(&self, url: Option<String>) {
        let _ = self.with_pairing(|svc| svc.set_public_base_url(url));
    }

    /// 应用退出：停止隧道（杀子进程，防孤儿）。
    pub fn shutdown(&self) {
        self.tunnel.stop();
    }
}

impl Drop for RemoteAccess {
    fn drop(&mut self) {
        // RAII 守护：无论何种退出路径都清理 cloudflared 子进程。
        self.tunnel.stop();
    }
}
