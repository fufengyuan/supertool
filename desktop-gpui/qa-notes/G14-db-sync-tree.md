# G14-db-sync-tree 研发自测与实机证据

分支：`lite-align/G14-db-sync-tree`
Worktree：`/home/fufy/workspace/supertool/.parallel-wt/G14-db-sync-tree`
本轮改动文件（仅本功能相关，未 `git commit` / `push` / `merge`，未改版本号、未打包 deb）：
- `core/src/commands_database.rs`：补齐 SQLite 结构对比（列修改用可执行重建表脚本、索引对比/DDL、跳过 `sqlite_autoindex_*`）、`diff_rows_by_pk`、`apply_field_mapping`、`db_execute_data_sync` 支持 `clearTarget`/`fieldMapping`/`cleared`、`.nb3` 备份 helper（`db_backup_create_file` / `db_backup_verify_file` / `db_backup_list_dir`，gzip JSON `{files, metadata}`，兼容既有 `db_backup_restore`）及 `sqlite_sync_tests` 单测。
- `desktop-gpui/src/db_view.rs`：连接→库/schema→表/视图文件夹→表→列(类型/PK/NOT NULL)/索引 树形展开；表结构独立 Tab；结构同步 / 数据同步 / DB 备份 5 步/双栏居中 Modal（`modal_card` + `modal_overlay` + 真实 `Select` Dropdown + Checkbox）；Redis/ES 树内与工具栏明确“由原版 SuperTool 承接”提示；非 SQLite 备份明确提示。
- `desktop-gpui/src/db_state.rs`、`desktop-gpui/src/db_conn_state.rs`：纯函数 diff/DDL 预览/字段映射默认推导与结构解析，附单元测试。

## 1. 编译与测试（均在 worktree 内执行，环境变量不变覆盖）

统一环境：`CARGO_TARGET_DIR=/home/fufy/workspace/supertool/.parallel-wt/G14-db-sync-tree/target`、`CARGO_BUILD_JOBS=1`，**不覆盖 `TMPDIR`**（`/tmp` 系统真值路径是 w7 磁盘清理单测白名单的前提）。

- `cargo test -p desktop-gpui --offline`
  - 结果：`test result: ok. 227 passed; 0 failed; 3 ignored`，`TEST_EXIT=0`（最后一次代码修改之后运行）。
- `cargo build -p desktop-gpui --offline`
  - 结果：`Finished dev profile`（`BUILD_EXIT=0`），产物 `target/debug/desktop-gpui`。
- `cargo test -p supertool-core --offline sqlite_sync_tests`
  - 结果：lib 4 个测试全过（`group_indexes_handles_sqlite_and_pg_shapes`、`diff_rows_and_field_mapping_helpers`、`sqlite_rebuild_sql_contains_copy_and_indexes`、`sqlite_structure_data_backup_real_roundtrip` 均 `ok`），0 failed。
- `cargo test -p supertool-core --offline --lib commands_database`
  - 结果：`22 passed; 0 failed`（含上述 SQLite 结构→执行→查库、数据同步→查库、`.nb3` 备份→还原 roundtrip 实库测试）。
- 备注：额外尝试全量 `cargo test -p supertool-core --offline --lib`（590 个混合单测）180s 超时未跑完，非 DB 相关测试耗时较长；本功能相应 DB 测试套件如上全部全绿。

## 2. 隔离浅色实机自测环境

- 独立 Xephyr：`:1029`（`Xephyr :1029 -screen 1440x900 -br -ac -noreset`），未使用任何其它显示号。
- 运行环境变量：
  - `DISPLAY=:1029`、unset `WAYLAND_DISPLAY`、`XDG_SESSION_TYPE=x11`、`WINIT_UNIX_BACKEND=x11`
  - `SUPERTOOL_LITE_DATA_DIR=/tmp/lite-G14-db-sync-tree/data`
  - `HOME=/tmp/lite-G14-db-sync-tree/home`
  - `XDG_CONFIG_HOME=/tmp/lite-G14-db-sync-tree/xdg-config`
  - `XDG_DATA_HOME=/tmp/lite-G14-db-sync-tree/xdg-data`
  - `XDG_CACHE_HOME=/tmp/lite-G14-db-sync-tree/xdg-cache`
  - 隔离 `lite_settings.json`：`{"theme":"aurora","light_theme":true,"language":"zh-CN"}`，截图为浅色 aurora，无硬编码深色块。
  - 自测脚本额外带了 `NO_AT_BRIDGE=1 GTK_MODULES= DBUS_SESSION_BUS_ADDRESS=unix:path=/tmp/lite-G14-db-sync-tree/no-dbus`：脚本高频点击下拉选项时，宿主会话的 AT-SPI a11y 偶尔触发 gpui 0.3.0 自身 `debug_assert`（Duplicate a11y node id，仅 debug 构建断言）；关闭 a11y 桥接后全部点击稳定。不带这些变量开启 AT-SPI 复测两次下拉选值也均正常完成。
- 隔离 SQLite 库与连接种子（位于 `/tmp/lite-G14-db-sync-tree/db/` 与隔离 `data/supertool.db`，生产库未碰）：
  - 连接写入 `db_connections` 表：`port` 列必须填整数（SQLite 填 `0`），填字符串 `''` 会导致 core 读取报 `Invalid column type Text at index: 4`。
  - 源结构库 `source.db`：`users(id INTEGER PK, name TEXT NOT NULL, age INTEGER, email TEXT)` + `idx_users_email(email)` + 2 行；`extra_items(id PK, note NOT NULL)` + 1 行。
  - 目标结构库 `target.db`：初始仅 `users(id INTEGER PK, name TEXT, age TEXT)` + 旧行 `(1,'Old','x')`。
  - 数据源 `data_src.db`：`items(src_id INTEGER PK, src_name TEXT, qty INTEGER)` 3 行 `(1,'Alpha',10),(2,'Beta',20),(3,'Gamma',30)`。
  - 数据目标 `data_tgt.db`：`items(id INTEGER PK, title TEXT, qty INTEGER)` 初始脏行 `(99,'Stale',0),(1,'OldAlpha',10)`。

## 3. 逐项实机验证结果（均查库/文件系统真值核对）

### 3.1 更完整表树 + 表结构独立 Tab
- 点击连接后自动读取库/schema、表、视图；展开 `users` 显示：
  - 列：`id INTEGER · PK`、`name TEXT · NOT NULL`、`age INTEGER`、`email TEXT`
  - `索引 (1)`：`idx_users_email · email`
- 点击表名（或表行展开箭头旁名称区）打开独立标签 `表结构 · users`（Tab id 可配合文本识别），面板含：
  - `字段 (n)` / `索引 (n)` 子标签、`刷新` 按钮
  - 字段表头：字段名 / 类型 / 主键 / 可空 / 默认值 / 额外/注释；`id` 显示钥匙图标与 `PK`
  - `建表 SQL` 区域显示真实 `CREATE TABLE`；不支持类型显示诚实提示
- 自测中修复的真实交互缺陷：原先在事件回调内 `window.update` 嵌套更新窗口导致新建表结构 Tab 与查询 `+` Tab 静默不创建；现改为置待处理标记，在 `render`（持有 `&mut Window`）的 `flush_pending_tabs` 统一创建并加载结构。

### 3.2 结构同步（StructureSync）→ 真实改目标库
- 入口：工具栏“结构同步”（按钮 id `db-tool-structure-sync`），居中 5 步向导 Modal。
- 源选 `G14 源库`、目标选 `G14 目标库`（下拉 id：`db-ss-source-conn` / `db-ss-source-db` / `db-ss-target-conn` / `db-ss-target-db`），数据库自动选中；默认范围下拉 `db-ss-scope` 为“仅共有表”（与原版默认一致），第 2 步可勾选源独有 `extra_items` 或切换“所有对象”。
- 勾选 `users` + `extra_items` 后“比较”：显示新增 1 / 修改 3 / 删除 0（其中 `age` 类型变更列入需人工复核，默认不可勾选自动执行），差异项 `diff_sql_executable` 过滤可执行 SQL；底部有“DDL 比较 / 部署脚本”预览与第 4 步完整脚本。
- 第 4 步点“开始”执行，第 5 步界面显示：`同步完成 / 已执行 3 条语句`（事务内 `execute_batch`）。
- 外部 Python `sqlite3` 直接读取 `target.db` 核对：
  - 新增表 `extra_items`：`"id" INTEGER, "note" TEXT NOT NULL, PRIMARY KEY ("id")`
  - `users` DDL 变为 `"name" TEXT NOT NULL, "age" INTEGER, "email" TEXT`（保留原 PK `id`），索引 `idx_users_email` 已重建
  - 原有行保留：`SELECT id,name,age,email FROM users` → `[(1, 'Old', 'x', None)]`

### 3.3 数据同步（DataSync）字段映射 + 清空目标 → 逐行一致
- 入口：工具栏“数据同步”（`db-tool-data-sync`），源选 `G14 数据源`、目标选 `G14 数据目标`（`db-ds-source-conn` / `db-ds-target-conn` / `db-ds-sync-mode` / `db-ds-clear-target` / `db-ds-clear-target-step2`）。
- 第 2 步自动勾选共有表 `items`，显示字段映射下拉（每源列一个真实 `Select`：`db-ds-map-dd-{table}-{src_col}`）：
  - 将 `src_id → id`、`src_name → title`（同名默认 `qty → qty`），勾选“清空目标选项”。
- 点“比较”：结果页显示 `新增 3 更新 0 删除 0`（3 行全部按目标主键 `id` 识别），差异内容为 `id=1,title=Alpha,qty=10` 等；底部预览真实 INSERT：
  - `INSERT INTO "items" ("id", "title", "qty") VALUES (3, 'Gamma', 30);` 等 3 条。
- 下一步 → 第 4 步部署脚本 → 第 5 步“开始”执行，界面显示：`同步完成 / 新增 3 更新 0 删除 0 已完成清空目标表`。
- 外部 Python `sqlite3` 逐行核对：
  - 源 `SELECT src_id,src_name,qty FROM items ORDER BY src_id` → `[(1,'Alpha',10),(2,'Beta',20),(3,'Gamma',30)]`
  - 目标 `SELECT id,title,qty FROM items ORDER BY id` → `[(1,'Alpha',10),(2,'Beta',20),(3,'Gamma',30)]`
  - `MATCH = True`（原脏行已清空，未产生双字段名重复映射）。

### 3.4 DB 备份（DBBackup）→ `.nb3` 真实落盘且可读
- 入口：工具栏“备份”（`db-tool-backup`），双栏居中 Modal（左对象含“含数据”子勾选，右备份历史；`db-bk-conn`、`db-bk-create`、`db-bk-select-all`、历史行 `db-bk-verify-{i}`）。
- 选 `G14 源库` 自动加载 `source.db` 的表清单并默认全选（2 张表含数据），点“新建备份”。
- 落盘隔离目录：`/tmp/lite-G14-db-sync-tree/data/db_backups/G14_source_db_20270101_180745_652.nb3`（475 字节）。
- 界面提示：`备份完成并已校验可读 ... (475 字节)`，历史行显示 `✓ 可读`；点击“校验可读”按钮后提示 `校验可读通过：475 字节`。
- 外部 Python 独立校验（不依赖 GUI 结论）：
  - `gzip.decompress` → `json.loads` 得 `{files, metadata}`；`metadata` 含 `databaseName="source.db"`、`tables=2`、`rows=3` 等。
  - `files` 内为 `table__users.sql`、`table__extra_items.sql`，含真实 `CREATE TABLE` 与逐行 INSERT。
  - 将全部 `files` 脚本在临时空 SQLite 库 `executescript` 重放：还原出 `users` 两行 `(1,'Alice',30,'alice@example.com'),(2,'Bob',25,'bob@example.com')` 与 `extra_items` `(1,'hello')`，与源库逐行相等（`NB3_RESTORE_VERIFY=PASS`）。

### 3.5 边界入口与无假按钮核对
- Redis 连接：左侧树显示 `db-redis-boundary` 明确提示树内仅做连接/边界说明，Redis 键树/管理由原版承接；工具栏切换为“管理器 / 控制台 / 消息队列”边界入口，点击仅在状态栏给出 `Redis 管理器/控制台/消息队列由原版 SuperTool 承接` 明确提示，不伪造数据或成功执行。
- Elasticsearch 连接：树内 `db-es-boundary` 提示，工具栏“ES 管理器”点击提示 `Elasticsearch 管理器由原版 SuperTool 承接`。
- 备份下拉对非 SQLite 连接（如 MySQL/ES）选择时给出由原版承接/仅支持 SQLite 的真实提示，不产出假备份文件。
- 结构/数据同步连接下拉（`eligible_connections`）仅提供 SQLite（及按 core 支持的类型），不放置 mock 连接。

## 4. 第 2 轮：串行集成回归（19:20 EXIT=101）复核与闭环

- 第 1 轮独立 QA 已 PASS（`ai-pi-5kwrwx`）。19:20 守卫串行集成把我们的 4 个文件整文件拷入主工作区（日志 `sync` 中 `"merged": []`、`"copied"` 覆盖）后，首次 `cargo test -p desktop-gpui --offline` 返回 `EXIT=101`（日志仅保留最后 12000 字节尾部，6 个 `E0425` 的具体位置行已被截断，仅剩 summary）。同期 `guard.py` 有 `main_workspace_recent_write()` 45s 写间隙保护，说明存在外部并发写主工作区源码导致瞬态编译失败的可能。
- 随后同一主工作区内容（G15 19:33 集成未改动任何 `.rs` 源文件，仅 `skipped` 其两个源文件）连续三次验证全部通过：
  1. G15 集成自带 `cargo test -p desktop-gpui --offline`：`EXIT=0`（见 `integrate-G15-nginx-tabs.log`）。
  2. 本次复核在主工作区以 `--offline --locked` 完整跑 `cargo test -p desktop-gpui --offline`：`EXIT=0`，`237 passed; 0 failed; 3 ignored`（主工作区已包含其它已集成特性的 10 个额外测试），且编译零错误。
  3. 逐字节 sha256 核对：主工作区当前 `core/src/commands_database.rs` 与 `desktop-gpui/src/{db_view,db_state,db_conn_state}.rs` 与本 worktree 完全一致（4 个文件 hash 全部 `MATCH`）；`db_sql.rs`、`db_history.rs` 亦完全一致。
- 本 worktree 同样复核通过（未覆盖 TMPDIR，`CARGO_TARGET_DIR`/`CARGO_BUILD_JOBS` 遵守约束）：
  - `cargo test -p desktop-gpui --offline` → `WT_TEST_EXIT=0`，`227 passed; 0 failed; 3 ignored`。
  - `cargo build -p desktop-gpui --offline` → `WT_BUILD_EXIT=0`。
- 处理结论：业务代码零改动，完整保留 QA 第 1 轮 PASS 的代码字节哈希，未修改任何共享文件或主工作区源码；仅追加本节证据。重新进入串行集成时主工作区 `cargo test` 已实测可过。
