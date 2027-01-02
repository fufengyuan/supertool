# Rind（内置磁盘清理 / 空间分析）

- 上游：https://github.com/ahjdzx/rind
- 版本：0.2.5（提交 `3e3ea97182213b60b669b9dcd6a73197ff8400da`）
- 许可证：GPL-3.0-or-later（全文见同目录 `LICENSE`）。SuperTool 整体为 AGPL-3.0-or-later，
  与 GPLv3 兼容；保留上游版权与许可证声明。

## 内置范围

```
third_party/rind/
├── crates/rind-core/   # 全部逻辑：扫描/清理/空间/保护区/废纸篓/History
├── crates/rind-i18n/   # 中文/英文文案
├── crates/rind-app/    # GPUI 页面（已改为 lib，入口由 desktop-gpui 提供）
├── rules/              # 上游 App 规则 TOML（编译时内嵌）
├── docs/, README*.md   # 上游文档
└── LICENSE
```

`rind-cli` 未内置（SuperTool 不需要独立 CLI 入口）。

## 接入方式

- `desktop-gpui` 的「磁盘清理」页（`NavId::DiskCleaner`）现在实例化
  `rind_app::RindApp::new_embedded(...)`，替换了原来的 `disk_cleaner_view.rs`、
  `w7_state` 里的路径白名单逻辑、设置页的「磁盘清理」卡片以及对应测试。
- 嵌入模式（`EmbeddedMode` 全局标记）：
  - 不使用 Rind 自己的主题/外观切换（主题由 SuperTool Lite 的 `theme` 控制）；
  - 不渲染 Rind 自带的 228px 侧栏，改为页面顶部一排标签页（总览 / 清理 / 空间 / 历史 / 设置）；
  - Linux 上隐藏 macOS 专属的「卸载 App / 孤儿 / 启动项」页面，总览卡片与智能扫描同步跳过。
- 资产：`desktop-gpui` 用 `rind_app::app_assets::AppAssets` 启动（在 gpui-kit 默认图标集上
  补充 Rind 用到的 Lucide 图标）。

## Linux 适配（上游为 macOS 应用）

| 位置 | 改动 |
| --- | --- |
| `rind-core/Cargo.toml` | `objc2` / `objc2-foundation` 仅限 macOS 目标 |
| `env.rs` | `Env::detect()` 在 Linux 用 `~/.cache`（缓存）、`~/.local/share/rind`（数据）、空 App 目录；`Env` 新增 `cache_dir` 字段（mac 仍为 `~/Library/Caches`） |
| `trash.rs` | Linux 走 freedesktop 废纸篓 `~/.local/share/Trash/{files,info}`（写 `.trashinfo`，跨卷复制校验）；放回用 `renameat2(RENAME_NOREPLACE)`；macOS 保留 `NSFileManager.trashItem` |
| `protect.rs` | Linux 保护区：`~/.ssh`、`~/.gnupg`、`~/.aws`、`~/.kube`、`~/.password-store`、keyrings、`~/.config/gh|gcloud`、`~/.supertool*`、废纸篓；`~/.config` / `~/.local` / `snap` 等作结构根；系统路径补 `/usr /etc /var /bin /lib /boot /proc /sys /dev /run /opt /snap /srv` |
| `history.rs` | 回收站识别同时接受 `~/.Trash` 与 `~/.local/share/Trash`；不在废纸篓的条目不再阻塞记录标记完成 |
| `cleanup.rs` | 固定清理项补 Linux 常见缓存（`~/.cache/{yarn,pnpm,pypoetry,go-build,deno,composer,Homebrew,electron}`），浏览器缓存补 `~/.cache` 与 `~/.config` 下的 Chrome/Edge/Brave/Firefox 布局，默认项目根补 `~/workspace`、`~/workspaces` |
| `remove.rs` | Linux 稳定 inode 判定改用 `statfs.f_type`（ext4/xfs/btrfs/tmpfs 稳定，vfat/exfat 不稳定） |
| `rind-app` | gpui-kit 0.9 → 1.1（源码基本兼容）；`main.rs` 改为 `lib.rs` 供桌面端嵌入；嵌入模式与 Linux 页面过滤 |
| 测试 | 上游 212 项单测在 Linux 通过（按平台调整了 3 处 macOS 专属断言），另加 `tests/linux_adaptation.rs` 3 项回归；`rind-app` 25 项单测通过；Lite 自测见 `desktop-gpui/qa-notes/T31-rind-selfcheck.md` |
