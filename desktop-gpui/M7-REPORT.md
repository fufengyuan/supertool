# SuperTool Lite M7：数据库深化与大数据分页报告

日期：2026-12-28 · 测试库：`/tmp/gpui-m3-testdata.sqlite`（`big_rows` 100,000 行 × 5 列，含 BLOB/NULL，4.1MB）· 数据目录：`/tmp/supertool-lite-demo`

## 1. M6 三处复核小修（先完成）

1. **命令片段安全**：`snippet_bytes()` 剥掉尾部 `\r`/`\n`；预设与自定义按钮仅把命令文本填入提示符，不发送回车，由用户按 Enter 执行；自定义按钮改「填入自定义」，页面提示「点击片段仅填入命令，按回车执行」；单测 `snippet_never_contains_newline_or_carriage_return`；实跑截图 `screenshots/m6-fix-snippets.png`（提示符 `ls -la█` 已填入、无输出）。
2. **SFTP 权限列**：`format_permissions()` 将八进制 st_mode（如 `40755`/`120777`/`100644`）转为 `drwxr-xr-x`/`lrwxrwxrwx`/`-rw-r--r--`，大小列 85px、权限列 90px 对齐；单测 `formats_octal_st_mode_to_rwx`。
3. **TabBar 高亮同步**：`TabBar::underline()` 明确显示当前选中标签下划线，且 `selected_index` 置于 `.children(tabs)` 之后；M6/M7 截图均确认当前视图与高亮一致。

## 2. M7 改动文件

- 新增 `desktop-gpui/src/db_sql.rs`：保守只读检查器、分页/COUNT 子查询包装、表结构 SQL 生成与 SQLite 信息解析（7 单测）。
- 新增 `desktop-gpui/src/db_history.rs`：`<Lite 数据目录>/lite_db_tools.db` 独立 SQLite 保存查询历史（上限 100 条）与收藏；CSV 生成（UTF-8 BOM、逗号/双引号/换行转义、NULL→`\N`）（4 单测）。
- 新增 `desktop-gpui/src/db_bench.rs`：10 万行改造前后压测（2 个 `--ignored` 基准测试）。
- 重写 `desktop-gpui/src/db_view.rs`：服务端分页、分页栏、按需 COUNT、表结构浏览、历史/收藏面板、CSV 导出、只读保护升级。
- 修改 `desktop-gpui/src/terminal_panels.rs`、`terminal_view.rs`、`sftp_helper.rs`、`shell.rs`、`main.rs`、`README.md`。

## 3. 测试数字

- `cargo test -p desktop-gpui --offline`：**45/45** 通过（新增分页 SQL 包装、只读拦截含绕过样本、CSV 转义、历史/收藏持久化、片段无 `\r`、权限格式化等 8 项）。
- core `database` 相关测试 18/18 通过（无回归）。
- 压测基准：`cargo test -p desktop-gpui --offline db_bench -- --ignored --nocapture`。

## 4. 10 万行改造前后压测对比

| 指标 | 旧方式（整表 `LIMIT 100000` 一次 JSON 解析） | M7 分页（每页 500 行，前 10 页共 5000 行） |
|---|---|---|
| 耗时 | **2539 ms**（100,000 行） | 总 **142 ms**，均值 **14 ms**，中位 **11 ms** |
| 进程 RSS 增量 | **+199,052 KB（~199 MB）** | **+5,040 KB（~5 MB，独立进程纯分页测量）** |
| 按需 `COUNT(*)` | — | **4 ms**（仅点「统计总行数」时执行） |
| 表格组件数 | 仅渲染可见约 18 行（虚拟滚动已 OK） | 仅渲染可见约 18 行 |

**结论**：瓶颈确实在 core `db_query` 一次性 JSON 序列化/解析与内存峰值；M7 子查询分页把单次查询耗时从 2.5s 降到 ~14ms、内存增量从 ~199MB 降到 ~5MB（约 40× 内存、180× 延迟改善），且 10 万行第 50 页（行 24501–25000）深翻页实测正常。

## 5. 分页与只读规则

- 分页 SQL：`SELECT * FROM (<user_sql>) AS _st_lite_page LIMIT <size> OFFSET <offset>`；页大小 100/500/1000（默认 500）；用户 SQL 末尾分号与尾部注释安全剥离（基于去字符串/注释后的有效字符位置切片），已含 LIMIT 的 SQL 包一层子查询同样有效。
- 总行数：默认不统计，分页栏显示「已加载第 X 页（本页 N 行 · 每页 M 行，未统计总数）」；点击「统计总行数」才异步执行 `SELECT COUNT(*) AS _st_lite_total FROM (<user_sql>) AS _st_lite_cnt`。
- 只读保护（保守词法分析，先去字符串字面量、quoted 标识符与 `--`/`/* */` 注释）：仅允许单条 `SELECT` 或 `WITH ... SELECT`；禁止分号多语句；逐词拦截 `INSERT/UPDATE/DELETE/DROP/ALTER/CREATE/TRUNCATE/REPLACE/ATTACH/DETACH/PRAGMA/VACUUM/GRANT/REVOKE/CALL/EXEC/EXECUTE/MERGE/COPY/LOAD/INTO/SET/BEGIN/COMMIT/ROLLBACK/SAVEPOINT/LOCK`；宁可误拦，提示「Lite 数据库页仅允许只读查询」。写操作不开放显式解锁开关。

## 6. 支持的数据库方言

| 驱动 | 分页/COUNT | 表结构浏览 | 实跑验证 |
|---|---|---|---|
| SQLite | `LIMIT/OFFSET` 子查询 | `PRAGMA table_info("t")` | **实跑**（100,000 行测试库，截图见下） |
| MySQL | `LIMIT/OFFSET` 子查询（标准语法） | `SHOW COLUMNS FROM \`t\`` | 仅 SQL 生成兼容，未连真实例 |
| PostgreSQL / `postgresql` | `LIMIT/OFFSET` 子查询（标准语法） | `information_schema.columns` | 仅 SQL 生成兼容，未连真实例 |
| Redis / Elasticsearch | 不适用 SQL 分页 | 不适用 | 不在 M7 范围 |

## 7. 截图索引

- `desktop-gpui/screenshots/m6-fix-snippets.png`：片段填入提示符未执行 + Tab 下划线高亮
- `desktop-gpui/screenshots/m7-1-paging-schema.png`：第 1 页 500 行 + 表结构 + 分页栏
- `desktop-gpui/screenshots/m7-2-history-csv.png`：查询历史、收藏与 CSV 导出完整路径
- `desktop-gpui/screenshots/m7-3-page50.png`：第 50 页（本页 500 行 / 共 100000 行）深翻页

## 8. 已知限制

1. 独立历史/收藏库 `lite_db_tools.db` 使用 `rusqlite` 同步打开（微秒级），未做跨进程并发写锁优化。
2. CSV 只导出**当前页**结果；NULL 以 `\N` 表示以区分空字符串；UTF-8 BOM 方便 Excel 打开中文。
3. 只读检查为保守词法分析，不追求 SQL 解析器级完备；自定义列名/别名恰好等于危险词（如 `set`）会被误拦。
4. 表结构浏览对 MySQL/PG 仅生成方言 SQL 与通用列映射，未连真实 MySQL/PG 实例验证。
5. M6/M7 演示脚本均由 `SUPERTOOL_LITE_M2_DEMO`/`M3_DEMO`/`M4_DEMO`/`M6_DEMO`/`M7_DEMO` 显式环境变量触发，正常启动不自动连 sshd、不自动发请求。
