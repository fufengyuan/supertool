//! M7 10 万行分页压测对比（需本地测试库，手动 `--ignored --nocapture` 运行）。

#[cfg(test)]
mod tests {
    use crate::db_sql::{parse_count_result, wrap_count_sql, wrap_page_sql};
    use crate::db_state::QueryResult;
    use supertool_core::commands_database;
    use supertool_core::db_pool::DbConnectionConfig;

    fn test_cfg() -> DbConnectionConfig {
        DbConnectionConfig {
            id: "bench-sqlite".into(),
            name: "bench".into(),
            db_type: "sqlite".into(),
            host: String::new(),
            port: 0,
            username: String::new(),
            password: None,
            db_name: None,
            db_index: None,
            path: Some("/tmp/gpui-m3-testdata.sqlite".into()),
        }
    }

    fn rss_kb() -> u64 {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("VmRSS:"))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .and_then(|v| v.parse().ok())
            })
            .unwrap_or(0)
    }

    #[test]
    #[ignore = "需要 /tmp/gpui-m3-testdata.sqlite 100000 行测试库"]
    fn compare_full_fetch_vs_paged() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let cfg = test_cfg();
        rt.block_on(async { commands_database::db_connect(cfg.clone()).await.unwrap() });
        let base_rss = rss_kb();

        // 旧方式：SELECT * FROM big_rows LIMIT 100000 一次拉回 + 解析
        let (full_ms, full_rows) = rt.block_on(async {
            let t = std::time::Instant::now();
            let v = commands_database::db_query(cfg.id.clone(), "SELECT * FROM big_rows LIMIT 100000".into())
                .await
                .unwrap();
            let rows = QueryResult::from_json(&v).unwrap().rows.len();
            (t.elapsed().as_millis(), rows)
        });
        let full_rss = rss_kb();

        // 新方式：每页 500 行，连续前 10 页（共 5000 行）
        let mut times = Vec::new();
        let mut total_rows = 0;
        for page in 1..=10 {
            let sql = wrap_page_sql("SELECT * FROM big_rows", 500, (page - 1) * 500).unwrap();
            let ms = rt.block_on(async {
                let t = std::time::Instant::now();
                let v = commands_database::db_query(cfg.id.clone(), sql).await.unwrap();
                total_rows += QueryResult::from_json(&v).unwrap().rows.len();
                t.elapsed().as_millis()
            });
            times.push(ms);
        }
        let paged_rss = rss_kb();

        // 总行数按需统计
        let count_sql = wrap_count_sql("SELECT * FROM big_rows").unwrap();
        let count = rt.block_on(async {
            let v = commands_database::db_query(cfg.id.clone(), count_sql).await.unwrap();
            parse_count_result(&v)
        });
        let count_ms = rt.block_on(async {
            let t = std::time::Instant::now();
            let v = commands_database::db_query(cfg.id.clone(), wrap_count_sql("SELECT * FROM big_rows").unwrap()).await.unwrap();
            let _ = parse_count_result(&v);
            t.elapsed().as_millis()
        });

        let mut sorted = times.clone();
        sorted.sort();
        let median = sorted[sorted.len() / 2];
        let avg = times.iter().sum::<u128>() / times.len() as u128;

        eprintln!("=== M7 压测（100000 行 SQLite 本地测试库）===");
        eprintln!("基线 RSS: {} KB", base_rss);
        eprintln!("旧方式整表拉取: {} ms, {} 行, RSS {} KB (增量 +{} KB)", full_ms, full_rows, full_rss, full_rss.saturating_sub(base_rss));
        eprintln!("新分页 10 页×500: 总 {} ms, 均值 {} ms, 中位 {} ms, {} 行, RSS {} KB (增量 +{} KB)",
            times.iter().sum::<u128>(), avg, median, total_rows, paged_rss, paged_rss.saturating_sub(base_rss));
        eprintln!("按需 COUNT(*): {:?}, {} ms", count, count_ms);
        assert_eq!(full_rows, 100000);
        assert_eq!(total_rows, 5000);
        assert_eq!(count, Some(100000));
    }

    #[test]
    #[ignore = "需要 /tmp/gpui-m3-testdata.sqlite 100000 行测试库；独立进程测纯分页 RSS"]
    fn paged_only_rss() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let cfg = test_cfg();
        rt.block_on(async { commands_database::db_connect(cfg.clone()).await.unwrap() });
        let base = rss_kb();
        for page in 1..=10 {
            let sql = wrap_page_sql("SELECT * FROM big_rows", 500, (page - 1) * 500).unwrap();
            rt.block_on(async {
                let v = commands_database::db_query(cfg.id.clone(), sql).await.unwrap();
                QueryResult::from_json(&v).unwrap();
            });
        }
        let after = rss_kb();
        eprintln!("=== 纯分页独立进程 RSS ===");
        eprintln!("基线 {} KB -> 10 页后 {} KB (增量 +{} KB)", base, after, after.saturating_sub(base));
    }
}
