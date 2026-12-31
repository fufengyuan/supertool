//! 备份范围与跨机器路径改写回归：
//! - 运行日志/历史表（deploy_step_logs / deploy_logs / deploy_history / audit_logs / alert_history）
//!   不参与备份；旧备份里仍带这些键时导入忽略且不动本地该表。
//! - 导入时对所有「本机路径」字段做跨机器改写（/Users/<他>/、/home/<他>/ → 本机 home），
//!   远端服务器路径（cicd deployPath / nginx* / logPresets.logPath）必须保持原样。
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::json;
use supertool_core::db::Database;
use supertool_core::logic::CoreService;
use tokio::runtime::Runtime;

static TEST_COUNTER: AtomicU32 = AtomicU32::new(0);

fn setup_core_with_db(setup: impl FnOnce(&rusqlite::Connection)) -> (CoreService, std::path::PathBuf) {
    let counter = TEST_COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("supertool_backup_scope_path_{counter}"));
    let _ = std::fs::create_dir_all(&dir);
    let db_path = dir.join("test.db");
    let _ = std::fs::remove_file(&db_path);
    let db = Database::new(&db_path).expect("create db");
    setup(db.conn());
    let core = CoreService::new(db, dir.clone());
    (core, dir)
}

#[test]
fn export_excludes_runtime_log_tables_but_keeps_config() {
    let rt = Runtime::new().unwrap();
    let (core, dir) = setup_core_with_db(|conn| {
        conn.execute(
            "INSERT INTO audit_logs (command, created_at) VALUES ('legacy-cmd', 'n')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO deploy_step_logs (id, deployLogId, stage, status, timestamp) \
             VALUES ('step-1', 'dl-1', 'build', 'ok', 'n')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO alert_history (id, message) VALUES ('ah-1', 'boom')",
            [],
        )
        .unwrap();
    });

    let data = rt.block_on(core.export_all_tables()).unwrap();
    let obj = data.as_object().unwrap();
    for excluded in [
        "deployStepLogs",
        "deployLogs",
        "deployHistory",
        "auditLogs",
        "alertHistory",
    ] {
        assert!(
            !obj.contains_key(excluded),
            "运行日志表 {} 不应进入备份（实测导入的第一步曾把 288 万行步骤日志打进 1GB JSON）",
            excluded
        );
    }
    // 配置类表仍应在备份内
    assert!(obj.contains_key("cicdConfigs"));
    assert!(obj.contains_key("deployModules"));
    assert!(obj.contains_key("todos"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn import_ignores_legacy_log_keys_and_preserves_local_logs() {
    let rt = Runtime::new().unwrap();
    let (core, dir) = setup_core_with_db(|conn| {
        conn.execute(
            "INSERT INTO audit_logs (command, created_at) VALUES ('local-audit', 'n')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO deploy_step_logs (id, deployLogId, stage, status, timestamp) \
             VALUES ('local-step', 'dl-local', 'build', 'ok', 'n')",
            [],
        )
        .unwrap();
    });

    // 旧版备份文件（仍包含日志键）
    let data = json!({
        "todos": [{
            "id": "t-after-log-skip", "text": "导入回归待办", "completed": false,
            "priority": "medium", "dueDate": "", "description": "", "tag": "",
            "createdAt": "n", "updatedAt": "n"
        }],
        "auditLogs": [{"id": 1, "command": "legacy-cmd", "created_at": "n"}],
        "deployStepLogs": [{
            "id": "old-step", "deployLogId": "dl-old", "stage": "build",
            "status": "ok", "message": "old", "timestamp": "n"
        }],
        "deployLogs": [{"id": "dl-old", "configId": "c1"}],
        "deployHistory": [{"id": "dh-old"}],
        "alertHistory": [{"id": "ah-old", "message": "old"}]
    });

    let res = rt.block_on(core.import_all_tables(data, "replace")).unwrap();
    assert!(res.2.is_empty(), "旧备份含日志键不应导致错误: {:?}", res.2);

    // 待办已导入
    let todos: i64 = core
        .db_read(|c| c.query_row("SELECT COUNT(*) FROM todos", [], |r| r.get(0)).unwrap())
        .unwrap();
    assert_eq!(todos, 1);

    // replace 模式不得清空/写入被排除的本地日志表
    let (audit_n, audit_cmd): (i64, String) = core
        .db_read(|c| {
            (
                c.query_row("SELECT COUNT(*) FROM audit_logs", [], |r| r.get(0)).unwrap(),
                c.query_row("SELECT command FROM audit_logs LIMIT 1", [], |r| r.get(0)).unwrap(),
            )
        })
        .unwrap();
    assert_eq!(audit_n, 1, "本地 audit_logs 不应被 replace 清空");
    assert_eq!(audit_cmd, "local-audit");

    let (step_n, step_id): (i64, String) = core
        .db_read(|c| {
            (
                c.query_row("SELECT COUNT(*) FROM deploy_step_logs", [], |r| r.get(0)).unwrap(),
                c.query_row("SELECT id FROM deploy_step_logs LIMIT 1", [], |r| r.get(0)).unwrap(),
            )
        })
        .unwrap();
    assert_eq!(step_n, 1, "本地 deploy_step_logs 不应被 replace 清空");
    assert_eq!(step_id, "local-step");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn import_rewrites_local_machine_paths_and_keeps_remote_paths() {
    let rt = Runtime::new().unwrap();
    let (core, dir) = setup_core_with_db(|_| {});
    let home = dirs::home_dir().expect("home dir").to_string_lossy().to_string();
    let home = home.trim_end_matches('/').to_string();

    let data = json!({
        "servers": [{
            "id": "s1", "name": "srv", "host": "1.1.1.1", "port": 22, "username": "u",
            "password": "enc:x", "sshKeyPath": "/Users/otheruser_machine/.ssh/id_ed25519",
            "createdAt": "n", "updatedAt": "n"
        }],
        "projects": [{
            "id": "p1", "name": "proj",
            "repoPath": "/Users/otheruser_machine/WebstormProjects/app",
            "repoPath2": "/home/otheruser_machine/work/app",
            "createdAt": "n", "updatedAt": "n"
        }],
        "gitRepos": [{ "id": "g1", "path": "/Users/otheruser_machine/repo" }],
        "cicdConfigs": [{
            "id": "c1", "name": "cfg",
            "localPath": "/Users/otheruser_machine/proj",
            "parentBuildPath": "/Users/otheruser_machine/proj/src",
            "nodeHome": "/Users/otheruser_machine/.nvm/v",
            "javaHome": "/usr",
            "deployPath": "/opt/app",
            "createdAt": "n", "updatedAt": "n"
        }],
        "deployModules": [{
            "id": "m1", "configId": "c1", "name": "api",
            "modulePath": "/Users/otheruser_machine/proj/src/api",
            "buildPath": "/Users/otheruser_machine/proj/src/api",
            "outputPath": "dist",
            "deployPath": "/opt/app"
        }],
        "chatMessages": [{ "id": "ch1", "filePath": "/Users/otheruser_machine/Downloads/a.png" }],
        "fileTransfers": [{ "id": "ft1", "filePath": "/Users/otheruser_machine/Downloads/b.zip" }],
        "imFiles": [{ "id": "im1", "storage_path": "/Users/otheruser_machine/.supertool/im/x.txt" }],
        "dbConnections": [{
            "id": "db1", "name": "sqlite", "type": "sqlite", "host": "", "port": 0,
            "username": "", "password": "", "path": "/Users/otheruser_machine/db.sqlite",
            "createdAt": "n", "updatedAt": "n"
        }],
        "accountingRecords": [{
            "id": "ar1", "date": "2026-01-01", "type": "expense", "category": "",
            "amount": 1.0, "createdAt": "n", "updatedAt": "n",
            "receipt_path": "/Users/otheruser_machine/.supertool/accounting-receipts/r.png"
        }],
        "nginxPresets": [{
            "id": "np1", "name": "p", "serverId": "",
            "configPath": "/home/otheruser_machine/nginx/nginx.conf",
            "description": "", "groupName": "g", "isActive": 0,
            "createdAt": "n", "updatedAt": "n"
        }],
        "logPresets": [{
            "id": "lp1", "name": "l", "logPath": "/home/otheruser_machine/logs/app.log"
        }],
        "settings": {
            "db_connections": serde_json::to_string(&json!([{
                "id": "st1", "type": "sqlite",
                "path": "/Users/otheruser_machine/.supertool/supertool.db"
            }])).unwrap(),
            "git_scan_directories": "/Users/otheruser_machine/projects\n/home/otheruser_machine/work\n/opt/keep",
            "lan_receive_path": "/Users/otheruser_machine/Downloads"
        }
    });

    let res = rt.block_on(core.import_all_tables(data, "replace")).unwrap();
    assert!(res.2.is_empty(), "不应有导入错误: {:?}", res.2);
    assert!(res.3 >= 10, "应改写多处路径，实际: {}", res.3);

    let got = |sql: &str| -> String {
        core.db_read(|c| c.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap())
            .unwrap()
    };

    assert_eq!(
        got("SELECT sshKeyPath FROM servers WHERE id='s1'"),
        format!("{}/.ssh/id_ed25519", home)
    );
    assert_eq!(
        got("SELECT repoPath FROM projects WHERE id='p1'"),
        format!("{}/WebstormProjects/app", home)
    );
    assert_eq!(
        got("SELECT repoPath2 FROM projects WHERE id='p1'"),
        format!("{}/work/app", home)
    );
    assert_eq!(
        got("SELECT path FROM git_repos WHERE id='g1'"),
        format!("{}/repo", home)
    );
    assert_eq!(
        got("SELECT localPath FROM cicd_configs WHERE id='c1'"),
        format!("{}/proj", home)
    );
    assert_eq!(
        got("SELECT parentBuildPath FROM cicd_configs WHERE id='c1'"),
        format!("{}/proj/src", home)
    );
    assert_eq!(
        got("SELECT nodeHome FROM cicd_configs WHERE id='c1'"),
        format!("{}/.nvm/v", home)
    );
    // 远端路径不变
    assert_eq!(got("SELECT deployPath FROM cicd_configs WHERE id='c1'"), "/opt/app");
    assert_eq!(got("SELECT javaHome FROM cicd_configs WHERE id='c1'"), "/usr");
    assert_eq!(
        got("SELECT modulePath FROM deploy_modules WHERE id='m1'"),
        format!("{}/proj/src/api", home)
    );
    assert_eq!(got("SELECT deployPath FROM deploy_modules WHERE id='m1'"), "/opt/app");
    assert_eq!(got("SELECT outputPath FROM deploy_modules WHERE id='m1'"), "dist");
    assert_eq!(
        got("SELECT filePath FROM chat_messages WHERE id='ch1'"),
        format!("{}/Downloads/a.png", home)
    );
    assert_eq!(
        got("SELECT filePath FROM file_transfers WHERE id='ft1'"),
        format!("{}/Downloads/b.zip", home)
    );
    assert_eq!(
        got("SELECT storage_path FROM im_files WHERE id='im1'"),
        format!("{}/.supertool/im/x.txt", home)
    );
    assert_eq!(
        got("SELECT path FROM db_connections WHERE id='db1'"),
        format!("{}/db.sqlite", home)
    );
    assert_eq!(
        got("SELECT receipt_path FROM accounting_records WHERE id='ar1'"),
        format!("{}/.supertool/accounting-receipts/r.png", home)
    );
    // 远端配置保持原样（绝不能把远端服务器路径改成目标机 home）
    assert_eq!(
        got("SELECT configPath FROM nginx_presets WHERE id='np1'"),
        "/home/otheruser_machine/nginx/nginx.conf"
    );
    assert_eq!(
        got("SELECT logPath FROM log_presets WHERE id='lp1'"),
        "/home/otheruser_machine/logs/app.log"
    );
    assert_eq!(
        got("SELECT value FROM settings WHERE key='lan_receive_path'"),
        format!("{}/Downloads", home)
    );
    assert_eq!(
        got("SELECT value FROM settings WHERE key='git_scan_directories'"),
        format!("{}/projects\n{}/work\n/opt/keep", home, home)
    );
    let db_conns: String = got("SELECT value FROM settings WHERE key='db_connections'");
    let arr: serde_json::Value = serde_json::from_str(&db_conns).unwrap();
    assert_eq!(
        arr[0]["path"].as_str().unwrap(),
        format!("{}/.supertool/supertool.db", home)
    );

    let _ = std::fs::remove_dir_all(&dir);
}
