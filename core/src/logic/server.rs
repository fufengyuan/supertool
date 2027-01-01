use super::ssh;
use crate::db::Server;
use crate::db::ServerGroup;
use crate::db::servers;
use crate::encryption::encrypt_password;
use serde_json::{Value, json};

/// 规范化服务器的认证字段：密钥与密码**二选一**
///
/// ## 为什么需要
/// GUI 表单对「未配置密钥」提交的是空字符串 `''`（不是 NULL）。
/// 原样入库后 `sshKeyPath` 既不是 NULL 也不是有效路径，下游 ssh2 会去打开空路径并报
/// `Unable to open private key file`；又因密钥认证先于密码认证，
/// 配了密码的服务器会永远走不到密码分支（表现为 GUI 能连、CLI 却报错）。
///
/// ## 规则
/// - 用密钥认证：写入 trim 后的密钥路径，并把密码置为空串（db 层据此清成 NULL）
/// - 用密码认证：密钥路径一律写 NULL（绝不留空串），密码原样保留
/// - 选了「密钥」却没填路径：视为无效并回退到密码认证，避免把密码也一起清掉
/// - 未显式传 `authType`（CLI / MCP / 旧客户端）：有密钥路径即视为密钥认证
fn normalize_server_auth(params: &mut Value) {
    let key_path = params
        .get("sshKeyPath")
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .unwrap_or("");
    let explicit = params
        .get("authType")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase());

    let use_key = match explicit.as_deref() {
        Some("key") => !key_path.is_empty(),
        Some("password") => false,
        _ => !key_path.is_empty(),
    };

    if use_key {
        params["sshKeyPath"] = json!(key_path);
        // 空串是给 db::update_server 的「显式清空密码」信号
        params["password"] = json!("");
    } else {
        params["sshKeyPath"] = json!(null);
    }
}

impl super::CoreService {
    /// **按 id 取出带明文凭据的 SSH 配置**，供后端内部连接使用。
    ///
    /// # 为什么必须存在这个方法
    ///
    /// 前端要连服务器（部署预检、AI 助手诊断等）时，原本的做法是：
    /// `get_server_by_id`（**解密并返回明文密码**）→ 前端把它塞进
    /// `test_connection` 的 config 里传回来。
    ///
    /// 那条链路让**明文密码进入浏览器内存**（DevTools / 内存 dump / 前端日志
    /// 都可能看到），对一个存着生产服务器 root 凭据的运维工具是不必要的暴露。
    ///
    /// 改为：前端只传 `serverId`，后端用本方法自行取凭据。
    /// 明文**全程不出后端进程**。
    ///
    /// # 安全约束
    ///
    /// - **绝不可经 IPC/HTTP 暴露**（不要注册成命令）。它返回的是明文凭据。
    /// - 解密失败返回 `Err` 而非空串：宁可让连接失败，也不能用"空密码"
    ///   去尝试登录（那会消耗服务器的失败计数，甚至触发封禁）。
    pub fn resolve_ssh_config(&self, server_id: &str) -> Result<crate::logic::ssh::SshServerConfig, String> {
        use crate::logic::ssh::SshServerConfig;

        // ApiResponse<Option<Server>> 的 data 是 Option<Option<Server>>：外层 None 表示
        // 查询本身失败，内层 None 表示记录不存在 —— 两者都按"取不到"处理。
        let server_opt: Option<crate::db::Server> = self.with_db(|db| {
            crate::db::servers::get_server_by_id(db, server_id.to_string()).data.flatten()
        });
        let server = server_opt.ok_or_else(|| format!("服务器 {} 不存在", server_id))?;

        // 密码：库里是密文，取出后解密。空/None 都视为「无密码」。
        let password = server
            .password
            .as_deref()
            .filter(|p| !p.is_empty())
            .map(crate::encryption::try_decrypt_password)
            .filter(|p| !p.is_empty());

        // 密钥路径：空串视为未配置（见 row_to_server 的说明）
        let ssh_key_path = server
            .ssh_key_path
            .clone()
            .filter(|p| !p.is_empty());

        if password.is_none() && ssh_key_path.is_none() {
            return Err(format!(
                "服务器 {} 未配置密码或密钥，无法建立连接",
                server.name
            ));
        }

        Ok(SshServerConfig {
            id: server.id,
            name: server.name,
            host: server.host,
            port: server.port as u32,
            username: server.username,
            password,
            ssh_key_path,
        })
    }

    pub async fn get_all_servers(&self) -> Result<Value, String> {
        let result = self.with_db(|db| {
            let resp = servers::get_all_servers(db);
            if let Some(servers) = resp.data {
                let filtered: Vec<Value> = servers
                    .into_iter()
                    .map(|s| {
                        let mut map = serde_json::to_value(&s).unwrap_or_default();
                        if let Some(obj) = map.as_object_mut() {
                            obj.remove("password");
                        }
                        map
                    })
                    .collect();
                Ok(json!(filtered))
            } else {
                Err(resp.error.unwrap_or_default())
            }
        });
        result
    }
    /// 按 id 取服务器详情。
    ///
    /// # ⚠️ 不返回密码（2026-10-03 起）
    ///
    /// 此前这里会**解密密码并返回明文**，供前端编辑表单回填。那条链路让生产
    /// 服务器的 root 密码进入浏览器内存（DevTools / 内存 dump / 前端异常上报
    /// 都可能带出去），对运维工具是不必要的暴露。
    ///
    /// 现在改为：**密码永不出后端**。
    /// - 编辑场景：`update_server` 的密码是三态，`None` = 保留库中旧值，
    ///   所以表单留空即可，根本不需要拿到原密码。
    /// - 需要凭据连接服务器的场景（部署预检等）：前端只传 `serverId`，
    ///   后端用 `resolve_ssh_config` 自行取凭据。
    ///
    /// 前端可据 `hasPassword` 布尔值判断"是否已配置密码"（用于显示提示），
    /// 这个信息不构成泄露。
    pub async fn get_server_by_id(&self, id: &str) -> Result<Value, String> {
        let sid = id.to_string();
        let result: Result<Value, String> = self.with_db(|db| {
            let resp = servers::get_server_by_id(db, sid);
            if let Some(server) = resp.data.flatten() {
                // 在序列化前就记下"是否配置了密码"，然后丢弃密码本身
                let has_password = server
                    .password
                    .as_deref()
                    .is_some_and(|p| !p.is_empty());
                let mut map = serde_json::to_value(&server).unwrap_or_default();
                if let Some(obj) = map.as_object_mut() {
                    obj.remove("password");
                    obj.insert("hasPassword".to_string(), json!(has_password));
                }
                Ok(map)
            } else {
                Ok(json!(null))
            }
        });
        Ok(result?)
    }
    pub async fn add_server(&self, params: Value) -> Result<Value, String> {
        let mut params = params.clone();
        normalize_server_auth(&mut params);
        // Auto-generate id if not provided (for CLI/stool)
        if params
            .get("id")
            .and_then(|v| v.as_str())
            .map_or(true, |s| s.is_empty())
        {
            params["id"] = json!(uuid::Uuid::new_v4().to_string());
        }
        let now = chrono::Utc::now().to_rfc3339();
        if params.get("createdAt").is_none() {
            params["createdAt"] = json!(now);
        }
        if params.get("updatedAt").is_none() {
            params["updatedAt"] = json!(now);
        }
        if params.get("tags").is_none() {
            params["tags"] = json!([]);
        }
        if params.get("description").is_none() {
            params["description"] = json!("");
        }
        if params.get("requiresApproval").is_none() {
            params["requiresApproval"] = json!(false);
        }
        if params.get("environment").is_none() {
            params["environment"] = json!("");
        }
        if params.get("favorite").is_none() {
            params["favorite"] = json!(false);
        }
        if params.get("lastConnectedAt").is_none() {
            params["lastConnectedAt"] = json!("");
        }
        let mut server =
            serde_json::from_value::<Server>(params.clone()).map_err(|e| e.to_string())?;
        // CLI 发送明文密码，需要加密后存储
        if let Some(ref pwd) = server.password {
            if pwd.is_empty() {
                // 空密码一律存 NULL，避免库里出现 '' 这种歧义值
                server.password = None;
            } else if !pwd.starts_with("enc:") {
                server.password = Some(encrypt_password(pwd).await.map_err(|e| e.to_string())?);
            }
        }
        let result = self.with_db(|db| servers::add_server(db, server));
        if result.success {
            Ok(json!({"id": params["id"].as_str().unwrap_or("")}))
        } else {
            Err(result.error.unwrap_or_default())
        }
    }
    pub async fn update_server(&self, params: Value) -> Result<Value, String> {
        let mut params = params.clone();
        normalize_server_auth(&mut params);
        // 新字段（environment/favorite/lastConnectedAt）在旧调用方（CLI/Web/MCP）的 payload 里可能缺省：
        // 缺省 ≠ 清空，必须保留库里现值，避免一次编辑把环境/收藏/最近连接静默抹掉。
        if params.get("environment").is_none()
            || params.get("favorite").is_none()
            || params.get("lastConnectedAt").is_none()
        {
            let id = params.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let existing: Option<(String, i64, String)> = self.with_db(|db| {
                db.conn()
                    .query_row(
                        "SELECT environment, favorite, lastConnectedAt FROM servers WHERE id = ?1",
                        rusqlite::params![id],
                        |row| {
                            Ok((
                                row.get::<_, String>(0).unwrap_or_default(),
                                row.get::<_, i64>(1).unwrap_or(0),
                                row.get::<_, String>(2).unwrap_or_default(),
                            ))
                        },
                    )
                    .map_err(|e| e.to_string())
            })
            .ok();
            if let Some((env, fav, last)) = existing {
                if params.get("environment").is_none() {
                    params["environment"] = json!(env);
                }
                if params.get("favorite").is_none() {
                    params["favorite"] = json!(fav != 0);
                }
                if params.get("lastConnectedAt").is_none() {
                    params["lastConnectedAt"] = json!(last);
                }
            }
        }
        let mut server =
            serde_json::from_value::<Server>(params.clone()).map_err(|e| e.to_string())?;
        // 只在明文密码时加密，避免重复加密已加密的密码
        if let Some(ref pwd) = server.password {
            if !pwd.is_empty() && !pwd.starts_with("enc:") {
                server.password = Some(encrypt_password(pwd).await.map_err(|e| e.to_string())?);
            }
        }
        let result = self.with_db(|db| servers::update_server(db, server));
        if result.success {
            Ok(json!({"id": params["id"].as_str().unwrap_or("")}))
        } else {
            Err(result.error.unwrap_or_default())
        }
    }
    pub async fn delete_server(&self, id: &str) -> Result<Value, String> {
        let result = self.with_db(|db| servers::delete_server(db, id.to_string()));
        if result.success {
            Ok(json!({"id": id}))
        } else {
            Err(result.error.unwrap_or_default())
        }
    }
    /// 收藏 / 取消收藏服务器（只改 favorite 列）
    pub async fn set_server_favorite(&self, id: &str, favorite: bool) -> Result<Value, String> {
        let sid = id.to_string();
        let result = self.with_db(|db| servers::set_server_favorite(db, sid, favorite));
        if result.success {
            Ok(json!({"id": id, "favorite": favorite}))
        } else {
            Err(result.error.unwrap_or_default())
        }
    }
    /// 记录最近一次成功连接时间（只改 lastConnectedAt 列）
    pub async fn touch_server_last_connected(&self, id: &str) -> Result<Value, String> {
        let sid = id.to_string();
        let now = chrono::Utc::now().to_rfc3339();
        let result = self.with_db(|db| servers::touch_server_last_connected(db, sid, now.clone()));
        if result.success {
            Ok(json!({"id": id, "lastConnectedAt": now}))
        } else {
            Err(result.error.unwrap_or_default())
        }
    }
    /// 测试服务器连通性（**已废弃的旧入口**，实际用的是 `ssh_ops::ssh_test_connection`）。
    ///
    /// 保留它是因为 `test_server_connection` 这个命令名仍被 CLI 使用。
    /// Web 端的 `test_connection` 命令走的是 `ssh_ops.rs`（那里有完整的
    /// "按 id 从库取凭据"逻辑），不要在两处各写一套。
    pub async fn test_server_connection(&self, params: Value) -> Result<Value, String> {
        let config = ssh::SshServerConfig {
            id: params["id"].as_str().unwrap_or("").to_string(),
            name: params["name"].as_str().unwrap_or("").to_string(),
            host: params["host"].as_str().unwrap_or("").to_string(),
            port: params["port"].as_u64().unwrap_or(22) as u32,
            username: params["username"].as_str().unwrap_or("").to_string(),
            password: params
                .get("password")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            // 显式选了「密码」认证时忽略密钥路径，与保存时的互斥规则保持一致
            ssh_key_path: match params.get("authType").and_then(|v| v.as_str()) {
                Some("password") => None,
                _ => params
                    .get("sshKeyPath")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string()),
            },
        };
        self.ssh.test_connection(&config)?;
        Ok(json!({"success": true}))
    }
    pub async fn get_all_server_groups(&self) -> Result<Value, String> {
        let result = self.with_db(|db| {
            let resp = servers::get_all_server_groups(db);
            if let Some(groups) = resp.data {
                serde_json::to_value(&groups).map_err(|e| e.to_string())
            } else {
                Err(resp.error.unwrap_or_default())
            }
        });
        Ok(json!(result?))
    }
    pub async fn add_server_group(&self, params: Value) -> Result<Value, String> {
        let group = serde_json::from_value::<ServerGroup>(params).map_err(|e| e.to_string())?;
        let result = self.with_db(|db| servers::add_server_group(db, group));
        if result.success {
            Ok(json!(result.data))
        } else {
            Err(result.error.unwrap_or_default())
        }
    }
    pub async fn update_server_group(&self, id: &str, params: Value) -> Result<Value, String> {
        let name = params["name"].as_str().unwrap_or("").to_string();
        let description = params["description"].as_str().unwrap_or("").to_string();
        let parent_id = params
            .get("parentId")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let color = params["color"].as_str().unwrap_or("#6c63ff").to_string();
        let result = self.with_db(|db| {
            servers::update_server_group(db, id.to_string(), name, description, parent_id, color)
        });
        if result.success {
            Ok(json!({"id": id}))
        } else {
            Err(result.error.unwrap_or_default())
        }
    }
    pub async fn delete_server_group(&self, id: &str) -> Result<Value, String> {
        let result = self.with_db(|db| servers::delete_server_group(db, id.to_string()));
        if result.success {
            Ok(json!({"id": id}))
        } else {
            Err(result.error.unwrap_or_default())
        }
    }
    // ============ MFA/OTP ============
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 密码认证：密钥路径必须写 NULL，绝不留空串
    #[test]
    fn password_auth_clears_ssh_key_path() {
        let mut p = json!({
            "id": "s1", "sshKeyPath": "", "password": "secret", "authType": "password"
        });
        normalize_server_auth(&mut p);
        assert!(p["sshKeyPath"].is_null(), "空串必须被规范成 NULL");
        assert_eq!(p["password"].as_str(), Some("secret"));
    }

    /// 密钥认证：清空密码（空串是给 db::update_server 的「显式清空」信号）
    #[test]
    fn key_auth_clears_password() {
        let mut p = json!({
            "id": "s1", "sshKeyPath": "  ~/.ssh/id_ed25519_github  ", "password": "secret", "authType": "key"
        });
        normalize_server_auth(&mut p);
        assert_eq!(p["sshKeyPath"].as_str(), Some("~/.ssh/id_ed25519_github"));
        assert_eq!(p["password"].as_str(), Some(""));
    }

    /// 选了密钥却没填路径：回退到密码认证，不能把密码也一起清掉
    #[test]
    fn key_auth_without_path_falls_back_to_password() {
        let mut p = json!({
            "id": "s1", "sshKeyPath": "", "password": "secret", "authType": "key"
        });
        normalize_server_auth(&mut p);
        assert!(p["sshKeyPath"].is_null());
        assert_eq!(p["password"].as_str(), Some("secret"), "不能把密码也清掉");
    }

    /// 未传 authType（CLI / MCP / 老客户端）：按有没有密钥路径推导
    #[test]
    fn auth_type_is_inferred_when_absent() {
        let mut p = json!({"id": "s1", "sshKeyPath": "", "password": "secret"});
        normalize_server_auth(&mut p);
        assert!(p["sshKeyPath"].is_null());
        assert_eq!(p["password"].as_str(), Some("secret"));

        let mut p = json!({"id": "s1", "sshKeyPath": "/root/.ssh/id_rsa", "password": "secret"});
        normalize_server_auth(&mut p);
        assert_eq!(p["sshKeyPath"].as_str(), Some("/root/.ssh/id_rsa"));
        assert_eq!(p["password"].as_str(), Some(""));
    }
    // ── 凭据不外泄（2026-10-03 加固） ──

    /// 造一个带加密密码的临时 CoreService + 一条服务器记录。
    fn core_with_server(tag: &str, password: Option<&str>) -> super::super::CoreService {
        let dir = std::env::temp_dir().join(format!("st_srv_{}_{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core = super::super::CoreService::new(
            crate::db::Database::new(&dir.join("t.db")).unwrap(),
            dir,
        );
        let enc = password.map(|p| crate::encryption::encrypt_password_sync(p).unwrap());
        let srv = crate::db::Server {
            id: "srv-1".into(),
            name: "测试机".into(),
            host: "10.0.0.9".into(),
            port: 22,
            username: "root".into(),
            ssh_key_path: None,
            password: enc,
            description: String::new(),
            tags: vec![],
            group_id: None,
            requires_approval: false,
            environment: String::new(),
            favorite: false,
            last_connected_at: String::new(),
            created_at: "2026-10-03 10:00:00".into(),
            updated_at: "2026-10-03 10:00:00".into(),
        };
        core.with_db(|db| crate::db::servers::add_server(db, srv));
        core
    }

    /// **核心保证**：`get_server_by_id` 绝不返回密码明文（也不返回密文）。
    #[test]
    fn get_server_by_id_never_exposes_password() {
        let core = core_with_server("nopw", Some("SuperSecretP@ss"));
        let v = tokio_test_block(core.get_server_by_id("srv-1")).expect("查询应成功");
        let obj = v.as_object().expect("应返回对象");

        assert!(!obj.contains_key("password"), "绝不能返回 password 字段");
        assert_eq!(obj.get("hasPassword").and_then(|x| x.as_bool()), Some(true),
            "应以布尔值告知是否配置了密码");
        // 兜底：整个 JSON 串里不得出现明文
        let rendered = v.to_string();
        assert!(!rendered.contains("SuperSecretP@ss"), "明文密码不得出现在返回体中: {}", rendered);
    }

    /// 未配置密码时 `hasPassword` 为 false。
    #[test]
    fn has_password_false_when_unset() {
        let core = core_with_server("nopw2", None);
        let v = tokio_test_block(core.get_server_by_id("srv-1")).expect("查询应成功");
        assert_eq!(v.get("hasPassword").and_then(|x| x.as_bool()), Some(false));
    }

    /// 后端内部取凭据可用（连接服务器要用），且能正确解密。
    #[test]
    fn resolve_ssh_config_returns_decrypted_credentials() {
        let core = core_with_server("resolve", Some("P@ss123"));
        let cfg = core.resolve_ssh_config("srv-1").expect("应能取到配置");
        assert_eq!(cfg.host, "10.0.0.9");
        assert_eq!(cfg.username, "root");
        assert_eq!(cfg.port, 22);
        assert_eq!(cfg.password.as_deref(), Some("P@ss123"), "密码应被正确解密");
    }

    /// 既无密码也无密钥时应明确报错，而不是返回空凭据去尝试连接。
    #[test]
    fn resolve_ssh_config_errors_when_no_credentials() {
        let core = core_with_server("nocred", None);
        let err = core.resolve_ssh_config("srv-1").unwrap_err();
        assert!(err.contains("未配置"), "应提示未配置凭据，实际: {}", err);
    }

    /// 服务器不存在时明确报错。
    #[test]
    fn resolve_ssh_config_errors_for_missing_server() {
        let core = core_with_server("missing", Some("x"));
        assert!(core.resolve_ssh_config("nope").is_err());
    }

    /// 空字符串密码视为「未配置」（历史上 `''` 被当有效值的坑）。
    #[test]
    fn resolve_ssh_config_treats_empty_password_as_unset() {
        let core = core_with_server("empty", Some(""));
        let err = core.resolve_ssh_config("srv-1").unwrap_err();
        assert!(err.contains("未配置"), "空密码应视为未配置，实际: {}", err);
    }
}

/// 极简 block_on（这些方法内部无真正 await，用于同步测试）。
fn tokio_test_block<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Wake, Waker};
    struct Noop;
    impl Wake for Noop {
        fn wake(self: std::sync::Arc<Self>) {}
    }
    let waker = Waker::from(std::sync::Arc::new(Noop));
    let mut cx = Context::from_waker(&waker);
    let mut fut = std::pin::pin!(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("测试用 block_on 遇到真正的 await 点"),
    }
}
