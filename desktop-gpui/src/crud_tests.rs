//! 第二批 A：服务器与数据库连接 CRUD 集成测试（只在隔离目录 + 本地回环临时 sshd 上做）。

#[cfg(test)]
mod tests {
    use crate::bridge::CoreBridge;
    use crate::db_conn_state::DbForm;
    use crate::server_state::{ServerForm, file_fingerprint, filter_servers};
    use std::time::{SystemTime, UNIX_EPOCH};
    use supertool_core::db::Database;
    use supertool_core::logic::CoreService;

    pub(super) fn temp_dir(tag: &str) -> std::path::PathBuf {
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
    async fn server_form_persists_tags_requires_approval_and_group_on_isolated_db() {
        let before_prod = crate::crud_tests::tests::prod_fingerprint_and_bytes();
        let dir = temp_dir("server_fields");
        let core = CoreService::new(Database::new(&dir.join("supertool.db")).unwrap(), dir.clone());
        let now = chrono::Utc::now().to_rfc3339();
        core.add_server_group(serde_json::json!({
            "id": "g-prod", "name": "生产", "description": "prod", "parentId": null,
            "color": "#5fc8f5", "createdAt": now, "updatedAt": now
        })).await.unwrap();
        let form = ServerForm {
            name: "带标签服务器".into(),
            host: "127.0.0.1".into(),
            port: 2222,
            username: "root".into(),
            auth_type: "password".into(),
            password: "secret".into(),
            group_id: "g-prod".into(),
            tags: vec!["生产".into(), "Web".into()],
            description: "审批机".into(),
            requires_approval: true,
            ..Default::default()
        };
        let created = core.add_server(form.to_params()).await.unwrap();
        let id = created["id"].as_str().unwrap().to_string();
        let raw = core.get_all_servers().await.unwrap();
        assert_eq!(raw[0]["tags"], serde_json::json!(["生产", "Web"]));
        assert_eq!(raw[0]["requiresApproval"], true);
        assert_eq!(raw[0]["groupId"], "g-prod");
        assert_eq!(raw[0]["description"], "审批机");
        assert!(raw[0].get("password").is_none(), "列表不返回密码");
        let parsed = crate::server_state::parse_servers(&raw).unwrap();
        assert_eq!(parsed[0].tags, vec!["生产", "Web"]);
        assert!(parsed[0].requires_approval);
        assert_eq!(parsed[0].group_id, "g-prod");

        // 编辑：password 留空保留旧密码；requiresApproval 改 false；tags 更新；清空分组 → NULL
        let upd = ServerForm {
            id: id.clone(),
            name: "带标签服务器-改".into(),
            host: "127.0.0.1".into(),
            port: 2222,
            username: "root".into(),
            auth_type: "password".into(),
            password: String::new(),
            group_id: String::new(),
            tags: vec!["测试".into()],
            description: "已编辑".into(),
            requires_approval: false,
            ..Default::default()
        };
        core.update_server(upd.to_params()).await.unwrap();
        let raw = core.get_all_servers().await.unwrap();
        assert_eq!(raw[0]["name"], "带标签服务器-改");
        assert_eq!(raw[0]["requiresApproval"], false);
        assert_eq!(raw[0]["tags"], serde_json::json!(["测试"]));
        assert!(raw[0]["groupId"].is_null(), "清空分组应落 NULL");
        let detail = core.get_server_by_id(&id).await.unwrap();
        assert_eq!(detail["hasPassword"], true, "编辑留空密码保留原密码");

        core.delete_server(&id).await.unwrap();
        assert_eq!(core.get_all_servers().await.unwrap().as_array().unwrap().len(), 0);
        assert_eq!(crate::crud_tests::tests::prod_fingerprint_and_bytes(), before_prod, "服务器字段测试绝不触碰生产库");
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
        assert_eq!(groups[0].color, "#5fc8f5");
        assert_eq!(groups[0].description, "");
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

#[cfg(test)]
mod cicd_full_save_tests {
    use super::tests::prod_fingerprint_and_bytes;
    use serde_json::{Value, json};
    use std::time::{SystemTime, UNIX_EPOCH};
    use supertool_core::db::Database;
    use supertool_core::logic::CoreService;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("lite-p6-cicd-{}-{}-{}", tag, std::process::id(), n));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".no-auto-bak"), b"isolated\n").unwrap();
        dir
    }

    #[tokio::test]
    async fn save_cicd_config_full_preserves_every_wizard_field_on_isolated_db() {
        let before = prod_fingerprint_and_bytes();
        let dir = temp_dir("fullsave");
        let core = CoreService::new(Database::new(&dir.join("supertool.db")).unwrap(), dir.clone());
        let payload = json!({
            "id": "cicd_p6_test",
            "name": "商城后端",
            "requiresApproval": false,
            "parentBuildMode": false,
            "parentBuildPath": "",
            "libSeparate": false,
            "healthCheckTimeout": 30,
            "buildMode": "maven",
            "mavenProfile": "",
            "createdAt": "",
            "updatedAt": "",
            "groupName": "生产",
            "gitRepoId": "repo-p6",
            "repoUrl": "/tmp/mall",
            "localPath": "SRC/mall",
            "deployBranch": "release-dev",
            "buildTool": "maven",
            "buildCommand": "mvn clean package -T 1",
            "buildMode": "maven-multi",
            "parentBuildMode": true,
            "parentBuildPath": "SRC/mall",
            "outputPath": "mall-server/target",
            "libSeparate": true,
            "libFilterRules": "*.jar",
            "deployPath": "/opt/app",
            "servers": [{"serverId":"s1","label":"支付网关-01","deployDir":""},{"serverId":"s2","label":"应用服务-02","deployDir":""}],
            "healthCheckUrl": "http://127.0.0.1/health",
            "healthCheckTimeout": 45,
            "incrementalUpload": true,
            "restartScript": "systemctl restart mall",
            "environments": "[{\"name\":\"prod\",\"deployPath\":\"/opt/app\",\"envVars\":{\"PROFILE\":\"prod\"}}]",
            "modules": [{"moduleName":"seller-api","modulePath":"SRC/mall/seller-api","buildPath":"SRC/mall/seller-api","outputPath":"target","buildCommand":"mvn -pl seller-api package","buildTool":"maven","artifactType":"jar-plus-lib","artifactName":"seller-api.jar","libFilterRules":"*.jar","deployPath":"/opt/app","enabled":true}],
        });
        let modules_backup = payload["modules"].clone();
        core.save_cicd_config_exact(payload).unwrap();
        let list = core.get_all_cicd_configs().unwrap();
        let arr = list.data.unwrap();
        let c = arr.iter().find(|x| x.id == "cicd_p6_test").expect("配置必须写入隔离库");
        assert_eq!(c.name, "商城后端");
        assert_eq!(c.group_name, "生产");
        assert_eq!(c.git_repo_id.as_deref(), Some("repo-p6"));
        assert_eq!(c.local_path.as_deref(), Some("SRC/mall"));
        assert_eq!(c.deploy_branch, "release-dev");
        assert_eq!(c.build_tool.as_deref(), Some("maven"));
        assert_eq!(c.build_command.as_deref(), Some("mvn clean package -T 1"));
        assert_eq!(c.build_mode, "maven-multi");
        assert!(c.parent_build_mode);
        assert_eq!(c.parent_build_path, "SRC/mall");
        assert_eq!(c.output_path.as_deref(), Some("mall-server/target"));
        assert!(c.lib_separate);
        assert_eq!(c.lib_filter_rules.as_deref(), Some("*.jar"));
        assert_eq!(c.deploy_path, "/opt/app");
        assert!(c.servers.as_deref().unwrap().contains("\"serverId\":\"s1\""));
        let mods = core.db_read(|conn| {
            let mut st = conn.prepare("SELECT moduleName, modulePath, outputPath, buildCommand, artifactType, libFilterRules FROM deploy_modules WHERE configId = 'cicd_p6_test'")
                .map_err(|e| e.to_string())?;
            let rows = st.query_map([], |r| Ok((
                r.get::<_, String>(0)?, r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                r.get::<_, Option<String>>(5)?.unwrap_or_default(),
            ))).map_err(|e| e.to_string())?;
            Ok::<Vec<(String, String, String, String, String, String)>, String>(rows.filter_map(|r| r.ok()).collect())
        }).unwrap().unwrap();
        assert_eq!(mods.len(), 1, "deploy_modules 必须真实落库");
        assert_eq!(mods[0].0, "seller-api");
        assert_eq!(mods[0].1, "SRC/mall/seller-api");
        assert_eq!(mods[0].3, "mvn -pl seller-api package");
        assert_eq!(mods[0].4, "jar-plus-lib");
        assert_eq!(mods[0].5, "*.jar");
        assert_eq!(prod_fingerprint_and_bytes(), before, "CI/CD 集成测试不触碰生产库");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod cicd_group_move_tests {
    use super::tests::prod_fingerprint_and_bytes;
    use serde_json::{Value, json};
    use std::time::{SystemTime, UNIX_EPOCH};
    use supertool_core::db::Database;
    use supertool_core::logic::CoreService;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let n = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("lite-p8-gm-{}-{}-{}", tag, std::process::id(), n));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".no-auto-bak"), b"isolated\n").unwrap();
        dir
    }

    #[tokio::test]
    async fn moving_config_group_preserves_all_other_columns_and_modules() {
        let before = prod_fingerprint_and_bytes();
        let dir = temp_dir("groupmove");
        let core = CoreService::new(Database::new(&dir.join("supertool.db")).unwrap(), dir.clone());
        let payload = json!({
            "id": "cicd_gm", "name": "配置A", "groupName": "测试环境",
            "gitRepoId": "repo-mall", "localPath": "/tmp/mall", "deployBranch": "release-dev",
            "buildTool": "maven", "buildCommand": "mvn package", "buildMode": "local",
            "parentBuildMode": true, "parentBuildPath": "SRC/mall", "outputPath": "target",
            "servers": [{"serverId":"s1","label":"网关","deployDir":""}],
            "healthCheckUrl": "http://127.0.0.1/health", "healthCheckTimeout": 45,
            "healthCheckRetries": 2, "restartScript": "./restart.sh",
            "deployPath": "/opt/app",
            "libSeparate": true, "libFilterRules": "*.jar", "mavenProfile": "",
            "requiresApproval": false, "createdAt": "", "updatedAt": "",
            "modules": [{"moduleName":"seller-api","modulePath":"SRC/mall/seller-api","buildPath":"SRC/mall/seller-api","outputPath":"target","buildCommand":"mvn -pl seller-api package","buildTool":"maven","artifactType":"jar-plus-lib","artifactName":"seller-api.jar","libFilterRules":"*.jar","deployPath":"seller-api","enabled":true}],
        });
        let modules_backup = payload["modules"].clone();
        core.save_cicd_config_exact(payload).unwrap();
        let read_all = |core: &CoreService| -> serde_json::Map<String, Value> {
            let cols: Vec<String> = core.db_read(|conn| {
                let mut st = conn.prepare("PRAGMA table_info(cicd_configs)").map_err(|e| e.to_string())?;
                let rows = st.query_map([], |r| r.get::<_, String>(1)).map_err(|e| e.to_string())?;
                Ok::<Vec<String>, String>(rows.filter_map(|r| r.ok()).collect())
            }).unwrap().unwrap();
            let select = format!("SELECT {} FROM cicd_configs WHERE id = 'cicd_gm'", cols.join(","));
            core.db_read(|conn| conn.query_row(&select, [], |r| {
                let mut m = serde_json::Map::new();
                for (i, col) in cols.iter().enumerate() {
                    m.insert(col.clone(), match r.get::<_, rusqlite::types::Value>(i)? {
                        rusqlite::types::Value::Null => Value::Null,
                        rusqlite::types::Value::Integer(n) => {
                            if matches!(col.as_str(), "libSeparate" | "parentBuildMode" | "requiresApproval" | "incrementalUpload" | "enabled") {
                                json!(n != 0)
                            } else { json!(n) }
                        },
                        rusqlite::types::Value::Real(f) => json!(f),
                        rusqlite::types::Value::Text(t) => Value::String(t),
                        rusqlite::types::Value::Blob(b) => Value::String(String::from_utf8_lossy(&b).to_string()),
                    });
                }
                Ok(m)
            })).unwrap().unwrap()
        };
        let row = read_all(&core);
        let mut moved = row.clone();
        moved.insert("groupName".into(), json!("未分组"));
        moved.insert("modules".into(), modules_backup);
        core.save_cicd_config_exact(serde_json::Value::Object(moved)).unwrap();
        let after = read_all(&core);
        for (k, v) in &row {
            if k == "groupName" || k == "updatedAt" { continue; }
            assert_eq!(after.get(k), Some(v), "字段 {} 在移动分组时必须原样保留", k);
        }
        assert_eq!(after["groupName"], "未分组");
        let mods = core.db_read(|conn| conn.query_row("SELECT COUNT(*) FROM deploy_modules WHERE configId = 'cicd_gm'", [], |r| r.get::<_, i64>(0))).unwrap().unwrap();
        assert_eq!(mods, 1, "移动分组不得删除模块行");
        assert_eq!(prod_fingerprint_and_bytes(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }
}


#[cfg(test)]
mod accounting_tests {
    use super::tests::temp_dir;
    use serde_json::{Value, json};
    use supertool_core::db::Database;
    use supertool_core::logic::CoreService;

    fn mk_core(tag: &str) -> (CoreService, std::path::PathBuf) {
        let dir = temp_dir(tag);
        let core = CoreService::new(Database::new(&dir.join("supertool.db")).unwrap(), dir.clone());
        (core, dir)
    }

    #[tokio::test]
    async fn accounting_full_crud_approval_filter_stats_budget_template_on_isolated_db() {
        let before_prod = crate::crud_tests::tests::prod_fingerprint_and_bytes();
        let (core, dir) = mk_core("accounting");

        let today = chrono::Local::now().date_naive();
        let (month_start, month_end) = crate::w6_state::accounting_period_range("month", "", "", today);
        let (prev_start, _prev_end) = crate::w6_state::accounting_previous_range("month", today).unwrap();
        let today_str = today.format("%Y-%m-%d").to_string();
        let prev_date = prev_start.clone();

        // ---- 分类：增 / 查 / 删 ----
        core.add_accounting_category(json!({"name": "云服务", "type": "expense", "icon": "☁", "sortOrder": 1})).await.unwrap();
        core.add_accounting_category(json!({"name": "顾问收入", "type": "income", "icon": "💼", "sortOrder": 2})).await.unwrap();
        let cats_val = core.get_accounting_categories().await.unwrap();
        let cats = crate::w6_state::parse_accounting_categories(&cats_val);
        assert_eq!(cats.len(), 2);
        assert_eq!(cats.iter().filter(|c| c.kind == "expense").count(), 1);
        let cloud_cat_id = cats.iter().find(|c| c.name == "云服务").unwrap().id.clone();

        // 附件落盘（与 Tauri upload_accounting_receipt 同语义）
        let src_img = dir.join("receipt.png");
        std::fs::write(&src_img, b"fake-png-content").unwrap();
        let stored = crate::w6_state::store_attachment(&dir, &src_img, "receipt.png").unwrap();
        assert!(stored.path.contains("accounting-receipts"));
        assert!(std::path::Path::new(&stored.path).is_file());
        assert_eq!(stored.file_type, "image");

        // ---- 新增凭证（完整字段 + 数值金额） ----
        let add = core.add_accounting_record(json!({
            "date": today_str,
            "type": "expense",
            "category": "差旅费",
            "amount": 128.5_f64,
            "description": "机票",
            "status": "pending",
            "voucher_number": "PZ-2026-001",
            "entity": "总部",
            "project": "P1",
            "supplier": "携程",
            "invoice_number": "INV-2026-001",
            "tax_amount": 7.71_f64,
            "payment_method": "支付宝",
            "approver": "王经理",
            "attachments_json": serde_json::to_string(&vec![stored.to_value()]).unwrap(),
        })).await.unwrap();
        let rec_a = add["id"].as_str().unwrap().to_string();
        assert!(!rec_a.is_empty());

        // 新增收入、被驳回支出、上月已报销支出
        let rec_b = core.add_accounting_record(json!({
            "date": today_str, "type": "income", "category": "客户回款", "amount": 1000.0_f64,
            "description": "回款-客户A", "status": "approved", "payment_method": "银行转账",
            "supplier": "客户A", "entity": "总部", "project": "P1",
        })).await.unwrap()["id"].as_str().unwrap().to_string();
        let rec_c = core.add_accounting_record(json!({
            "date": today_str, "type": "expense", "category": "办公采购", "amount": 50.0_f64,
            "description": "文具", "status": "rejected", "payment_method": "现金",
        })).await.unwrap()["id"].as_str().unwrap().to_string();
        let rec_d = core.add_accounting_record(json!({
            "date": prev_date, "type": "expense", "category": "差旅费", "amount": 200.0_f64,
            "description": "上月差旅", "status": "reimbursed", "payment_method": "信用卡",
        })).await.unwrap()["id"].as_str().unwrap().to_string();

        // ---- 筛选（后端 SQLite 查询） ----
        let filtered = core.get_accounting_records(json!({
            "startDate": month_start, "endDate": month_end,
            "type": "expense", "category": "差旅费", "status": "pending",
            "payment_method": "支付宝", "entity": "总部", "project": "P1", "search": "机票",
            "page": 1, "pageSize": 50,
        })).await.unwrap();
        assert_eq!(filtered["total"].as_i64(), Some(1), "组合筛选应只命中待审批差旅机票");
        let row_a = &filtered["records"][0];
        assert_eq!(row_a["id"], rec_a);
        assert_eq!(row_a["type"], "expense");
        assert_eq!(row_a["category"], "差旅费");
        assert_eq!(row_a["amount"].as_f64(), Some(128.5));
        assert_eq!(row_a["status"], "pending");
        assert_eq!(row_a["voucher_number"], "PZ-2026-001");
        assert_eq!(row_a["entity"], "总部");
        assert_eq!(row_a["project"], "P1");
        assert_eq!(row_a["supplier"], "携程");
        assert_eq!(row_a["invoice_number"], "INV-2026-001");
        assert_eq!(row_a["tax_amount"].as_f64(), Some(7.71));
        assert_eq!(row_a["payment_method"], "支付宝");
        assert_eq!(row_a["approver"], "王经理");
        assert_eq!(row_a["attachments_json"].as_array().unwrap().len(), 1);
        assert_eq!(row_a["attachments_json"][0]["name"], "receipt.png");
        assert_eq!(row_a["attachments_json"][0]["type"], "image");

        // 状态 / 付款方式 / 类型 筛选分别命中不同记录
        assert_eq!(core.get_accounting_records(json!({"startDate": month_start, "endDate": month_end, "status": "approved"})).await.unwrap()["total"], 1);
        assert_eq!(core.get_accounting_records(json!({"startDate": month_start, "endDate": month_end, "payment_method": "微信"})).await.unwrap()["total"], 0);
        assert_eq!(core.get_accounting_records(json!({"startDate": month_start, "endDate": month_end, "type": "income"})).await.unwrap()["total"], 1);
        assert_eq!(core.get_accounting_records(json!({"startDate": month_start, "endDate": month_end, "status": "rejected"})).await.unwrap()["records"][0]["id"], rec_c);

        // ---- 统计（KPI：总收入/总支出/结余/待审批/已报销/分类） ----
        let cur_stats = core.get_accounting_stats(json!({"startDate": month_start, "endDate": month_end})).await.unwrap();
        assert_eq!(cur_stats["totalIncome"].as_f64(), Some(1000.0));
        assert_eq!(cur_stats["totalExpense"].as_f64(), Some(178.5));
        assert_eq!(cur_stats["balance"].as_f64(), Some(821.5));
        assert_eq!(cur_stats["pendingAmount"].as_f64(), Some(128.5));
        assert_eq!(cur_stats["reimbursedAmount"].as_f64(), Some(0.0));
        let by_cat = cur_stats["byCategory"].as_array().unwrap();
        assert_eq!(by_cat[0]["category"], "差旅费");
        assert_eq!(by_cat[0]["amount"].as_f64(), Some(128.5));
        let prev_stats = core.get_accounting_stats(json!({"startDate": prev_start, "endDate": prev_start})).await.unwrap();
        assert_eq!(prev_stats["totalExpense"].as_f64(), Some(200.0));
        let parsed = crate::w6_state::parse_accounting_stats(&cur_stats, Some(&prev_stats), &month_start, &month_end);
        assert_eq!(parsed.balance, 821.5);
        assert!(parsed.daily_avg > 0.0);
        assert_eq!(parsed.income_mom, 999);
        let parsed_prev = crate::w6_state::parse_accounting_stats(&prev_stats, None, &prev_start, &prev_start);
        assert_eq!(parsed_prev.reimbursed_amount, 200.0);

        // ---- 编辑：全字段更新（尤其 tax_amount 必须落库） ----
        core.update_accounting_record(&rec_a, json!({
            "date": today_str,
            "type": "expense",
            "category": "差旅费",
            "amount": 150.25_f64,
            "description": "改签机票",
            "status": "pending",
            "supplier": "携程商旅",
            "entity": "上海分公司",
            "project": "P2",
            "invoice_number": "INV-2026-009",
            "tax_amount": 8.35_f64,
            "payment_method": "信用卡",
            "approver": "李总",
            "attachments_json": serde_json::to_string(&vec![stored.to_value(), json!({"path":"/tmp/b.pdf","name":"b.pdf","type":"pdf","size":9})]).unwrap(),
        })).await.unwrap();
        let after_edit = core.get_accounting_records(json!({"startDate": month_start, "endDate": month_end, "search": "改签机票"})).await.unwrap();
        assert_eq!(after_edit["total"].as_i64(), Some(1));
        let e = &after_edit["records"][0];
        assert_eq!(e["amount"].as_f64(), Some(150.25));
        assert_eq!(e["description"], "改签机票");
        assert_eq!(e["supplier"], "携程商旅");
        assert_eq!(e["entity"], "上海分公司");
        assert_eq!(e["project"], "P2");
        assert_eq!(e["invoice_number"], "INV-2026-009");
        assert_eq!(e["tax_amount"].as_f64(), Some(8.35), "编辑税额必须持久化（core update 字段清单）");
        assert_eq!(e["payment_method"], "信用卡");
        assert_eq!(e["approver"], "李总");
        assert_eq!(e["attachments_json"].as_array().unwrap().len(), 2);
        assert_eq!(e["attachments_json"][1]["type"], "pdf");

        // ---- 审批状态流转：pending → rejected → approved → reimbursed ----
        core.update_accounting_record(&rec_a, json!({"status": "rejected"})).await.unwrap();
        assert_eq!(core.get_accounting_records(json!({"startDate": month_start, "endDate": month_end, "status": "rejected"})).await.unwrap()["total"], 2);
        core.update_accounting_record(&rec_a, json!({"status": "approved"})).await.unwrap();
        let approved_row = core.get_accounting_records(json!({"startDate": month_start, "endDate": month_end, "status": "approved"})).await.unwrap();
        assert!(approved_row["records"].as_array().unwrap().iter().any(|r| r["id"] == rec_a));
        core.update_accounting_record(&rec_a, json!({"status": "reimbursed"})).await.unwrap();
        let reimbursed_stat = core.get_accounting_stats(json!({"startDate": month_start, "endDate": month_end})).await.unwrap();
        assert_eq!(reimbursed_stat["reimbursedAmount"].as_f64(), Some(150.25));
        assert_eq!(reimbursed_stat["pendingAmount"].as_f64(), Some(0.0));
        assert_eq!(reimbursed_stat["totalExpense"].as_f64(), Some(200.25));

        // ---- 删除 ----
        core.delete_accounting_record(&rec_c).await.unwrap();
        assert_eq!(core.get_accounting_records(json!({"startDate": month_start, "endDate": month_end})).await.unwrap()["total"].as_i64(), Some(2));

        // ---- 趋势（12 个月合并） ----
        let trend_raw = core.get_accounting_trend(12).await.unwrap();
        let trend = crate::w6_state::parse_accounting_trend(&trend_raw);
        assert_eq!(trend.len(), 2, "本月与上月两条年份-月份");
        assert!(trend.iter().any(|p| p.month == month_start[..7] && (p.income > 0.0 || p.expense > 0.0)));
        assert!(trend.iter().any(|p| p.month == prev_date[..7] && p.expense == 200.0));

        // ---- 预算 + 预警 ----
        core.add_budget(json!({"category": "差旅费", "amount": 100.0_f64, "period": "monthly"})).await.unwrap();
        let budgets = crate::w6_state::parse_budgets(&core.get_budgets().await.unwrap());
        assert_eq!(budgets.len(), 1);
        assert_eq!(budgets[0].category, "差旅费");
        assert_eq!(budgets[0].amount, 100.0);
        let alerts = crate::w6_state::parse_budget_alerts(&core.check_budget_alerts().await.unwrap());
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].category, "差旅费");
        assert_eq!(alerts[0].spent, 150.25);
        assert!(alerts[0].over, "150.25 > 100 应预警超支");
        core.delete_budget(&budgets[0].id).await.unwrap();
        assert!(crate::w6_state::parse_budgets(&core.get_budgets().await.unwrap()).is_empty());

        // ---- 快捷模板：增 / 改 / 用 / 删 ----
        let tpl_added = core.add_template(json!({
            "name": "月租服务器", "type": "expense", "category": "服务器费用", "amount": 300.0_f64,
            "description": "月租", "entity": "总部", "project": "运维", "supplier": "云厂商",
            "payment_method": "银行转账", "tax_rate": 6.0_f64,
        })).await.unwrap();
        let tpl_id = tpl_added["id"].as_str().unwrap().to_string();
        let tpls = crate::w6_state::parse_templates(&core.get_templates().await.unwrap());
        assert_eq!(tpls.len(), 1);
        assert_eq!(tpls[0].name, "月租服务器");
        assert_eq!(tpls[0].kind, "expense");
        assert_eq!(tpls[0].payment_method, "银行转账");
        assert_eq!(tpls[0].tax_rate, 6.0);
        core.update_template(&tpl_id, json!({
            "name": "月租服务器-改", "type": "expense", "category": "服务器费用", "amount": 360.0_f64,
            "description": "年付月摊", "entity": "总部", "project": "运维", "supplier": "云厂商2",
            "payment_method": "支付宝", "tax_rate": 6.5_f64,
        })).await.unwrap();
        let tpls2 = crate::w6_state::parse_templates(&core.get_templates().await.unwrap());
        assert_eq!(tpls2[0].name, "月租服务器-改");
        assert_eq!(tpls2[0].amount, 360.0);
        assert_eq!(tpls2[0].payment_method, "支付宝");
        assert_eq!(tpls2[0].tax_rate, 6.5);
        let used = core.use_template(&tpl_id).await.unwrap();
        assert_eq!(used["name"], "月租服务器-改");
        core.delete_template(&tpl_id).await.unwrap();
        assert!(crate::w6_state::parse_templates(&core.get_templates().await.unwrap()).is_empty());

        // ---- 导出账本 CSV ----
        let csv = core.export_accounting_csv(json!({"startDate": month_start, "endDate": month_end})).await.unwrap();
        let csv_str = csv.as_str().unwrap_or("");
        assert!(csv_str.starts_with("date,type,category,amount,description,status,entity,project,supplier,invoice_number,payment_method"));
        assert!(csv_str.contains("改签机票"));
        assert!(csv_str.contains("携程商旅"));

        // ---- 分类删除 ----
        core.delete_accounting_category(&cloud_cat_id).await.unwrap();
        assert_eq!(crate::w6_state::parse_accounting_categories(&core.get_accounting_categories().await.unwrap()).len(), 1);

        // 生产库完全未触碰
        let after_prod = crate::crud_tests::tests::prod_fingerprint_and_bytes();
        assert_eq!(before_prod, after_prod, "记账测试绝不能修改真实生产库");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
