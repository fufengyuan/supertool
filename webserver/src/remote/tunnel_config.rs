//! 命名隧道（固定公网地址）配置的持久化。
//!
//! 为什么单独一个文件而不是塞进 core 的 settings 表：
//! - 该配置**只被 webserver 的隧道模块使用**，且 `RemoteAccess::new()` 在拿到
//!   core 句柄之前就要读取它（构造期决定隧道模式）；走 DB 会引入构造顺序依赖。
//! - 与设备表（`remote-devices.json`）同址同权限策略（0600 + 原子改名），
//!   运维上一处备份即可。
//!
//! **容错原则同设备表**：文件缺失/损坏一律当作「未配置」而非拒绝启动 ——
//! 固定地址是便利功能，坏文件不应让整个远程访问起不来。
//!
//! 安全：`token` 是 Cloudflare 隧道凭据（等同密钥），故文件 0600，且
//! `RemoteTunnelConfig` 的 `Debug` 实现**脱敏**（见下方手写 impl）。

use std::path::{Path, PathBuf};

/// 隧道模式（对照 dsh 原版 `tunnel-plan.ts` 的 `TunnelPlan`）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum TunnelMode {
    /// 不启用隧道（仅局域网可达）。
    #[default]
    Off,
    /// Cloudflare 快速隧道：免账号，但**每次启动换域名**。
    Quick,
    /// Cloudflare 命名隧道：地址固定为 `public_url`，需账号 token。
    Named,
}

/// 命名隧道配置。
#[derive(Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RemoteTunnelConfig {
    /// 是否使用命名隧道（固定地址）。
    pub enabled: bool,
    /// Cloudflare 命名隧道 token（`cloudflared tunnel run --token <...>`）。
    pub token: String,
    /// 该隧道对外暴露的完整地址（如 `https://supertool.example.com`）。
    /// 必须自带，因为 token **不携带主机名** —— 没有它就无法生成配对二维码，
    /// 门控也无法建立信任基址。
    pub public_url: String,
}

/// 手写 `Debug`：**脱敏 token**，防止日志/panic 信息泄露隧道凭据。
impl std::fmt::Debug for RemoteTunnelConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteTunnelConfig")
            .field("enabled", &self.enabled)
            .field("token", &if self.token.is_empty() { "(empty)" } else { "(redacted)" })
            .field("public_url", &self.public_url)
            .finish()
    }
}

/// 默认配置文件路径：`<data_dir>/remote-tunnel.json`。
pub fn default_config_file(data_dir: &Path) -> PathBuf {
    data_dir.join("remote-tunnel.json")
}

/// 读取配置；缺失/损坏/权限不足一律返回默认（未配置），绝不 panic。
pub fn load(file: &Path) -> RemoteTunnelConfig {
    let Ok(content) = std::fs::read_to_string(file) else {
        return RemoteTunnelConfig::default();
    };
    match serde_json::from_str::<RemoteTunnelConfig>(&content) {
        Ok(cfg) => cfg,
        Err(e) => {
            tracing::warn!(
                "[远程访问] 隧道配置解析失败（按未配置处理）: {} — {}",
                file.display(),
                e
            );
            RemoteTunnelConfig::default()
        }
    }
}

/// 写入配置（0600 + 临时文件原子改名）。失败只记日志、返回 false。
pub fn save(file: &Path, cfg: &RemoteTunnelConfig) -> bool {
    if let Some(parent) = file.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            tracing::error!("[远程访问] 创建隧道配置目录失败: {} — {}", parent.display(), e);
            return false;
        }
    }
    let payload = match serde_json::to_string_pretty(cfg) {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("[远程访问] 序列化隧道配置失败: {}", e);
            return false;
        }
    };
    let temp = file.with_extension("json.tmp");
    if let Err(e) = crate::remote::devices::write_private(&temp, &payload) {
        tracing::error!("[远程访问] 写隧道配置临时文件失败: {} — {}", temp.display(), e);
        let _ = std::fs::remove_file(&temp);
        return false;
    }
    if let Err(e) = std::fs::rename(&temp, file) {
        tracing::error!("[远程访问] 隧道配置改名失败: {} — {}", file.display(), e);
        let _ = std::fs::remove_file(&temp);
        return false;
    }
    true
}

/// 校验 `public_url` 是否是可用的 http(s) 地址（对照 dsh 的 `isHttpUrl`）。
///
/// 命名隧道**必须**有合法主机名：token 不含主机名，缺了它二维码与门控信任基址
/// 都无源可用，故此时应判为「未配置」而非带病启动。
pub fn is_valid_public_url(value: &str) -> bool {
    match url::Url::parse(value) {
        Ok(u) => {
            (u.scheme() == "http" || u.scheme() == "https")
                && u.host_str().is_some_and(|h| !h.is_empty())
        }
        Err(_) => false,
    }
}

/// 由配置决定隧道模式（纯函数，对照 dsh `tunnelPlanOf` 的优先级）。
///
/// 优先级与 dsh 一致：**命名隧道优先于快速隧道** —— 用户显式配了 token 就说明
/// 他想要固定地址，此时不该被 `autoTunnel` 的快速隧道覆盖。
///
/// 返回 `None` 表示「配置不完整」（开了命名隧道但 token 或 public_url 缺失/非法），
/// 调用方应提示用户补全，而不是静默退回快速隧道（那样用户会拿到随机地址却不知道
/// 为什么）。
pub fn resolve_mode(cfg: &RemoteTunnelConfig) -> Result<TunnelMode, &'static str> {
    if !cfg.enabled {
        return Ok(TunnelMode::Off);
    }
    if cfg.token.trim().is_empty() {
        return Err("已启用命名隧道但未填写 token");
    }
    if !is_valid_public_url(&cfg.public_url) {
        return Err("已启用命名隧道但公网地址不合法（需形如 https://your.domain.com）");
    }
    Ok(TunnelMode::Named)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named() -> RemoteTunnelConfig {
        RemoteTunnelConfig {
            enabled: true,
            token: "eyJhIjoiMTIzIn0".into(),
            public_url: "https://supertool.example.com".into(),
        }
    }

    #[test]
    fn disabled_yields_off() {
        assert_eq!(resolve_mode(&RemoteTunnelConfig::default()), Ok(TunnelMode::Off));
        // enabled=false 时即便填了 token 也不启用（显式开关优先）
        let mut cfg = named();
        cfg.enabled = false;
        assert_eq!(resolve_mode(&cfg), Ok(TunnelMode::Off));
    }

    #[test]
    fn enabled_with_valid_config_yields_named() {
        assert_eq!(resolve_mode(&named()), Ok(TunnelMode::Named));
    }

    #[test]
    fn enabled_without_token_is_rejected() {
        let mut cfg = named();
        cfg.token = "  ".into(); // 纯空白视为未填
        assert!(resolve_mode(&cfg).is_err(), "缺 token 应报错而非静默降级");
    }

    #[test]
    fn enabled_with_invalid_public_url_is_rejected() {
        for bad in ["", "not-a-url", "ftp://example.com", "http://"] {
            let mut cfg = named();
            cfg.public_url = bad.into();
            assert!(resolve_mode(&cfg).is_err(), "非法地址 {:?} 应被拒绝", bad);
        }
    }

    #[test]
    fn public_url_accepts_http_and_https_with_host() {
        assert!(is_valid_public_url("https://a.example.com"));
        assert!(is_valid_public_url("http://192.168.1.5:14200"));
        assert!(!is_valid_public_url("https://"));
        assert!(!is_valid_public_url("foo/bar"));
    }

    #[test]
    fn debug_redacts_token() {
        let rendered = format!("{:?}", named());
        assert!(!rendered.contains("eyJhIjoiMTIzIn0"), "token 不得出现在 Debug 输出");
        assert!(rendered.contains("redacted"), "应标明已脱敏");
        // 空 token 单独标注，便于排查「配了但没填」
        let mut empty = named();
        empty.token = String::new();
        assert!(format!("{:?}", empty).contains("(empty)"));
    }

    #[test]
    fn load_missing_file_yields_default() {
        let cfg = load(Path::new("/definitely/not/here/remote-tunnel.json"));
        assert_eq!(cfg, RemoteTunnelConfig::default());
    }

    #[test]
    fn load_corrupted_file_yields_default_not_panic() {
        let dir = std::env::temp_dir().join(format!("st-tunnel-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("bad.json");
        std::fs::write(&file, b"{ this is not json").unwrap();
        assert_eq!(load(&file), RemoteTunnelConfig::default(), "坏文件应容错为未配置");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn save_then_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("st-tunnel-rt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("remote-tunnel.json");
        let cfg = named();
        assert!(save(&file, &cfg), "保存应成功");
        assert_eq!(load(&file), cfg, "往返后配置应一致");
        // 落盘内容确实含 token（配置需要它），故权限必须 0600
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "含凭据的文件必须 0600，实际 {:o}", mode);
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn camel_case_serialization_matches_frontend_contract() {
        // 前端按 camelCase 读写（publicUrl），字段名是接口契约
        let json = serde_json::to_string(&named()).unwrap();
        assert!(json.contains("\"publicUrl\""), "实际: {}", json);
        assert!(!json.contains("public_url"), "不得输出 snake_case");
        // 缺字段的旧文件应能解析（#[serde(default)]）
        let partial: RemoteTunnelConfig = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert_eq!(partial.token, "");
    }
}
