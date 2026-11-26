//! 单实例保护的**配置回归测试**。
//!
//! 为什么需要它（2026-11-26 LAN 审查 R1 实测）：SuperTool 双击多开时会各自绑定
//! UDP 49152（`SO_REUSEADDR` + macOS `SO_REUSEPORT`）。实测**两个 socket 都能
//! 绑定成功，但全部包只投给其中一个，另一个收到 0 条** —— 于是后启动的实例
//! 看起来"离线"、消息时好时坏。
//!
//! 修复：注册 `tauri-plugin-single-instance`，第二个实例在**任何窗口/后台服务
//! 初始化之前**就 `exit(0)`。
//!
//! 这个测试不启动应用（那需要图形环境且会抢占真实实例的端口），而是校验源码
//! 与依赖配置：一旦有人删掉插件、或把注册顺序挪到其他插件之后，测试就会失败。
//!
//! 顺序为什么重要：若单实例检查放在后面，第二个实例会先把其他插件、窗口、
//! 后台线程初始化一遍才退出——LAN 服务正是其中之一，端口已被抢过一次。
//!
//! Run: cargo test -p supertool --test single_instance_guard

use std::path::Path;

fn read(rel: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("tauri/ 应有上级目录");
    let p = root.join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("读取 {} 失败: {}", p.display(), e))
}

#[test]
fn dependency_is_declared() {
    let cargo = read("tauri/Cargo.toml");
    assert!(
        cargo.contains("tauri-plugin-single-instance"),
        "tauri/Cargo.toml 必须依赖 tauri-plugin-single-instance（否则双击多开会抢 UDP 49152）"
    );
}

#[test]
fn plugin_is_registered_before_all_others() {
    let main = read("tauri/src/main.rs");

    let si = main
        .find("tauri_plugin_single_instance::init")
        .expect("main.rs 必须注册 tauri_plugin_single_instance::init");

    // 其余插件的注册位置必须都在单实例之后
    for other in [
        "tauri_plugin_notification::init",
        "tauri_plugin_dialog::init",
        "tauri_plugin_fs::init",
        "tauri_plugin_shell::init",
        "tauri_plugin_opener::init",
        "tauri_plugin_store::Builder",
    ] {
        if let Some(pos) = main.find(other) {
            assert!(
                si < pos,
                "单实例插件必须**先于** {} 注册（当前 {} > {}）。\
                 顺序错了会让第二实例先初始化其他插件/服务才退出。",
                other,
                si,
                pos
            );
        }
    }
}

#[test]
fn callback_focuses_existing_window() {
    let main = read("tauri/src/main.rs");
    let start = main
        .find("tauri_plugin_single_instance::init")
        .expect("应已注册单实例插件");
    // 取回调这段文本（到下一个 .plugin( 为止）
    let rest = &main[start..];
    let end = rest.find(".plugin(").unwrap_or(rest.len());
    let body = &rest[..end];

    assert!(
        body.contains("get_webview_window(\"main\")"),
        "回调里应聚焦已存在的主窗口，用户才知道「程序本来就在运行」而不是双击没反应"
    );
    assert!(
        body.contains("set_focus"),
        "回调必须调用 set_focus，否则新实例退出后窗口不前置，用户以为启动失败"
    );
}
