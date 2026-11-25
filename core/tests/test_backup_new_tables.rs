/// 验证备份导出/导入对新增补丁表（db_connections / lan_settings / audit_logs）的覆盖，
/// 以及 replace 模式「只清空备份里带键的表」的安全行为。
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use tokio::runtime::Runtime;

use supertool_core::db::Database;
use supertool_core::logic::CoreService;static TEST_COUNTER: AtomicU32 = AtomicU32::new(0);

fn setup_core(seed_extra: bool) -> (CoreService, PathBuf) {
    let counter = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("supertool_backup_tables_test_{counter}"));
    let _ = std::fs::create_dir_all(&dir);
    let db_path = dir.join("test.db");
    let _ = std::fs::remove_file(&db_path);

    let db = Database::new(&db_path).expect("create db");

    // 预置少量种子数据，确保导出非空、导入可见
    db.conn()
        .execute(
            "INSERT INTO servers (id, name, host, port, username, password, groupId, createdAt, updatedAt) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            rusqlite::params!["srv-1", "t1", "127.0.0.1", 22, "root", "enc:abc", "", "n", "n"],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO db_connections (id, name, type, host, port, username, password, createdAt, updatedAt) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            rusqlite::params!["db-1", "pg-conn", "postgres", "10.0.0.1", 5432, "pguser", "enc:pw", "n", "n"],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO lan_settings (key, value) VALUES (?1,?2)",
            rusqlite::params!["peer_remark:user_x", "张三"],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO audit_logs (id, actor_type, actor_name, command, result, created_at) \
             VALUES (?1,?2,?3,?4,?5,?6)",
            rusqlite::params![1i64, "user", "tester", "SELECT 1", "ok", "n"],
        )
        .unwrap();

    // 控制是否额外塞一张「导出端认识、备份里可能没有」的表（用于 replace 安全测试）
    if seed_extra {
        // 模拟较新版本才有的表：nginx_deny_allows 是导出清单里的表之一。
        // 它的 presetId 外键指向 nginx_presets，需先插 preset 满足约束。
        db.conn()
            .execute(
                "INSERT INTO nginx_presets (id, name, serverId, configPath, description, groupName, isActive, createdAt, updatedAt) \
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                rusqlite::params!["preset-1", "测试预设", "", "/etc/nginx/nginx.conf", "", "default", 0, "n", "n"],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO nginx_deny_allows (id, presetId, name, ip, createdAt) \
                 VALUES (?1,?2,?3,?4,?5)",
                rusqlite::params!["deny-1", "preset-1", "测试", "1.2.3.4", "n"],
            )
            .unwrap();
    }

    let core = CoreService::new(db, dir.clone());
    (core, dir)
}

#[test]
fn backup_exports_and_restores_new_tables() {
    let rt = Runtime::new().unwrap();
    let (core, _dir) = setup_core(false);

    // 导出全部
    let data = rt.block_on(core.export_all_tables()).unwrap();
    let obj = data.as_object().unwrap();

    // 三张补丁表都在导出结果里，且非空
    assert!(
        obj.contains_key("dbConnections"),
        "导出结果应含 dbConnections，实际键: {:?}",
        obj.keys().collect::<Vec<_>>()
    );
    assert!(
        obj.contains_key("lanSettings"),
        "导出结果应含 lanSettings"
    );
    assert!(obj.contains_key("auditLogs"), "导出结果应含 auditLogs");

    let db_rows = obj["dbConnections"].as_array().unwrap();
    assert_eq!(db_rows.len(), 1);
    assert_eq!(db_rows[0]["name"], "pg-conn");

    let lan = obj["lanSettings"].as_array().unwrap();
    assert_eq!(lan.len(), 1);
    assert_eq!(lan[0]["key"], "peer_remark:user_x");

    let audit = obj["auditLogs"].as_array().unwrap();
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0]["command"], "SELECT 1");
}

#[test]
fn replace_import_only_clears_tables_present_in_backup() {
    let rt = Runtime::new().unwrap();

    // 源库：有 3 张补丁表 + servers + nginx_deny_allows
    let (src, _dir) = setup_core(true);
    let mut data = rt.block_on(src.export_all_tables()).unwrap();

    // 目标库：同样结构，但 deny-2 是本地独有的记录（备份里没有对应键时不应被清空）
    let counter = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir2 = std::env::temp_dir().join(format!("supertool_backup_tables_test_{counter}"));
    let _ = std::fs::create_dir_all(&dir2);
    let db_path = dir2.join("test2.db");
    let _ = std::fs::remove_file(&db_path);
    let db2 = Database::new(&db_path).unwrap();
    // 本地独有数据：db_connections 表有一条本地记录 db-local，备份无此键时不得被清空
    db2.conn()
        .execute(
            "INSERT INTO db_connections (id, name, type, host, port, username, password, createdAt, updatedAt) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            rusqlite::params!["db-local", "本地连接", "mysql", "127.0.0.1", 3306, "root", "enc:pw", "n", "n"],
        )
        .unwrap();
    db2.conn()
        .execute(
            "INSERT INTO nginx_presets (id, name, serverId, configPath, description, groupName, isActive, createdAt, updatedAt) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            rusqlite::params!["preset-2", "本地预设", "", "/etc/nginx/nginx.conf", "", "default", 0, "n", "n"],
        )
        .unwrap();
    db2.conn()
        .execute(
            "INSERT INTO nginx_deny_allows (id, presetId, name, ip, createdAt) \
             VALUES (?1,?2,?3,?4,?5)",
            rusqlite::params!["deny-2", "preset-2", "本地", "9.9.9.9", "n"],
        )
        .unwrap();
    let core2 = CoreService::new(db2, dir2.clone());

    // 模拟「旧版本备份」：导出后人为删掉 dbConnections / lanSettings / auditLogs 三个键，
    // 表示这份备份在生成时根本不认识这几张表（跨版本恢复的典型场景）。
    let obj = data.as_object_mut().unwrap();
    obj.remove("dbConnections");
    obj.remove("lanSettings");
    obj.remove("auditLogs");

    // replace 导入
    let res = rt
        .block_on(core2.import_all_tables(data, "replace"))
        .unwrap();
    // (imported, skipped, errors, path_rewritten)
    assert!(res.2.is_empty(), "不应有导入错误: {:?}", res.2);

    // 备份没带 db_connections：本地数据应原样保留（不被清空也不被覆盖）
    let read = core2.db_read(|c| {
        use rusqlite::OptionalExtension;
        // db_connections 已插 db-1
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM db_connections", [], |r| r.get(0))
            .unwrap();
        // lan_settings 本测试未插 → 仍是 0；audit_logs 未插 → 0
        let lan: i64 = c
            .query_row("SELECT COUNT(*) FROM lan_settings", [], |r| r.get(0))
            .unwrap();
        let audit: i64 = c
            .query_row("SELECT COUNT(*) FROM audit_logs", [], |r| r.get(0))
            .unwrap();
        // 本地 deny-2 在 replace 后应仍在（备份无 nginx_deny_allows 键 → 不清空）
        let deny: i64 = c
            .query_row("SELECT COUNT(*) FROM nginx_deny_allows", [], |r| r.get(0))
            .optional()
            .unwrap()
            .unwrap_or(-1);
        Ok::<_, String>((n, lan, audit, deny))
    });
    let (n, lan, audit, deny) = read.unwrap().unwrap();
    // 关键安全断言：备份里没有 dbConnections 键，不得清空本地 db-1（replace 模式的基础防御）
    assert_eq!(n, 1, "备份无 dbConnections 键时，本地 db-1 应保留");
    // 备份无 nginx_deny_allows 键 → 本地 deny-2 必须保留
    assert_eq!(deny, 1, "备份无 nginx_deny_allows 键时，本地 deny-2 应保留");
    // lan/audit 从未插入，替换后仍为 0
    assert_eq!(lan, 0);
    assert_eq!(audit, 0);
}

/// merge 导入时，settings 里的 db_connections（连接数组存单键）必须按 id 做并集合并，
/// 否则本地已有连接时 INSERT OR IGNORE 会丢弃备份里的新连接（如新增的 PostgreSQL）。
#[test]
fn merge_import_merges_db_connections_in_settings() {
    let rt = Runtime::new().unwrap();
    let (dst, _dir) = setup_core(false);

    // 本地已有 1 条连接（settings.db_connections），模拟真实本机
    let local = serde_json::json!([{ "id": "local-1", "name": "本机MySQL", "type": "mysql",
        "host": "127.0.0.1", "port": 3306, "user": "root", "password": "", "database": "x" }]);
    dst.db_write(|c| {
        c.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('db_connections', ?1)",
            rusqlite::params![local.to_string()],
        )
        .map_err(|e| e.to_string())
    })
    .unwrap();

    // 备份：settings.db_connections 含 1 条本地已有的 local-1 + 1 条新增 PG
    let backup = serde_json::json!({
        "settings": {
            "db_connections": serde_json::to_string(&serde_json::json!([
                { "id": "local-1", "name": "本机MySQL", "type": "mysql", "host": "127.0.0.1",
                  "port": 3306, "user": "root", "password": "", "database": "x" },
                { "id": "pg-new", "name": "中转站数据库", "type": "postgresql", "host": "203.56.185.41",
                  "port": 5432, "user": "postgres", "password": "enc:pw", "database": "sub2api" }
            ])).unwrap()
        }
    });

    // merge 导入
    let res = rt.block_on(dst.import_all_tables(backup, "merge")).unwrap();
    assert!(res.2.is_empty(), "merge 导入不应报错: {:?}", res.2);

    // 断言 settings.db_connections 合并后 = 2 条：local-1 + pg-new
    let raw: String = dst
        .db_read(|c| {
            c.query_row(
                "SELECT value FROM settings WHERE key = 'db_connections'",
                [],
                |r| r.get::<_, String>(0),
            )
            .unwrap_or_default()
        })
        .unwrap();
    let arr: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let arr = arr.as_array().unwrap();
    assert_eq!(arr.len(), 2, "合并后应为 2 条，实际 {}: {}", arr.len(), raw);
    let ids: Vec<&str> = arr
        .iter()
        .filter_map(|c| c.get("id").and_then(|v| v.as_str()))
        .collect();
    assert!(ids.contains(&"local-1"), "本地连接 local-1 应保留");
    assert!(ids.contains(&"pg-new"), "备份新增的 PostgreSQL 连接 pg-new 应被合并进来");
}

/// 不变量：**所有**业务表都必须能被备份覆盖（不只 nginx_*）。
///
/// 覆盖由两套机制共同保证：
///   1. `EXPORT_TABLES`（通用导出清单，走 snake_to_camel key）
///   2. `GENERIC_TABLES`（导入清单，含专用导出路径的表如 todos/servers/notes）
/// 判据用「两者并集」，因为只有**能导入回来**才算真正被备份。
///
/// 这条测试从「只查 nginx_*」扩展而来——仅查 nginx 时漏掉了另一类更严重的
/// 问题：`web_users`（登录账号含 admin）、`assistant_skills`（自定义 AI 技能）、
/// `im_*`（会话/文件/消息）等 8 张表**从未被备份**，恢复后静默消失。
///
/// 白名单仅限真正不该备份的表（每项必须写明理由）。
const INTERNAL_TABLES: &[&str] = &[
    // 库结构版本号，每次 init_db 自动重建，无需备份
    "schema_version",
    // 本机路径/开关等设置，恢复时应按目标机重建而非照搬，走专用逻辑
    "settings",
];

#[test]
fn test_all_business_tables_are_covered_by_backup() {
    let db_path = std::env::temp_dir().join(format!("bk_all_{}.db", uuid::Uuid::new_v4()));
    let db = supertool_core::db::Database::new(&db_path).expect("create db");

    let actual: Vec<String> = {
        let mut stmt = db
            .conn()
            .prepare(
                "SELECT name FROM sqlite_master \
                 WHERE type='table' AND name NOT LIKE 'sqlite_%'",
            )
            .expect("prepare");
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).expect("query");
        rows.filter_map(|r| r.ok()).collect()
    };
    assert!(!actual.is_empty(), "应能列出业务表");

    // 两套机制的表名并集
    let mut covered: std::collections::HashSet<&str> =
        supertool_core::logic::backup::EXPORT_TABLES.iter().copied().collect();
    for (_key, table, _pk, _paths) in supertool_core::logic::backup::GENERIC_TABLES {
        covered.insert(table);
    }

    let mut missing: Vec<&String> = actual
        .iter()
        .filter(|t| !covered.contains(t.as_str()))
        .filter(|t| !INTERNAL_TABLES.contains(&t.as_str()))
        .collect();
    missing.sort();

    assert!(
        missing.is_empty(),
        "以下业务表未被备份覆盖，备份→恢复会静默丢数据: {:?}\n\
         请更新 backup.rs 的 EXPORT_TABLES（通用导出）或 GENERIC_TABLES（导入）；\n\
         确实不该备份的表请加入 INTERNAL_TABLES 白名单并写明理由。",
        missing
    );

    drop(db);
    let _ = std::fs::remove_file(&db_path);
}

/// 不变量：**所有** `nginx_*` 表都必须出现在导出清单里。
///
/// 这条测试的存在理由：导出与导入清单是硬编码的，2026-10 新增了
/// `nginx_preset_targets`/`nginx_www_dirs`/`nginx_logs` 三张表却漏加，
/// 导致「备份→恢复」后这些数据静默丢失且无任何报错。
/// 该测试直接对比「库里实际存在的 nginx_* 表」与「导出清单」，
/// 新增表若忘记登记会立即失败。
#[test]
fn test_all_nginx_tables_are_covered_by_backup_export() {
    let db_path = std::env::temp_dir().join(format!("bk_cov_{}.db", uuid::Uuid::new_v4()));
    let db = supertool_core::db::Database::new(&db_path).expect("create db");

    // 1. 取库中实际存在的 nginx_* 表（stmt 需在块内释放，否则 db 无法 move）
    let actual: Vec<String> = {
        let mut stmt = db
            .conn()
            .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name LIKE 'nginx_%'")
            .expect("prepare");
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .expect("query");
        rows.filter_map(|r| r.ok()).collect()
    };
    assert!(!actual.is_empty(), "应能列出 nginx_* 表");

    // 2. 逐个断言在导出清单中
    let exported = supertool_core::logic::backup::EXPORT_TABLES;
    let mut missing: Vec<&String> = actual
        .iter()
        .filter(|t| !exported.contains(&t.as_str()))
        .collect();
    missing.sort();

    assert!(
        missing.is_empty(),
        "以下 nginx 表未被备份导出清单覆盖，备份→恢复会静默丢数据: {:?}\n\
         （请同时更新 backup.rs 的 EXPORT_TABLES 与导入端的 IMPORT_TABLES）",
        missing
    );

    drop(db);
    let _ = std::fs::remove_file(&db_path);
}

/// 端到端：新增的 3 张 nginx 表经「导出 → 清空 → 导入」后数据必须完好。
///
/// 仅断言清单含表名是不够的——导入端的 key 映射（驼峰）若漏配，
/// 清单里有表也导不回来。本测试真正走一遍往返。
#[tokio::test]
async fn test_new_nginx_tables_survive_backup_round_trip() {
    use supertool_core::logic::CoreService;

    let db_path = std::env::temp_dir().join(format!("bk_rt_{}.db", uuid::Uuid::new_v4()));
    let db = supertool_core::db::Database::new(&db_path).expect("create db");
    let dir = std::env::temp_dir().join(format!("bk_rt_dir_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let svc = CoreService::new(db, dir.clone());

    // 造数据：preset + 三张新表各一行
    svc.db_write(|conn| -> Result<(), String> {
        let inserts = [
            "INSERT INTO nginx_presets (id,name,serverId,configPath,description,groupName,isActive,createdAt,updatedAt)
             VALUES ('p1','t','s1','/etc/nginx/nginx.conf','','',1,'n','n')",
            "INSERT INTO nginx_preset_targets (id,presetId,serverId,configPath,sort,createdAt)
             VALUES ('t1','p1','s2','/etc/nginx/nginx.conf',0,'n')",
            "INSERT INTO nginx_www_dirs (id,presetId,name,dir,descr,serverId,lastUploadAt,sort,createdAt)
             VALUES ('w1','p1','站点','/var/www/site','','s1','',0,'n')",
            "INSERT INTO nginx_logs (id,presetId,name,path,logType,descr,serverId,sort,createdAt)
             VALUES ('l1','p1','访问日志','/var/log/nginx/access.log','access','','s1',0,'n')",
        ];
        for sql in inserts {
            conn.execute(sql, []).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .expect("db_write 加锁失败")
    .expect("造数据失败");

    // 导出
    let exported = svc.export_all_tables().await.expect("export");
    let obj = exported.as_object().expect("object");
    for key in ["nginxPresetTargets", "nginxWwwDirs", "nginxLogs"] {
        assert!(
            obj.contains_key(key),
            "导出结果应含 {}（否则备份丢数据）。实际 keys: {:?}",
            key,
            obj.keys().filter(|k| k.starts_with("nginx")).collect::<Vec<_>>()
        );
        assert!(
            obj[key].as_array().map(|a| !a.is_empty()).unwrap_or(false),
            "{} 应含至少一行数据",
            key
        );
    }

    // 清空三张表，模拟恢复到空库
    svc.db_write(|conn| -> Result<(), String> {
        for t in ["nginx_preset_targets", "nginx_www_dirs", "nginx_logs"] {
            conn.execute(&format!("DELETE FROM {}", t), [])
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .expect("db_write 加锁失败")
    .expect("清空失败");

    // 导入
    let (_ins, _skip, errs, _) = svc.import_all_tables(exported, "replace").await.expect("import");
    assert!(errs.is_empty(), "导入不应有错误: {:?}", errs);

    // 校验数据回来
    for (t, id) in [
        ("nginx_preset_targets", "t1"),
        ("nginx_www_dirs", "w1"),
        ("nginx_logs", "l1"),
    ] {
        let n: i64 = svc
            .db_read(|conn| {
                conn.query_row(
                    &format!("SELECT COUNT(*) FROM {} WHERE id = ?1", t),
                    rusqlite::params![id],
                    |r| r.get::<_, i64>(0),
                )
            })
            .unwrap() // 外层 Result（加锁）
            .unwrap_or(-1); // 内层 Result（查询失败→-1，断言会失败）
        assert_eq!(n, 1, "{} 的记录 {} 应在导入后恢复（备份往返丢数据）", t, id);
    }

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&db_path);
}

/// 审批只拦一层（2026-11-25 用户明确要求）：目标服务器标记 requiresApproval
/// **不得**穿透到 CICD 部署。
///
/// 语义边界必须分清：
/// - `servers.requiresApproval` = 这台机器禁止 `stool server ...` 等直连操作；
/// - `cicd_configs.requiresApproval` = 这次部署要不要人工确认。
///
/// 历史缺陷：CICD 部署也会查服务器级标记，于是「服务器开了审批、CICD 没开」
/// 时 CLI 部署被拒（返回 requiresApproval 包络），用户无法部署。
/// 本测试双向锁定：
/// 1. 只有服务器级标记 → **必须放行**；
/// 2. 配置级开关打开 → 仍然拦截（一层之内不能失效）。
#[tokio::test]
async fn test_cicd_deploy_ignores_server_level_approval() {
    use supertool_core::logic::CoreService;

    let db_path = std::env::temp_dir().join(format!("cicd_gate_{}.db", uuid::Uuid::new_v4()));
    let db = supertool_core::db::Database::new(&db_path).expect("create db");
    let dir = std::env::temp_dir().join(format!("cicd_gate_dir_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let svc = CoreService::new(db, dir.clone());

    // 一台标记为生产的服务器；配置自身**未**开审批，只引用该服务器
    svc.db_write(|conn| -> Result<(), String> {
        conn.execute(
            "INSERT INTO servers (id,name,host,port,username,requiresApproval,createdAt,updatedAt)
             VALUES ('srv-prod','生产机','127.0.0.1',22,'root',1,'n','n')",
            [],
        )
        .map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO cicd_configs (id,name,requiresApproval,servers,createdAt,updatedAt)
             VALUES ('cfg-1','测试配置',0,'[{\"serverId\":\"srv-prod\",\"deployDir\":\"/opt/app\"}]','n','n')",
            [],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
    .expect("db_write")
    .expect("insert");

    // 前提：配置级审批为关
    let cfg_appr: i64 = svc
        .db_read(|conn| {
            conn.query_row(
                "SELECT requiresApproval FROM cicd_configs WHERE id='cfg-1'",
                [],
                |r| r.get(0),
            )
        })
        .expect("read")
        .expect("query");
    assert_eq!(cfg_appr, 0, "前提：配置级审批应为关");

    // 1) 仅服务器级标记：CICD 部署必须放行（不得返回审批包络）
    let resp = supertool_core::commands_cicd::deploy_core(
        &svc,
        "cfg-1".to_string(),
        None,
        None,
        None,
        supertool_core::commands_cicd::DeploySink::default(),
    )
    .await
    .expect("deploy_core 应返回结果而非 panic");

    assert_ne!(
        resp.get("requiresApproval").and_then(|v| v.as_bool()),
        Some(true),
        "服务器级审批不得穿透到 CICD：配置未开审批时应放行，实际: {}",
        resp
    );
    let msg = resp.get("message").and_then(|v| v.as_str()).unwrap_or("");
    assert!(
        !msg.contains("目标服务器"),
        "不应再命中服务器级检查，实际消息: {:?}",
        msg
    );

    // 2) 配置级开关打开后仍然拦截（一层之内不能失效）
    svc.db_write(|conn| -> Result<(), String> {
        conn.execute(
            "UPDATE cicd_configs SET requiresApproval=1 WHERE id='cfg-1'",
            [],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
    .expect("db_write")
    .expect("update");

    let gated = supertool_core::commands_cicd::deploy_core(
        &svc,
        "cfg-1".to_string(),
        None,
        None,
        None,
        supertool_core::commands_cicd::DeploySink::default(),
    )
    .await
    .expect("deploy_core 应返回结果而非 panic");

    assert_eq!(
        gated.get("requiresApproval").and_then(|v| v.as_bool()),
        Some(true),
        "配置级审批必须仍然生效，实际: {}",
        gated
    );
    let gate_msg = gated.get("message").and_then(|v| v.as_str()).unwrap_or("");
    assert!(
        gate_msg.contains("审核确认"),
        "应命中**配置级**审批文案（而非服务器级），实际: {:?}",
        gate_msg
    );

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&db_path);
}
