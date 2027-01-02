# T-31 用 rind 替换磁盘清理 —— 研发自测记录

工作区：`.parallel-wt/T31-rind`（分支 `lite-align/T31-rind`）；主工作区 `/home/fufy/workspace/supertool` 同步了相同源码改动。
最终测试二进制：`/home/fufy/.cache/qa-T31/bin3`（硬链接自 2027-01-02 13:02 构建的 `target/debug/desktop-gpui`，与最终源码一致）。
隔离自测环境（已停止，未留进程）：Xvfb `:1062`（`/home/fufy/.local/bin/Xvfb`，1440x900x24，已按新规矩弃用 Xephyr 并终止此前的 :1061）
+ 独立 `HOME=/home/fufy/.cache/qa-T31/home`、`SUPERTOOL_LITE_DATA_DIR=/home/fufy/.cache/qa-T31/data`、`XDG_*`、`TMPDIR=/home/fufy/.cache/tmpbuild`，清除 `WAYLAND_DISPLAY`。未触碰真实 HOME/生产库。

## 改动范围

- 新增 `third_party/rind/`（上游 ahjdzx/rind 0.2.5，提交 3e3ea971…，GPL-3.0-or-later；保留 LICENSE，说明见 `UPSTREAM.md`）：
  `rind-core` / `rind-i18n` / `rind-app`（改为 lib 嵌入）+ 规则/文档。
- `desktop-gpui`「磁盘清理」页改用 `rind_app::RindApp::new_embedded`（顶部标签页：总览/缓存清理/空间分析/历史/设置；Linux 隐藏 macOS 专属的卸载 App/孤儿/启动项页）。
- 删除旧的 Lite 磁盘清理实现：`disk_cleaner_view.rs`、`w7_state` 的路径白名单/风险/删除逻辑与测试、设置页「磁盘清理」卡片及其输入/扫描/删除/确认弹窗、`crud_tests` 对应测试与 import。
- 启动资产改为 `rind_app::app_assets::AppAssets`（补 Rind 用到的 Lucide 图标）；全局注入 `EmbeddedMode` / `CleanupPrefs` / `LangSetting`。
- Linux 适配：`Env::detect` 用 `~/.cache`（`cache_dir`）、`~/.local/share/rind`；freedesktop 废纸篓 `~/.local/share/Trash/{files,info}`（写 `.trashinfo`，跨卷复制校验）；放回用 `renameat2(RENAME_NOREPLACE)`；保护区补 Linux 敏感目录/系统路径；清理规则补 Linux 缓存/浏览器/包管理器/`~/work|~/workspace` 项目根；稳定 inode 按 `statfs.f_type`；文案去掉 Linux 上的 macOS 专有表述。

## 自测结果

- `cargo test -p rind-core --lib`：212 passed / 0 failed。
- `cargo test -p rind-core --test linux_adaptation`：3 passed（Linux 缓存/浏览器/包管理/开发产物扫描、敏感区保护、空间分析）。
- `cargo test -p rind-app --lib --offline`：25 passed / 0 failed。
- `cargo test -p desktop-gpui --offline`：**273 passed / 2 failed / 6 ignored**；2 项失败为既有 LocalSend 测试端口 53317/53318 被并行的其他任务 desktop-gpui 进程占用（`Address already in use`），与本次改动无关。
- `cargo build -p desktop-gpui` 成功（13:02 最终二进制）。

## 隔离 Xvfb 实机验证（截图：`/home/fufy/.cache/qa-T31/shots/`）

- 深色（supertool）与浅色（aurora）主题均正常渲染，对比度可读；浅色截图 `22/23/24/25`。
- 缓存清理：扫描出 `~/.cache` 应用缓存、Chrome 浏览器缓存、pip 包缓存、`~/work/demo/target` 项目产物、`~/.cache/ms-playwright`（NeedsReview 不预勾）；底栏「已选 6 项 · 可释放 13.6 MB · 清理所选」（`30-xvfb-cleanup.png`）。
- 确认弹窗（移到废纸篓？）出现，取消保留文件；确认后 6 项真实移入 `~/.local/share/Trash/files` + `.trashinfo`，写 `~/.local/share/rind/history.jsonl`，顶部 toast 汇总，列表自动刷新只余 NeedsReview（`12/13`，文件系统核对通过）。
- 历史页显示批次记录；点「放回原处」6 项全部恢复原路径、废纸篓清空；空间分析移动 `~/data` 再放回同样通过（`14/15/20`，文件系统核对通过）。
- 空间分析家目录：显示各目录大小条与受保护原因（`.local`/`.config`/`.ssh`），底栏可选中并移入废纸篓（`16/18/19`；Linux 不再显示 Library/Applications 入口）。
- 设置页：不显示外观切换；语言/清理范围/未动时间/保护区（Linux 仅列存在的 `~/.ssh`、废纸篓）/关于（文案改为通用磁盘清理，不再写 macOS）（`31-xvfb-settings.png`）。
- 总览：磁盘容量条、可释放 13.6 MB、只显示「缓存清理」「大文件」两张卡（Linux 隐藏 App/孤儿/启动项卡）（`25-light-overview.png`）。

## 未改动（有意保留）

旧端（Tauri / Vue / Web）仍在使用 `core/src/logic/disk_cleaner.rs` 等实现，未删除，避免破坏非 Lite 端构建；本次「原磁盘清理代码删除」范围是 SuperTool Lite 的旧实现。

## 返修（2027-01-02 14:00）

专职验收员初审结论：FAIL，唯一挡验收缺陷——Linux 从废纸篓放回后未删 `Trash/info/<name>.trashinfo`（`files/` 已空但 `info/` 留 5 个幽灵条目）。已修：
- `rind-core/src/trash.rs::restore()`：同卷 rename 成功分支与跨卷删源成功分支均调用 `remove_trash_info()` 删除对应 `info/<name>.trashinfo`；`file_goes_to_trash_and_comes_back` 单测补断言（写入时存在、放回后不存在）。
- 顺带修验收建议 2/3：`desktop-gpui/src/w6_state.rs` 更多功能 hub 的「磁盘清理」desc 改为「缓存与项目产物清理、空间占用分析（rind）」，「设置」desc 去掉「磁盘清理」；`rind-app/src/strings.rs::cleanup_card` 副标题改为「共发现 N 项，合计 X」（与主数字口径区分）。
- 新二进制：`/home/fufy/.cache/qa-T31/bin4`（13:58 构建）。返修自测（Xvfb :1063，隔离 HOME=qa-T31/verify2/home）：清理→历史放回后 `Trash/files` 与 `Trash/info` 均空、原文件恢复；总览卡片显示「2.0 MB / 共发现 3 项，合计 2.0 MB」（截图 `40-overview-newcard.png`、`41-restored-info-empty.png`；进程已清理）。

## 独立验收结论（2027-01-02 14:0x）

专职验收员复验 `/home/fufy/.cache/qa-T31/bin4`：**PASS**。原 blockers（恢复后 `Trash/info/*.trashinfo` 残留）已修复并复验三轮（清理 4 目录恢复、同路径二次清理再恢复、空间分析 `~/data` 恢复）：`Trash/files` 与 `Trash/info` 均清空，原文件 sha256 6/6 回原路径；hub 文案与总览副标题改动核对正确；无新回归。复验证据：`/home/fufy/.cache/qa-T31/accept2/shots/`（50–73 系列截图）。测试隔离环境，未触碰真实 HOME。
