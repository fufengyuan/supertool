# database 命令层下沉 - 回归验证报告

**日期**：2026-09-11
**验证人**：QA 严过关（Edward）
**改动**：[e685add9] `feat(core): 下沉database命令层(51命令+24helper)，tauri薄壳化，两端共享池`

---

## 1. 智能路由判定

**Send To: NoOne（全过）**

源码无 bug，测试脚本无 bug，51 个命令 IPC 契约与函数体逐字一致（除 db_compare_structures 的预期 emit→sink 改造外）。所有编译/测试通过。

---

## 2. 编译/测试结果

| 项 | 命令 | 结果 |
|---|---|---|
| Workspace 编译 | `cargo check --workspace` | ✅ 0 错（4 个 warning，全部为既有，非本次引入） |
| Core 单元测试 | `cargo test -p supertool-core --lib` | ✅ 173/173 通过（157 原有 + 16 新增回归测试） |
| 新增回归测试 | `cargo test -p supertool-core --lib commands_database` | ✅ 16/16 通过 |

---

## 3. IPC 契约完整性比对

**方法**：写脚本 `scripts/check_ipc_contract.py`（参考 check_dispatch_args.py 思路），解析 tauri 壳和 core 函数的 Rust 源码 AST 级签名（参数名/参数序/参数类型/返回类型），并校验壳内转发调用实参顺序与形参一致。

**结果**：
```
共比对 51 个命令
tauri 独有: 0  core 独有: 0
✓ 51 个命令 IPC 契约完全一致（名字/参数名/参数序/参数类型/返回类型/转发顺序）
```

51 个命令一一对应，零遗漏零错位：

- 命令名集合一致（51 = 51，无独有）
- 每个命令的参数名 snake_case 完全一致
- 参数序完全一致
- 参数类型完全一致（含 `Option<String>`、`Vec<String>`、`HashMap<String,String>`、`serde_json::Value`、`DbConnectionConfig` 等）
- 返回类型完全一致（全部 `Result<serde_json::Value, String>`）
- tauri 壳内转发实参顺序 == 形参顺序（一行壳，已逐字核对）
- `db_compare_structures` 是唯一的非一行壳：tauri 壳额外接收 `app: AppHandle`，构造 `ProgressSink` 闭包，调 core 时把 sink 作为第 6 个参数传入。core 端签名 `progress_sink: ProgressSink` 是 core 多出的尾巴参数，不下沉 AppHandle，符合预期。

**脚本路径**：`scripts/check_ipc_contract.py`（可重复运行，纳入 CI 防回归）

---

## 4. 行为等价性比对

### 4.1 抽样逐字 diff（去壳/去注解/路径归一后）

| 命令 | 结果 |
|---|---|
| `db_connect` | ✅ 逐字一致（ES 建连 `EsClient::connect`、Redis 写 `REDIS_CONFIGS`、最后写 `CONNECTION_POOL` 顺序保留） |
| `db_compare_structures` | ✅ 除 `app.emit` → `if let Some(cb) = &progress_sink { cb(...) }` 外逐字一致（已用 AST 工具归一后比对） |
| `db_execute_data_sync` | ✅ 逐字一致（152 行函数体） |
| `db_redis_stream_claim` | ✅ 逐字一致（28 行函数体） |
| `db_get_table_data_filtered` | ✅ 逐字一致（107 行函数体） |

### 4.2 全量比对（51 个命令）

跑全量 diff 脚本，对 51 个 `pub async fn db_*` 函数体做提取 + 归一化（去 `#[tauri::command]`、去 `#[allow(...)]`、`supertool_core::` → `crate::`、`crate::commands::es::connect_es` → `EsClient::connect`）后逐字比对：

```
旧 tauri 命令数: 51  新 core 命令数: 51
仅旧: []
仅新: []
仅 db_compare_structures 有 13 行差异（即 AppHandle→ProgressSink 改造），其余 50 个逐字一致
```

---

## 5. 回归测试点核验（design §5）

| 检查项 | 方法 | 结果 |
|---|---|---|
| 连接五类（mysql/postgres/redis/sqlite/es） | `db_connect` 逐字 diff，五分枝齐全 | ✅ |
| 库表（db_get_databases / db_get_tables / db_get_table_structure） | 全量 diff 一致 | ✅ |
| 行编辑空串→NULL 分支 | 新增单元测试 `mysql_literal_empty_string_on_nullable_int_becomes_null` 等 8 个 | ✅ |
| Redis 全家桶（databases/keys/tree/by_type/info/value/set/add/delete/exec/scan/streams 系列/zset 系列） | 全量 diff 一致（28 个 Redis 命令） | ✅ |
| 对比进度事件 payload 键 `current/total/table` | tauri 壳第 99 行确认 `json!({"current": cur, "total": total, "table": table})`，事件名 `db:compare-progress` 不变 | ✅ |
| 同步（db_execute_structure_sync / db_execute_data_sync） | 全量 diff 一致 | ✅ |
| 备份（db_backup_create/list/restore/delete） | 全量 diff 一致 | ✅ |

---

## 6. 新增回归测试（16 个）

加到 `core/src/commands_database.rs` 文件尾 `#[cfg(test)] mod tests`：

**mysql_literal 空串→NULL 分支（8 个）**：
- `mysql_literal_empty_string_on_nullable_int_becomes_null` — 可空 int + 空串 → `NULL`
- `mysql_literal_whitespace_string_on_nullable_datetime_becomes_null` — 可空 datetime + 纯空白 → `NULL`
- `mysql_literal_empty_string_on_non_nullable_int_returns_err` — 非空 int + 空串 → 明确报错（含列名+类型）
- `mysql_literal_empty_string_on_varchar_stays_quoted_empty` — varchar + 空串 → `''`（不被强制 NULL）
- `mysql_literal_non_empty_string_escaped` — `O'Brien` → `'O''Brien'`
- `mysql_literal_null_value_becomes_null` / `mysql_literal_number_passthrough` / `mysql_literal_bool_passthrough`

**quote_ident（4 个）**：mysql 反引号 / postgres 双引号 / sqlite 双引号 / 内嵌引号转义

**extract_primary_keys（2 个）**：识别 PRI 列 / 无 PRI 返回空

**group_indexes（2 个）**：按小写名分组+列按 Seq 排序 / Non_unique=0 时 unique=true

这 16 个测试锁定下沉前的关键行为，后续重构若改坏会立即变红。

---

## 7. 结论

| 验证项 | 结果 |
|---|---|
| 编译 | ✅ 0 错 |
| Core 测试 | ✅ 173/173 通过 |
| IPC 契约 51 个 | ✅ 全对 |
| 行为等价性 | ✅ 50 个逐字一致，db_compare_structures 仅 emit→sink 预期差异 |
| 设计 §5 回归点 | ✅ 全覆盖 |

**下沉改动质量合格，可发布。**
