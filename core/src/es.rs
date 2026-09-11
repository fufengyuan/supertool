// Elasticsearch REST 客户端与业务方法。
//
// 从 tauri/src/commands/es.rs 下沉到 core，让 CLI（stool db/es）与 GUI 共用同一套实现，
// 符合项目「core 是唯一业务逻辑来源，CLI/GUI 行为一致」的架构约定。
// GUI 的连接池与 @tauri::command 包装仍留在 tauri 层（EsClient 可 Clone），这里只放纯业务。
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;
use tokio::sync::Mutex as TokioMutex;

use crate::db_pool::DbConnectionConfig;

/// GUI/Web 共用的 ES 连接池（由 db_connect 建立连接后写入，es_* 命令按 id 取用）。
/// 此前在 tauri/src/commands/database.rs 私有，导致 Web/CLI 无法复用 —— 下沉至此。
pub static ES_POOL: LazyLock<TokioMutex<HashMap<String, EsClient>>> =
    LazyLock::new(|| TokioMutex::new(HashMap::new()));

/// 按 id 从连接池取 ES 客户端（等价于桌面端 `get_es`）。
pub async fn get_es_from_pool(id: &str) -> Result<EsClient, String> {
    let pool = ES_POOL.lock().await;
    match pool.get(id) {
        Some(c) => Ok(c.clone()),
        None => Err("Connection not found. Call db_connect first.".to_string()),
    }
}

/// 对路径片段做百分号编码（索引名可能含特殊字符）。
fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// Elasticsearch REST 客户端
#[derive(Clone)]
pub struct EsClient {
    client: reqwest::Client,
    base_url: String, // e.g. http://host:9200
    auth: Option<(String, String)>,
}

impl EsClient {
    async fn request(&self, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
        let url = format!("{}{}", self.base_url, path);
        let m = reqwest::Method::from_bytes(method.as_bytes())
            .map_err(|e| format!("Invalid HTTP method: {}", e))?;
        let mut req = self.client.request(m, &url);
        if let Some((u, p)) = &self.auth {
            req = req.basic_auth(u.clone(), Some(p.clone()));
        }
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req.send().await.map_err(|e| format!("ES 请求失败: {}", e))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| format!("ES 读取响应失败: {}", e))?;
        if status.is_success() {
            if text.trim().is_empty() {
                return Ok(json!({ "ok": true }));
            }
            return Ok(serde_json::from_str(&text).unwrap_or_else(|_| json!({ "raw": text })));
        }
        let reason = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v.get("error").cloned())
            .unwrap_or_else(|| json!(text));
        let snippet = reason.to_string();
        let snippet = if snippet.len() > 500 {
            format!("{}...", &snippet[..500])
        } else {
            snippet
        };
        Err(format!("ES {} {} 失败 ({}): {}", method, path, status, snippet))
    }

    // ── 连接 ──
    /// 建立 ES 连接并校验连通性（5s 连接超时）
    pub async fn connect(config: &DbConnectionConfig) -> Result<EsClient, String> {
        let base_url = format!("http://{}:{}", config.host, config.port);
        let auth = if config.username.is_empty() {
            None
        } else {
            let pw = config
                .password
                .as_deref()
                .map(|p| crate::encryption::try_decrypt_password(p))
                .unwrap_or_default();
            Some((config.username.clone(), pw))
        };
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(5))
            .build()
            .map_err(|e| format!("ES client 创建失败: {}", e))?;
        let es = EsClient { client, base_url: base_url.clone(), auth };
        let v = es
            .request("GET", "/", None)
            .await
            .map_err(|e| format!("ES 连接失败 ({}): {}", base_url, e))?;
        if v.get("version").is_none() {
            return Err(format!("ES 端点 {} 响应异常: {}", base_url, v));
        }
        Ok(es)
    }

    // ── 集群 / 节点 ──
    pub async fn cluster_health(&self) -> Result<Value, String> {
        self.request("GET", "/_cluster/health", None).await
    }

    pub async fn nodes(&self) -> Result<Value, String> {
        self.request(
            "GET",
            "/_cat/nodes?format=json&h=name,ip,heap.percent,ram.percent,cpu,load_1m,disk.used_percent,master,version",
            None,
        )
        .await
    }

    pub async fn cluster_stats(&self) -> Result<Value, String> {
        self.request("GET", "/_cluster/stats", None).await
    }

    // ── 索引 ──
    pub async fn list_indices(&self) -> Result<Value, String> {
        self.request("GET", "/_cat/indices?format=json&bytes=b", None).await
    }

    pub async fn index_info(&self, index: &str) -> Result<Value, String> {
        let enc = url_encode(index);
        let info = self.request("GET", &format!("/{}?flat_settings=false", enc), None).await?;
        let stats = self.request("GET", &format!("/{}/_stats", enc), None).await?;
        Ok(json!({ "info": info, "stats": stats }))
    }

    pub async fn index_mapping(&self, index: &str) -> Result<Value, String> {
        let enc = url_encode(index);
        self.request("GET", &format!("/{}/_mapping", enc), None).await
    }

    pub async fn create_index(&self, index: &str, body: Option<Value>) -> Result<Value, String> {
        let enc = url_encode(index);
        self.request("PUT", &format!("/{}", enc), body).await
    }

    pub async fn update_index_settings(&self, index: &str, settings: Value) -> Result<Value, String> {
        let enc = url_encode(index);
        self.request("PUT", &format!("/{}/_settings", enc), Some(settings)).await
    }

    pub async fn delete_index(&self, indices: &str) -> Result<Value, String> {
        let encoded: Vec<String> = indices
            .split(',')
            .map(|s| url_encode(s.trim()))
            .filter(|s| !s.is_empty())
            .collect();
        if encoded.is_empty() {
            return Err("索引名不能为空".to_string());
        }
        self.request("DELETE", &format!("/{}", encoded.join(",")), None).await
    }

    // ── 别名 / reindex ──
    pub async fn aliases(&self) -> Result<Value, String> {
        self.request("GET", "/_cat/aliases?format=json", None).await
    }

    pub async fn update_aliases(&self, actions: Value) -> Result<Value, String> {
        self.request("POST", "/_aliases", Some(json!({ "actions": actions }))).await
    }

    pub async fn reindex(&self, source: &str, dest: &str) -> Result<Value, String> {
        self.request(
            "POST",
            "/_reindex",
            Some(json!({ "source": { "index": source }, "dest": { "index": dest } })),
        )
        .await
    }

    // ── 搜索 / 文档 ──
    pub async fn search(
        &self,
        index: &str,
        body: Value,
        from: Option<u64>,
        size: Option<u64>,
    ) -> Result<Value, String> {
        let enc = url_encode(index);
        let mut search = body;
        if let Some(f) = from {
            search["from"] = json!(f);
        }
        if let Some(s) = size {
            search["size"] = json!(s);
        }
        self.request("POST", &format!("/{}/_search", enc), Some(search)).await
    }

    pub async fn get_document(&self, index: &str, doc_id: &str) -> Result<Value, String> {
        let enc = url_encode(index);
        self.request("GET", &format!("/{}/_doc/{}", enc, url_encode(doc_id)), None).await
    }

    /// 新增/覆写文档：doc_id 为空则 POST 自动生成 id
    pub async fn index_document(
        &self,
        index: &str,
        doc_id: Option<&str>,
        body: Value,
    ) -> Result<Value, String> {
        let enc = url_encode(index);
        match doc_id {
            Some(did) if !did.trim().is_empty() => {
                self.request("PUT", &format!("/{}/_doc/{}", enc, url_encode(did)), Some(body)).await
            }
            _ => self.request("POST", &format!("/{}/_doc", enc), Some(body)).await,
        }
    }

    /// 局部更新文档（_update 合并 doc）
    pub async fn update_document(&self, index: &str, doc_id: &str, body: Value) -> Result<Value, String> {
        let enc = url_encode(index);
        self.request(
            "POST",
            &format!("/{}/_update/{}", enc, url_encode(doc_id)),
            Some(json!({ "doc": body })),
        )
        .await
    }

    pub async fn delete_document(&self, index: &str, doc_id: &str) -> Result<Value, String> {
        let enc = url_encode(index);
        self.request("DELETE", &format!("/{}/_doc/{}", enc, url_encode(doc_id)), None).await
    }
}
