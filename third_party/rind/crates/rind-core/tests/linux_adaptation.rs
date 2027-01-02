//! Linux 适配回归：真实 Linux 目录布局（~/.cache、~/.local/share、工作目录项目）下
//! 清理扫描、保护区与空间分析都能工作，且 macOS 专属项缺省不误报。

use std::path::{Path, PathBuf};
use std::time::Duration;

use rind_core::cleanup::{CleanupCategory, CleanupOptions};
use rind_core::space::SpaceOptions;
use rind_core::Env;

fn linux_env(home: &Path) -> Env {
    Env {
        home: home.to_path_buf(),
        user_library: home.join(".local/share"),
        cache_dir: home.join(".cache"),
        system_library: PathBuf::from("/Library"),
        app_dirs: Vec::new(),
        system_app_dirs: Vec::new(),
        data_dir: home.join(".local/share/rind"),
        receipts_dir: PathBuf::from("/nonexistent/rind-receipts"),
        homebrew_prefix: None,
    }
}

fn write_file(path: &Path, bytes: usize) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, vec![b'x'; bytes]).unwrap();
}

#[test]
fn linux_cleanup_scan_finds_caches_browsers_packages_and_dev_artifacts() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let env = linux_env(home);

    // 应用缓存（~/.cache 一层）
    write_file(&home.join(".cache/app-cache/data.bin"), 4096);
    // 固定包管理器缓存
    write_file(&home.join(".cache/pip/http-cache/body"), 4096);
    write_file(&home.join(".npm/_cacache/content-v2/blob"), 2048);
    // 浏览器缓存（profile 里的 Cache 目录）
    write_file(&home.join(".cache/google-chrome/Default/Cache/data_0"), 4096);
    write_file(&home.join(".config/google-chrome/Default/Preferences"), 128);
    // 项目开发产物：有 Cargo.toml + Cargo.lock + 标记文件
    let proj = home.join("work/demo");
    write_file(&proj.join("Cargo.toml"), 32);
    write_file(&proj.join("Cargo.lock"), 32);
    write_file(&proj.join("target/debug/CACHEDIR.TAG"), 64);
    write_file(&proj.join("target/debug/app"), 8192);

    let opts = CleanupOptions {
        measure: true,
        size_budget: Duration::from_secs(5),
        cancel: None,
        project_roots: vec![home.join("work")],
        artifact_min_age_days: 0,
        categories: Vec::new(),
        running_executables: Some(vec![PathBuf::from("/bin/true")]),
    };
    let report = rind_core::cleanup::scan(&env, &[], &opts, &|_| {});
    let find = |p: &Path| report.items.iter().find(|i| i.path == p).cloned();

    let app = find(&home.join(".cache/app-cache")).expect("app cache listed");
    assert_eq!(app.category, CleanupCategory::AppCaches);
    assert!(app.size.known().is_some(), "size measured");

    let pip = find(&home.join(".cache/pip")).expect("pip cache listed");
    assert_eq!(pip.category, CleanupCategory::PackageCaches);
    assert!(pip.suggested, "vetted package cache is suggested");

    let chrome = find(&home.join(".cache/google-chrome/Default/Cache")).expect("chrome cache listed");
    assert_eq!(chrome.category, CleanupCategory::BrowserCaches);

    let target = find(&proj.join("target")).expect("cargo target listed");
    assert_eq!(target.category, CleanupCategory::DevArtifacts);
    assert!(target.suggested, "project artifact older than 0 days is suggested");

    // macOS 专属位置在这台机器上不存在，不应该凭空出现
    assert!(!report
        .items
        .iter()
        .any(|i| i.path.to_string_lossy().contains("Library/Caches/com.apple")));
}

#[test]
fn linux_protect_blocks_home_secrets_and_supertool_data() {
    let dir = tempfile::tempdir().unwrap();
    let env = linux_env(dir.path());
    assert_eq!(
        rind_core::protect::check(&env, &env.home.join(".ssh")),
        Some(rind_core::ProtectReason::SshKeys)
    );
    assert_eq!(
        rind_core::protect::check(&env, &env.home.join(".gnupg")),
        Some(rind_core::ProtectReason::GpgKeys)
    );
    assert_eq!(
        rind_core::protect::check(&env, &env.home.join(".supertool-lite/supertool.db")),
        Some(rind_core::ProtectReason::RindItself)
    );
    assert!(matches!(
        rind_core::protect::check(&env, &env.home.join(".config")),
        Some(rind_core::ProtectReason::RootFolder)
    ));
    assert!(matches!(
        rind_core::protect::check(&env, Path::new("/usr/bin/ls")),
        Some(rind_core::ProtectReason::SystemPath)
    ));
}

#[test]
fn linux_space_analysis_reports_sizes() {
    let dir = tempfile::tempdir().unwrap();
    let env = linux_env(dir.path());
    let root = dir.path().join("data");
    write_file(&root.join("big.bin"), 1024 * 1024);
    write_file(&root.join("sub/small.txt"), 2048);
    let report = rind_core::space::analyze(&env, &root, &SpaceOptions::default(), &|_| {});
    assert!(report.root.size.known().unwrap_or(0) >= 1024 * 1024);
    assert!(!report.incomplete);
    assert!(report.unreadable.is_empty(), "{:?}", report.unreadable);
}
