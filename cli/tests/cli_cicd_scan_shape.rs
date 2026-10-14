//! `stool cicd tools --scan-path` 的构建工具检测必须**说真话**。
//!
//! ## 背景（2026-10-15）
//!
//! `scan_project_modules`（core/src/logic/cicd_tools.rs）返回
//! `{success, modules: [{name, path, type, children}]}`。
//! CLI 却去读 `hasPomXml` / `hasBuildGradle` / `hasPackageJson`
//! —— 三个键 core 从不产出 → 全部 `unwrap_or(false)` →
//! **三个恒显示 ❌**，即使仓库里明明有 package.json：
//!
//!     $ stool cicd tools --scan-path <有 package.json 的仓库>
//!       pom.xml: ❌ | build.gradle: ❌ | package.json: ❌
//!
//! 改为**从 modules 的 type 推导**（core 已判定 npm / maven / gradle）。
//! 本文件锁两件事：源码不再读幻影键 + 行为与真实文件系统一致。

use std::process::Command;

fn src() -> String {
    String::from_utf8_lossy(
        &std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/cicd.rs"),
        )
        .expect("读不到 cli/src/commands/cicd.rs"),
    )
    .to_string()
}

#[test]
fn does_not_read_phantom_flags() {
    let s = src();
    for bad in ["\"hasPomXml\"", "\"hasBuildGradle\"", "\"hasPackageJson\""] {
        assert!(
            !s.contains(bad),
            "cicd.rs 不得读 `{bad}` —— core 的 scan_project_modules 不产出该键，\
             读它会让三个构建工具标记**恒为 ❌**（连有 package.json 的仓库也报无）。"
        );
    }
}

#[test]
fn derives_flags_from_module_types() {
    let s = src();
    assert!(
        s.contains("get(\"modules\")"),
        "必须从 core 真实返回的 `modules` 取数据。"
    );
    assert!(
        s.contains("\"type\""),
        "必须读 module 的 `type`（core 判定的 npm/maven/gradle）。"
    );
}

/// 行为验证：core 的扫描结果必须能推出"有 package.json"。
#[test]
fn scan_truthfully_reports_package_json() {
    let dir = std::env::temp_dir().join(format!("cliscan_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("package.json"), br#"{"name":"probe"}"#).unwrap();

    let v = supertool_core::logic::cicd_tools::scan_project_modules(dir.to_str().unwrap());
    let types: Vec<String> = v
        .get("modules")
        .and_then(|m| m.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.get("type").and_then(|t| t.as_str()))
                .map(|t| t.to_ascii_lowercase())
                .collect()
        })
        .unwrap_or_default();
    assert!(
        types.iter().any(|t| t.contains("npm") || t.contains("node")),
        "有 package.json 的目录必须被判定为 npm 类模块（否则 CLI 会显示 ❌）。\
         实际 type 列表：{types:?}"
    );

    // 负例：空目录不应出现任何构建工具类型
    let empty = std::env::temp_dir().join(format!("cliscan_empty_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&empty);
    std::fs::create_dir_all(&empty).unwrap();
    let v2 = supertool_core::logic::cicd_tools::scan_project_modules(empty.to_str().unwrap());
    let n = v2
        .get("modules")
        .and_then(|m| m.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    assert_eq!(n, 0, "空目录不应扫出模块（否则 CLI 会误报 ✅）");

    let _ = Command::new("true").status();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&empty);
}
