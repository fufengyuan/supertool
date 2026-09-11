//! Elasticsearch 命令层（从 tauri/src/commands/es.rs 下沉）。
//!
//! 业务实现本就在 `core::es::EsClient`，这里只保留命令级编排骨架：
//! 按 id 从共享池取客户端 → 调对应方法。GUI/Web/CLI 共用。

use serde_json::Value;

use crate::db_pool::DbConnectionConfig;
use crate::es::{get_es_from_pool, EsClient, ES_POOL};

/// 建立 ES 连接（供 db_connect 调用，存入 ES_POOL）
pub async fn connect_es(config: &DbConnectionConfig) -> Result<EsClient, String> {
    EsClient::connect(config).await
}

/// 从连接池移除（供 db_disconnect 调用）
pub async fn disconnect_es(id: &str) {
    ES_POOL.lock().await.remove(id);
}

// ============ 集群/节点 ============

pub async fn es_cluster_health(id: String) -> Result<Value, String> {
    get_es_from_pool(&id).await?.cluster_health().await
}

pub async fn es_nodes(id: String) -> Result<Value, String> {
    get_es_from_pool(&id).await?.nodes().await
}

pub async fn es_cluster_stats(id: String) -> Result<Value, String> {
    get_es_from_pool(&id).await?.cluster_stats().await
}

// ============ 索引 ============

pub async fn es_list_indices(id: String) -> Result<Value, String> {
    get_es_from_pool(&id).await?.list_indices().await
}

pub async fn es_index_info(id: String, index: String) -> Result<Value, String> {
    get_es_from_pool(&id).await?.index_info(&index).await
}

pub async fn es_index_mapping(id: String, index: String) -> Result<Value, String> {
    get_es_from_pool(&id).await?.index_mapping(&index).await
}

pub async fn es_create_index(id: String, index: String, body: Option<Value>) -> Result<Value, String> {
    get_es_from_pool(&id).await?.create_index(&index, body).await
}

pub async fn es_update_index_settings(id: String, index: String, settings: Value) -> Result<Value, String> {
    get_es_from_pool(&id).await?.update_index_settings(&index, settings).await
}

pub async fn es_delete_index(id: String, indices: String) -> Result<Value, String> {
    get_es_from_pool(&id).await?.delete_index(&indices).await
}

// ============ 别名 / reindex ============

pub async fn es_aliases(id: String) -> Result<Value, String> {
    get_es_from_pool(&id).await?.aliases().await
}

pub async fn es_update_aliases(id: String, actions: Value) -> Result<Value, String> {
    get_es_from_pool(&id).await?.update_aliases(actions).await
}

pub async fn es_reindex(id: String, source: String, dest: String) -> Result<Value, String> {
    get_es_from_pool(&id).await?.reindex(&source, &dest).await
}

// ============ 搜索 / 文档 ============

pub async fn es_search(
    id: String,
    index: String,
    body: Value,
    from: Option<u64>,
    size: Option<u64>,
) -> Result<Value, String> {
    get_es_from_pool(&id).await?.search(&index, body, from, size).await
}

pub async fn es_get_document(id: String, index: String, doc_id: String) -> Result<Value, String> {
    get_es_from_pool(&id).await?.get_document(&index, &doc_id).await
}

pub async fn es_index_document(
    id: String,
    index: String,
    doc_id: Option<String>,
    body: Value,
) -> Result<Value, String> {
    get_es_from_pool(&id).await?.index_document(&index, doc_id.as_deref(), body).await
}

pub async fn es_update_document(
    id: String,
    index: String,
    doc_id: String,
    body: Value,
) -> Result<Value, String> {
    get_es_from_pool(&id).await?.update_document(&index, &doc_id, body).await
}

pub async fn es_delete_document(id: String, index: String, doc_id: String) -> Result<Value, String> {
    get_es_from_pool(&id).await?.delete_document(&index, &doc_id).await
}
