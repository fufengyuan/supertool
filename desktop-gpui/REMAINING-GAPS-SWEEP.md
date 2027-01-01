# SuperTool Lite 剩余差距扫尾清单（0.11.11 扫尾 + G01–G15 并行收口）

日期：2026-12-31（0.11.11 扫尾）· 2027-01-01（G01–G15 并行槽位收口，G16 文档统一更新） · 本轮基线：`a8619535` + 各 G 槽位未提交改动
安全指纹（G16 收口时复核未变）：生产库 `~/.supertool/supertool.db` = `684032` 字节 / mtime `2026-12-27 23:59:17.877459742 +0800`；正式版 `super-tool 7.111.11` 未触碰；`Cargo.toml` workspace version 与 `desktop-gpui/Cargo.toml` version 均保持 `7.111.11`；无 commit/push、未打包/安装 deb。

> G16 说明：本轮 G01–G15 由各功能独立 worktree 开发并分别经专职验收员独立验收；G16 仅做文档与验收证据收口（不改业务代码）。各 G 项落地明细与残留边界见 §7，独立验收记录见 `desktop-gpui/FULL-CLICK-AUDIT.md` §10.1。历史 0.11.11 扫尾内容保留在 §1–§6。

## 0. 盘点来源

| 来源 | 内容 |
|---|---|
| `desktop-gpui/MIGRATION-MATRIX.md` | 25 条原版路由条目：9 原生完整 / 13 原生部分 / 3 原版承接（`/image`、`/login` `/pair`、`/messages`） |
| `desktop-gpui/LAYOUT-GAP-MATRIX.md` | §1–§26 逐页骨架对照、已知近似、F01–F15 各功能验收后遗留项 |
| `/tmp/qa-F01-cicd/REPORT.md` … `/tmp/qa-F15-backup/REPORT.md` | 15 个个功能验收报告：**全部 `QA_VERDICT: PASS`**；各报告「观察项 / 非阻断 / 未覆盖边界」已纳入本清单 §3 |
| `/tmp/qa-G01-accounting/REPORT.md` … `/tmp/qa-G15-nginx-tabs/REPORT.md` | 本轮 G01–G15 并行槽位独立验收：14 项有报告（其中 G03/G05/G10/G12/G15 的 verdict 见 QA 日志；G06 报告缺失待补）；逐项落地/边界见 §7，不编造 verdict |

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

### P1 — 真实功能/数据一致性缺口（标注 G01–G15 本轮落地 / 剩余）

1. **任务页高级交互（G12 已落地大部分，验收 PASS）**：批量多选 + 底部「完成 (N) / 删除 (N)」批量条与居中确认、任务行展开详情（描述/详细描述 Markdown/标签/截止/优先级/项目/重复/子任务/编辑详情）、导出菜单（JSON/Markdown/Word 真实文件到隔离 `exports/`）、键盘导航（↑↓/Enter/Space/Del/1-3 + 提示条）；core `update_todo` 补 `markdownDescription` PATCH。报告：`/tmp/qa-G12-todo/REPORT.md`（第 2 轮增量复验，QA 日志 `qa-G12-todo-r2-a7.log` 含 `QA_VERDICT: PASS`，desktop 217、core todo 15 全绿）。**仍有未做/边界**：core 无评论/协作字段表，未伪造评论模块；拖拽排序仅 `todo_state::reorder_todos` 纯函数/单测，未见 UI 交互接入（如实保留）。
2. **日志聚合「离线查看」与虚拟滚动（G07 已落地，验收 PASS）**：离线查看入口/选择弹窗（实时日志下载 / 历史日志选择，经隔离 SSH 真实下载到隔离 HOME 缓存）、多节点查看器、搜索/跳行/复制全部；流式与离线查看器均接入 `VirtualList` 视口渲染（1200/2400 行仅渲染可见区）；修复 core `parse_grep_output` 对 `HH:MM:SS` 上下文行/时间戳前缀误判与 journalctl 解析。报告：`/tmp/qa-G07-logs/REPORT.md` **PASS**（desktop 201、core `log_presets` 33 全绿；隔离 SSH 下载两节点各 56583B、复制日志与远端 sha256 一致）。**仍保留**：全屏按钮仅隐侧栏铺满内容区（未接 OS 窗口全屏）；失败预设显式报错、历史文件选择器、预设编辑/删除等为 QA 限时未独立复测项（研发 `desktop-gpui/qa-notes/G07-logs.md` 有证据，不夸大）。
3. **告警「立即检查」/ 邮件外发（G03 修正为诚实本地校验，外部硬边界保留）**：G03 后 `manual_check_local` 不再写 `last_status/last_check_at`、不把未探测服务标成「正常」，改为本地校验启用服务的配置字段并提示「未发起真实网络探测，不改变服务健康状态与上次检查时间」；按钮改「立即检查（本地模拟）」并常驻「不发起真实网络探测」；邮件按钮改「测试连接（仅本地校验）」、明确不连 SMTP/不发真实邮件；原「本地 mock 通知」假开关卡片移除改为静态边界说明。报告：`/tmp/qa-G03-alert/REPORT.md`（第 2 轮 **PASS**；第 3 轮为串行集成合并冲突增量修复，结论无阻断，QA 日志 `qa-G03-alert-r3-a7.log` 含 `QA_VERDICT: PASS`）。**外部硬边界（不伪造成功）**：真实 TCP/Nginx upstream 探测、写 `alert_history` 与 SMTP 真实外发仍由原版 `trigger_alert_check_core`/原版承接，Lite 测试环境不发起真实外发。
4. **备份自动定时守护与轮转（仍未实现，桌面壳/外部边界）**：G02 仅完成浅色弹窗补测与集成回归（`/tmp/qa-G02-backup/REPORT.md` **PASS**，全量 196 passed；数据库自动快照开关一次性初始化持久化沿用 0.11.11 修复）。Lite 仍只持久化 `auto_backup_*` 设置并展示最近状态；tokio 定时 + 保留 14 份轮转在 `tauri/src/auto_backup.rs`（非 core，依赖桌面壳），Lite 不启动后台任务，不伪造守护成功。
5. **设置 · AI 技能管理（G13 已落地，验收 PASS）**：设置 → AI 模型页末尾新增「助手技能」卡：列出真实技能（名称/ID/描述/触发关键词/内置或自定义/启用状态/Switch/编辑/删除）、新增/编辑居中 Modal（全字段、ID 留空自动生成/内置禁用、多行提示词、关联工具/知识条目、本地校验）、删除确认、恢复默认确认；启停只调 `assistant_set_skill_enabled`（不清 `builtinVersion`）。报告：`/tmp/qa-G13-settings-ai-skills/REPORT.md` **PASS**（desktop 219 全绿；隔离库字段/重启回显/空态恢复默认均查库核对）。
6. **数据库跨页能力（G14 已落地结构/数据同步、DB 备份、表结构 Tab 与更完整树；部分仍边界）**：G14 补齐连接→库/schema→表/视图→表→列(类型/PK/NOT NULL)/索引 树形展开、表结构独立 Tab（字段/索引/建表 SQL/刷新）、结构同步 5 步向导（真实重建表/索引并写目标 SQLite）、数据同步 5 步向导（字段映射 + 清空目标 + 逐行一致）、DB 备份/校验双栏 Modal（真实 `.nb3` gzip JSON 落盘并可由 SQL 回放还原）。报告：`/tmp/qa-G14-db-sync-tree/REPORT.md` **PASS**（第 2 轮补测数据同步/`.nb3` 备份/非 SQLite 边界；desktop 227、core DB 22 全绿）。**仍为边界/未做**：Redis 管理器/控制台/消息队列、ES 管理器、Redis 键树/ES 索引管理仍明确「由原版 SuperTool 承接」提示不做 mock；非 SQLite 备份明确提示仅支持 SQLite；列头排序/筛选/行内编辑/批量删改/导入导出与 SQL 历史/收藏完整版未做（`desktop-gpui/qa-notes/G14-db-sync-tree.md` 与 LAYOUT §19 如实保留）。
7. **项目 ColorPicker 任意色值与双栏分文件 Diff（G10 已落地，验收 PASS）**：表单颜色支持任意 `#RRGGBB` 输入并实时预览/校验（非法 `#12AB` 红框报错），真实落库 `projects.color` 并在列表/详情/编辑回显；Git 提交 diff 改为原版 `SplitDiffViewer` 风格：按文件分组折叠 + 旧/新双栏行对齐 + 行号 + 红删绿增（含仅缩进变化与缺失侧占位）。报告：`/tmp/qa-G10-project/REPORT.md` **PASS**（desktop 211；任意色 `#12AB34` 落库、`/tmp` 真实临时仓库提交双栏 diff 与 `git` 真值一致；返回链/删除确认已补测）。
8. **Git 高级管理体验（G09 已落地右键菜单/Graph/Console/高级弹窗/路径校验/双栏 Diff，验收 PASS）**：添加仓库 Modal 450ms 防抖真实调用 `validate_repo_path` 并显示 checking/✓有效的 Git 仓库/✗路径不存在/✗不是 Git 仓库 状态条、校验成功才自动填名称；Graph 视图与命令控制台真实输出；分支/文件/日志右键菜单接入 core 动作与居中确认弹窗（查看详情/复制 hash/重置/拣选/回退/标签/获取文件/批量拣选/比较、签出/合并/Stash 等）；提交详情高级弹窗（文件历史/比较两提交/Blame）与双栏分文件树 Diff；修复右键/顶栏菜单遮挡、Stash 确认框层级、子模块刷新误写等真实缺陷。报告：`/tmp/qa-G09-git/REPORT.md` **PASS**（desktop 207；隔离仓库路径三态、图形视图、分支右键、提交详情双栏 diff 实机通过）。**仍保留**：首次进入功能引导弹窗未复刻；远程 push/pull 与部分右键写链路依赖远端网络/QA 限时未全部独立实机覆盖（研发 `qa-notes/G09-git.md` 有记录，不夸大）。

### P2 — 视觉/交互近似（非阻断；多数为 GPUI 0.3 能力或既定放行）

> G16 说明：以下为历史外观近似，按派单不作为本轮新功能阻断项；G01–G15 各页已完成浅色 aurora 对比度与控件规范补测（未见 chips 替下拉/手敲英文枚举/内联横条替弹窗/mock 按钮冒充功能）。个别通用 `Select` 弹层选中行沿用 gpui-kit 全局 accent token 属共享组件样式（未改共享 `theme.rs`，见 `qa-notes/G06-audit.md` 等如实记录）。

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
4. **外部网络/通知/设备副作用（外部硬边界，G01–G15 均未伪造成功）**：真实 SMTP 邮件外发、真实第三方云/远程探测、真实 Nginx reload/ACME、WireGuard `wg-quick` 隧道与真实对端握手、真实 GitHub/远端 Git push/pull、真实局域网广播/互传、磁盘清理真实生产/系统路径等——只在隔离环境/隔离库验证，不在 Lite 中伪造成功。本轮具体状态：告警「立即检查/测试连接」仅本地配置/字段校验且明确不探测/不连 SMTP（G03）；Nginx 重载仅 mock/dry-run 记录、ACME/SSH/SFTP 上传下载仅边界说明、静态站点目录/日志查看仅限隔离目录（G15）；Git 远端 push/pull 未做真实网络验证（G09）；磁盘清理只在隔离 `/tmp` 自建目录实测真实删除，非 `/tmp` 白名单仅持久化与二次确认（G08）；备份导出/导入/恢复只作用于 Lite 隔离数据目录（§26/F15）；跨端完整恢复/真实 WireGuard 隧道/多用户登录与 TOTP 仍由原版承接。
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

- 0.11.11 扫尾：见 §5（新增 `bridge::tests::lite_auto_snapshot_guard_initializes_once_and_keeps_user_enable`、`bridge::tests::settings_only_db_connection_is_migrated_and_encrypted`，更新 `project_state` 完成率断言）。
- G01–G15 并行收口自测（G16，2027-01-01，默认 CST）：`cargo test -p desktop-gpui --offline` = **237 passed / 0 failed / 3 ignored**（日志 `/tmp/lite-G16-docs-final/cargo-test.log`）；`cargo build -p desktop-gpui --offline` 成功（debug 二进制见 `qa-notes/G16-docs-final.md`）。core 改动相关套件由各 G 报告分别记录（G07 `log_presets` 33、G12 `todo` 15、G14 `commands_database` 22、G15 `nginx` 121 全绿）。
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

## 7. G01–G15 并行槽位落地与独立验收索引（2027-01-01，G16 收口）

> 本轮采用独立 worktree 并行开发，未改 `Cargo.toml`/`Cargo.lock` 版本、未打包/安装 deb、未 commit/push；G16 只更新共享文档与验收证据。各 G 项由专职验收员 `ai-pi-5kwrwx` 在隔离 Xephyr/隔离 HOME/XDG/`SUPERTOOL_LITE_DATA_DIR` 中独立验收（不自验）。

| G 项 | 本轮落地 / 修复摘要 | 独立验收报告 | verdict 与备注 |
|---|---|---|---|
| G01 记账 | 浅色语义色 `tone()` 高对比修复；统计周期下拉固定宽度防挤压；修跨年时区预算月边界（`check_budget_alerts` 改 `Local::now()`） | `/tmp/qa-G01-accounting/REPORT.md` | **PASS**（末尾 `QA_VERDICT: PASS`；192 passed） |
| G02 备份 | 导出/导入/恢复/快照卡浅色补测；集成回归修复记账时区用例（与 G01 同源对齐主工作区） | `/tmp/qa-G02-backup/REPORT.md` | **PASS**（196 passed；自动备份后台守护仍由原版承接，见 P1 #4） |
| G03 告警 | 浅色对比度修复；「立即检查」改本地配置校验且不改 `last_status/last_check_at`、不探测；邮件测试仅本地校验；移除「本地 mock 通知」假开关改静态边界卡片；编辑资源不改写空到期时间 | `/tmp/qa-G03-alert/REPORT.md` | **PASS**（第 2 轮 PASS；第 3 轮增量合并修复无阻断，QA 日志 `qa-G03-alert-r3-a7.log` 含 `QA_VERDICT: PASS`） |
| G04 笔记 | 分组栏多分组自动换行（创建/重命名按钮可点）；浅色对比度/主按钮前景/错误横幅修复 | `/tmp/qa-G04-notes/REPORT.md` | **PASS**（`QA_VERDICT: PASS`；197 passed） |
| G05 周报/任务报告 | 按原版重写周报（周一~周日 + 本周/上周/自定义 + 项目统计/工作表/下周计划 + 历史周报自动保存/恢复）与任务报告（周日~周六 + 上下周 + 标签分布 + 周对比）；时间范围标准 Dropdown；Markdown/Word 真实导出、复制经 X11 剪贴板逐字节校验；修无效日期串周期、历史恢复工具栏不同步、a11y 重复 id panic | `/tmp/qa-G05-weekly/REPORT.md` | **PASS**（报告结论无阻断项；QA 日志 `qa-G05-weekly-r1-a3.log` 含 `QA_VERDICT: PASS`；202 passed） |
| G06 操作审计 | 修日期区间筛选仅命中同一天（改闭区间 `date_in_range`）；修底部状态栏/导出反馈被撑出窗口；浅色语义色/表头/详情底色；导出文件名毫秒+冲突序号；本地筛选变化重置旧导出提示；详情/CSV 脱敏与筛选逐项对照隔离库 | `desktop-gpui/qa-notes/G06-audit.md`（研发自测） | **独立验收报告缺失**：`/tmp/qa-G06-audit/REPORT.md` 不存在，守卫日志 `qa-G06-audit-r1-a2.log` 内容串为 G04 报告文本，未找到 G06 独立 verdict；不得据此记 PASS，待守卫补派/补录验收。研发自测 198 passed，证据仅作参考 |
| G07 日志聚合 | 离线查看实时/历史下载（隔离 SSH → 隔离 HOME 缓存）、多节点查看器、搜索/跳行/复制全部、主结果与查看器 `VirtualList` 虚拟滚动、预设/浅色修复；core `parse_grep_output` 修复上下文/时间戳误判 | `/tmp/qa-G07-logs/REPORT.md` | **PASS**（`QA_VERDICT: PASS`；desktop 201、core `log_presets` 33 全绿） |
| G08 磁盘清理 | 浅色语义色/主按钮/危险按钮/筛选按钮 hover 修复；父目录与子项同时勾选去重（已选合计与删除清单一致）；仅隔离 `/tmp` 自建目录真实删除验证 | `/tmp/qa-G08-disk-cleaner/REPORT.md` | **PASS**（`QA_VERDICT: PASS`；206 passed；真实生产/系统路径未触碰） |
| G09 Git | 双栏分文件树 Diff；分支/文件/日志右键菜单与居中确认弹窗、写链路；Graph/命令控制台；提交详情高级弹窗（历史/比较/Blame）；添加仓库实时路径校验状态条；修右键/顶栏菜单遮挡、Stash 确认层级、子模块刷新误写 | `/tmp/qa-G09-git/REPORT.md` | **PASS**（`QA_VERDICT: PASS`；207 passed；首次引导/远端网络覆盖未全测，如实保留） |
| G10 项目 | 任意 `#RRGGBB` ColorPicker（实时预览/校验/落库/回显）；双栏分文件树 Diff；导航返回列表复位详情保留筛选；浅色语义色/主按钮/ghost hover 修复 | `/tmp/qa-G10-project/REPORT.md` | **PASS**（报告结论无阻断项；QA 日志 `qa-G10-project-r1-a3.log` 含 `QA_VERDICT: PASS`；211 passed） |
| G11 DevTools | 逐工具真值核对与修复（AES/SM4/RC4/DES/3DES/Rabbit/SM2/RSA、HMAC、OpenAPI/国密报文、Base64 文件、时间/Cron、序列化/格式化、条码/二维码/图像/计算等）；二维码图片解析/Bcrypt/`wss://`/外网查询保持诚实边界 | `/tmp/qa-G11-devtools/REPORT.md` | **PASS**（`QA_VERDICT: PASS`；218 passed，devtools 17 项全过；未逐界面点开的工具依赖真值单测与研发记录，如实注明） |
| G12 任务 | 批量多选 +「完成 (N)/删除 (N)」批量条与居中确认；行展开详情（描述/详细描述 Markdown/标签/子任务/编辑详情）；导出 JSON/Markdown/Word 真实文件；键盘导航与提示条；core `update_todo` 补 `markdownDescription` PATCH；修详情展开顶出底部 | `/tmp/qa-G12-todo/REPORT.md` | **PASS**（第 1 轮 PASS、第 2 轮增量复验；QA 日志 `qa-G12-todo-r2-a7.log` 含 `QA_VERDICT: PASS`；desktop 217、core todo 15 全绿；评论协作无 core 表未伪造） |
| G13 设置 · AI 技能 | 「助手技能」卡列表/新增/编辑/删除确认/恢复默认确认/启停独立命令（不清 `builtinVersion`）/空态恢复；弹窗视口居中修复（设置页滚动容器拆层） | `/tmp/qa-G13-settings-ai-skills/REPORT.md` | **PASS**（`QA_VERDICT: PASS`；219 passed；隔离库字段/回显/空态实测） |
| G14 数据库 | 更完整表树（库/schema/表/视图/列/索引）+ 表结构独立 Tab；结构同步 5 步向导真实改目标库；数据同步字段映射+清空目标逐行一致；DB `.nb3` 备份真实落盘/校验/可回放；Redis/ES/非 SQLite 边界诚实提示 | `/tmp/qa-G14-db-sync-tree/REPORT.md` | **PASS**（第 2 轮补测全部通过；desktop 227、core DB 22 全绿；Redis/ES 管理器仍承接） |
| G15 Nginx | 补齐原版 12 个子 tab（Server/Upstream/HTTP/Stream/Cert/模板/基本设置/额外参数/黑白名单/密码文件/静态站点/日志）与通用表单 CRUD（真实落库）；Upstream 策略/模板/额外参数生成配置联动（core `nginx_generator` 补 preset 级参数）；静态站点隔离目录选择器、日志仅本地隔离 tail；ACME/上传/下载仅边界提示；重载仍 mock/dry-run 绝不真实 reload | `/tmp/qa-G15-nginx-tabs/REPORT.md` | **PASS**（报告结论无阻断项；QA 日志 `qa-G15-nginx-tabs-r1-a5.log` 含 `QA_VERDICT: PASS`；desktop 233、core nginx 121 全绿） |

- **G06 待补说明**：截至 G16 收口，`/tmp/qa-G06-audit/REPORT.md` 不存在，`qa-G06-audit-r1-a2.log` 记录的内容实际为 G04 验收回执（会话/任务号串号），故本文档不为其编造 verdict；仅在 §7 记录研发 `qa-notes/G06-audit.md` 的自测结果，待守卫补派独立验收后追加裁决。
- **外部硬边界汇总（保留诚实提示，无伪造成功）**：真实 SMTP 邮件外发 / 真实告警探测（G03 本地校验）；真实 Nginx reload/ACME（G15 mock/dry-run + 边界提示）；局域网 WebRTC 音视频/远控（承接页，不做假聊天）；多用户登录/设备配对/TOTP 绑定（单机隔离，远程/TOTP 如实展示不可达/需原版）；WireGuard 真实隧道（当前仅隔离配置/空态与边界，仓库缺 `lite_vpn_configs` 迁移）；Git 远端 push/pull 真实网络（G09 未真实网络验证）；磁盘清理真实生产/系统路径（G08 仅隔离目录真实删除）；图片 `/image` 独立路由（DevTools 内图像工具真实实现，路由由原版承接）；跨端恢复/密钥轮换写生产目录（仅 Lite 隔离目录/只读查看）。
