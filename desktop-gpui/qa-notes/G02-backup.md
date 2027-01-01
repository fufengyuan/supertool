# G02-backup 研发自测与浅色补测证据

功能：备份导入导出弹窗浅色补测 + 后台定时守护与轮转
分支 / worktree：`lite-align/G02-backup`（`/home/fufy/workspace/supertool/.parallel-wt/G02-backup`）
代码改动范围：仅 `desktop-gpui/src/backup_view_aligned.rs`（按 `.parallel-baseline/manifest.json` 全库哈希比对，仅该 1 个文件相对基线变化；未改 core、shell.rs、main.rs、Cargo.toml、共享 state 或共享文档）。另新增本证据文件 `desktop-gpui/qa-notes/G02-backup.md`。

## 隔离环境

- Xephyr：`:1017`（`1440x900`，自测结束已关闭我们的 Xephyr 释放显示号供 QA 使用）
- 环境变量（自测脚本 `/tmp/lite-G02-backup/run.sh`）：
  - `SUPERTOOL_LITE_DATA_DIR=/tmp/lite-G02-backup/data`
  - `HOME=/tmp/lite-G02-backup/home`、`XDG_CONFIG_HOME=/tmp/lite-G02-backup/xdg-config`、`XDG_DATA_HOME=/tmp/lite-G02-backup/xdg-data`、`XDG_CACHE_HOME=/tmp/lite-G02-backup/xdg-cache`
  - 注意：宿主环境默认带 `WAYLAND_DISPLAY=wayland-1` 与 `XDG_SESSION_TYPE=wayland`，GPUI 会优先连宿主 Wayland！实机自测必须显式 `unset WAYLAND_DISPLAY`、`export XDG_SESSION_TYPE=x11`、`export DISPLAY=:1017`（QA 在 Xephyr 上跑时请务必同样处理）。
- 浅色主题：`/tmp/lite-G02-backup/data/lite_settings.json` 设置 `"theme": "aurora", "light_theme": true`。
- 生产库 `~/.supertool/supertool.db` 与用户已打开的 Lite 进程全程未触碰。
- 运行二进制：`/home/fufy/workspace/supertool/.parallel-wt/G02-backup/target/debug/desktop-gpui`（`cargo build -p desktop-gpui --offline` debug 产物）。

---

## 【A】浅色主题补测与导入导出真值验证

### 1. 逐个打开/操作的弹窗与界面（aurora 实机截图位于 `/tmp/lite-G02-backup/shots/`）

| 场景 | 实机操作与结果 | 证据截图 |
|---|---|---|
| 备份主页（数据导出 / 数据导入 / 自动备份 / 数据库自动快照 / 数据目录 / Git / 任务 / 历史） | 全页浅色白卡 + 深灰正文，无硬编码深色块、无白底白字 | `01-page.png` |
| 导出备份弹窗 | 居中白卡 `backup-export-modal`，路径输入默认填 `…/data/exports/supertool-backup-2027-01-01.stbackup`，warning 面板琥珀字浅底可读，`取消` / `导出` 右对齐 | `02-export-modal.png`、`04-export-filled.png` |
| 导出目录选择 picker | `选择` 打开 `FilePickerState` 目录模式 Modal，奶油浅底列表 + 深字，`取消` / `选择目录` 正常 | `03-export-dir-picker.png` |
| 导出真实生成 zip | 通过 Modal 填 `/tmp/lite-G02-backup/exports/export-g02.stbackup` 点 `导出`：页面绿底深绿字提示「完整备份已导出: …（59 个表，12 条记录）」；Python `zipfile` 解包校验包含 `all-data.json`，内含预置 3 条待办 | `05-export-done.png` |
| 导入备份 Modal（replace / merge） | 两条 `Radio`（`backup-import-mode-radio-replace/merge`）点选有效，并与页面顶部 `backup-import-mode` 下拉双向同步（Modal 选「合并」后页面下拉同步变为「合并（保留本地，跳过重复）」）；warning 文案随模式切换 | `06-import-modal-replace.png`、`07-import-merge-warning.png` |
| 导入文件选择 picker（`.stbackup` 过滤） | `选择文件` 打开 `backup-fp` 文件 picker，标题「选择备份文件 (.stbackup)」，提示「仅显示 *.stbackup」；目录里同时放 `readme.txt` 与 `export-g02.stbackup`，仅列出 `.stbackup`；点选后高亮为浅蓝底深字，`已选:` 路径展示正确，点 `选择文件` 确认后真实回填导入路径输入框 | `09-type-test.png`、`10-picker-selected.png`、`11-import-path-picked.png` |
| 真实 merge 导入 → 查库验证 | 先在隔离库把 `g02-todo-1` 改成 `本地修改-合并应保留`、删除 `g02-todo-2`、插入 `g02-local-only`。Modal 选 merge 点 `开始导入` 后查 SQLite：`g02-local-only` 与本地修改的 `g02-todo-1` 均保留，`g02-todo-2` 从备份恢复。横幅「成功导入 12 条记录」 | `14-merge-done.png` + 下方 SQL 结果 |
| 真实 replace 导入 + 二次确认 Modal（`backup-import-ask` / `backup-confirm-*`） | replace 模式点 `开始导入` 弹出居中二次确认 Modal（卡片 id `backup-import-ask`，遮罩 `backup-confirm-overlay`，按钮 `backup-confirm-no` / `backup-confirm-yes` / 关闭 `backup-confirm-close`）。点 `取消` 返回导入 Modal；点 `确认覆盖导入` 真实执行 replace。查库：本地独有行 `g02-local-only` / `g02-replace-local` 被移除，3 条备份待办全部恢复 | `38-import-ask-open.png`、`39-replace-confirmed.png` |
| 快照列表 / 开关 / 清理全部快照 | 预置 2 份 `supertool.db.auto-bak-*` 点 `刷新`：列表显示两行文件名与大小，`占用 8.0 KB（2 份）`；点 `开启自动快照` 删除 `.no-auto-bak` 且状态变 `已开启`；点 `清理全部快照` 清理 2 份并提示「已清理 2 份，释放 8.0 KB」，磁盘文件确实删除 | `31-snapshot-list.png`、`32-snapshot-enabled.png`、`33-snapshot-cleared.png` |
| 任务卡片添加任务表单（频率/时间/路径） | 新增/编辑 Modal 增加标准 `Dropdown`（`backup-form-freq`：每天/每周）与 `HH:MM` 时间输入（`backup-form-time`，带格式校验）+ 名称/源路径/输出路径（含选择器）。选择「每周」、时间 `04:30`、名称 `G02-Task-Alpha` 保存后查库 `lite_backup_tasks` 记录 `frequency='weekly', time='04:30', kind='SQLite'`；任务卡片副标题显示本地化「每周 04:30」而非英文枚举 | `20-task-form.png`、`21-task-freq-dropdown.png`、`23-task-saved.png` |
| 立即备份 / 历史列表 / 恢复 Modal | 点 `立即备份` 在 `/tmp/lite-G02-backup/task-out` 真实生成 `.stbackup`，进度条到 100%，历史列表出现该文件与大小/时间；点 `恢复…` 打开恢复 Modal（radio 模式 + 路径 + 风险提示），浅色正常 | `24-history-list.png`、`25-restore-modal.png` |
| 删除任务确认 Modal（取消与确认均实测） | 点任务行 `删除` 打开居中 `backup-delete-modal`（深琥珀警告图标 + 深灰正文 + 红色描边危险按钮）。点 `取消` 后查库任务数仍 `1`；再打开点 `删除` 后查库任务数为 `0`（提示「备份任务已删除」） | `30-delete-confirm-scrolled.png` |

### 2. 补测中发现并已修复的真实缺陷（均在 `backup_view_aligned.rs`）

1. **滚动后所有 Modal 位置上移/被裁剪、按钮点不中（真实交互缺陷）**
   - 复现：页面向下滚动后点 `恢复…`，Modal 原来作为子节点挂在 `.overflow_y_scrollbar()` 的 `v_flex` 上（`absolute().top_0()`），会相对「滚动内容顶部」定位，导致弹窗被顶出可视区、标题/×被裁切（见修复前 `25-restore-modal.png`、`27-delete-confirm.png`）。
   - 修复：新增非滚动根容器 `div().id("backup-viewport").relative().size_full()` 包裹滚动页面 `page`，把导出、导入、恢复、任务表单、删除确认、覆盖导入二次确认、文件 picker 全部挂到 `root` 上。
   - 复测：页面滚到底部再点 `恢复…` 或任务 `删除`，Modal 在可视视口正中完整显示，`取消` 一键关闭正常（见 `29-restore-modal-scrolled.png`、`30-delete-confirm-scrolled.png`）。
2. **浅色语义色对比度不足（亮绿/亮红/亮黄在白底发虚）**
   - 原 `tone_hex` 浅色下仍用 `0x10b981`（亮绿）、`0xf87171`（浅红）、`0xf59e0b`（亮黄）。快照状态、大小（琥珀）、Git 徽标、进度条文字、历史 ✓/✗、快照成功提示、删除警告图标等在 aurora 白底下对比度偏低。
   - 修复：`tone_hex` 在浅色主题改用深语义色（success `0x047857`、error `0xb91c1c`、warning `0xb45309`、info `0x0369a1`），灰色辅助标签改用 `active_theme().muted`。
3. **导入 replace 覆盖提示文案与实际行为不符 + 缺少 `backup-import-ask`/`backup-confirm-*` 确认弹窗**
   - 实测发现 core `import_all_tables(replace)` 会 `DELETE FROM` 备份中带键的表（含 `settings`），本地独有行会被删除（不是仅“覆盖同 ID”），且原页面缺少 `backup-import-ask`/`backup-confirm-*` 确认弹窗入口。
   - 修复：修正 replace warning 文案如实说明“先清空备份中包含的数据表（含 settings）再写入备份内容，本地独有记录会被移除且不可撤销”；`replace` 点 `开始导入` 先校验路径与文件存在，再弹居中二次确认 Modal（`backup-import-ask` / `backup-confirm-*`），确认后才真实导入，`merge` 保持直接导入。

> 已知非本模块改动的全局外观：aurora 主题主按钮为 gpui-kit 全局主题 token（`theme.rs` 设置 `0x0ea5e9` 底 + `#fff` 前景），改全局 `theme.rs` 会影响所有并行槽位页面，故未改动，特此记录。

---

## 【B】后台定时守护与轮转实现与实测

### 实现位置与设计（`backup_view_aligned.rs`）

- `BackupView::new`（由 `LiteShell::new` 在应用启动时创建，无需用户先进入备份页）调用 `start_auto_backup_scheduler(&bridge)`：
  - 使用 `bridge.tokio_handle().spawn` 在现有 Tokio Runtime 后台循环，**不阻塞 GPUI UI 线程**。
  - 进程内 `static AtomicBool AUTO_BACKUP_LOOP_STARTED` + `OnceLock<Arc<AutoBackupControl>>` 保证**全局只启动一次循环**（多个 `BackupView` 实例共享同一 control，`Drop` 时停止循环并 `notify_one` 立即唤醒退出，循环在 `tokio::select!` 监听 `cancel` 安全退出）。
  - 启动立即做一次到点检查，之后每 **10 分钟** tick；页面保存自动备份设置后也会 `wake()` 立即做一次到点检查。
- 设置项完全对齐原版：读取 `auto_backup_enabled`（`true`/`1`）、`auto_backup_frequency`（`daily`/`weekly`，默认 `daily`）、`auto_backup_time`（`HH:MM`，非法/空默认 `02:00`）、`auto_backup_path`；成功写 `auto_backup_last_success`（RFC3339）；去重标记持久化在 `settings.auto_backup_last_run_date`（`YYYY-MM-DD`），应用重启当天也不会重复跑。
- tick 语义（`auto_backup_decision` 纯函数 + `auto_backup_tick_at` 可注入时间执行）：
  - 未启用 / `now < 设定时间` 跳过；`weekly` 非周一跳过；标记等于今天跳过。
  - 执行前先写当日标记占位（单线程循环内串行执行不会并发重入）；调用 `core.run_auto_backup(&dir, 14)`（保留 14 份轮转）。
  - 成功写 `auto_backup_last_success`；失败**清除标记为空串**，下一轮/下一次唤醒立即重试。
- **隔离安全边界（不碰生产目录）**：
  - `core.run_auto_backup` 在 `dir` 为空时默认会落到 core `resolve_data_dir()`（即原版 `~/.supertool/backups`），因此我们在 `resolve_auto_backup_dir(app_dir, raw)` 中把空路径显式解析为 **当前 Lite 隔离目录 `app_dir/backups`**，并对非空路径拒绝 `..` 穿越、`.supertool`/`.supertool_dir` 生产目录与 `/etc`、`/usr`、`/bin`、`/var/lib` 系统目录。
- **最近执行状态接线展示**：
  - 页面原有 `backup-last-status` 横幅绑定 `last_backup_status`；格式化 `auto_backup_last_success` 为本地 `YYYY-MM-DD HH:MM:SS`。
  - 保存设置 2.5s 后回读 `auto_backup_last_success` 刷新横幅；另有一个 Tokio 后台通道每 5s 对比 `auto_backup_last_success` 变化并推送给 GPUI 更新横幅（不改写用户正在输入的输入框，View 释放接收端即自动断开退出）。

### 单元测试（4 个新增调度/轮转单测，全部通过）

1. `backup_view_aligned::tests::auto_backup_decision_covers_due_dedupe_weekly_and_validation`
   - 覆盖：到点判断（差 1 分钟不跑 / 到点跑）、daily 同日去重 / 次日再跑、weekly 非周一不跑 / 周一跑 / 本周已跑去重、disabled 跳过、`HH:MM` 解析与非法时间回退 `02:00`、路径安全拦截（生产目录 / `..` / `/etc`）及空路径默认隔离目录。
2. `backup_view_aligned::tests::auto_backup_tick_runs_once_per_day_and_defaults_to_isolated_dir`（`#[tokio::test]`）
   - 隔离临时 DB 实测 `auto_backup_tick_at`：生成真实 `.stbackup` zip（落在 `app_dir/backups`）、写 `auto_backup_last_run_date` 与 `auto_backup_last_success`、同日二次 tick 跳过、次日再次执行成功。
3. `backup_view_aligned::tests::auto_backup_weekly_skips_non_monday_and_failure_clears_marker_for_retry`（`#[tokio::test]`）
   - 隔离临时 DB 实测：周二跳过且不创建目录；周一设置一个“已存在的普通文件”作为备份目录触发 `run_auto_backup` 真实失败 → 断言返回错误且去重标记被清空为 `""` → 修正为合法目录后同时间重试成功并写 `last_success` 与标记 → 再次 tick 同日跳过。
4. `backup_view_aligned::tests::auto_backup_rotation_keeps_latest_14`（`#[tokio::test]`）
   - 预置 16 份 `supertool-auto-2020-01-01..16.stbackup`（错开 mtime）→ 触发一次真实自动备份 → 断言目录内 `.stbackup` 恰好 **14 份**，最旧的 `01/02/03` 被删除，最新与当日新备份保留。

### 隔离 GUI 实机后台守护端到端验证（非单测模拟，真实应用后台线程）

在 Xephyr `:1017` 运行的真实 `desktop-gpui` 进程上验证：

1. **设置到点自动生成 `.stbackup` 与 `last_success`**：开启开关 + 填时间 `05:00`（当前 05:22，已到点）保存 → 后台循环被唤醒立即执行 → 日志 `[AutoBackup] 自动备份完成: /tmp/lite-G02-backup/data/backups/supertool-auto-2027-01-01.stbackup`，DB 写入 `auto_backup_last_success` 与当日标记。
2. **daily 同日不重复 + 跨重启持久去重**：
   - 同日修改路径再次唤醒 → 标记为当天，`tick` 跳过，未重复备份；
   - 完全关闭并重启 `desktop-gpui` 进程（隔离 DB 未换）→ 页面重新加载出 `自动备份成功: 2027-01-01 05:22:57`，当天未再次执行自动备份（`app2.log` 无启动即跑日志）。
3. **预置 16 份旧 auto 备份再触发 → 只保留最近 14 份**：
   - 预置 `16` 份旧 `supertool-auto-2020-01-XX.stbackup` 到 `/tmp/lite-G02-backup/auto-out-rot`（显式 `os.utime` 控制 mtime），页面将备份路径改为该目录，清除当日标记后按 Enter 唤醒循环 →
   - 结果目录恰好 `14` 份：保留 `2020-01-04`…`2020-01-16` 共 13 份 + 新生成的 `supertool-auto-2027-01-01.stbackup`，最旧 3 份被删除；
   - 页面 `backup-last-status` 横幅**自动刷新**为 `自动备份成功: 2027-01-01 05:53:49`（截图 `40-auto-rot-status.png`），无需手动重进页面。
4. **weekly 非周一不跑**：将频率下拉改为 `每周`（截图 `41-auto-freq-open.png`），清掉当日标记后按 Enter 唤醒循环（真实日期为 **2027-01-01 星期五**）→ 等待 8s：`auto_backup_last_run_date` 保持空、`auto_backup_last_success` 未变（仍为 `05:53:49`）、目录无新增备份、`app2.log` 无新执行日志。
5. **失败清标记 → 下轮自动重试成功**：
   - 先将 `auto_backup_path` 设为普通文件 `/tmp/lite-G02-backup/not-a-dir-file` 并清标记唤醒 → 日志输出 `[AutoBackup] 自动备份失败: 创建备份目录失败: File exists (os error 17)`，DB 标记被清空为 `""`、`last_success` 保持旧值。
   - 不重启进程，仅将页面 `备份路径` 改为有效新目录 `/tmp/lite-G02-backup/auto-retry` 按 Enter → 循环立刻重试成功，生成 `supertool-auto-2027-01-01.stbackup`（5849 字节），标记恢复 `2027-01-01`，`last_success` 更新为 `05:59:40`，页面横幅实时显示 `自动备份成功: 2027-01-01 05:59:40`（截图 `43-auto-retry-banner.png`）。

---

## cargo test / cargo build 结果说明（重要）

- `cargo build -p desktop-gpui --offline`：**通过**（debug 二进制 `/home/fufy/workspace/supertool/.parallel-wt/G02-backup/target/debug/desktop-gpui` 已生成）。
- 未修改 `core/`（因此按规则无需另跑 supertool-core 测试）。
- `cargo test -p desktop-gpui --offline`（不带 skip 直接跑）结果：**195 passed, 1 failed, 3 ignored**。
  - 唯一失败项：`crud_tests::accounting_tests::accounting_full_crud_approval_filter_stats_budget_template_on_isolated_db`（`crud_tests.rs:843`，`alerts[0].spent` 实际 `200.0`，预期 `150.25`）。
  - **这是基线已有的记账时区缺陷，非本模块引入**：
    - 文件哈希核对：`desktop-gpui/src/crud_tests.rs`、`core/src/logic/accounting.rs` 的 md5 与 `.parallel-baseline/manifest.json` 完全一致（`baseline_match=True`）；全仓库对比基线 manifest，仅 `desktop-gpui/src/backup_view_aligned.rs` 一个文件被本槽位修改。
    - 根因：`core/src/logic/accounting.rs:605` `check_budget_alerts` 使用 `chrono::Utc::now()` 计算本月起止日期；测试 `crud_tests.rs` 用本地时区 `Local::now()` 的当月 `month_start` 判断。自测时间 `2027-01-01 05:20 CST`（+08:00），对应 UTC 为 `2026-12-31 21:20`，于是 `check_budget_alerts` 统计 UTC 月 `2026-12-01 <= date < 2027-01-01`：把测试预置的“上月 200.0 支出”（2026-12）算了进去，而当日编辑后的 `150.25`（日期字符串 `2027-01-01`）被 `< '2027-01-01'` 排除，故精确得到 `spent = 200.0`。本地时间 00:00–08:00 期间（UTC 仍在上一月）该基线测试必现；本地 08:00 后 UTC 与本地同日则通过。
    - 按并行边界约束未修改 `core/src/logic/accounting.rs` 与 `crud_tests.rs`（属记账模块/G01 范围），交由守卫协调记账归属方修复。
  - 跳过该唯一基线失败用例复跑验证其余全绿（含全部新增调度单测）：
    - 命令：`cargo test -p desktop-gpui --offline -- --skip crud_tests::accounting_tests::accounting_full_crud_approval_filter_stats_budget_template_on_isolated_db`
    - 结果：**`test result: ok. 195 passed; 0 failed; 3 ignored; 0 measured; 1 filtered out`**。
    - 单独跑本模块备份相关测试：`cargo test -p desktop-gpui --offline backup` → **11 passed; 0 failed**。

## 给 QA 的提示

1. 在 Xephyr 上运行 debug 二进制时务必 `unset WAYLAND_DISPLAY` 并设 `XDG_SESSION_TYPE=x11`、`DISPLAY=:1017`，否则 GPUI 会连到宿主 Wayland。
2. 若用 `xdotool` 输入文本，避免一次 `--repeat 120 BackSpace` 瞬时洪峰（会堵塞 XIM 导致后续输入延迟/错位）；推荐 `keydown ctrl → key a → keyup ctrl → BackSpace` 后 `type --delay 25`。
3. 推荐 QA 测试“自动备份立即触发”的顺序：先开开关（此时可能先按默认时间/路径触发一次并写入当天去重标记）→ 填好目标 `auto_backup_path` → 若要验证预置 16 份轮转或改目录后再跑一次，在隔离库删除 `auto_backup_last_run_date` 键（或改 `auto_backup_time` 模拟新到点窗口并在隔离库删标记）后在 `备份路径` 输入框按 Enter 触发保存唤醒即可立即执行，无需等待 10 分钟周期；也可以预置 `settings` 后重启应用启动即 tick。

---

## 第 2 轮返工（仅修串行集成回归唯一失败项；界面与备份逻辑零改动）

背景：第 1 轮专职 QA 已 PASS（`/tmp/qa-G02-backup/REPORT.md` 结论：核心验收项全部通过、未改生产库）。随后守卫把本功能文件串行集成到主工作区跑回归，`cargo test -p desktop-gpui --offline` 以 `EXIT=101` 失败（日志 `integrate-G02-backup.log`），唯一失败项即此前记录的基线记账单测：
`crud_tests::accounting_tests::accounting_full_crud_approval_filter_stats_budget_template_on_isolated_db`（`crud_tests.rs:843`，`check_budget_alerts` 期望 `spent=150.25` 实得 `200.0`）。

- 按守卫指示「请只修本功能集成暴露的问题」并在专属 worktree 内修复。未改动任何已通过验收的备份界面骨架、`backup_view_aligned.rs` 实现或 `crud_tests.rs`。
- 根因修复（最小 1 行逻辑改动 + 2 行注释）：`core/src/logic/accounting.rs` `check_budget_alerts` 计算月度预算当月区间原来用 `chrono::Utc::now()`，而记账 `date` 是本地 `YYYY-MM-DD` 日期串、统计/测试均按本地月（`Local::now()`）口径。改为 `chrono::Local::now()`，使月度预算按本地自然月统计，彻底消除本地 00:00–08:00（UTC 仍在上月）错算上/下月支出的问题。
- 自测验证（本地时间仍为 06:45–06:54 CST，仍处于原失败窗口内，与验收员失败用例同一时段验证）：
  - 验收员失败用例单独 `--exact` 运行：**1 passed; 0 failed**。
  - 完整无 skip `cargo test -p desktop-gpui --offline`：**`test result: ok. 196 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out`**（全绿！）。
  - 因改了 core 另跑 `cargo test -p supertool-core --offline accounting` 与 `--lib budget`：均通过（core 无 `accounting`/`budget` 命名匹配的单测，`accounting` 过滤器命中 1 个 CSV 测试通过）。
  - `cargo build -p desktop-gpui --offline`：成功，更新 debug 二进制 `target/debug/desktop-gpui`（06:54）。

---

## 第 3 轮返工（消除 `core/src/logic/accounting.rs` 三路合并冲突）

背景：第 2 轮 QA 已 PASS（`/tmp/qa-G02-backup/REPORT.md`：`QA_VERDICT: PASS`，全量测试 `196 passed / 0 failed`），但守卫把 G02 文件同步到主工作区时 `core/src/logic/accounting.rs` 三路合并冲突。原因：主工作区在 06:50 已先行集成了 G01 对同一个问题的修复（同样把 `check_budget_alerts` 的 `Utc::now()` 改为 `Local::now()`，只是注释文字与行数略不同），与我 worktree 里同一行的独立修改在 `git merge-file` 下冲突（守卫提示截取了合并输出末尾 500 字符，因此显示为文件尾部片段）。

处理（只改本 worktree 文件，未直接写主工作区、未 git commit/merge/push）：
- 将我 worktree 的 `core/src/logic/accounting.rs` 内容对齐为与主工作区当前文件**逐字节完全一致**（sha256 均为 `da1fad8a8238d13a1ca7d38f7037c66789a10a6236d9986f6aa120785a33af6b`，保留主工作区已合入的 `Local::now()` 修复）；`desktop-gpui/src/backup_view_aligned.rs` 与已通过 QA 的版本一致未动。
- 按 `guard.py` 的 `sync_to_main` 逻辑在本机做只读 dry-run 模拟（调用其 `worktree_changes` / `sha256_file` 判断，不执行写入主工作区的 `sync_to_main`）：
  - `core/src/logic/accounting.rs` → `skipped (main==wt)`（`main_digest == wt_digest`，不进入 `git merge-file`）；
  - `desktop-gpui/src/backup_view_aligned.rs` → `skipped (main==wt)`；
  - 剩余仅本槽位自己的新增 `qa-notes` 普通复制，**0 conflicts**。
- 自测（本 worktree）：`cargo test -p desktop-gpui --offline` → **`196 passed; 0 failed; 3 ignored; 0 filtered out` 全绿**；`cargo test -p supertool-core --offline accounting` → 命中测试通过；`cargo build -p desktop-gpui --offline` → 成功，debug 二进制已更新。
