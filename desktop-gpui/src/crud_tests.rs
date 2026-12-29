//! 第二批 A：服务器与数据库连接 CRUD 集成测试（只在隔离目录 + 本地回环临时 sshd 上做）。

#[cfg(test)]
mod tests {
    use crate::bridge::CoreBridge;
    use crate::db_conn_state::DbForm;
    use crate::server_state::{ServerForm, file_fingerprint, filter_servers};
    use std::time::{SystemTime, UNIX_EPOCH};
    use supertool_core::db::Database;
    use supertool_core::logic::CoreService;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("lite-crud-{}-{}-{}", tag, std::process::id(), n));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".no-auto-bak"), b"isolated\n").unwrap();
        dir
    }

    pub(super) fn prod_fingerprint_and_bytes() -> Option<((u64, String), Vec<u8>)> {
        let prod = dirs::home_dir()?.join(".supertool").join("supertool.db");
        if !prod.is_file() {
            return None;
        }
        Some((file_fingerprint(&prod)?, std::fs::read(&prod).ok()?))
    }

    #[tokio::test]
    async fn server_crud_and_search_on_isolated_db_production_untouched() {
        let before_prod = crate::crud_tests::tests::prod_fingerprint_and_bytes();
        let dir = temp_dir("server");
        let core = CoreService::new(Database::new(&dir.join("supertool.db")).unwrap(), dir.clone());

        let form = ServerForm {
            name: "本地测试机".into(),
            host: "127.0.0.1".into(),
            port: 22222,
            username: "fufy".into(),
            auth_type: "key".into(),
            ssh_key_path: "/tmp/gpui-m2-client_key".into(),
            description: "CRUD 测试".into(),
            ..Default::default()
        };
        assert!(form.validate().is_ok());
        let created = core.add_server(form.to_params()).await.unwrap();
        let id = created["id"].as_str().unwrap().to_string();

        let all = core.get_all_servers().await.unwrap();
        assert_eq!(all.as_array().unwrap().len(), 1);
        // get_all_servers 不返回 password
        assert!(all[0].get("password").is_none());
        let filtered = crate::server_state::filter_servers(
            &crate::server_state::parse_servers(&all).unwrap(),
            "本地",
            "",
        );
        assert_eq!(filtered.len(), 1);

        // 编辑（不改密码凭据，密码置空表示保留）
        let upd = ServerForm {
            id: id.clone(),
            name: "本地测试机-改名".into(),
            host: "127.0.0.1".into(),
            port: 22222,
            username: "fufy".into(),
            auth_type: "key".into(),
            ssh_key_path: "/tmp/gpui-m2-client_key".into(),
            description: "已编辑".into(),
            ..Default::default()
        };
        core.update_server(upd.to_params()).await.unwrap();
        let all = core.get_all_servers().await.unwrap();
        assert_eq!(all[0]["name"], "本地测试机-改名");

        // 删除
        core.delete_server(&id).await.unwrap();
        assert_eq!(core.get_all_servers().await.unwrap().as_array().unwrap().len(), 0);

        // 生产库完全不变
        let after_prod = crate::crud_tests::tests::prod_fingerprint_and_bytes();
        assert_eq!(before_prod, after_prod, "CRUD 测试绝不能修改真实生产库");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn db_connection_crud_and_sqlite_test_on_isolated_db() {
        let before_prod = crate::crud_tests::tests::prod_fingerprint_and_bytes();
        let dir = temp_dir("db");
        let core = CoreService::new(Database::new(&dir.join("supertool.db")).unwrap(), dir.clone());
        let sqlite_file = dir.join("sample.db");
        {
            let c = rusqlite::Connection::open(&sqlite_file).unwrap();
            c.execute("CREATE TABLE demo (id INTEGER PRIMARY KEY, name TEXT)", []).unwrap();
        }

        let f = DbForm {
            name: "隔离测试 SQLite".into(),
            db_type: "sqlite".into(),
            path: sqlite_file.to_string_lossy().to_string(),
            ..Default::default()
        };
        let cfg = f.to_config().unwrap();
        CoreBridge::write_db_connection(&core, &cfg, false).await.unwrap();
        assert_eq!(core.db_read(|c| c.query_row("SELECT COUNT(*) FROM db_connections", [], |r| r.get::<_, i64>(0)).unwrap()).unwrap(), 1);
        // 同步写入 settings.db_connections（原版 GUI 数据源）
        let settings_list = core.get_db_connections().await.unwrap();
        assert_eq!(settings_list.as_array().unwrap().len(), 1);
        assert_eq!(settings_list[0]["name"], "隔离测试 SQLite");

        // 测试连接（纯只读打开 SQLite）
        CoreBridge::test_db_connection(&core, &cfg.id).await.unwrap();

        // 更新名称
        let mut edit_form = f.clone();
        edit_form.id = cfg.id.clone();
        edit_form.name = "隔离测试 SQLite-改".into();
        let edit_cfg = edit_form.to_config().unwrap();
        CoreBridge::write_db_connection(&core, &edit_cfg, true).await.unwrap();

        // 删除
        CoreBridge::delete_db_connection(&core, &cfg.id).await.unwrap();
        assert_eq!(core.db_read(|c| c.query_row("SELECT COUNT(*) FROM db_connections", [], |r| r.get::<_, i64>(0)).unwrap()).unwrap(), 0);

        let after_prod = crate::crud_tests::tests::prod_fingerprint_and_bytes();
        assert_eq!(before_prod, after_prod, "数据库连接 CRUD 绝不能修改生产库");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod local_sshd_tests {
    use super::tests::*;
    use serde_json::json;
    use supertool_core::db::Database;
    use supertool_core::logic::CoreService;

    #[test]
    #[ignore = "需要本地 127.0.0.1:22222 临时 sshd；只在隔离库验证 ssh_test_connection"]
    fn test_connection_against_local_ephemeral_sshd() {
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let before = crate::crud_tests::tests::prod_fingerprint_and_bytes();
            let dir = std::env::temp_dir().join(format!("lite-sshd-conn-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let core = CoreService::new(Database::new(&dir.join("supertool.db")).unwrap(), dir.clone());
            let created = core.add_server(serde_json::json!({
                "name": "ephemeral-sshd", "host": "127.0.0.1", "port": 22222,
                "username": "fufy", "authType": "key", "sshKeyPath": "/tmp/gpui-m2-client_key"
            })).await.unwrap();
            let id = created["id"].as_str().unwrap().to_string();
            let res = core.ssh_test_connection(json!({"serverId": id})).await;
            assert!(res.is_ok(), "本地临时 sshd 测试连接应成功: {:?}", res);
            eprintln!("=== 本地回环临时 sshd ssh_test_connection 成功 ===");
            let after = crate::crud_tests::tests::prod_fingerprint_and_bytes();
            assert_eq!(before, after, "生产库不得被改动");
            let _ = std::fs::remove_dir_all(&dir);
        });
    }
}

#[cfg(test)]
mod w4_git_tests {
    use super::*;

    fn run_git(dir: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git").current_dir(dir).args(args).output().unwrap();
        assert!(out.status.success(), "git {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[tokio::test]
    async fn git_branch_create_checkout_diff_on_tmp_repo_only() {
        let dir = std::env::temp_dir().join(format!("git-w4-test-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        run_git(&dir, &["init", "-q"]);
        run_git(&dir, &["config", "user.email", "demo@example.test"]);
        run_git(&dir, &["config", "user.name", "W4 Demo"]);
        std::fs::write(dir.join("README.md"), "# W4\n").unwrap();
        std::fs::write(dir.join("app.rs"), "fn main() {}\n").unwrap();
        run_git(&dir, &["add", "-A"]);
        run_git(&dir, &["commit", "-q", "-m", "init: demo"]);
        std::fs::write(dir.join("app.rs"), "fn main() { println!(\"w4\"); }\n").unwrap();
        run_git(&dir, &["add", "-A"]);
        run_git(&dir, &["commit", "-q", "-m", "feat: 打印 w4"]);

        let before = crate::crud_tests::tests::prod_fingerprint_and_bytes();
        let commits = supertool_core::logic::git::git_log(dir.to_str().unwrap(), Some(20)).await.unwrap();
        assert_eq!(commits["commits"].as_array().unwrap().len(), 2);
        let hash = commits["commits"][0]["hash"].as_str().unwrap().to_string();
        let diff = supertool_core::logic::git::git_commit_diff(dir.to_str().unwrap(), &hash).await.unwrap();
        let parsed = crate::w4_state::parse_unified_diff(diff["diff"].as_str().unwrap());
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].path, "app.rs");
        assert!(parsed[0].added > 0 && parsed[0].removed > 0);

        supertool_core::logic::git::git_create_branch(dir.to_str().unwrap(), "feature-w4", None).await.unwrap();
        let branches = supertool_core::logic::git::git_branches(dir.to_str().unwrap()).await.unwrap();
        let names: Vec<String> = branches["branches"].as_array().unwrap().iter()
            .map(|b| if let Some(s) = b.as_str() { s.to_string() } else { b["name"].as_str().unwrap_or("").to_string() }).collect();
        assert!(names.iter().any(|n| n == "feature-w4"));

        supertool_core::logic::git::git_checkout(dir.to_str().unwrap(), "feature-w4").await.unwrap();
        let cur = supertool_core::logic::git::git_current_branch(dir.to_str().unwrap()).await.unwrap();
        assert!(cur.to_string().contains("feature-w4"));

        std::fs::write(dir.join("untracked.tmp"), "dirty\n").unwrap();
        let st = supertool_core::logic::git::git_status(dir.to_str().unwrap()).await.unwrap();
        let summary = crate::w4_state::GitStatusSummary::from_value(&st);
        assert_eq!(summary.untracked, 1);
        assert!(crate::w4_state::has_local_changes(&summary));

        assert_eq!(crate::crud_tests::tests::prod_fingerprint_and_bytes(), before, "Git 测试绝不改动生产库");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod w5_backup_tests {
    use super::*;

    #[test]
    fn backup_paths_guard_progress_and_production_untouched() {
        let before = crate::crud_tests::tests::prod_fingerprint_and_bytes();
        let root = std::env::temp_dir().join(format!("backup-w5-test-{}", uuid::Uuid::new_v4().simple()));
        let src = root.join("src"); let out = root.join("out");
        std::fs::create_dir_all(&src).unwrap(); std::fs::create_dir_all(&out).unwrap();
        std::fs::write(src.join("demo.txt"), "w5 isolated backup payload").unwrap();
        let src_s = src.to_string_lossy().to_string();
        let out_s = out.to_string_lossy().to_string();
        assert!(crate::w5_state::validate_backup_paths(&src_s, &out_s, None).is_ok());
        let home = dirs::home_dir().unwrap_or_default().to_string_lossy().to_string();
        assert!(crate::w5_state::validate_backup_paths(&src_s, &format!("{}/.supertool/supertool.db", home), None).is_err());

        let mut st = crate::w5_state::ProgressState::default();
        crate::w5_state::apply_backup_progress(&mut st, 40, "copy");
        assert!(st.running);
        crate::w5_state::apply_backup_progress(&mut st, 100, "done");
        assert!(st.done && !st.running);

        let dest = out.join("demo.bak");
        let bytes = std::fs::read(src.join("demo.txt")).unwrap();
        std::fs::write(&dest, &bytes).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), bytes);
        assert_eq!(crate::crud_tests::tests::prod_fingerprint_and_bytes(), before, "备份测试绝不改动生产库");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod w6_security_tests {
    use super::*;

    #[test]
    fn rfc6238_test_secret_only_and_production_db_untouched() {
        let before = crate::crud_tests::tests::prod_fingerprint_and_bytes();
        let secret = crate::w6_state::RFC_TEST_SECRET;
        assert_eq!(secret, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        assert!(crate::w6_state::validate_base32_secret(secret).is_ok());
        assert_eq!(supertool_core::logic::mfa::totp_at_step(secret, 8, "SHA1", 1).unwrap(), "94287082");
        assert_eq!(crate::crud_tests::tests::prod_fingerprint_and_bytes(), before, "MFA 测试绝不读取/改动生产库");
    }
}

#[cfg(test)]
mod phase4_integration_tests {
    use super::tests::prod_fingerprint_and_bytes;
    use crate::db_sql::{WriteRisk, check_read_only_sql, classify_write_sql};
    use crate::server_state::{ServerGroupRow, build_group_tree, parse_server_groups, validate_group_parent};
    use crate::w7_state::{
        canonical_delete_target, deletion_list_text, load_clean_dirs, save_clean_dirs,
        validate_custom_clean_dir, validate_scan_path,
    };
    use serde_json::json;
    use std::time::{SystemTime, UNIX_EPOCH};
    use supertool_core::commands_database;
    use supertool_core::db::Database;
    use supertool_core::db_pool::DbConnectionConfig;
    use supertool_core::logic::CoreService;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("lite-p4-{}-{}-{}", tag, std::process::id(), n));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".no-auto-bak"), b"isolated\n").unwrap();
        dir
    }

    #[tokio::test]
    async fn recurrence_core_generates_next_instance_and_respects_end_date() {
        let before = prod_fingerprint_and_bytes();
        let dir = temp_dir("repeat");
        let core = CoreService::new(Database::new(&dir.join("supertool.db")).unwrap(), dir.clone());

        let created = core.add_todo(json!({
            "text": "每日巡检", "priority": "medium", "dueDate": "2026-12-29",
            "repeatType": "daily", "repeatInterval": 2, "repeatEndDate": "2027-01-05"
        })).await.unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        let list = core.get_all_todos().await.unwrap();
        assert_eq!(list[0]["repeatType"], "daily");
        assert_eq!(list[0]["repeatInterval"], 2);

        let next = core.create_repeat_instance(&id).await.unwrap();
        assert_eq!(next["dueDate"], "2026-12-31");
        assert_eq!(next["parentTodoId"], id);
        let list = core.get_all_todos().await.unwrap();
        assert_eq!(list.as_array().unwrap().len(), 2, "完成时自动生成下一期实例");

        let next2 = core.create_repeat_instance(next["id"].as_str().unwrap()).await.unwrap();
        assert_eq!(next2["dueDate"], "2027-01-02");
        let next3 = core.create_repeat_instance(next2["id"].as_str().unwrap()).await.unwrap();
        assert_eq!(next3["dueDate"], "2027-01-04");
        let stopped = core.create_repeat_instance(next3["id"].as_str().unwrap()).await.unwrap();
        assert!(stopped.get("stopped").is_some(), "超过 repeatEndDate 停止生成");
        assert_eq!(core.get_all_todos().await.unwrap().as_array().unwrap().len(), 4);

        assert_eq!(prod_fingerprint_and_bytes(), before, "循环待办测试不触碰生产库");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn server_group_parent_hierarchy_crud_on_isolated_db() {
        let before = prod_fingerprint_and_bytes();
        let dir = temp_dir("groups");
        let core = CoreService::new(Database::new(&dir.join("supertool.db")).unwrap(), dir.clone());
        let now = chrono::Utc::now().to_rfc3339();
        core.add_server_group(json!({"id":"prod","name":"生产","description":"","parentId":null,"color":"#5fc8f5","createdAt":now,"updatedAt":now})).await.unwrap();
        core.add_server_group(json!({"id":"east","name":"华东","description":"","parentId":"prod","color":"#5fc8f5","createdAt":now,"updatedAt":now})).await.unwrap();
        core.add_server_group(json!({"id":"pay","name":"支付","description":"","parentId":"east","color":"#5fc8f5","createdAt":now,"updatedAt":now})).await.unwrap();
        let raw = core.get_all_server_groups().await.unwrap();
        let groups = parse_server_groups(&raw);
        assert_eq!(groups.len(), 3);
        let tree = build_group_tree(&groups);
        assert_eq!(tree.iter().map(|(g, d)| (g.id.as_str(), *d)).collect::<Vec<_>>(), vec![("prod", 0), ("east", 1), ("pay", 2)]);
        assert!(validate_group_parent(&groups, "prod", Some("pay")).is_err());
        core.update_server_group("pay", json!({"name":"支付","description":"","parentId":null,"color":"#5fc8f5"})).await.unwrap();
        assert_eq!(parse_server_groups(&core.get_all_server_groups().await.unwrap())[2].parent_id, None);
        core.delete_server_group("prod").await.unwrap();
        assert_eq!(parse_server_groups(&core.get_all_server_groups().await.unwrap()).len(), 1, "删除根分组递归清理子分组");
        assert_eq!(prod_fingerprint_and_bytes(), before, "分组测试不触碰生产库");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn sqlite_write_unlock_real_execution_on_temp_instance() {
        let before = prod_fingerprint_and_bytes();
        let dir = temp_dir("sqlwrite");
        let db_file = dir.join("lite_rw_demo.sqlite");
        std::fs::write(&db_file, b"").unwrap();
        let cfg = DbConnectionConfig {
            id: "p4-sqlite".into(), name: "临时 SQLite".into(), db_type: "sqlite".into(),
            host: String::new(), port: 0, username: String::new(), password: None,
            db_name: None, db_index: None, path: Some(db_file.to_string_lossy().to_string()),
        };
        commands_database::db_connect(cfg.clone()).await.unwrap();
        // 默认只读检查：写语句必须拦截
        assert!(check_read_only_sql("INSERT INTO notes VALUES (1, 'hello')").is_err());
        assert_eq!(classify_write_sql("INSERT INTO notes VALUES (1, 'hello')").unwrap(), WriteRisk::Normal);
        assert_eq!(classify_write_sql("DELETE FROM notes WHERE id = 1").unwrap(), WriteRisk::Normal);
        assert_eq!(classify_write_sql("UPDATE notes SET body = 'x'").unwrap(), WriteRisk::HighRisk);
        assert!(classify_write_sql("SELECT 1; INSERT INTO notes VALUES (2, 'bad')").is_err());

        commands_database::db_execute_write(cfg.id.clone(), "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT)".into()).await.unwrap();
        commands_database::db_execute_write(cfg.id.clone(), "INSERT INTO notes (id, body) VALUES (1, 'hello')".into()).await.unwrap();
        let rows = commands_database::db_query(cfg.id.clone(), "SELECT id, body FROM notes".into()).await.unwrap();
        assert_eq!(rows["rows"][0]["body"], "hello");
        commands_database::db_execute_write(cfg.id.clone(), "UPDATE notes SET body = 'world' WHERE id = 1".into()).await.unwrap();
        let rows = commands_database::db_query(cfg.id.clone(), "SELECT body FROM notes".into()).await.unwrap();
        assert_eq!(rows["rows"][0]["body"], "world");
        commands_database::db_disconnect(cfg.id.clone()).await.unwrap();
        drop(cfg);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(prod_fingerprint_and_bytes(), before, "SQLite 写联测不触碰生产库");
    }

    #[test]
    fn disk_cleaner_whitelist_and_delete_only_in_tmp_dir() {
        let before = prod_fingerprint_and_bytes();
        let dir = temp_dir("disk");
        let scan_root = dir.join("scan");
        std::fs::create_dir_all(&scan_root).unwrap();
        let target = scan_root.join("old.log");
        std::fs::write(&target, b"delete me").unwrap();
        let root_s = scan_root.to_string_lossy().to_string();
        let target_s = target.to_string_lossy().to_string();
        assert_eq!(validate_scan_path(&root_s, &[]).unwrap(), root_s);
        assert!(canonical_delete_target(&root_s, &target_s, &[]).is_ok());
        let item = crate::w7_state::CleanItem {
            path: target_s.clone(), name: "old.log".into(), size: 9, files: 1,
            risk: crate::w7_state::RiskLevel::Safe, checked: true,
        };
        assert!(deletion_list_text(&[item]).contains(&target_s));
        save_clean_dirs(&dir, &["/mnt/lite-clean-demo".into()]).unwrap();
        assert_eq!(load_clean_dirs(&dir), vec!["/mnt/lite-clean-demo"]);
        let home = dirs::home_dir().unwrap();
        assert!(validate_custom_clean_dir(&home.join(".ssh").to_string_lossy()).is_err());
        assert!(validate_custom_clean_dir("/var/lib").is_err());
        std::fs::remove_file(&target).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(prod_fingerprint_and_bytes(), before, "磁盘清理测试不触碰生产库");
    }
}
