# SuperTool Lite 剩余差距扫尾清单（0.11.11）

日期：2026-12-31 · 基线：`f0696c34` + 主工作区未提交改动（全保留）
安全指纹：生产库 `~/.supertool/supertool.db` = `684032` 字节 / mtime `2026-12-27 23:59:17.877459742 +0800`；正式版 `super-tool 7.111.11` 未触碰；`Cargo.toml` workspace version 保持 `7.111.11`。

## 0. 盘点来源

| 来源 | 内容 |
|---|---|
| `desktop-gpui/MIGRATION-MATRIX.md` | 25 条原版路由条目：8 原生完整 / 13 原生部分 / 4 原版承接（`/image`、`/login` `/pair`、`/messages` 等） |
| `desktop-gpui/LAYOUT-GAP-MATRIX.md` | §1–§26 逐页骨架对照、已知近似、F01–F15 各功能验收后遗留项 |
| `/tmp/qa-F01-cicd/REPORT.md` … `/tmp/qa-F15-backup/REPORT.md` | 15 个个功能验收报告：**全部 `QA_VERDICT: PASS`**；各报告「观察项 / 非阻断 / 未覆盖边界」已纳入本清单 §3 |

## 1. 本轮已修复的真实缺陷 / 行为不一致（0.11.11 扫尾）

| # | 问题 | 根因 / 修复 | 代码位置 | 验证 |
|---|---|---|---|---|
| 1 | 备份页「数据库自动快照」开关重启后回落为「已关闭」（QA F15 观察项，真实未持久化） | `bridge::resolve_lite_data_dir` 每次启动无条件补写 `.no-auto-bak`，用户开启（删除标记）后重启又被写回。改为 `.lite-auto-bak-initialized` 一次性初始化：首次/新目录放默认守卫，之后尊重用户在备份页的显式开关；老库若已无标记也不覆盖 | `desktop-gpui/src/bridge.rs` | 单测 `lite_auto_snapshot_guard_initializes_once_and_keeps_user_enable` |
| 2 | 告警页未被引用的 `LegacyAlertView` 旧实现死代码（QA F14 两个轮次观察项） | 删除 `alert_view.rs` 中整段 `LegacyAlertView` 结构体/impl/Render（约 430 行）及随之失效的 import；模块文档改指 `AlertView.vue` 当前实现 | `desktop-gpui/src/alert_view.rs` | `cargo check` 无该文件未使用告警；实机页面不变 |
| 3 | `LAYOUT-GAP-MATRIX` §20/§23 记录的完成率小数位与原版不一致 | 原版 Vue 模板直接插值 `stats.progress` f64。Dashboard 项目 Top 卡改回不再 `round()`；项目列表/详情的 `format_progress` 去掉取整/1 位裁剪，改为与原版 JS 一致的最短 f64 字符串（`50.0→50%`、`1/3*100→33.33333333333333%`） | `overview_view.rs`、`project_state.rs` | 单测 `stats_and_todo_split_and_commit_parse` 更新断言 |
| 4 | 任务页缺少原版主列表底部「清空已完成」入口（QA F03 观察项） | 按原版条件（有已完成任务且状态筛选=全部）在列表底部右侧显示 ghost「清空已完成」；点击打开 420px 居中确认 Modal（标题「确认清空」、原文案「确定清空 N 条已完成任务吗？此操作不可撤销。」、取消/确认清空）；确认调 core `delete_todos_many` 真实删除并刷新 | `todo_view.rs` | 单测/core `delete_todos_many` 既有；QA 实机点击 + 查隔离库验证 |
| 5 | 无项目任务编辑后 `projectId` 落空串 `''` 而非 NULL（QA F03 观察项） | core `add_todo` 过滤空串；`update_todo` 对 `projectId` 的 `""` 或显式 `null` 写 `NULL`；重复任务复制也过滤空串（原版清空传 null，两边统一语义） | `core/src/logic/todo.rs` | core 单测 `todo_project_id_empty_or_null_stored_as_null` |
| 6 | 设置页初始状态栏残留模板文案「只读展示，点击按钮前不会修改任何数据」（QA F08 观察项） | 初始状态改为中性「就绪」，实际操作/保存后仍写入真实状态反馈 | `settings_view.rs` | 干净进程肉眼/QA 核对 |
| 7 | 原版独有 / 从原版库导入的 DB 连接只存在 `settings.db_connections`：Lite 左树能列出，但连接/编辑/测试按 `db_connections` 表查不到（QA F04 观察项，真实跨端数据不一致） | `db_view::load_connections` 在读取表前调 `CoreBridge::sync_settings_db_connections`：将 settings 中表缺失的连接（原版 GUI 数据源）以 core 加密密码补进 `db_connections` 表，已存在的 id 不覆盖、可重复调用幂等；`write_db_connection`/`delete_db_connection` 原本已双写两边 | `bridge.rs`、`db_view.rs` | 单测 `settings_only_db_connection_is_migrated_and_encrypted`（断言补行、密码加密可解、二次同步幂等） |
| 8 | 原版万年历点击日期会弹「黄历」详情，Lite 此前点击日期无反应（用户 #789 补报的真实差距） | 新增 `scripts/gen_almanac_data.mjs` 从项目已有 `lunar-javascript` 离线导出 1970–2050 共 29585 日的完整黄历表 `assets/almanac_data.bin`（32 字段/日：公历/农历/年月日干支/生肖/星座/纳音/彭祖百忌/冲煞/喜福财神/二十八宿/节气/节日/宜/忌/13 时辰吉凶）；`lunar.rs::lookup_almanac` 纯 Rust 查询；`calendar.rs::DayCell` 携带精确公历日期；`overview_view.rs` 点击日期格打开 640px 统一居中 Modal（遮罩、右上 ×、底部「关闭」），按原版字段真实展示 | `scripts/gen_almanac_data.mjs`、`assets/almanac_data.bin`、`src/lunar.rs`、`src/calendar.rs`、`src/overview_view.rs` | `lunar.rs` 2 条精确值单测 + `calendar.rs` 1 条日期携带单测；QA `/tmp/qa-almanac-0112/REPORT.md` PASS（4 日期 32/32 与原版一致，181 passed） |

> 本轮未改 `Cargo.toml` 版本、未打包/安装 deb（待独立验收 PASS 后执行）；未 commit/push。

## 2. 剩余差距清单（按优先级，盘点后仍未闭环项）

### P1 — 真实功能/数据一致性缺口（本地可做但本轮未纳入，或需较大界面/跨端设计）

1. **任务页批量操作与原版高级交互**（§18）：原版多选后「完成 (N) / 删除 (N)」批量条、TodoItem 展开详情/Markdown/评论/协作、拖拽排序、键盘导航、导出菜单。core 已有 `delete_todos_many` / `update_todos_order`，缺的是多选模式与交互设计；本轮只补了「清空已完成」。
2. **日志聚合「离线查看」**（§17、F02 报告）：原版可把远程日志下载到本地缓存并多节点全屏查看/复制搜索。core 仅暴露 `read_log_cache_file_core`（受限基线目录读缓存），下载编排/缓存列表/查看器未在 core 下沉，Lite 未实现；仍由原版承接。另有全屏按钮仅隐侧栏铺满（非 OS 窗口全屏）、结果列表无虚拟滚动、`parse_grep_output` 对含 `HH:MM:SS` 上下文行的 core 既有解析误判（原版共用同 core）。
3. **告警「立即检查」真实探测**（§24、F14 报告）：Lite 当前按安全红线为本地模拟（只更新隔离库 `last_check_at/last_status`）。core `trigger_alert_check_core` 已存在，但一次检查包含真实 TCP 探测、Nginx upstream 探测、资产到期判断并会写 `alert_history` 且按配置真实发 SMTP 邮件——依赖外部网络与外部邮件侧，且测试安全红线禁止真实外发；按边界保留现状并如实标注，不伪造成功。邮件「测试连接」同理仅本地校验。
4. **备份自动定时守护与轮转**（§26、F15 报告）：Lite 只持久化 `auto_backup_*` 设置并展示最近状态；tokio 定时 + 保留 14 份轮转在 `tauri/src/auto_backup.rs`（非 core，依赖桌面壳），Lite 不启动后台任务。
5. **设置 · AI 技能管理 `AssistantSkillsSettings`**（§21）：core `assistant_skills_ops` 已提供 list/save/delete/enable/reset，Lite 设置页 AI Tab 尚未做技能编辑界面（只提供商/模型/提示词参数）。
6. **数据库跨页能力**（§19、F04 报告）：结构同步 / 数据同步 / 备份、Redis 管理器/控制台/消息队列、ES 管理器、MySQL/PostgreSQL 多库/schema/视图树、Redis 键树、ES 索引、表结构独立 Tab、列头排序/筛选/行内编辑/批量删改/导入导出、SQL 历史/收藏完整版；Lite 保留入口并在状态栏明确提示由原版承接，不做 mock。
7. **项目 ColorPicker 任意色值与分栏 Diff**（§23）：Lite 为当前色块 + hex 文本 + 8 套预设（不支持任意手输 hex）；Git 提交 diff 为统一 diff 文本行，非原版 `SplitDiffViewer` 双栏分文件树。
8. **Git 高级管理体验**（§2.8、F09 报告）：分支/日志/文件右键菜单、Graph/Console 视图、提交详情高级弹窗（历史/比较/Blame）简化实现；添加仓库 Modal 无原版实时路径校验状态条；未复刻首次进入功能引导弹窗；远程 push/pull 等依赖远端网络的路径测试覆盖有限。

### P2 — 视觉/交互近似（非阻断；多数为 GPUI 0.3 能力或既定放行）

1. 行级 hover 显隐：任务行内图标、笔记删除/分组图标、日志预设行图标、CI/CD 配置叶按钮等常驻显示（原版 hover 才显示；GPUI 0.3 无 group-hover 条件显隐，CI/CD 两项已获用户批准放行）。
2. Modal 遮罩范围：服务器/CI/CD 弹窗为全窗口遮罩（`LiteShell` 根层），其余页面弹窗由各视图根层渲染，遮罩仅覆盖内容区、不含全局侧栏/标签栏（原版 `Teleport to body` 全窗口；§25 已记录）。
3. 综合看板：告警卡片 `today>0` 仅切红色无呼吸动画；卡片 hover 用边框高亮代替位移/阴影；「最近刷新」在快速添加待办刷新时也更新；无连通性检测文案为 ghost 小按钮非虚线下划线。
4. 侧栏底部双图标按钮无原生 tooltip；非激活 Tab 的 × 常驻；视觉紧凑度（KPI/活动卡/日历间距）略小于原版（QA F07/F12）。
5. 下拉/选择器用 gpui-component 标准 `Select`（Fluent 2 / IBM Carbon 风格），未在每个选项内自绘原版彩色小图标；日期字段统一为 `YYYY-MM-DD` 文本 Input（未接 OS 日期选择器）。
6. 表格/列表形态：服务器卡片固定 224px 宽而非 `minmax(200px,1fr)` 自适应；审计为紧凑表格带列头而非原版两行卡片；告警服务/资源用 flex 行模拟 table、操作是文字按钮；项目列表操作区为文字按钮 + 显式「详情 →」、底部多一行状态计数；记账记录表更紧凑、趋势图为静态 canvas 无 hover/动画。
7. 笔记：富文本为 Markdown 渲染预览（点击切源码编辑，GPUI 无 contenteditable），工具栏操作等价改写 Markdown 源码；分组移动用标准 Select；`note_groups` 无 icon 列回退 📁；窗口关闭前 500ms 内未保存编辑不保证落盘。
8. 文案/格式细差：告警历史无时区时间按本地解析、资源分组按 Unicode 字典序（非 `localeCompare`）；少量弹窗标题/placeholder 富化（如 `（可选）`、`✏️ 编辑项目`）；备份/数据库连接等密码眼睛由 gpui-component `mask_toggle` 提供；部分图标为 Tabler 通用图标（CI/CD 构建工具卡片色彩/版本号缺失已获批准放行）。

### P3 — 外部条件/硬边界（无法纯本地闭环，不造假按钮/mock 冒充）

1. **局域网消息 / 音视频通话 / 远控**（`/messages`）：独立 `lanchat` 库与 `lanchat.sqlite3`，Rust 侧 225 处 `AppHandle` 宿主耦合；WebRTC 音视频与 30fps 远控需要真实对端与外部宿主，Lite 不做假聊天窗口。
2. **图片处理 `/image`**：压缩/转格式/尺寸依赖图形处理栈，由原版承接。
3. **登录 / 配对 / 多用户账号 / TOTP 绑定**：多用户 JWT、设备配对、Web 账号管理属原版 Web 账号体系，Lite 单机隔离免登录；设置页远程访问/TOTP 如实展示「后端不可达/需原版」状态。
4. **外部网络/通知/设备副作用**：真实 SMTP 邮件外发、真实第三方云/远程探测、真实 Nginx reload/ACME、WireGuard `wg-quick` 隧道与真实对端握手、真实 GitHub/远端 Git push/pull、真实局域网广播/互传、磁盘清理真实删除生产路径等——只在隔离环境/隔离库验证，不在 Lite 中伪造成功；对应功能要么保留原版承接，要么在页面注明边界。
5. **数据迁移/跨端恢复边界**：Lite 的导出/导入/恢复仅作用于 Lite 隔离数据目录（`SUPERTOOL_LITE_DATA_DIR` / `~/.supertool-lite-dir`）；不触碰正式版 `~/.supertool/supertool.db`，跨端完整恢复由原版承接。
6. **加密密钥轮换写生产目录**：Lite 仅查看/复制当前密钥，写 `.encryption_key` 轮换由原版执行。

## 3. 验收报告残余项汇总（全部 15 个功能均 PASS）

| 功能 | 报告 | 结论 | 报告内残余（均已归档至 §2 或本轮修复） |
|---|---|---|---|
| F01 CI/CD | `/tmp/qa-F01-cicd/REPORT.md` | PASS | 已完成 6 轮 REJECT 销项；两项外观近似已获准放行 |
| F02 日志聚合 | `/tmp/qa-F02-logs/REPORT.md` | PASS | 离线查看/OS 全屏/虚拟滚动/hover 图标/core grep 解析误判 |
| F03 任务 | `/tmp/qa-F03-todo/REPORT.md` | PASS | 清空已完成（本轮修）、projectId 空串（本轮修）、批量/详情/导出、hover 图标 |
| F04 数据库 | `/tmp/qa-F04-database/REPORT.md` | PASS | settings/table 连接同步（本轮修）、跨页能力、简化树、内容区 Modal |
| F05 服务器 | `/tmp/qa-F05-servers/REPORT.md` | PASS | 固定卡片宽、Select 缩进层级、管理分组色板循环、删除即时无确认（与原版一致） |
| F06 记账 | `/tmp/qa-F06-accounting/REPORT.md` | PASS | 紧凑表格、静态趋势图、PDF 仅文件名、日期文本输入 |
| F07 综合看板 | `/tmp/qa-F07-dashboard/REPORT.md` | PASS | f64 完成率（本轮修）、告警呼吸/hover、内容区 Modal、刷新时机、虚线下划线 |
| F08 设置 | `/tmp/qa-F08-settings/REPORT.md` | PASS | 初始状态模板文案（本轮修）、账号 Tab、远程/TOTP 外部、密钥轮换、i18n、AI 技能 |
| F09 Git | `/tmp/qa-F09-git/REPORT.md` | PASS | 高级弹窗/右键/Graph/路径校验状态条/引导 |
| F10 笔记 | `/tmp/qa-F10-notes/REPORT.md` | PASS | 富文本渲染预览、Select 下拉、Modal 遮罩范围、窗口关闭前防抖边界 |
| F11 审计 | `/tmp/qa-F11-audit/REPORT.md` | PASS | 日期文本输入、紧凑表格带列头、actor 原值徽标、导出当前筛选全量 |
| F12 全局壳层 | `/tmp/qa-F12-shell/REPORT.md` | PASS | 其余页 Modal 遮罩范围、页脚 tooltip、非激活 Tab × 常驻、Git 高级弹窗未逐个统一 |
| F13 项目 | `/tmp/qa-F13-projects/REPORT.md` | PASS | f64 完成率（本轮修）、ColorPicker 任意色、SplitDiffViewer、Select 图标、文字按钮、额外状态行 |
| F14 告警 | `/tmp/qa-F14-alert/REPORT.md` | PASS | LegacyAlertView（本轮清理）、本地模拟检查/SMTP 边界、本地 ack 表、时区/排序、日期文本输入 |
| F15 备份 | `/tmp/qa-F15-backup/REPORT.md` | PASS | 快照开关持久化（本轮修）、后台定时守护边界、数据目录/任务历史/Modal 遮罩范围 |

## 4. 本轮回归口径

- `cargo test -p desktop-gpui --offline`：见本轮验收/交付汇报（新增 `bridge::tests::lite_auto_snapshot_guard_initializes_once_and_keeps_user_enable`、`bridge::tests::settings_only_db_connection_is_migrated_and_encrypted`，更新 `project_state` 完成率断言）。
- `cargo test -p supertool-core --offline project_id_empty`：新增 `todo_project_id_empty_or_null_stored_as_null` 通过。
- 独立验收由专职「验收员」在隔离 Xephyr/隔离数据目录执行，研发不由自己出 PASS 结论。

## 5. 独立验收与 0.11.11 交付记录

- 第 1 轮独立验收（专职验收员 `ai-pi-5kwrwx`，独立会话 `pi:dd37e802-9ff3-4398-a392-7fc4ef0b753e`，2026-12-31 07:55–08:15）：**REJECT**，唯一未过项为任务页「清空已完成」执行成功后状态栏提示「已清空 N 条已完成任务」被 `reload` 成功回调的 `status = None` 立即清除；其余 6 项 PASS。报告备份：`/tmp/qa-sweep-0111/REPORT-round1.md`。
- 修复后第 2 轮增量独立验收（2026-12-31 08:49–08:52）：**PASS**，7 项全部通过（清空后提示在 1.8s / 3.3s 后仍可见；查隔离库 2 条已完成被删、2 条进行中保留；其余 6 项引用第 1 轮 PASS 证据且源码未再改动），`cargo test -p desktop-gpui --offline` = **178 passed / 0 failed / 3 ignored**，`cargo build -p desktop-gpui --offline` 成功。报告：`/tmp/qa-sweep-0111/REPORT.md`。
- 新版 deb：`desktop-gpui/dist/SuperTool-Lite-0.11.11-linux-amd64.deb`（由 `desktop-gpui/pack-deb.sh` 打包，`dpkg -i` 安装成功）；`dpkg -l`：`ii super-tool 7.111.11`、`ii supertool-lite 0.11.11`。
- 安装后实测：隔离 Xephyr `:1021` + 独立 HOME/XDG/`SUPERTOOL_LITE_DATA_DIR` 启动已安装 `/usr/bin/supertool-lite`（无任何 demo 钩子）→ 正常进入综合看板，点击侧栏「任务」正常进入任务页，进程存活、日志无 panic；生产库 `~/.supertool/supertool.db` 仍 `684032` / mtime `2026-12-27 23:59:17.877459742 +0800`。

## 6. 追加修复：万年历黄历弹窗（2026-12-31，用户 #789）

- 验收员独立报告：`/tmp/qa-almanac-0112/REPORT.md`，**PASS**；干净新进程正常进看板并实机点击 2026-12-29、2026-01-01、2026-02-17、2026-04-05，32 个字段与原版 `lunar-javascript` 逐项比对一致（`/tmp/qa-almanac-0112/logs/compare.txt`）；右上角 × 与底部「关闭」均可关闭，年度切换及其他页面无回归。
- `cargo test -p desktop-gpui --offline` = **181 passed / 0 failed / 3 ignored**，`cargo build -p desktop-gpui --offline` 成功；生产库 `~/.supertool/supertool.db` 与正式版 `super-tool 7.111.11` 未变。
- 本修复已追加提交到 GPUI 分支 `feat/gpui-lite` 并 push 更新远程同名分支；已安装的 `supertool-lite 0.11.11` deb 早于本修复（本次未要求重打 deb）。
