# database 命令层下沉共享 · 技术设计

> 目标：把 `tauri/src/commands/database.rs`（3543 行，51 命令 + 24 helper）整体下沉到 `supertool_core`，tauri 留 51 个一行薄壳，webserver 经 gen_verbatim 逐字复用。桌面端行为逐字节不变。

## 1. 模块划分

**决策：新建 `core/src/commands_database.rs`**，不并入 `db_pool.rs`。理由：db_pool 管"连接生命周期/查询执行"（~纯基础设施），commands_database 是"命令级业务编排"（对比/同步/备份/Redis Streams），单一职责 + 与 tauri 侧文件一一对应便于 diff 核对；db_pool 已 2000+ 行，再塞 3500 行不可维护。

```rust
// core/src/lib.rs 追加：
pub mod commands_database;
```

公开 API（core 侧，全部 `pub async fn ... -> Result<serde_json::Value, String>`，签名与现 tauri 命令去掉 `#[tauri::command]` 后**逐字一致**）：

| 分组 | 函数 |
|---|---|
| 连接 | `db_connect(config: DbConnectionConfig)` / `db_disconnect(id)` / `db_test(config)` |
| 查询/库表 | `db_query` `db_execute_write` `db_get_tables(id,db_name)` `db_get_databases(id)` `db_get_table_structure(id,db_name:Option<String>,table)` `db_get_table_data(...)` `db_get_table_primary_keys` `db_get_views` `db_get_create_sql` `db_get_table_data_filtered(...)` |
| 行编辑 | `db_insert_table_row(id,table_name,values_json,db_name)` `db_update_table_row(...)` `db_delete_table_row(...)` |
| 对比/同步 | `db_compare_structures(source_id,source_db,target_id,target_db,_table_name,progress: ProgressSink)`（**签名唯一变化点**）`db_execute_structure_sync(...)` `db_compare_data(...)` `db_execute_data_sync(params: Value)` |
| 备份 | `db_backup_create(id,db_name,objects)` `db_backup_list(_id)` `db_backup_restore(id,file)` `db_backup_delete(file)` |
| Redis（27 个） | `db_redis_databases/keys/keys_tree/keys_by_type/key_info/key_value/set_key/add_key/delete_key/exec/scan_keys/streams/stream_info/stream_messages/stream_add/stream_del/stream_delete/stream_group_create/stream_group_destroy/stream_consumers/stream_pending/stream_claim/stream_ack/stream_retry/stream_trim/zset_range/zset_remove` |

24 个 helper 全部 `pub(crate)` 随文件下沉（`mysql_literal` L73、`mysql_column_meta` L27、`quote_ident` L659、`get_conn_type` L648、`group_indexes` L1034、`extract_primary_keys` L1093、`generate_create_table_sql*` L1119/1123、`build_col_def_from_info` L1213、`generate_insert/update/delete_sql` L1685/1726/1774、`escape_sql_value` L1801、`row_key` L1453、`extract_pk` L1471、`rows_differ` L1486、`redis_key_bytes` L2523、`redis_raw_value` L2279、`redis_scan_all_keys*` L2531/2558、`build_where_from_filters` L3316、`execute_mysql/sqlite_transaction` L3381/3415），外加文件尾的 `connect_sqlite`（L3492，`pub(crate)`）。

依赖沿用 `supertool_core::db_pool::*`、`supertool_core::es::{EsClient, ES_POOL}`；core 需确认已依赖 `mysql_async/redis/tokio/shellexpand/base64`（db_pool 已在用，基本零新增）。

## 2. 三个 tauri 依赖点改造

### 2.1 `db_compare_structures` 的 emit（L789 唯一一处）

core 定义进度回调类型（不用 trait 对象异步闭包，用同步回调足够——emit 本就 fire-and-forget）：

```rust
// core/src/commands_database.rs
pub type ProgressSink = Option<std::sync::Arc<dyn Fn(u64, u64, &str) + Send + Sync>>;
// db_compare_structures(..., progress: ProgressSink)
// 内部 L789 替换为：
if let Some(cb) = &progress { cb(progress as u64, total_tables as u64, src_table); }
```

**tauri 薄壳**（保持前端事件名/payload 逐字节一致）：

```rust
#[tauri::command(rename_all = "camelCase")]
pub async fn db_compare_structures(app: tauri::AppHandle, /* 原参数不变 */) -> Result<Value, String> {
    use tauri::Emitter;
    let sink: commands_database::ProgressSink = Some(std::sync::Arc::new(move |cur, total, table| {
        let _ = app.emit("db:compare-progress", serde_json::json!({"current": cur, "total": total, "table": table}));
    }));
    commands_database::db_compare_structures(source_id, source_db, target_id, target_db, _table_name, sink).await
}
```

**webserver 侧**：dispatch_verbatim 手写一条，传 `Some(Arc::new(move |c,t,tb| state.events.emit_json("db:compare-progress", &json!({...}).to_string())))`——前端 `listen()` 口径不变（events.rs 注释已承诺"同名同 payload"）。

### 2.2 `db_connect` / `db_test` 的 `connect_es`（L150、L3484）

`crate::commands::es::connect_es` 本体只是 `EsClient::connect` 的转发（tauri/src/commands/es.rs L14）。core 内直接 `EsClient::connect(&config).await?`，**零行为差异**。

### 2.3 `db_execute_structure_sync`(L1252) / `db_execute_data_sync`(L1531)

已确认无 emit，原样下沉，签名不变。

## 3. tauri 薄壳重建

`tauri/src/commands/database.rs` 从 3543 行瘦身到 ~350 行：51 个 `#[tauri::command(rename_all="camelCase")]` 壳，**命令名/参数名/参数序/返回值逐字不动**（IPC 契约），内部一行：

```rust
#[tauri::command(rename_all = "camelCase")]
pub async fn db_query(id: String, sql: String) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_query(id, sql).await
}
```

`db_compare_structures` 为唯一非一行壳（见 2.1）。lib.rs 的 `generate_handler!` 列表不动。

## 4. 任务拆解（有序，每步验证）

| # | 步骤 | 验证命令 |
|---|---|---|
| S1 | core 新建 commands_database.rs：先搬 24 helper + connect_sqlite，改 `pub(crate)`，加 mod 声明；此时 core 内 helper 无调用方会 dead_code 警告，加 `#![allow(dead_code)]` 文件头暂忍 | `cargo check -p supertool_core` |
| S2 | 搬 51 命令函数体（去掉 tauri 属性），改造 2.1/2.2 两处；**函数体其余字符逐字不碰** | `cargo check -p supertool_core` + `cargo test -p supertool_core` |
| S3 | tauri 换薄壳（S3 与 S2 同 PR 提交，避免中间态），删 `use tauri::Emitter` 以外的旧 import | `cargo check -p tauri-app`（或 tauri crate 名）+ 桌面端冒烟（§5） |
| S4 | webserver：`scripts/gen_verbatim.py` 的 `PORT_MODULES` 加 `"database"`；BANNED_IN_BODY 中 `ES_POOL/REDIS_*/CONNECTION_POOL/connect_es` 对 database 已无引用自然通过；`db_compare_structures` 因含 `app` 仍被跳过 → 在 dispatch.rs 手写一条（2.1） | `python3 scripts/gen_verbatim.py && cargo check -p webserver` |
| S5 | 回归（§5）全绿后删 core 的 allow(dead_code) | `cargo clippy -p supertool_core -- -D warnings` |

提交策略：S1+S2 一个 commit，S3 一个 commit，S4 一个 commit，便于二分定位回归。

## 5. 回归测试点（桌面端手动冒烟清单）

| 区域 | 操作 | 预期 |
|---|---|---|
| 连接 | MySQL/PG/SQLite/Redis/ES 五类各建连、断开、测试 | success:true，池行为同前 |
| 库表 | 库列表、表列表、表结构（含索引分组）、CREATE SQL、视图 | 与旧版截图/导出 diff 一致 |
| 数据 | 表数据分页、`db_get_table_data_filtered` 过滤、主键获取 | 同上 |
| 行编辑 | 插入（含空串→数值列 NULL 的 mysql_literal 分支）、更新、删除、事务回滚路径 | SQL 生成逐字一致 |
| Redis | keys/keys_tree/keys_by_type/key_info/key_value/set/add/del/exec/scan、stream 全家桶、zset range/remove | 同上 |
| 对比 | **结构对比：进度条事件 `db:compare-progress` 每表一次、payload 键 current/total/table 齐全**；数据对比 rows_differ 判定 | 进度条逐表跳动 |
| 同步 | 结构同步、数据同步执行结果 | diff 一致 |
| 备份 | 创建（MySQL/PG/SQLite 三分支）、恢复（读文件解压）、删除 | 备份文件字节一致 |

建议：挑 1 个 MySQL 实例 + 1 个 Redis，旧版/新版各跑一遍把关键响应 JSON dump 后 `diff`，做到"逐字节一致"可证。

## 6. 风险与缓解

1. **薄壳搬运时参数名/序手滑** → IPC camelCase 契约破坏、前端静默挂掉。缓解：薄壳由脚本半自动生成（rustfmt + 对比 `generate_handler!` 列表 51 个一个不少）；S5 前人工 diff 签名行。
2. **gen_verbatim 的 BANNED_IN_BODY 误伤**：`db_connect` 函数体现在引用 `ES_POOL`（core 的），但生成器是把 core 函数体当字符串扫描——若 `ES_POOL` 字样仍在 BANNED 名单，database 模块会整模块跳过。缓解：S4 先把名单里池相关条目对 database 豁免（这些符号已在 core，webserver 直调 core 函数体内不含它们），跑完检查 dispatch_verbatim.rs 里 db_* 命令数 = 50（除 compare_structures）。
3. **进度回调在 webserver 端的时序**：WS 广播是异步的，前端"对比完成"响应可能先于最后一条进度帧到达。缓解：桌面端本就 `let _ = emit` 不保证时序，web 端接受同语义；文档注明即可。
4. **Redis 事务/多连接锁的 Send 边界**：`execute_mysql_transaction` 持有连接跨 await，下沉后 core 若被 webserver 多线程调度需保证 `Send`。缓解：core 已是 tokio 多线程（db_pool 同样模式已在 webserver 跑通），编译期 `Send` 不满足会直接报错，S2 即暴露。
5. **mysql_column_meta 失败降级路径**（L44 warn 后退回拼接）：下沉后 log 前缀 `[db]` 别改，避免运维 grep 失联。缓解：函数体逐字原则天然覆盖。
