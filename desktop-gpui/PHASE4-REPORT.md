# SuperTool Lite 第四期（0.9.0）剩余高价值差距收口报告

日期：2026-12-29 · 环境：Debian 13 trixie / niri Wayland / Intel N100 · 交付包 `desktop-gpui/dist/SuperTool-Lite-0.9.0-linux-amd64.deb`（13 MB）

## 1. 一句话结论

按前序 `ALIGNMENT-REPORT.md` 第 6 节与 `OVERNIGHT-FINAL-REPORT.md` 的剩余差距，本批完成了**视觉小尾巴、循环待办与拖拽/上下移排序、服务器多级分组树、数据库写解锁与多标签、磁盘清理自定义白名单**五大项，打包并安装为 `supertool-lite 0.9.0`（`ii 0.9.0`），正式版 `super-tool 7.111.11` 保持 `ii` 完好共存；生产库 `~/.supertool/supertool.db` 字节与 mtime 全程不变（`684032 / 1798387157`），14200/49152/49154/18400/22222 无残留监听，无测试窗口残留。

## 2. 完成项明细

### 2.1 视觉小尾巴收口（任务页 + 侧栏图标）

- **内嵌 Tabler SVG 图标替换 gpui-kit 默认图标**：核查 gpui 0.3.0 + gpui-component 1.1.0 后确认 `Icon::data(&[u8])` 可直接渲染原始 SVG 字节（`stroke="currentColor"` 由 `text_color` 着色），**不存在自定义 SVG 受限问题**。新增 `src/icons.rs` 与 `assets/icons/*.svg`（16 个 outline SVG，来自项目已有 `@tabler/icons@3.46.0`），侧栏 13 个菜单图标与 `src/layouts/MainLayout.vue::iconMap` 一一对应（`IconLayoutDashboard/IconChecklist/IconMessage2/IconServer/IconRocket/IconFileText/IconWorld/IconDatabase/IconTool/IconNotebook/IconGitBranch/IconLock/IconShieldLock`），品牌图标用 `IconBolt`，底部用 `IconLayoutGrid`/`IconRobot`。深浅主题均可着色，单测校验 24×24 viewBox、currentColor 与 Tabler 来源。
- **任务页按钮与排版对齐原版 `TodoList.vue`**：新增 `工作台 / 任务 / 今日待办与任务清单` 页头；独立快速添加卡片（输入框 + 优先级 + 更多字段 + 添加）；工具栏按原版分两行分组（搜索+状态+排序+进行中计数 / 优先级+标签筛选），按钮间距与卡片留白加大；补「今日进度」条与百分比；任务行改为有边框圆角卡片（`p_3`、行间 `gap_2`、hover 低透明度青色而非实心高亮），操作按钮独立成组避免拥挤。深浅两主题实机截图见第 5 节。

### 2.2 待办循环与排序

- **循环待办（接 core，未改生产表结构）**：core `todos` 表原生支持 `repeatType/repeatInterval/repeatEndDate`，`CoreService::add_todo` 落库、`CoreService::create_repeat_instance` 按 `daily/weekly/monthly/yearly` + 间隔计算下一期 `dueDate`、尊重 `repeatEndDate` 并写入 `parentTodoId`。Lite 在「更多字段 / 编辑任务」表单中接出重复周期、间隔与结束日期（仅新建时可设，因 core `update_todo` 为 PATCH 且不含重复字段，编辑时只读展示当前规则），任务行显示 `↻ 每天 / 每周` 徽标；勾选完成时若存在 `repeatType` 则调用 `core.create_repeat_instance`，自动生成下一期。隔离库集成测试 `recurrence_core_generates_next_instance_and_respects_end_date` 验证 2 天间隔与结束日期停止生成。
- **拖拽排序已实现（非替代方案）**：GPUI 0.3 提供 `on_drag` + `on_drop::<String>` + `drag_over::<String>`，在每行添加 `⠿` 拖拽手柄，拖拽中以 `TodoDragGhost` 显示提示、落点行高亮，松手后按落点重排并通过 `core.update_todos_order` 持久化 `orderNum`；同时保留 `↑`/`↓` 按钮与 4 种显式排序，便于键盘/无拖拽场景。纯逻辑单测覆盖落点重排与边界。

### 2.3 服务器多级分组树

- 核实 core `server_groups` 已有 `parentId TEXT` 列，`get_all_server_groups`/`add_server_group`/`update_server_group`/`delete_server_group` 均支持父子层级（删除递归清理子分组）。**未修改生产表结构**。
- `server_state.rs` 新增 `ServerGroupRow`、`build_group_tree`（DFS 缩进 + 坏数据环检测）、`descendant_group_ids`、`filter_servers_in_group_tree`、`validate_group_parent`（禁止自挂/成环）、`build_group_tree_chips`（层级缩进 + 含子分组的服务器计数）。
- 页面分组 chips 改为树形缩进展示，选中父分组自动包含所有后代分组的服务器；「管理分组」弹窗改为树形管理，支持选择上级、新建子分组、改挂上级、移入目标服务器、删除分组；服务器表单分组选择也按树缩进显示。所有写操作集成测试仅在隔离库 `temp_dir` 执行。

### 2.4 数据库写操作显式解锁 + 多标签

- **默认只读不变**：`check_read_only_sql` 未放宽，仍仅允许单条 `SELECT/WITH`，禁止写关键字与多语句拼接。
- **显式解锁**：点「解锁写操作…」弹出风险确认（明确列出可执行的写语句、5 分钟会话有效期、切连接自动回落只读、逐次确认、多语句与 PRAGMA/ATTACH 绕过继续拦截、高危强确认）。解锁状态 `WriteUnlock` 与 `conn_id` 绑定、TTL 300s，切连接或点「立即回落只读」即失效。
- **逐次确认与高危强确认**：解锁后每条写 SQL 仍需确认；`classify_write_sql` 严格拒绝分号多语句（含 `SELECT 1; DELETE ...`）、`PRAGMA/ATTACH/DETACH/VACUUM/EXEC/GRANT/LOCK` 等逃逸；`DROP/TRUNCATE/ALTER` 与无 `WHERE` 的 `UPDATE/DELETE` 归为 `HighRisk`，弹额外强确认文案与按钮。确认后经 `commands_database::db_execute_write` 执行，刷新结果与连接列表。
- **SQL 多标签页**：`SqlTab` 持有独立 `EditorState`、`QueryResult`/`TableState`、`raw_sql`、分页状态、执行状态与查询历史；支持 `+ 新建查询`、切换、关闭（至少保留 1 个），异步回调按 `tab_idx` 回填结果，切标签不串数据。
- **真实联测情况**：本机无 MySQL/PostgreSQL 服务端，也无 docker/podman（仅 `libmariadb3`/`libpq5` 客户端库）。**已做**：在 `/tmp` 自建临时 SQLite 实例上完成 `db_connect → 只读拦截断言 → db_execute_write(CREATE/INSERT/UPDATE) → db_query 验证 → db_disconnect → 删除临时目录` 的真实读写联测；**未做**：真实 MySQL/PG 实例连接与读写联测（未安装重型服务、未触碰任何生产实例，如实记为未联测）。

### 2.5 磁盘清理白名单目录

- 新增自定义清理目录输入与白名单管理，持久化到 Lite 自身数据目录 `lite_clean_dirs.json`（`~/.supertool-lite/`，生产库目录零写入），加载时二次过滤非法项。
- 内置硬编码禁区：`/`、`/etc`、`/usr`、`/bin`、`/sbin`、`/lib`、`/lib64`、`/boot`、`/var`、`/dev`、`/proc`、`/sys`、`/run`、`/opt`、`/root`、`/home`、`/tmp` 本身，以及 `~/.ssh`、`~/.gnupg`、`~/.supertool`、`~/.supertool-lite`、`~/.config`、`~/.local`、`~/.aws`、`~/.kube`；**即使用户加入白名单也拒绝**。
- 清理任何非 `/tmp` 目录必须二次确认：第一次弹窗列出**完整待删文件清单**（路径、大小、风险）与禁区提示，点击「列出清单并进入二次确认」后再点「确认永久删除」才执行；删除前逐项重做白名单校验与 `canonicalize` 前缀校验（防符号链接逃逸）。自动化测试仍只在 `/tmp` 自建目录做真实删除验证。

## 3. 测试与构建验证

| 项目 | 结果 |
|---|---|
| `cargo test -p desktop-gpui --offline` | **112 passed / 0 failed / 3 ignored**（新增 12 项，含 4 项 phase4 集成测试） |
| `cargo test -p supertool-core --offline --lib -- todo commands_database::tests logic::server::tests logic::ssh::tests` | **47 passed / 0 failed** |
| `cargo test -p supertool-core --offline --lib`（全量） | 579 passed / 3 failed，3 项为环境/历史遗留且与本批无关：`apple_stub_dir_is_rejected`、`symbolic_ref_lines_are_filtered`、`af_header_strip_and_prepend`；本批未改动 `core/` 代码 |
| `cargo build -p desktop-gpui --release --offline` | 通过，二进制 `/usr/bin/supertool-lite`（65 MB） |
| `dpkg -l` | `ii super-tool 7.111.11`、`ii supertool-lite 0.9.0` |
| 生产库不变断言 | `684032 / 1798387157` 字节与 mtime 不变；测试仅用隔离库、`/tmp` 临时目录与 demo 数据目录 |
| 端口/进程/窗口 | 14200/49152/49154/18400/22222 无监听；无残留 `supertool-lite` 进程与窗口；`/tmp/p4-*` 临时数据已清理 |

## 4. 未做项与原因

| 项 | 原因与承接 |
|---|---|
| 真实 MySQL/PostgreSQL 实例连接与读写联测 | 本机无服务端与容器运行时（docker/podman 均缺失），不安装重型服务、不碰生产实例；仅完成临时 SQLite 真实读写联测。 |
| core 写库改动（如 `update_todo` 编辑重复规则） | 为保持正式版 core 零改动与三端行为一致，重复规则仅创建时设定；如需编辑已有任务的重复规则由原版承接。 |
| 数据/结构同步、ES/Redis、Nginx 12 子页签、AI 知识库/技能/写库提案、LAN WebRTC 与远控 | 属前序报告已明确的非原生重写边界，继续由原版 SuperTool/Web 承接，不缩水造假。 |

## 5. 截图索引（相对 `desktop-gpui/`）

| 截图 | 内容 |
|---|---|
| `screenshots/p4-compare-todo.png` | 原版 Web 任务页 vs Lite 0.9.0 深色任务页并排对比（页头/快捷输入/分组工具栏/进度条/卡片留白） |
| `screenshots/p4-compare-todo-themes.png` | Lite 任务页深色 `supertool` vs 浅色 `cupcake` 并排对比 |
| `screenshots/p4-todo-dark.png` | 任务页深色：Tabler 内嵌图标、循环徽标、拖拽手柄与 ↑↓ 排序、今日进度条 |
| `screenshots/p4-todo-light.png` | 任务页浅色主题 |
| `screenshots/p4-servers-tree.png` | 服务器多级分组树（生产→华东→支付层级缩进、挂上级/改挂/删除/移入目标服务器） |
| `screenshots/p4-db-tabs.png` | 数据库多标签（查询 1/查询 2 独立 SQL、默认只读、解锁入口） |
| `screenshots/p4-db-unlock.png` | 写操作解锁风险确认弹窗 |
| `screenshots/p4-disk-whitelist.png` | 磁盘清理自定义白名单（已持久化 `/mnt/lite-clean-demo`）+ `/tmp` 扫描排行 |
