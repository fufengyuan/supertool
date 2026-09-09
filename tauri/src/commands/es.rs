// Elasticsearch 管理的 Tauri 命令层（薄封装）。
//
// 业务实现已下沉到 core::es::EsClient，GUI 与 CLI（stool db/es）共用同一套逻辑。
// 这里只保留：@tauri::command 包装、GUI 侧连接池（ES_POOL，见 database.rs）、按 id 取连接。
use serde_json::Value;

use super::database::ES_POOL;
use supertool_core::db_pool::DbConnectionConfig;

// 复用 core 的客户端类型（database.rs 的 ES_POOL 也引用此路径）
pub use supertool_core::es::EsClient;

/// 建立 ES 连接（委托 core），供 database.rs 的 db_connect 存入 ES_POOL
pub async fn connect_es(config: &DbConnectionConfig) -> Result<EsClient, String> {
    EsClient::connect(config).await
}

async fn get_es(id: &str) -> Result<EsClient, String> {
    let pool = ES_POOL.lock().await;
    match pool.get(id) {
        Some(c) => Ok(c.clone()),
        None => Err("Connection not found. Call db:connect first.".to_string()),
    }
}

// ============ 集群/节点 ============

#[tauri::command(rename_all = "camelCase")]
pub async fn es_cluster_health(id: String) -> Result<Value, String> {
    get_es(&id).await?.cluster_health().await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_nodes(id: String) -> Result<Value, String> {
    get_es(&id).await?.nodes().await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_cluster_stats(id: String) -> Result<Value, String> {
    get_es(&id).await?.cluster_stats().await
}

// ============ 索引 ============

#[tauri::command(rename_all = "camelCase")]
pub async fn es_list_indices(id: String) -> Result<Value, String> {
    get_es(&id).await?.list_indices().await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_index_info(id: String, index: String) -> Result<Value, String> {
    get_es(&id).await?.index_info(&index).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_index_mapping(id: String, index: String) -> Result<Value, String> {
    get_es(&id).await?.index_mapping(&index).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_create_index(id: String, index: String, body: Option<Value>) -> Result<Value, String> {
    get_es(&id).await?.create_index(&index, body).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_update_index_settings(id: String, index: String, settings: Value) -> Result<Value, String> {
    get_es(&id).await?.update_index_settings(&index, settings).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_delete_index(id: String, indices: String) -> Result<Value, String> {
    get_es(&id).await?.delete_index(&indices).await
}

// ============ 别名 / reindex ============

#[tauri::command(rename_all = "camelCase")]
pub async fn es_aliases(id: String) -> Result<Value, String> {
    get_es(&id).await?.aliases().await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_update_aliases(id: String, actions: Value) -> Result<Value, String> {
    get_es(&id).await?.update_aliases(actions).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_reindex(id: String, source: String, dest: String) -> Result<Value, String> {
    get_es(&id).await?.reindex(&source, &dest).await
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
    get_es(&id).await?.search(&index, body, from, size).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_get_document(id: String, index: String, doc_id: String) -> Result<Value, String> {
    get_es(&id).await?.get_document(&index, &doc_id).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_index_document(
    id: String,
    index: String,
    doc_id: Option<String>,
    body: Value,
) -> Result<Value, String> {
    get_es(&id).await?.index_document(&index, doc_id.as_deref(), body).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_update_document(
    id: String,
    index: String,
    doc_id: String,
    body: Value,
) -> Result<Value, String> {
    get_es(&id).await?.update_document(&index, &doc_id, body).await
}

#[tauri::command(rename_all = "camelCase")]
pub async fn es_delete_document(id: String, index: String, doc_id: String) -> Result<Value, String> {
    get_es(&id).await?.delete_document(&index, &doc_id).await
}
