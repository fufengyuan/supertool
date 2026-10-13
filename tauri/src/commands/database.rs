//! database 薄壳：51 个 #[tauri::command] 一行委托到 supertool_core::commands_database。
//!
//! IPC 契约（命令名 / 参数名 / 参数序 / 返回值）与下沉前逐字节一致。
//! 业务实现见 `core/src/commands_database.rs`，由 GUI / webserver / CLI 共享。

use std::collections::HashMap;
use supertool_core::db_pool::DbConnectionConfig;


#[tauri::command(rename_all = "camelCase")]
pub async fn db_connect(config: DbConnectionConfig) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_connect(config).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_disconnect(id: String) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_disconnect(id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_query(id: String, sql: String) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_query(id, sql).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_execute_write(id: String, sql: String) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_execute_write(id, sql).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_get_tables(id: String, db_name: String, schema: Option<String>) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_get_tables(id, db_name, schema).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_get_schemas(id: String) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_get_schemas(id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_get_databases(id: String) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_get_databases(id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_get_table_structure(
    id: String,
    db_name: Option<String>,
    table: String,
    schema: Option<String>,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_get_table_structure(id, db_name, table, schema).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_get_table_data(
    id: String,
    db_name: String,
    table: String,
    limit: usize,
    offset: usize,
    order_by: Option<String>,
    order_dir: Option<String>,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_get_table_data(id, db_name, table, limit, offset, order_by, order_dir).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_get_table_primary_keys(
    id: String,
    table: String,
    db_name: String,
    schema: Option<String>,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_get_table_primary_keys(id, table, db_name, schema).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_get_views(id: String, db_name: String, schema: Option<String>) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_get_views(id, db_name, schema).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_get_create_sql(
    id: String,
    table: String,
    db_name: String,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_get_create_sql(id, table, db_name).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_compare_structures(
    app: tauri::AppHandle,
    source_id: String,
    source_db: String,
    target_id: String,
    target_db: String,
    _table_name: Option<String>,
) -> Result<serde_json::Value, String> {
    use tauri::Emitter;
    let sink: supertool_core::commands_database::ProgressSink = Some(std::sync::Arc::new(
        move |cur, total, table| {
            let _ = app.emit(
                "db:compare-progress",
                serde_json::json!({"current": cur, "total": total, "table": table}),
            );
        },
    ));
    supertool_core::commands_database::db_compare_structures(source_id, source_db, target_id, target_db, _table_name, sink).await
}

#[allow(non_snake_case)]
#[tauri::command(rename_all = "camelCase")]
pub async fn db_execute_structure_sync(
    id: String,
    sqls: Vec<String>,
    targetDbName: String,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_execute_structure_sync(id, sqls, targetDbName).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_compare_data(
    source_id: String,
    target_id: String,
    table_name: String,
    primary_keys: Vec<String>,
    source_db: String,
    target_db: String,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_compare_data(source_id, target_id, table_name, primary_keys, source_db, target_db).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_execute_data_sync(params: serde_json::Value) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_execute_data_sync(params).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_backup_create(
    id: String,
    db_name: String,
    objects: Vec<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_backup_create(id, db_name, objects).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_backup_list(_id: Option<String>) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_backup_list(_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_backup_restore(id: String, file: String) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_backup_restore(id, file).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_backup_delete(file: String) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_backup_delete(file).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_databases(id: String) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_databases(id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_keys(
    id: String,
    db_index: i64,
    pattern: String,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_keys(id, db_index, pattern).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_keys_tree(
    id: String,
    db_index: i64,
    pattern: String,
    prefix_b64: Option<String>,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_keys_tree(id, db_index, pattern, prefix_b64).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_keys_by_type(
    id: String,
    db_index: i64,
    pattern: String,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_keys_by_type(id, db_index, pattern).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_key_info(
    id: String,
    db_index: i64,
    key: String,
    key_b64: Option<String>,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_key_info(id, db_index, key, key_b64).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_key_value(
    id: String,
    db_index: i64,
    key: String,
    key_b64: Option<String>,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_key_value(id, db_index, key, key_b64).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_set_key(
    id: String,
    db_index: i64,
    key: String,
    key_b64: Option<String>,
    value: String,
    ttl: i64,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_set_key(id, db_index, key, key_b64, value, ttl).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_add_key(
    id: String,
    db_index: i64,
    key_type: String,
    key: String,
    value: serde_json::Value,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_add_key(id, db_index, key_type, key, value).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_delete_key(
    id: String,
    db_index: i64,
    key: String,
    key_b64: Option<String>,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_delete_key(id, db_index, key, key_b64).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_exec(
    id: String,
    db_index: i64,
    command: String,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_exec(id, db_index, command).await
}

#[allow(unused_variables)]
#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_scan_keys(
    id: String,
    db_index: i64,
    pattern: String,
    type_filter: String,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_scan_keys(id, db_index, pattern, type_filter).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_streams(
    id: String,
    db_index: i64,
    pattern: String,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_streams(id, db_index, pattern).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_stream_info(
    id: String,
    db_index: i64,
    stream: String,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_stream_info(id, db_index, stream).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_stream_messages(
    id: String,
    db_index: i64,
    stream: String,
    count: i64,
    start: String,
    end: String,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_stream_messages(id, db_index, stream, count, start, end).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_stream_add(
    id: String,
    db_index: i64,
    stream: String,
    data: HashMap<String, String>,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_stream_add(id, db_index, stream, data).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_stream_del(
    id: String,
    db_index: i64,
    stream: String,
    msg_id: String,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_stream_del(id, db_index, stream, msg_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_stream_delete(
    id: String,
    db_index: i64,
    stream: String,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_stream_delete(id, db_index, stream).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_stream_group_create(
    id: String,
    db_index: i64,
    stream: String,
    group: String,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_stream_group_create(id, db_index, stream, group).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_stream_group_destroy(
    id: String,
    db_index: i64,
    stream: String,
    group: String,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_stream_group_destroy(id, db_index, stream, group).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_stream_consumers(
    id: String,
    db_index: i64,
    stream: String,
    group: String,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_stream_consumers(id, db_index, stream, group).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_stream_pending(
    id: String,
    db_index: i64,
    stream: String,
    group: String,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_stream_pending(id, db_index, stream, group).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_stream_claim(
    id: String,
    db_index: i64,
    stream: String,
    group: String,
    consumer: String,
    msg_ids: Vec<String>,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_stream_claim(id, db_index, stream, group, consumer, msg_ids).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_stream_ack(
    id: String,
    db_index: i64,
    stream: String,
    group: String,
    msg_ids: Vec<String>,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_stream_ack(id, db_index, stream, group, msg_ids).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_stream_retry(
    id: String,
    db_index: i64,
    stream: String,
    group: String,
    consumer: String,
    msg_ids: Vec<String>,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_stream_retry(id, db_index, stream, group, consumer, msg_ids).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_stream_trim(
    id: String,
    db_index: i64,
    stream: String,
    count: i64,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_stream_trim(id, db_index, stream, count).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_zset_range(
    id: String,
    db_index: i64,
    key: String,
    key_b64: Option<String>,
    start: i64,
    stop: i64,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_zset_range(id, db_index, key, key_b64, start, stop).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_redis_zset_remove(
    id: String,
    db_index: i64,
    key: String,
    key_b64: Option<String>,
    members: Vec<String>,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_redis_zset_remove(id, db_index, key, key_b64, members).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_insert_table_row(
    id: String,
    table_name: String,
    values_json: serde_json::Value,
    db_name: Option<String>,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_insert_table_row(id, table_name, values_json, db_name).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_update_table_row(
    id: String,
    table_name: String,
    primary_key_json: serde_json::Value,
    values_json: serde_json::Value,
    db_name: Option<String>,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_update_table_row(id, table_name, primary_key_json, values_json, db_name).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_delete_table_row(
    id: String,
    table_name: String,
    primary_key_json: serde_json::Value,
    db_name: Option<String>,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_delete_table_row(id, table_name, primary_key_json, db_name).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_get_table_data_filtered(
    id: String,
    db_name: String,
    table_name: String,
    filters_json: serde_json::Value,
    limit: usize,
    offset: usize,
    sort_column: Option<String>,
    sort_dir: Option<String>,
) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_get_table_data_filtered(id, db_name, table_name, filters_json, limit, offset, sort_column, sort_dir).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn db_test(config: DbConnectionConfig) -> Result<serde_json::Value, String> {
    supertool_core::commands_database::db_test(config).await
}
