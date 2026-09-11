// Elasticsearch 管理的 Tauri 命令层（薄壳）。
//
// 业务实现已下沉到 core::commands_es，GUI/Web/CLI 共用同一套逻辑。
// ES 连接池在 core::es::ES_POOL（由 db_connect 写入）。
use serde_json::Value;
use supertool_core::commands_es;

// 复用 core 的客户端类型（供 database.rs 的 db_connect 使用）
pub use supertool_core::es::EsClient;

/// 建立 ES 连接（委托 core），供 database.rs 的 db_connect 存入 ES_POOL
pub async fn connect_es(config: &supertool_core::db_pool::DbConnectionConfig) -> Result<EsClient, String> {
    commands_es::connect_es(config).await
}

// ============ 集群/节点 ============

#[tauri::command(rename_all = "camelCase")]
pub async fn es_cluster_health(id: String) -> Result<Value, String> {
    commands_es::es_cluster_health(id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_nodes(id: String) -> Result<Value, String> {
    commands_es::es_nodes(id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_cluster_stats(id: String) -> Result<Value, String> {
    commands_es::es_cluster_stats(id).await
}

// ============ 索引 ============

#[tauri::command(rename_all = "camelCase")]
pub async fn es_list_indices(id: String) -> Result<Value, String> {
    commands_es::es_list_indices(id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_index_info(id: String, index: String) -> Result<Value, String> {
    commands_es::es_index_info(id, index).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_index_mapping(id: String, index: String) -> Result<Value, String> {
    commands_es::es_index_mapping(id, index).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_create_index(id: String, index: String, body: Option<Value>) -> Result<Value, String> {
    commands_es::es_create_index(id, index, body).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_update_index_settings(id: String, index: String, settings: Value) -> Result<Value, String> {
    commands_es::es_update_index_settings(id, index, settings).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_delete_index(id: String, indices: String) -> Result<Value, String> {
    commands_es::es_delete_index(id, indices).await
}

// ============ 别名 / reindex ============

#[tauri::command(rename_all = "camelCase")]
pub async fn es_aliases(id: String) -> Result<Value, String> {
    commands_es::es_aliases(id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_update_aliases(id: String, actions: Value) -> Result<Value, String> {
    commands_es::es_update_aliases(id, actions).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_reindex(id: String, source: String, dest: String) -> Result<Value, String> {
    commands_es::es_reindex(id, source, dest).await
}

// ============ 搜索 / 文档 ============

#[tauri::command(rename_all = "camelCase")]
pub async fn es_search(
    id: String,
    index: String,
    body: Value,
    from: Option<u64>,
    size: Option<u64>,
) -> Result<Value, String> {
    commands_es::es_search(id, index, body, from, size).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_get_document(id: String, index: String, doc_id: String) -> Result<Value, String> {
    commands_es::es_get_document(id, index, doc_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_index_document(
    id: String,
    index: String,
    doc_id: Option<String>,
    body: Value,
) -> Result<Value, String> {
    commands_es::es_index_document(id, index, doc_id, body).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_update_document(
    id: String,
    index: String,
    doc_id: String,
    body: Value,
) -> Result<Value, String> {
    commands_es::es_update_document(id, index, doc_id, body).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_delete_document(id: String, index: String, doc_id: String) -> Result<Value, String> {
    commands_es::es_delete_document(id, index, doc_id).await
}
