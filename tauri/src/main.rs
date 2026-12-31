#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assistant;
mod acme_renew;
mod auto_backup;
mod commands;
mod embedded_web;
mod lan_message_notify;
mod system_logger;
mod tray_notification;
#[cfg(test)]
mod tests;
use supertool_core::logic::wireguard;

use std::sync::OnceLock;
use supertool_core::db::Database;
use supertool_core::logic::CoreService;
use tauri::Emitter;
use tauri::Manager;
use tauri::Wry;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};

static APP_HANDLE: OnceLock<tauri::AppHandle<Wry>> = OnceLock::new();

#[tauri::command]
fn update_frequent_menu(items: Vec<String>) -> Result<(), String> {
    let handle = APP_HANDLE.get().ok_or("App handle not initialized")?;

    let nav_item = |id: &str, title: &str| -> Result<MenuItem<Wry>, String> {
        MenuItem::with_id(handle, id, title, true, None::<&str>).map_err(|e| e.to_string())
    };

    let mut menu_items: Vec<MenuItem<Wry>> = Vec::new();
    for item in &items {
        let parts: Vec<&str> = item.splitn(2, '|').collect();
        if parts.len() == 2 {
            menu_items.push(nav_item(parts[0], parts[1])?);
        }
    }

    // Build the frequent submenu items manually
    let frequent_submenu =
        Submenu::with_id(handle, "frequent", "常用功能", true).map_err(|e| e.to_string())?;
    for item in menu_items {
        frequent_submenu.append(&item).map_err(|e| e.to_string())?;
    }

    // Rebuild all menus
    let edit_menu = Submenu::with_items(
        handle,
        "编辑",
        true,
        &[
            &MenuItem::with_id(handle, "search", "全局搜索", true, Some("CmdOrCtrl+K"))
                .map_err(|e| e.to_string())?,
            &PredefinedMenuItem::separator(handle).map_err(|e| e.to_string())?,
            &PredefinedMenuItem::undo(handle, Some("撤销")).map_err(|e| e.to_string())?,
            &PredefinedMenuItem::redo(handle, Some("重做")).map_err(|e| e.to_string())?,
            &PredefinedMenuItem::separator(handle).map_err(|e| e.to_string())?,
            &PredefinedMenuItem::cut(handle, Some("剪切")).map_err(|e| e.to_string())?,
            &PredefinedMenuItem::copy(handle, Some("复制")).map_err(|e| e.to_string())?,
            &PredefinedMenuItem::paste(handle, Some("粘贴")).map_err(|e| e.to_string())?,
            &PredefinedMenuItem::separator(handle).map_err(|e| e.to_string())?,
            &PredefinedMenuItem::select_all(handle, Some("全选")).map_err(|e| e.to_string())?,
        ],
    )
    .map_err(|e| e.to_string())?;

    let business_menu = Submenu::with_items(
        handle,
        "业务",
        true,
        &[
            &nav_item("nav_todo", "任务列表")?,
            &nav_item("nav_weekly", "周报")?,
            &nav_item("nav_projects", "项目")?,
            &nav_item("nav_accounting", "记账本")?,
        ],
    )
    .map_err(|e| e.to_string())?;

    let ops_menu = Submenu::with_items(
        handle,
        "运维",
        true,
        &[
            &nav_item("nav_servers", "服务器管理")?,
            &nav_item("nav_cicd", "CI/CD 部署")?,
            &nav_item("nav_logs", "日志聚合")?,
        ],
    )
    .map_err(|e| e.to_string())?;

    let dev_menu = Submenu::with_items(
        handle,
        "开发",
        true,
        &[
            &nav_item("nav_db", "数据库管理")?,
            &nav_item("nav_devtools", "开发工具")?,
            &nav_item("nav_notes", "笔记")?,
            &nav_item("nav_git", "Git 仓库")?,
        ],
    )
    .map_err(|e| e.to_string())?;

    let security_menu = Submenu::with_items(
        handle,
        "安全",
        true,
        &[
            &nav_item("nav_mfa", "MFA 验证码")?,
            &nav_item("nav_vpn", "VPN")?,
        ],
    )
    .map_err(|e| e.to_string())?;

    let system_menu = Submenu::with_items(
        handle,
        "系统",
        true,
        &[
            &MenuItem::with_id(handle, "about", "关于", true, None::<&str>)
                .map_err(|e| e.to_string())?,
            &PredefinedMenuItem::separator(handle).map_err(|e| e.to_string())?,
            &nav_item("nav_backup", "数据备份")?,
            &PredefinedMenuItem::separator(handle).map_err(|e| e.to_string())?,
            &MenuItem::with_id(handle, "toggle_locale", "切换语言", true, None::<&str>)
                .map_err(|e| e.to_string())?,
            &MenuItem::with_id(handle, "toggle_theme", "切换主题", true, None::<&str>)
                .map_err(|e| e.to_string())?,
            &PredefinedMenuItem::separator(handle).map_err(|e| e.to_string())?,
            &PredefinedMenuItem::quit(handle, Some("退出")).map_err(|e| e.to_string())?,
        ],
    )
    .map_err(|e| e.to_string())?;

    let menu = Menu::with_items(
        handle,
        &[
            &edit_menu,
            &frequent_submenu,
            &business_menu,
            &ops_menu,
            &dev_menu,
            &security_menu,
            &system_menu,
        ],
    )
    .map_err(|e| e.to_string())?;

    handle.set_menu(menu).map_err(|e| e.to_string())?;

    Ok(())
}

fn main() {
    // ── wg-tunnel 模式：由 WireGuard 管理器以 sudo 提权启动的隧道宿主进程 ──
    // 直接在当前进程运行 supertool-core 的隧道逻辑（boringtun），不进 GUI 初始化。
    // 用法: supertool wg-tunnel --conf <json路径> --socket <fd传递socket路径>
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "wg-tunnel") {
        let arg_val = |name: &str| -> String {
            args.iter()
                .position(|a| a == name)
                .and_then(|i| args.get(i + 1))
                .cloned()
                .unwrap_or_default()
        };
        let conf_path = arg_val("--conf");
        let socket_path = arg_val("--socket");
        let rt = tokio::runtime::Runtime::new()
            .map_err(|e| e.to_string())
            .unwrap_or_else(|e| {
                eprintln!("[wg-tunnel] 创建 runtime 失败: {}", e);
                std::process::exit(1);
            });
        if let Err(e) = rt.block_on(
            supertool_core::logic::wireguard_tunnel::run_tunnel(&conf_path, &socket_path),
        ) {
            eprintln!("[wg-tunnel] {}", e);
            std::process::exit(1);
        }
        std::process::exit(0);
    }

    // ── wg-route-cleanup 模式：以 root 删除一条 endpoint 主机路由 ──
    // 由 WireGuard 管理器在 disconnect 时经免密 sudo 调用（清理防环路主机路由，
    // 该路由走物理网关、不随 utun 接口销毁）。用法: supertool wg-route-cleanup --host <ip>
    if args.iter().any(|a| a == "wg-route-cleanup") {
        let host = args
            .iter()
            .position(|a| a == "--host")
            .and_then(|i| args.get(i + 1))
            .cloned()
            .unwrap_or_default();
        if host.is_empty() {
            eprintln!("[wg-route-cleanup] 缺少 --host");
            std::process::exit(2);
        }
        match std::process::Command::new("route")
            .args(["-n", "delete", "-host", &host])
            .output()
        {
            Ok(o) if o.status.success() => {
                eprintln!("[wg-route-cleanup] 已删除 host 路由 {}", host);
                std::process::exit(0);
            }
            Ok(o) => {
                // 路由本就不存在视为成功（幂等）
                let stderr = String::from_utf8_lossy(&o.stderr).to_lowercase();
                if stderr.contains("not in table") || stderr.contains("no such") {
                    eprintln!("[wg-route-cleanup] host 路由 {} 本不存在", host);
                    std::process::exit(0);
                }
                eprintln!("[wg-route-cleanup] 删除失败: {}", stderr.trim());
                std::process::exit(1);
            }
            Err(e) => {
                eprintln!("[wg-route-cleanup] 执行 route 失败: {}", e);
                std::process::exit(1);
            }
        }
    }

    // ── wg-route-set 模式：以 root 刷新一条 endpoint 主机路由（先删后加）──
    // 网络变化致网关变更后由隧道循环调用（免密 sudo）。用法:
    //   supertool wg-route-set --host <ip> --gateway <gw>
    if args.iter().any(|a| a == "wg-route-set") {
        let host = args
            .iter()
            .position(|a| a == "--host")
            .and_then(|i| args.get(i + 1))
            .cloned()
            .unwrap_or_default();
        let gateway = args
            .iter()
            .position(|a| a == "--gateway")
            .and_then(|i| args.get(i + 1))
            .cloned()
            .unwrap_or_default();
        if host.is_empty() || gateway.is_empty() {
            eprintln!("[wg-route-set] 需要 --host <ip> --gateway <gw>");
            std::process::exit(2);
        }
        // 先删（忽略不存在），再加
        let _ = std::process::Command::new("route")
            .args(["-n", "delete", "-host", &host])
            .output();
        match std::process::Command::new("route")
            .args(["-n", "add", "-host", &host, "-gateway", &gateway])
            .output()
        {
            Ok(o) if o.status.success() => {
                eprintln!("[wg-route-set] 已刷新 host 路由 {} → {}", host, gateway);
                std::process::exit(0);
            }
            Ok(o) => {
                eprintln!(
                    "[wg-route-set] 添加失败: {}",
                    String::from_utf8_lossy(&o.stderr).trim()
                );
                std::process::exit(1);
            }
            Err(e) => {
                eprintln!("[wg-route-set] 执行 route 失败: {}", e);
                std::process::exit(1);
            }
        }
    }

    // ── wg-iface-down 模式：以 root 兜底销毁一个（本次创建的）utun 接口 ──
    // disconnect 后若 fd 未及时释放导致僵尸接口，用它 down + destroy。
    // 用法: supertool wg-iface-down --iface utunN
    if args.iter().any(|a| a == "wg-iface-down") {
        let iface = args
            .iter()
            .position(|a| a == "--iface")
            .and_then(|i| args.get(i + 1))
            .cloned()
            .unwrap_or_default();
        // 安全护栏：只允许 utun*
        if iface.is_empty() || !iface.starts_with("utun") {
            eprintln!("[wg-iface-down] 需要 --iface utunN（仅允许 utun 接口）");
            std::process::exit(2);
        }
        let _ = std::process::Command::new("ifconfig").args([&iface, "down"]).output();
        let out = std::process::Command::new("ifconfig")
            .args([&iface, "destroy"])
            .output();
        match out {
            Ok(o) if o.status.success() => {
                eprintln!("[wg-iface-down] 已销毁接口 {}", iface);
                std::process::exit(0);
            }
            Ok(o) => {
                eprintln!(
                    "[wg-iface-down] 销毁 {} 失败: {}",
                    iface,
                    String::from_utf8_lossy(&o.stderr).trim()
                );
                std::process::exit(1);
            }
            Err(e) => {
                eprintln!("[wg-iface-down] 执行 ifconfig 失败: {}", e);
                std::process::exit(1);
            }
        }
    }

    // ── --check-hwcodec-config 模式：硬件编解码探测子进程 ──
    //
    // 引擎的 `scrap::hwcodec::start_check_process` 会 `Command::new(current_exe)
    // .arg("--check-hwcodec-config")` 拉起第二个自己，由它在**干净进程**里枚举
    // VideoToolbox 的可用编解器，再经 IPC 把结果交回主进程。
    //
    // 这个分支必须存在，且必须**早于 single_instance 插件**：否则子进程会被
    // 单实例插件判定为「重复启动」，聚焦一下主窗口就以 0 退出，一个编码器都探测不到。
    // 后果是 `HwCodecConfig` 始终为空 → `h265_useable` 恒 false → hwcodec 编进二进制
    // 也永远不生效（实测日志只有一条 `Check hwcodec config, exit with: exit status: 0`）。
    //
    // 顺序同 `core_main`：set_app_name 必须先于 global_init，因为 app name 决定
    // 配置目录与 IPC socket 路径，两者都在初始化时解析并缓存。
    if args.iter().any(|a| a == "--check-hwcodec-config") {
        commands::rustdesk_bridge::init_engine_app_name();
        if !librustdesk::tauri_embed::global_init() {
            eprintln!("[check-hwcodec-config] global_init 失败");
            std::process::exit(1);
        }
        // `hwcodec_process` 自带 `#[tokio::main]`，是同步函数（内部自建 runtime），
        // 不要在这里 block_on，否则会「runtime 里套 runtime」。
        librustdesk::ipc::hwcodec_process();
        std::process::exit(0);
    }

    tauri::Builder::default()
        // ★ 必须**第一个**注册：第二个实例启动时由它检测到已有实例、把参数转发过去
        //   然后直接退出，避免后续插件/窗口/后台服务被初始化第二次
        //   （双开会各自绑定 UDP 49152，实测包只投给其中一个 → 局域网消息时好时坏）。
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            log::info!("[Main] 检测到已有实例，聚焦现有主窗口并退出本次启动");
            // 把已存在实例的主窗口拉到前台，让用户明确看到「程序本来就在运行」
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        // lanchat 前端有「开机自启」开关，走 autostart 插件。
        // 不注册 → 前端调用 plugin:autostart|is_enabled 会报
        // "not allowed by ACL" 并弹错误框（用户实测点「消息」就弹）。
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        // lanchat 的桌宠功能用全局快捷键注册/反注册。
        // 不注册此插件 → lanchat 的 register_desktop_pet_hotkey 调
        // app.global_shortcut() 会 panic（state() called before manage()），
        // 而该命令由「消息」页 onMounted 触发 → 点开就闪退。
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_store::Builder::new().build())
        .on_window_event(|window, event| {
            // 主窗口关闭时，退出整个应用（含 floating-todo 等子窗口）
            // 否则悬浮窗会残留，只能强制退出
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { .. } = event {
                    log::info!("[Main] 主窗口关闭，退出应用");
                    // 退出整个应用进程（会自动关闭所有窗口）
                    tauri::AppHandle::<tauri::Wry>::exit(
                        &window.app_handle(),
                        0,
                    );
                }
            }
        })
        .setup(|app| {
            // Resolve data directory: check ~/.supertool_dir for custom path, fallback to ~/.supertool
            let home_dir = dirs::home_dir().expect("Failed to resolve home directory");
            let config_file = home_dir.join(".supertool_dir");
            let supertool_dir = if config_file.exists() {
                match std::fs::read_to_string(&config_file) {
                    Ok(content) => {
                        let custom_path = content.trim();
                        if !custom_path.is_empty() {
                            let path = std::path::PathBuf::from(custom_path);
                            log::info!("[Main] Using custom data directory: {}", path.display());
                            path
                        } else {
                            home_dir.join(".supertool")
                        }
                    }
                    Err(e) => {
                        log::warn!(
                            "[Main] Failed to read ~/.supertool_dir: {}, using default",
                            e
                        );
                        home_dir.join(".supertool")
                    }
                }
            } else {
                home_dir.join(".supertool")
            };
            std::fs::create_dir_all(&supertool_dir).expect("Failed to create data directory");

            // Initialize file logger (also under ~/.supertool/logs/)
            crate::system_logger::SystemLogger::init(&supertool_dir);

            log::info!("[Main] ================================");
            log::info!("[Main] SuperTool Tauri v{} 启动", env!("CARGO_PKG_VERSION"));
            log::info!("[Main] ================================");

            // Initialize SQLite database
            let db_path = supertool_dir.join("supertool.db");
            let database =
                Database::new(&db_path).expect("[Database] Failed to initialize database");
            log::info!("[Database] 初始化完成: {}", db_path.display());

            // CoreService
            let core = CoreService::new(database, supertool_dir.clone());
            app.manage(core.clone());
            log::info!("[CoreService] 初始化完成");

            // ===== LocalSend（与手机 LocalSend App 互通）=====
            // 接收目录固定为数据目录下的 localsend_received（用户内容，不自动清理）。
            {
                let ls_dir = supertool_dir.join("localsend_received");
                let ls_state = crate::commands::localsend::LocalSendState::new(ls_dir);
                app.manage(ls_state);
                log::info!("[LocalSend] 状态已注册（接收目录: localsend_received/）");

                // ⚠️ 不要在这里启动服务。
                //
                // 2026-12-04 实测教训：在 setup 里自动拉起会导致两个问题：
                // 1. **事件全丢**——服务在窗口页面出现之前就开始跑，此时前端
                //    还没挂载、还没 listen("localsend-peer-found")，画面上永远
                //    看不到设备（用户现象：等半天看不到，手动点反而立刻能看到）；
                // 2. **重复启动**——setup 异步启动 + 前端打开页面又启动一次，
                //    两者并发通过幂等检查，各起一套 UDP/HTTP，多个 socket 抢组播包。
                //
                // 正确做法：**只在前端打开页面时启动**（界面已就绪，事件收得到）。
                // 见 src/views/lanshare/LocalSendPanel.vue 的 onMounted。
            }

            // ===== lanchat（局域网聊天，移植自 DumKing/lanchat）=====
            // 独立数据库 lanchat.sqlite3，与 supertool.db 完全隔离：
            // 出问题删掉这个文件即可回到干净状态，不影响主库。
            {
                let lanchat_dir = supertool_dir.clone();
                match lanchat_lib::init_lanchat_state(app.handle(), &lanchat_dir) {
                    Ok(()) => log::info!("[lanchat] 局域网聊天初始化完成"),
                    Err(e) => log::error!("[lanchat] 初始化失败（聊天功能不可用）: {}", e),
                }
            }

            // ===== RustDesk 远控引擎 =====
            // 独立 app name（SuperToolRD）→ 独立配置目录
            // ~/Library/Preferences/com.carriez.SuperToolRD/、独立 IPC socket
            // /tmp/SuperToolRD-<uid>/ipc，与本机已装的正版 RustDesk 以及
            // supertool.db / lanchat.sqlite3 完全不相交。
            //
            // 固定直连端口 29116（不是 RustDesk 默认的 21118）：引擎的 listen_any 开了
            // SO_REUSEPORT，若和正版共用 21118，连接会被内核随机分流到正版那边。
            //
            // 被控端在这里开机即启。若产品上改为「按需开启」，把 init_engine(false) 换掉，
            // 由前端调 rd_start_server 触发。start_server 内部自起线程，不阻塞 setup。
            match commands::rustdesk_bridge::init_engine(true) {
                Ok(()) => log::info!("[RustDesk] 远控引擎就绪（监听 29116）"),
                Err(e) => log::error!("[RustDesk] 远控引擎初始化失败（功能不可用）: {}", e),
            }
            // 入站「点击确认」的请求走事件推给前端。引擎的 server 与宿主同进程，
            // 这条也顺带证明确认链路是通的。
            commands::rustdesk_bridge::attach_incoming_events(app.handle().clone());

            // 内置 Web 服务：桌面端启动时顺带起本机 Web 服务（127.0.0.1），
            // 桌面端 + Web 端共用同一份数据；桌面端也借此支持多用户 IM。
            {
                let core_for_web = core.clone();
                let dir_for_web = supertool_dir.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = crate::embedded_web::start_embedded_web(core_for_web, dir_for_web).await {
                        log::error!("[EmbeddedWeb] 内置 Web 服务启动失败: {}", e);
                    }
                });
            }

            // 加载用户自定义加密密钥（设置页可修改；未设置时用内置默认密钥）
            let key_path = supertool_core::logic::data_dir::encryption_key_path();
            supertool_core::encryption::load_custom_key_sync(&key_path);


            // WireGuard
            app.manage(wireguard::WireGuardManager::new());
            log::info!("[WireGuard] 管理器初始化完成");

            // 旧 LAN 服务已移除（2026-12-04）：局域网聊天改用 lanchat（见下方
            // lanchat_lib::init_lanchat_state）。旧实现占 UDP 49152 / TCP 49154，
            // 与 lanchat 的 18145/18146 并存会造成两套发现机制互相干扰。

            // ACME 证书自动续签调度：每 2 小时检查（对齐 nginxWebUI ScheduleTask）
            {
                let core_for_acme = core.clone();
                app.manage(crate::acme_renew::AcmeRenewState::default());
                let acme_state = app
                    .state::<crate::acme_renew::AcmeRenewState>()
                    .inner()
                    .clone();
                tauri::async_runtime::spawn(async move {
                    crate::acme_renew::acme_renew_loop(core_for_acme, acme_state).await;
                });
            }

            // 自动备份调度：每 10 分钟检查一次是否到达设定时间（设置项 auto_backup_*）
            {
                let core_for_backup = core.clone();
                app.manage(crate::auto_backup::AutoBackupState::default());
                let state = app.state::<crate::auto_backup::AutoBackupState>().inner().clone();
                tauri::async_runtime::spawn(async move {
                    crate::auto_backup::auto_backup_loop(core_for_backup, state).await;
                });
            }

            // Build custom application menu (mirrors Electron version)
            // Note: accelerators removed — on Linux GTK they produce
            // Gtk-WARNING about accel group registration. Keyboard shortcuts
            // are handled by the frontend instead.
            let handle = app.handle();
            let nav_item = |id: &str, title: &str| -> Result<MenuItem<Wry>, tauri::Error> {
                MenuItem::with_id(handle, id, title, true, None::<&str>)
            };
            let action_item = |id: &str, title: &str| -> Result<MenuItem<Wry>, tauri::Error> {
                MenuItem::with_id(handle, id, title, true, None::<&str>)
            };

            let edit_menu = Submenu::with_items(
                handle,
                "编辑",
                true,
                &[
                    &action_item("search", "全局搜索")?,
                    &PredefinedMenuItem::separator(handle)?,
                    &PredefinedMenuItem::undo(handle, Some("撤销"))?,
                    &PredefinedMenuItem::redo(handle, Some("重做"))?,
                    &PredefinedMenuItem::separator(handle)?,
                    &PredefinedMenuItem::cut(handle, Some("剪切"))?,
                    &PredefinedMenuItem::copy(handle, Some("复制"))?,
                    &PredefinedMenuItem::paste(handle, Some("粘贴"))?,
                    &PredefinedMenuItem::separator(handle)?,
                    &PredefinedMenuItem::select_all(handle, Some("全选"))?,
                ],
            )?;

            let business_menu = Submenu::with_items(
                handle,
                "业务",
                true,
                &[
                    &nav_item("nav_todo", "任务列表")?,
                    &nav_item("nav_weekly", "周报")?,
                    &nav_item("nav_projects", "项目")?,
                    &nav_item("nav_accounting", "记账本")?,
                    &action_item("open_floating_todo", "待办悬浮窗")?,
                ],
            )?;

            let ops_menu = Submenu::with_items(
                handle,
                "运维",
                true,
                &[
                    &nav_item("nav_servers", "服务器管理")?,
                    &nav_item("nav_cicd", "CI/CD 部署")?,
                    &nav_item("nav_logs", "日志聚合")?,
                ],
            )?;

            let dev_menu = Submenu::with_items(
                handle,
                "开发",
                true,
                &[
                    &nav_item("nav_db", "数据库管理")?,
                    &nav_item("nav_devtools", "开发工具")?,
                    &nav_item("nav_notes", "笔记")?,
                    &nav_item("nav_git", "Git 仓库")?,
                ],
            )?;

            let security_menu = Submenu::with_items(
                handle,
                "安全",
                true,
                &[
                    &nav_item("nav_mfa", "MFA 验证码")?,
                    &nav_item("nav_vpn", "VPN")?,
                ],
            )?;

            let system_menu = Submenu::with_items(
                handle,
                "系统",
                true,
                &[
                    &action_item("about", "关于")?,
                    &PredefinedMenuItem::separator(handle)?,
                    &nav_item("nav_backup", "数据备份")?,
                    &PredefinedMenuItem::separator(handle)?,
                    &action_item("toggle_locale", "切换语言")?,
                    &action_item("toggle_theme", "切换主题")?,
                    &PredefinedMenuItem::separator(handle)?,
                    &PredefinedMenuItem::quit(handle, Some("退出"))?,
                ],
            )?;

            let menu = Menu::with_items(
                handle,
                &[
                    &edit_menu,
                    &business_menu,
                    &ops_menu,
                    &dev_menu,
                    &security_menu,
                    &system_menu,
                ],
            )?;
            app.set_menu(menu)?;
            let _ = APP_HANDLE.set(app.handle().clone());

            // Handle menu clicks
            let handle_clone = handle.clone();
            app.on_menu_event(move |_app, event| {
                let id = event.id.0.as_str();
                log::info!("[MENU] Clicked menu item ID: {}", id);
                if id.starts_with("nav_") {
                    // Map backend menu IDs to frontend view names
                    let view = match id {
                        "nav_todo" => "todo",
                        "nav_weekly" => "weekly-report",
                        "nav_projects" => "projects",
                        "nav_accounting" => "accounting",
                        "nav_servers" => "servers",
                        "nav_cicd" => "cicd",
                        "nav_logs" => "log-aggregator",
                        "nav_db" => "database",
                        "nav_devtools" => "devtools",
                        "nav_notes" => "notes",
                        "nav_git" => "git",
                        "nav_mfa" => "mfa",
                        "nav_vpn" => "vpn",
                        "nav_backup" => "data-backup",
                        _ => {
                            log::warn!("[MENU] Unknown nav item: {}", id);
                            return;
                        }
                    };
                    log::info!("[MENU] Emitting 'menu:nav' with view='{}'", view);
                    let _ = handle_clone.emit("menu:nav", view);
                } else {
                    let action = match id {
                        "new_task" => "new-task",
                        "search_tasks" => "search-tasks",
                        "about" => "about",
                        "toggle_locale" => "toggle-locale",
                        "toggle_theme" => "toggle-theme",
                        "open_floating_todo" => {
                            // 直接调后端方法，不 emit 到前端；用户主动打开 → 聚焦
                            let _ = crate::commands::floating_todo::ensure_floating_todo(&handle_clone, true);
                            return;
                        }
                        _ => id,
                    };
                    log::info!("[MENU] Emitting 'menu:{}'", action);
                    let _ = handle_clone.emit(&format!("menu:{}", action), ());
                }
            });

            log::info!("[Main] === SuperTool Tauri ready ===");

            // 启动时默认显示悬浮待办窗。
            // 注意传 false：创建悬浮窗时不能让它抢焦点，否则主窗口启动后
            // 不是 key window，第一次点击只用于聚焦、点不到按钮。
            if let Err(e) =
                crate::commands::floating_todo::ensure_floating_todo(app.handle(), false)
            {
                log::warn!("[FloatingTodo] failed to create: {}", e);
            }
            // 双保险：显式把主窗口设为 key window（平台差异下 set_focus 幂等）。
            if let Some(main_window) = app.get_webview_window("main") {
                let _ = main_window.show();
                let _ = main_window.set_focus();
            }

            // 把通知身份钉到本 App 自己的 bundle id。必须在第一条通知之前调用：
            // 否则 notify-rust 会拿 "use_default" 去模糊查 LaunchServices，被匹配成
            // 机器上某个无关应用（本机实测匹配到豆包），通知以别人的名义弹出。
            crate::tray_notification::init_notification_identity();
            // 后台监听局域网新消息并直接发系统通知。
            // 不能指望前端：聊天页是懒加载路由，不进那个页面就收不到事件。
            crate::lan_message_notify::start_lan_message_listener(app.handle());
            // 启动后台通知检查定时器（每 5 分钟检查到期任务）
            crate::tray_notification::start_notification_timer(app.handle().clone());

            // 启动后台告警检查定时器（每分钟检查服务端口和资源到期）
            crate::commands::alert::start_alert_scheduler(app.handle().clone());

            // 启动时清理临时目录中超过 24 小时的旧文件
            {
                let temp_dir = supertool_core::logic::data_dir::tmp_dir();
                if temp_dir.exists() {
                    let now = std::time::SystemTime::now();
                    let mut deleted = 0u64;
                    if let Ok(entries) = std::fs::read_dir(&temp_dir) {
                        for entry in entries.flatten() {
                            let path = entry.path();
                            if path.is_file() {
                                if let Ok(metadata) = path.metadata() {
                                    if let Ok(modified) = metadata.modified() {
                                        if let Ok(duration) = now.duration_since(modified) {
                                            if duration.as_secs() > 24 * 3600 {
                                                let _ = std::fs::remove_file(&path);
                                                deleted += 1;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if deleted > 0 {
                        log::info!("[Main] 启动时清理临时目录，删除了 {} 个旧文件", deleted);
                    }
                }
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // Project commands
            commands::projects::get_projects,
            commands::projects::add_project,
            commands::projects::update_project,
            commands::projects::delete_project,
            commands::projects::get_project_stats,
            commands::projects::get_project_todos,
            // Server commands
            commands::servers::get_all_servers,
            commands::servers::get_server_by_id,
            commands::servers::add_server,
            commands::servers::update_server,
            commands::servers::delete_server,
            commands::servers::get_all_server_groups,
            commands::servers::add_server_group,
            commands::servers::update_server_group,
            commands::servers::delete_server_group,
            commands::servers::test_connection,
            // SFTP commands
            commands::servers::sftp_upload_file,
            commands::servers::sftp_upload_file_with_progress,
            commands::servers::sftp_download_file,
            commands::servers::sftp_download_file_with_progress,
            commands::servers::sftp_upload_folder,
            commands::servers::sftp_upload_folder_zip,
            commands::servers::sftp_get_downloads_dir,
            commands::servers::list_sftp_dir,
            commands::servers::open_sftp_file_editor,
            commands::servers::write_sftp_file,
            commands::servers::extract_sftp_archive,
            commands::servers::delete_sftp_file,
            commands::servers::sftp_create_dir,
            // Database commands (external DB connections)
            commands::database::db_connect,
            commands::database::db_disconnect,
            commands::es::es_cluster_health,
            commands::es::es_nodes,
            commands::es::es_cluster_stats,
            commands::es::es_list_indices,
            commands::es::es_index_info,
            commands::es::es_index_mapping,
            commands::es::es_create_index,
            commands::es::es_update_index_settings,
            commands::es::es_delete_index,
            commands::es::es_aliases,
            commands::es::es_update_aliases,
            commands::es::es_reindex,
            commands::es::es_search,
            commands::es::es_get_document,
            commands::es::es_index_document,
            commands::es::es_update_document,
            commands::es::es_delete_document,
            commands::database::db_query,
            commands::database::db_execute_write,
            commands::database::db_get_tables,
            commands::database::db_get_schemas,
            commands::database::db_get_databases,
            // PTY Terminal commands
            commands::terminal::create_terminal,
            commands::terminal::read_terminal,
            commands::terminal::write_to_terminal,
            commands::terminal::resize_terminal,
            commands::terminal::close_terminal,
            commands::terminal::is_terminal_active,
            // SSH commands
            commands::ssh::connect_server,
            commands::ssh::disconnect_server,
            commands::ssh::is_server_connected,
            commands::ssh::get_server_monitor,
            // Todo commands
            commands::todos::get_todos,
            commands::todos::add_todo,
            commands::todos::update_todo,
            commands::todos::delete_todo,
            commands::todos::delete_many,
            commands::todos::update_order,
            commands::todos::create_repeat_instance,
            commands::todos::add_tag,
            commands::todos::get_all_tags,
            commands::todos::delete_tag,
            commands::todos::add_subtask,
            commands::todos::update_subtask,
            commands::todos::delete_subtask,
            commands::todos::get_subtasks_for_todo,
            commands::todos::update_todo_completion_based_on_subtasks,
            // Settings commands
            commands::settings::get_encryption_key,
            commands::settings::rotate_encryption_key,
            commands::settings::get_setting,
            commands::settings::set_setting,
            commands::settings::get_db_connections,
            commands::settings::set_db_connections,
            commands::settings::get_notification_settings,
            commands::settings::set_notification_settings,
            commands::settings::get_app_version,
            commands::settings::notification_test,
            tray_notification::play_sound,
            tray_notification::play_confirm_sound,
            // 局域网新消息的系统通知 + 提示音（与 CICD 部署通知同一实现路径）。
            tray_notification::notify_lan_message,
            // Notes commands
            commands::notes::get_all_notes,
            commands::notes::add_note,
            commands::notes::update_note,
            commands::notes::delete_note,
            commands::notes::get_all_note_groups,
            commands::notes::add_note_group,
            commands::notes::update_note_group,
            commands::notes::delete_note_group,
            // Weekly report commands
            commands::weekly::get_weekly_reports,
            commands::weekly::get_weekly_report,
            commands::weekly::save_weekly_report,
            // MFA commands
            commands::mfa::get_all_mfa_secrets,
            commands::mfa::add_mfa_secret,
            commands::mfa::update_mfa_secret,
            commands::mfa::delete_mfa_secret,
            commands::mfa::generate_totp,
            commands::mfa::mfa_parse_uri,
            // Accounting commands
            commands::accounting::get_accounting_records,
            commands::accounting::add_accounting_record,
            commands::accounting::update_accounting_record,
            commands::accounting::delete_accounting_record,
            commands::accounting::get_accounting_categories,
            commands::accounting::add_accounting_category,
            commands::accounting::update_accounting_category,
            commands::accounting::delete_accounting_category,
            commands::accounting::get_accounting_stats,
            commands::accounting::get_accounting_trend,
            commands::accounting::check_budget_alerts,
            commands::accounting::export_accounting_csv,
            commands::accounting::get_budgets,
            commands::accounting::add_budget,
            commands::accounting::update_budget,
            commands::accounting::delete_budget,
            commands::accounting::get_templates,
            commands::accounting::add_template,
            commands::accounting::update_template,
            commands::accounting::delete_template,
            commands::accounting::use_template,
            commands::accounting::upload_accounting_receipt,
            commands::accounting::get_accounting_receipt_file,
            // Log commands
            commands::logs::get_log_presets,
            commands::logs::add_log_preset,
            commands::logs::update_log_preset,
            commands::logs::delete_log_preset,
            commands::logs::log_search,
            commands::logs::log_tail,
            commands::logs::logs_load_more,
            commands::logs::log_context,
            commands::logs::read_log_cache_file,
            commands::logs::logs_start_stream,
            commands::logs::logs_stop_stream,
            commands::logs::write_system_log,
            // Data backup commands
            commands::data_backup::export_all_data,
            commands::data_backup::db_auto_snapshot_list,
            commands::data_backup::db_auto_snapshot_set_disabled,
            commands::data_backup::db_auto_snapshot_clear,
            commands::data_backup::export_data,
            commands::data_backup::import_all_data,
            commands::data_backup::import_json,
            commands::data_backup::export_csv,
            // 账号管理（桌面端独占，走 IPC；Web 端不注册这些命令）
            commands::account::account_list_users,
            commands::account::account_create_user,
            commands::account::account_update_user,
            commands::account::account_delete_user,
            // WireGuard commands
            commands::wireguard::wireguard_get_all,
            commands::wireguard::wireguard_get_by_id,
            commands::wireguard::wireguard_add,
            commands::wireguard::wireguard_update,
            commands::wireguard::wireguard_delete,
            commands::wireguard::wireguard_connect,
            commands::wireguard::wireguard_disconnect,
            commands::wireguard::wireguard_get_status,
            commands::wireguard::wireguard_generate_keypair,
            commands::wireguard::wireguard_derive_public_key,
            commands::wireguard::wireguard_parse_conf,
            commands::wireguard::wireguard_passwordless_status,
            commands::wireguard::wireguard_passwordless_install,
            commands::wireguard::wireguard_passwordless_uninstall,
            commands::floating_todo::open_floating_todo,
            commands::floating_todo::close_floating_todo,
            commands::floating_todo::toggle_floating_todo,
            commands::floating_todo::set_floating_todo_pinned,
            commands::data_backup::get_app_path,
            // CICD commands
            commands::cicd::detect_tool_paths,
            commands::cicd::detect_build_tools,
            commands::cicd::detect_sdk_versions,
            commands::cicd::check_java,
            commands::cicd::check_maven,
            commands::cicd::check_node,
            commands::cicd::scan_project,
            commands::cicd::get_cicd_configs,
            commands::cicd::get_cicd_config_by_id,
            commands::cicd::get_cicd_groups,
            commands::cicd::save_cicd_config,
            commands::cicd::delete_cicd_config,
            commands::cicd::deploy,
            commands::cicd::cancel_deploy,
            commands::cicd::rollback,
            commands::cicd::get_deploy_logs,
            commands::cicd::get_all_deploy_logs,
            commands::cicd::read_log_file,
            commands::cicd::read_log_file_lines,
            commands::cicd::find_log_matches,
            commands::cicd::gunzip_local_file,
            commands::cicd::get_deploy_modules,
            commands::cicd::get_deploy_step_logs,
            commands::cicd::scan_project_modules,
            commands::cicd::save_deploy_module,
            commands::cicd::update_deploy_module,
            commands::cicd::delete_deploy_module,
            // AI 配置助手：模型提供商配置
            assistant::commands::list_ai_providers,
            assistant::commands::save_ai_provider,
            assistant::commands::delete_ai_provider,
            assistant::commands::get_active_ai_model,
            assistant::commands::set_active_ai_model,
            assistant::commands::test_ai_model,
            assistant::commands::test_ai_model_raw,
            assistant::commands::fetch_ai_models,
            assistant::commands::assistant_chat,
            assistant::commands::assistant_abort,
            assistant::commands::assistant_get_state,
            // AI 配置助手：技能管理
            assistant::commands::assistant_list_skills,
            assistant::commands::assistant_save_skill,
            assistant::commands::assistant_set_skill_enabled,
            assistant::commands::assistant_delete_skill,
            assistant::commands::assistant_reset_builtin_skills,
            assistant::floating::open_floating_assistant,
            assistant::floating::close_floating_assistant,
            assistant::floating::toggle_floating_assistant,
            assistant::floating::set_floating_assistant_pinned,
            // AI 配置助手：历史会话
            commands::assistant_sessions::list_assistant_sessions,
            commands::assistant_sessions::get_assistant_session,
            commands::assistant_sessions::save_assistant_session,
            commands::assistant_sessions::delete_assistant_session,
            // Database additional commands
            commands::database::db_get_table_structure,
            commands::database::db_get_table_primary_keys,
            commands::database::db_get_views,
            commands::database::db_get_create_sql,
            commands::database::db_get_table_data,
            commands::database::db_compare_structures,
            commands::database::db_execute_structure_sync,
            commands::database::db_compare_data,
            commands::database::db_execute_data_sync,
            commands::database::db_backup_create,
            commands::database::db_backup_list,
            commands::database::db_backup_restore,
            commands::database::db_backup_delete,
            commands::database::db_redis_databases,
            commands::database::db_redis_keys,
            commands::database::db_redis_keys_tree,
            commands::database::db_redis_keys_by_type,
            commands::database::db_redis_key_info,
            commands::database::db_redis_key_value,
            commands::database::db_redis_set_key,
            commands::database::db_redis_add_key,
            commands::database::db_redis_delete_key,
            commands::database::db_redis_exec,
            commands::database::db_redis_scan_keys,
            commands::database::db_redis_streams,
            commands::database::db_redis_stream_info,
            commands::database::db_redis_stream_messages,
            commands::database::db_redis_stream_add,
            commands::database::db_redis_stream_del,
            commands::database::db_redis_stream_delete,
            commands::database::db_redis_stream_group_create,
            commands::database::db_redis_stream_group_destroy,
            commands::database::db_redis_stream_consumers,
            commands::database::db_redis_stream_pending,
            commands::database::db_redis_stream_claim,
            commands::database::db_redis_stream_ack,
            commands::database::db_redis_stream_retry,
            commands::database::db_redis_stream_trim,
            commands::database::db_redis_zset_range,
            commands::database::db_redis_zset_remove,
            // DDL/DML commands
            commands::database::db_insert_table_row,
            commands::database::db_update_table_row,
            commands::database::db_delete_table_row,
            commands::database::db_get_table_data_filtered,
            commands::database::db_test,
            // LAN commands
            // Settings additional commands
            commands::settings::check_network_permission,
            commands::settings::get_menu_icon,
            commands::settings::get_data_dir,
            commands::settings::set_data_dir,
            // Git commands
            commands::git::get_git_branches,
            commands::git::get_git_commits,
            commands::git::scan_local_repos,
            commands::git::validate_repo_path,
            commands::git::open_in_file_manager,
            commands::git::get_git_commit_detail,
            // Git 状态操作
            commands::git::git_status,
            commands::git::git_current_branch,
            commands::git::git_branches,
            commands::git::git_log,
            commands::git::git_diff,
            // Git 写操作
            commands::git::git_add,
            commands::git::git_reset,
            commands::git::git_commit,
            commands::git::git_checkout,
            commands::git::git_create_branch,
            commands::git::git_delete_branch,
            commands::git::git_merge,
            // Git 远程操作
            commands::git::git_pull,
            commands::git::git_push,
            commands::git::git_force_push,
            commands::git::git_fetch,
            commands::git::git_remotes,
            commands::git::git_discard_changes,
            // Git Stash 操作
            commands::git::git_stash_save,
            commands::git::git_stash_list,
            commands::git::git_stash_show,
            commands::git::git_stash_apply,
            commands::git::git_stash_pop,
            commands::git::git_stash_drop,
            // Git Tag 操作
            commands::git::git_list_tags,
            commands::git::git_create_tag,
            commands::git::git_delete_tag,
            // Git Rebase 操作
            commands::git::git_rebase,
            commands::git::git_rebase_abort,
            commands::git::git_rebase_continue,
            commands::git::git_rebase_interactive,
            commands::git::git_rebase_todo_list,
            // Git 高级操作
            commands::git::git_file_history,
            commands::git::git_unpushed_commits,
            commands::git::git_cherry_pick,
            commands::git::git_revert,
            commands::git::git_amend_commit,
            commands::git::git_reset_to_commit,
            commands::git::git_file_blame,
            commands::git::git_submodule_list,
            commands::git::git_submodule_init,
            // Git 远程仓库管理
            commands::git::git_add_remote,
            commands::git::git_delete_remote,
            commands::git::git_rename_branch,
            commands::git::git_diff_branches,
            commands::git::git_push_tags,
            commands::git::git_clean,
            commands::git::git_delete_remote_branch,
            commands::git::git_checkout_remote_branch,
            commands::git::git_get_file_at_revision,
            // Git 新增高级命令
            commands::git::git_submodule_update,
            commands::git::git_submodule_update_all,
            commands::git::git_compare_commits,
            commands::git::git_create_patch,
            commands::git::git_apply_patch,
            commands::git::git_raw_command,
            commands::git::get_file_tree,
            commands::git::read_file_content,
            commands::git::save_file_content,
            // Git sync commands
            commands::git_sync::git_sync_status,
            commands::git_sync::git_sync_configure,
            commands::git_sync::git_sync_init,
            commands::git_sync::git_sync_pull,
            commands::git_sync::git_sync_push,
            // Nginx commands
            commands::nginx::get_all_nginx_presets,
            commands::nginx::add_nginx_preset,
            commands::nginx::update_nginx_preset,
            commands::nginx::delete_nginx_preset,
            commands::nginx::fetch_nginx_config,
            commands::nginx::test_nginx_config,
            commands::nginx::test_nginx_config_content,
            commands::nginx::deploy_nginx_config,
            commands::nginx::deploy_nginx_config_decomposed,
            commands::nginx::get_nginx_config_versions,
            commands::nginx::save_nginx_config_version,
            commands::nginx::set_active_nginx_version,
            // NginxServer commands
            commands::nginx::get_servers_by_preset,
            commands::nginx::add_nginx_server,
            commands::nginx::update_nginx_server,
            commands::nginx::delete_nginx_server,
            // NginxLocation commands
            commands::nginx::get_locations_by_server,
            commands::nginx::add_nginx_location,
            commands::nginx::update_nginx_location,
            commands::nginx::delete_nginx_location,
            // NginxUpstream commands
            commands::nginx::get_upstreams_by_preset,
            commands::nginx::add_nginx_upstream,
            commands::nginx::update_nginx_upstream,
            commands::nginx::delete_nginx_upstream,
            // NginxUpstreamServer commands
            commands::nginx::get_upstream_servers,
            commands::nginx::add_nginx_upstream_server,
            commands::nginx::update_nginx_upstream_server,
            commands::nginx::delete_nginx_upstream_server,
            // NginxHttpParam commands
            commands::nginx::get_http_params_by_preset,
            commands::nginx::add_nginx_http_param,
            commands::nginx::update_nginx_http_param,
            commands::nginx::delete_nginx_http_param,
            // NginxStream commands
            commands::nginx::get_streams_by_preset,
            commands::nginx::add_nginx_stream,
            commands::nginx::update_nginx_stream,
            commands::nginx::delete_nginx_stream,
            // NginxCert commands
            commands::nginx::get_certs_by_preset,
            commands::nginx::add_nginx_cert,
            commands::nginx::update_nginx_cert,
            commands::nginx::delete_nginx_cert,
            // NginxTemplate commands
            commands::nginx::get_templates_by_preset,
            commands::nginx::add_nginx_template,
            commands::nginx::update_nginx_template,
            commands::nginx::delete_nginx_template,
            // NginxPreview commands
            commands::nginx::preview_nginx_server,
            // NginxBasicSetting commands
            commands::nginx::get_basic_settings,
            commands::nginx::save_basic_settings,
            // NginxParam commands
            commands::nginx::get_params_by_preset,
            commands::nginx::add_nginx_param,
            commands::nginx::update_nginx_param,
            commands::nginx::delete_nginx_param,
            // NginxDenyAllow commands
            commands::nginx::get_deny_allows_by_preset,
            commands::nginx::add_nginx_deny_allow,
            commands::nginx::update_nginx_deny_allow,
            commands::nginx::delete_nginx_deny_allow,
            // NginxPassword commands
            commands::nginx::get_passwords_by_preset,
            commands::nginx::add_nginx_password,
            commands::nginx::update_nginx_password,
            commands::nginx::delete_nginx_password,
            // Config Generation
            commands::nginx::generate_nginx_config,
            commands::nginx::generate_nginx_config_decomposed,
            commands::nginx::import_nginx_config,
            commands::nginx::get_nginx_preset_stats,
            // 多服务器同步（一键同步）
            commands::nginx::get_nginx_preset_targets,
            commands::nginx::set_nginx_preset_targets,
            commands::nginx::sync_nginx_preset_to_servers,
            commands::nginx::sync_nginx_preset_decomposed,
            // ACME 证书
            commands::nginx::detect_acme_sh,
            commands::nginx::issue_nginx_cert,
            commands::nginx::renew_nginx_cert,
            // 静态站点目录（www）
            commands::nginx::get_www_dirs_by_preset,
            commands::nginx::add_nginx_www_dir,
            commands::nginx::update_nginx_www_dir,
            commands::nginx::delete_nginx_www_dir,
            commands::nginx::upload_nginx_www_dir,
            commands::nginx::clean_nginx_www_dir,
            // nginx 日志登记
            commands::nginx::get_nginx_logs_by_preset,
            commands::nginx::add_nginx_log,
            commands::nginx::update_nginx_log,
            commands::nginx::delete_nginx_log,
            commands::nginx::resolve_nginx_log_server,
            commands::nginx::build_nginx_log_tail_cmd,
            // Disk cleaner commands
            commands::disk_cleaner::get_home_dir,
            commands::disk_cleaner::get_disk_info,
            commands::disk_cleaner::scan_directory,
            commands::disk_cleaner::scan_by_category,
            commands::disk_cleaner::get_cache_paths,
            commands::disk_cleaner::delete_items,
            commands::disk_cleaner::find_duplicates,
            // Alert commands
            commands::alert::get_email_config,
            commands::audit::audit_list,
            commands::cli_install::check_cli_version,
            commands::cli_install::install_cli,
            commands::cli_install::sync_user_skills,
            commands::alert::test_email_config,
            commands::alert::save_email_config,
            commands::alert::get_alert_services,
            commands::alert::add_alert_service,
            commands::alert::update_alert_service,
            commands::alert::delete_alert_service,
            commands::alert::get_alert_resources,
            commands::alert::add_alert_resource,
            commands::alert::update_alert_resource,
            commands::alert::delete_alert_resource,
            commands::alert::get_alert_history,
            commands::alert::trigger_alert_check,
            commands::git_repo::get_git_repos,
            commands::git_repo::add_git_repo,
            commands::git_repo::update_git_repo,
            commands::git_repo::delete_git_repo,
            update_frequent_menu,
            // HTTP Fetch (HTML to Markdown tool)
            commands::fetch::fetch_page_content,
            commands::fetch::fetch_page_content_js,
            // Agent commands (direct DB access)
            // Image commands
            commands::image::image_compress,
            commands::image::image_compress_with_options,
            commands::image::image_resize,
            commands::image::image_convert,
            commands::image::image_crop,
            commands::image::image_remove_bg,
            // rembg 环境状态与一键安装（去背景功能的依赖引导）
            commands::image::rembg_status,
            commands::image::rembg_install,
            // 抠图取消（长任务必备：首次要下 1GB 模型）
            commands::image::remove_bg_cancel,
            commands::image::clean_temp_dir,
            // ============ AI 图像（涂抹抠图 SAM / 智能消除 LaMa / 换脸 InSwapper）====
            commands::ai_image::ai_image_status,
            commands::ai_image::ai_model_ensure,
            commands::ai_image::ai_sam_segment,
            commands::ai_image::ai_lama_inpaint,
            commands::ai_image::ai_face_swap,
            commands::ai_image::ai_cancel,

            // ===== LocalSend（与手机 LocalSend App 互通）=====
            commands::localsend::localsend_status,
            commands::localsend::localsend_received,
            commands::localsend::localsend_peers,
            commands::localsend::localsend_read_clipboard,
            commands::localsend::localsend_check_paths,
            commands::localsend::localsend_set_alias,
            commands::localsend::localsend_set_pin,
            commands::localsend::localsend_start,
            commands::localsend::localsend_read_text,
            commands::localsend::localsend_open_file,
            commands::localsend::localsend_reveal_file,
            commands::localsend::localsend_send_file,
            commands::localsend::localsend_send_clipboard,
            commands::localsend::localsend_send_folder,
            commands::localsend::localsend_send_text,
            // ===== lanchat（移植自 DumKing/lanchat，112 个命令）=====
            commands::lanchat_bridge::lc_set_active_conversation,
            commands::lanchat_bridge::lc_refresh_update_proxy,
            commands::lanchat_bridge::lc_get_platform_info,
            commands::lanchat_bridge::lc_get_face_monitor_status,
            commands::lanchat_bridge::lc_get_vision_runtime_snapshot,
            commands::lanchat_bridge::lc_set_vision_runtime_paused,
            commands::lanchat_bridge::lc_update_face_monitor_local_settings,
            commands::lanchat_bridge::lc_submit_face_monitor_frame,
            commands::lanchat_bridge::lc_submit_vision_frame_raw,
            commands::lanchat_bridge::lc_get_vision_runtime_diagnostics,
            commands::lanchat_bridge::lc_list_vision_model_profiles,
            commands::lanchat_bridge::lc_refresh_vision_model_catalog,
            commands::lanchat_bridge::lc_install_vision_model_profile,
            commands::lanchat_bridge::lc_uninstall_vision_model_profile,
            commands::lanchat_bridge::lc_activate_vision_model_profile,
            commands::lanchat_bridge::lc_list_face_people,
            commands::lanchat_bridge::lc_delete_face_person_local,
            commands::lanchat_bridge::lc_delete_local_face_person_reference_photo,
            commands::lanchat_bridge::lc_analyze_face_reference_photo_candidates,
            commands::lanchat_bridge::lc_save_face_reference_photo,
            commands::lanchat_bridge::lc_create_local_face_person,
            commands::lanchat_bridge::lc_get_effective_face_monitor_policy,
            commands::lanchat_bridge::lc_list_camera_face_alerts,
            commands::lanchat_bridge::lc_clear_camera_face_alerts,
            commands::lanchat_bridge::lc_send_camera_face_alert_feedback,
            commands::lanchat_bridge::lc_send_face_monitor_policy,
            commands::lanchat_bridge::lc_send_face_person_policy,
            commands::lanchat_bridge::lc_get_app_version_info,
            commands::lanchat_bridge::lc_check_for_update,
            commands::lanchat_bridge::lc_get_update_github_token_info,
            commands::lanchat_bridge::lc_save_update_github_token,
            commands::lanchat_bridge::lc_clear_update_github_token,
            commands::lanchat_bridge::lc_open_update_url,
            commands::lanchat_bridge::lc_is_portable_runtime,
            commands::lanchat_bridge::lc_send_admin_remote_update,
            commands::lanchat_bridge::lc_execute_admin_remote_update,
            commands::lanchat_bridge::lc_install_portable_update,
            commands::lanchat_bridge::lc_get_profile,
            commands::lanchat_bridge::lc_update_profile,
            commands::lanchat_bridge::lc_list_peers,
            commands::lanchat_bridge::lc_update_peer_note,
            commands::lanchat_bridge::lc_delete_peer,
            commands::lanchat_bridge::lc_admin_rename_peer,
            commands::lanchat_bridge::lc_connect_peer,
            commands::lanchat_bridge::lc_list_conversations,
            commands::lanchat_bridge::lc_delete_direct_conversation,
            commands::lanchat_bridge::lc_list_game_stats,
            commands::lanchat_bridge::lc_upsert_game_stats,
            commands::lanchat_bridge::lc_list_minesweeper_leaderboard,
            commands::lanchat_bridge::lc_upsert_minesweeper_leaderboard,
            commands::lanchat_bridge::lc_list_channel_members,
            commands::lanchat_bridge::lc_create_private_channel,
            commands::lanchat_bridge::lc_invite_private_channel_members,
            commands::lanchat_bridge::lc_remove_private_channel_member,
            commands::lanchat_bridge::lc_leave_private_channel,
            commands::lanchat_bridge::lc_set_private_channel_member_muted,
            commands::lanchat_bridge::lc_dissolve_private_channel,
            commands::lanchat_bridge::lc_admin_mute_channel_member,
            commands::lanchat_bridge::lc_build_private_channel_invite_card,
            commands::lanchat_bridge::lc_accept_private_channel_invite,
            commands::lanchat_bridge::lc_is_channel_muted,
            commands::lanchat_bridge::lc_broadcast_channel_notice,
            commands::lanchat_bridge::lc_list_messages,
            commands::lanchat_bridge::lc_send_message,
            commands::lanchat_bridge::lc_authenticate_super_admin,
            commands::lanchat_bridge::lc_clear_super_admin_session,
            commands::lanchat_bridge::lc_is_super_admin_authenticated,
            commands::lanchat_bridge::lc_simulate_message,
            commands::lanchat_bridge::lc_save_system_notice,
            commands::lanchat_bridge::lc_recall_message,
            commands::lanchat_bridge::lc_send_file_message,
            commands::lanchat_bridge::lc_send_pasted_image_message,
            commands::lanchat_bridge::lc_cache_preview_media,
            commands::lanchat_bridge::lc_get_preview_media_cache_info,
            commands::lanchat_bridge::lc_clear_preview_media_cache,
            commands::lanchat_bridge::lc_send_voice_message,
            commands::lanchat_bridge::lc_send_game_frame,
            commands::lanchat_bridge::lc_send_call_signal,
            commands::lanchat_bridge::lc_send_quick_alert,
            commands::lanchat_bridge::lc_simulate_quick_alert,
            commands::lanchat_bridge::lc_send_quick_alert_feedback,
            commands::lanchat_bridge::lc_send_quick_alert_trust_reset,
            commands::lanchat_bridge::lc_send_admin_disco_mode,
            commands::lanchat_bridge::lc_send_admin_alert_mode,
            commands::lanchat_bridge::lc_send_admin_alert_push_policy,
            commands::lanchat_bridge::lc_send_nudge,
            commands::lanchat_bridge::lc_reveal_and_shake_main_window,
            commands::lanchat_bridge::lc_list_admin_notifications,
            commands::lanchat_bridge::lc_send_admin_notification,
            commands::lanchat_bridge::lc_submit_admin_notification,
            commands::lanchat_bridge::lc_decide_admin_notification,
            commands::lanchat_bridge::lc_list_desktop_pets,
            commands::lanchat_bridge::lc_refresh_desktop_pets,
            commands::lanchat_bridge::lc_import_desktop_pet,
            commands::lanchat_bridge::lc_remove_desktop_pet,
            commands::lanchat_bridge::lc_select_desktop_pet,
            commands::lanchat_bridge::lc_get_desktop_pet_settings,
            commands::lanchat_bridge::lc_update_desktop_pet_settings,
            commands::lanchat_bridge::lc_apply_admin_alert_push_policy,
            commands::lanchat_bridge::lc_update_desktop_pet_playback_config,
            commands::lanchat_bridge::lc_open_desktop_pet_folder,
            commands::lanchat_bridge::lc_set_desktop_pet_enabled,
            commands::lanchat_bridge::lc_update_desktop_pet_state,
            commands::lanchat_bridge::lc_register_desktop_pet_send_hotkey,
            commands::lanchat_bridge::lc_register_desktop_pet_stop_hotkey,
            commands::lanchat_bridge::lc_hide_to_tray,
            commands::lanchat_bridge::lc_start_main_window_drag,
            commands::lanchat_bridge::lc_minimize_main_window,
            commands::lanchat_bridge::lc_toggle_main_window_maximized,
            commands::lanchat_bridge::lc_show_from_tray,
            commands::lanchat_bridge::lc_update_tray_attention,
            commands::lanchat_bridge::lc_quit_app,
            commands::lanchat_bridge::lc_repair_windows_firewall,
            // ===== 局域网远程控制（RustDesk fork，桌面专属，不进 Web dispatch）=====
            // 帧走 Channel 裸字节（BGRA，见 rustdesk_bridge.rs 模块注释），
            // 元数据走 rd:connected / rd:closed / rd:message / rd:displays 事件。
            commands::rustdesk_bridge::rd_get_server_info,
            // 屏幕录制权限：三态各自独立上报（授权=系统记账，生效=流能不能开），
            // 以及「真抓一次」/ 请求授权 / 打开设置面板三个动作。
            commands::rustdesk_bridge::rd_probe_screen_capture,
            commands::rustdesk_bridge::rd_request_screen_permission,
            commands::rustdesk_bridge::rd_open_screen_permission_settings,
            commands::rustdesk_bridge::rd_start_server,
            commands::rustdesk_bridge::rd_start_session,
            commands::rustdesk_bridge::rd_close_session,
            commands::rustdesk_bridge::rd_send_key,
            commands::rustdesk_bridge::rd_send_text,
            commands::rustdesk_bridge::rd_send_mouse,
            commands::rustdesk_bridge::rd_switch_display,
            commands::rustdesk_bridge::rd_login,
            commands::rustdesk_bridge::rd_send_2fa,
            // 画质档位：引擎默认 balanced（码率系数 0.67），1080P 下会糊。
            commands::rustdesk_bridge::rd_set_image_quality,
            commands::rustdesk_bridge::rd_get_image_quality,
            commands::rustdesk_bridge::rd_get_privacy_mode,
            commands::rustdesk_bridge::rd_set_privacy_mode,
            // 被控端设置：永久密码、凭据策略、入站允许方式（点击确认）。
            commands::rustdesk_bridge::rd_set_permanent_password,
            commands::rustdesk_bridge::rd_get_host_policy,
            commands::rustdesk_bridge::rd_set_verification_method,
            commands::rustdesk_bridge::rd_set_approve_mode,
            commands::rustdesk_bridge::rd_answer_incoming,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Tauri application");
}
