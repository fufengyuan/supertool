/// Integration tests for the full nginx pipeline:
/// 1. Populate DB with preset, settings, upstreams, servers, locations
/// 2. Generate config using `generate_nginx_config()`
/// 3. Parse the generated config using `parse_nginx_config()`
/// 4. Verify round-trip fidelity
use rusqlite::Connection;

/// Helper: set up an in-memory DB with a complete test configuration.
fn setup_full_db() -> (Connection, String) {
    let conn = Connection::open_in_memory().unwrap();
    supertool_core::db::init_db(&conn).unwrap();

    let preset_id = "integration-test-preset";
    let now = "2025-06-01T00:00:00Z";

    // Insert preset
    conn.execute(
        "INSERT INTO nginx_presets (id, name, serverId, configPath, description, groupName, isActive, createdAt, updatedAt)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![preset_id, "integration-test", "srv-1", "/etc/nginx/nginx.conf",
         "Integration test preset", "default", 1, now, now],
    ).unwrap();

    // Basic settings
    conn.execute(
        "INSERT INTO nginx_basic_settings (id, presetId, name, value, sort, createdAt) VALUES (?1,?2,?3,?4,?5,?6)",
        rusqlite::params!["bs-1", preset_id, "worker_processes", "auto", 0, now],
    ).unwrap();
    conn.execute(
        "INSERT INTO nginx_basic_settings (id, presetId, name, value, sort, createdAt) VALUES (?1,?2,?3,?4,?5,?6)",
        rusqlite::params!["bs-2", preset_id, "error_log", "/var/log/nginx/error.log warn", 1, now],
    ).unwrap();
    conn.execute(
        "INSERT INTO nginx_basic_settings (id, presetId, name, value, sort, createdAt) VALUES (?1,?2,?3,?4,?5,?6)",
        rusqlite::params!["bs-3", preset_id, "pid", "/var/run/nginx.pid", 2, now],
    ).unwrap();

    // HTTP params
    conn.execute(
        "INSERT INTO nginx_http_params (id, presetId, name, value, enabled, sort, createdAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
        rusqlite::params!["hp-1", preset_id, "sendfile", "on", 1, 0, now],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO nginx_http_params (id, presetId, name, value, enabled, sort, createdAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
        rusqlite::params!["hp-2", preset_id, "tcp_nopush", "on", 1, 1, now],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO nginx_http_params (id, presetId, name, value, enabled, sort, createdAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
        rusqlite::params!["hp-3", preset_id, "keepalive_timeout", "65", 1, 2, now],
    )
    .unwrap();

    // Upstream 1: ip_hash, 2 servers
    let up1_id = "up-1";
    conn.execute(
        "INSERT INTO nginx_upstreams (id, presetId, name, proxyType, strategy, descr, paramJson, sort, createdAt, updatedAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        rusqlite::params![up1_id, preset_id, "backend", 0, "ip_hash", "Main backend pool", "", 0, now, now],
    ).unwrap();
    conn.execute(
        "INSERT INTO nginx_upstream_servers (id, upstreamId, address, port, weight, maxFails, failTimeout, maxConns, backup, down, sort, enabled, param)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        rusqlite::params!["us-1", up1_id, "10.0.0.1", 8080, 5, 3, "10s", 100, 0, 0, 0, 1, ""],
    ).unwrap();
    conn.execute(
        "INSERT INTO nginx_upstream_servers (id, upstreamId, address, port, weight, maxFails, failTimeout, maxConns, backup, down, sort, enabled, param)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        rusqlite::params!["us-2", up1_id, "10.0.0.2", 8080, 3, 5, "30s", 0, 1, 0, 1, 1, ""],
    ).unwrap();

    // Upstream 2: least_conn, 1 server
    let up2_id = "up-2";
    conn.execute(
        "INSERT INTO nginx_upstreams (id, presetId, name, proxyType, strategy, descr, paramJson, sort, createdAt, updatedAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        rusqlite::params![up2_id, preset_id, "api", 0, "least_conn", "API servers", "", 1, now, now],
    ).unwrap();
    conn.execute(
        "INSERT INTO nginx_upstream_servers (id, upstreamId, address, port, weight, maxFails, failTimeout, maxConns, backup, down, sort, enabled, param)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        rusqlite::params!["us-3", up2_id, "10.0.0.3", 9000, 1, 3, "10s", 0, 0, 0, 0, 1, ""],
    ).unwrap();

    // Server 1: SSL server with locations
    let srv1_id = "srv-1";
    conn.execute(
        "INSERT INTO nginx_servers (id, presetId, proxyType, listen, ip, def, ipv6, proxyProtocol,
         serverName, ssl, certId, rewrite, rewriteListen, http2, protocols,
         passwordId, denyAllow, denyId, allowId, proxyUpstreamId,
         descr, enabled, sort, paramJson, createdAt, updatedAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,
                 ?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26)",
        rusqlite::params![
            srv1_id,
            preset_id,
            0,
            "443",
            "",
            1,
            1,
            0,
            "example.com",
            1,
            "",
            0,
            "443",
            1,
            "TLSv1.2 TLSv1.3",
            "",
            0,
            "",
            "",
            "",
            "Main HTTPS server",
            1,
            0,
            "",
            now,
            now
        ],
    )
    .unwrap();

    // Locations for server 1
    conn.execute(
        "INSERT INTO nginx_locations (id, serverId, enabled, path, locType, value,
         upstreamType, upstreamId, upstreamPath, rootPath, rootPage, rootType,
         header, websocket, cros, headerHost, returnUrl, returnPath, paramJson, sort, descr, createdAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)",
        rusqlite::params!["loc-1", srv1_id, 1, "/", 0, "",
         0, up1_id, "/", "", "", "",
         1, 1, 0, "", "", 0, "", 0, "root proxy", now],
    ).unwrap();
    conn.execute(
        "INSERT INTO nginx_locations (id, serverId, enabled, path, locType, value,
         upstreamType, upstreamId, upstreamPath, rootPath, rootPage, rootType,
         header, websocket, cros, headerHost, returnUrl, returnPath, paramJson, sort, descr, createdAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)",
        rusqlite::params!["loc-2", srv1_id, 1, "/api", 0, "",
         0, up2_id, "/v2/", "", "", "",
         1, 0, 1, "", "", 0, "", 1, "API proxy with CORS", now],
    ).unwrap();
    conn.execute(
        "INSERT INTO nginx_locations (id, serverId, enabled, path, locType, value,
         upstreamType, upstreamId, upstreamPath, rootPath, rootPage, rootType,
         header, websocket, cros, headerHost, returnUrl, returnPath, paramJson, sort, descr, createdAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)",
        rusqlite::params!["loc-3", srv1_id, 1, "/static", 1, "",
         1, "", "", "/var/www/static", "index.html", "",
         0, 0, 0, "", "", 0, "", 2, "static files", now],
    ).unwrap();
    conn.execute(
        "INSERT INTO nginx_locations (id, serverId, enabled, path, locType, value,
         upstreamType, upstreamId, upstreamPath, rootPath, rootPage, rootType,
         header, websocket, cros, headerHost, returnUrl, returnPath, paramJson, sort, descr, createdAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)",
        rusqlite::params!["loc-4", srv1_id, 1, "/old", 0, "301",
         4, "", "", "", "", "",
         0, 0, 0, "", "https://new.example.com", 1, "", 3, "redirect", now],
    ).unwrap();

    // Server 2: plain HTTP server
    let srv2_id = "srv-2";
    conn.execute(
        "INSERT INTO nginx_servers (id, presetId, proxyType, listen, ip, def, ipv6, proxyProtocol,
         serverName, ssl, certId, rewrite, rewriteListen, http2, protocols,
         passwordId, denyAllow, denyId, allowId, proxyUpstreamId,
         descr, enabled, sort, paramJson, createdAt, updatedAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,
                 ?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26)",
        rusqlite::params![
            srv2_id,
            preset_id,
            0,
            "80",
            "",
            0,
            0,
            0,
            "plain.example.com",
            0,
            "",
            0,
            "",
            0,
            "",
            "",
            0,
            "",
            "",
            "",
            "Plain HTTP server",
            1,
            1,
            "",
            now,
            now
        ],
    )
    .unwrap();

    conn.execute(
        "INSERT INTO nginx_locations (id, serverId, enabled, path, locType, value,
         upstreamType, upstreamId, upstreamPath, rootPath, rootPage, rootType,
         header, websocket, cros, headerHost, returnUrl, returnPath, paramJson, sort, descr, createdAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)",
        rusqlite::params!["loc-5", srv2_id, 1, "/", 0, "http://localhost:3000",
         0, "", "", "", "", "",
         0, 0, 0, "", "", 0, "", 0, "frontend proxy", now],
    ).unwrap();

    // Stream
    conn.execute(
        "INSERT INTO nginx_streams (id, presetId, listen, proxyUpstreamId, proxyPass,
         ssl, certId, protocol, descr, enabled, sort, paramJson, createdAt, updatedAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        rusqlite::params![
            "stream-1",
            preset_id,
            "1234",
            "",
            "10.0.0.1:5678",
            0,
            "",
            "TCP",
            "MySQL proxy",
            1,
            0,
            "",
            now,
            now
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO nginx_streams (id, presetId, listen, proxyUpstreamId, proxyPass,
         ssl, certId, protocol, descr, enabled, sort, paramJson, createdAt, updatedAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
        rusqlite::params![
            "stream-2",
            preset_id,
            "1235",
            "backend-stream",
            "",
            1,
            "stream-cert-id",
            "TCP",
            "SSL stream",
            1,
            1,
            "",
            now,
            now
        ],
    )
    .unwrap();

    (conn, preset_id.to_string())
}

#[test]
fn test_round_trip_full_pipeline() {
    let (conn, preset_id) = setup_full_db();

    // STEP 1: Generate config
    let generated =
        supertool_core::logic::nginx_generator::generate_nginx_config(&conn, &preset_id)
            .expect("generate_nginx_config should succeed");

    // Verify generated config has expected high-level structure
    assert!(
        generated.contains("worker_processes auto;"),
        "basic settings should be present"
    );
    assert!(generated.contains("http {"), "http block should exist");
    assert!(
        generated.contains("sendfile on;"),
        "http params should be present"
    );
    assert!(
        generated.contains("upstream backend {"),
        "upstream backend should exist"
    );
    assert!(
        generated.contains("upstream api {"),
        "upstream api should exist"
    );
    assert!(
        generated.contains("ip_hash;"),
        "ip_hash strategy should be present"
    );
    assert!(
        generated.contains("least_conn;"),
        "least_conn strategy should be present"
    );
    assert!(
        generated.contains("10.0.0.1:8080"),
        "upstream server 1 should be present"
    );
    assert!(
        generated.contains("10.0.0.2:8080"),
        "upstream server 2 should be present"
    );
    assert!(generated.contains("server {"), "at least one server block");
    assert!(
        generated.contains("listen 443 default_server"),
        "server 1 should have ssl listen"
    );
    assert!(
        generated.contains("listen [::]:443 default_server"),
        "server 1 should have ipv6 listen"
    );
    assert!(
        generated.contains("server_name example.com"),
        "server 1 server_name"
    );
    assert!(
        generated.contains("listen 80"),
        "server 2 should have port 80"
    );
    assert!(
        generated.contains("server_name plain.example.com"),
        "server 2 server_name"
    );
    assert!(generated.contains("location / {"), "root location");
    assert!(generated.contains("location /api {"), "api location");
    assert!(generated.contains("location /static {"), "static location");
    assert!(generated.contains("location /old {"), "redirect location");
    assert!(generated.contains("stream {"), "stream block should exist");
    assert!(generated.contains("listen 1234;"), "stream listen 1");
    // stream-2 的 ssl=1，故 listen 行带 ssl 标志（对齐原版 tcpListenPort：
    // 原版把 ssl 写在 listen 行上，而非只输出裸端口）
    assert!(
        generated.contains("listen 1235 ssl;"),
        "stream listen 2 应带 ssl 标志"
    );

    // STEP 2: Parse the generated config back
    let parsed = supertool_core::logic::nginx_parser::parse_nginx_config(&generated)
        .expect("parse_nginx_config should succeed on generated output");

    // STEP 3: Verify parsed data

    // Basic settings count (worker_processes, error_log, pid) = 3
    // Plus events block is stored as basic setting with name "events"
    // Plus include mime.types and default_type from http block
    // Let's check at least our 3 main settings are present
    let worker_setting = parsed
        .basic_settings
        .iter()
        .find(|s| s.name == "worker_processes");
    assert!(
        worker_setting.is_some(),
        "worker_processes should be parsed back"
    );
    if let Some(ws) = worker_setting {
        assert_eq!(ws.value, "auto");
    }
    let error_log_setting = parsed.basic_settings.iter().find(|s| s.name == "error_log");
    assert!(
        error_log_setting.is_some(),
        "error_log should be parsed back"
    );
    let pid_setting = parsed.basic_settings.iter().find(|s| s.name == "pid");
    assert!(pid_setting.is_some(), "pid should be parsed back");

    // HTTP params (sendfile, tcp_nopush, keepalive_timeout, include, default_type)
    let sendfile = parsed.http_params.iter().find(|p| p.name == "sendfile");
    assert!(
        sendfile.is_some(),
        "sendfile http param should be parsed back"
    );
    if let Some(sf) = sendfile {
        assert_eq!(sf.value, " on");
    }
    let keepalive = parsed
        .http_params
        .iter()
        .find(|p| p.name == "keepalive_timeout");
    assert!(
        keepalive.is_some(),
        "keepalive_timeout should be parsed back"
    );

    // Upstreams
    assert_eq!(parsed.upstreams.len(), 2, "should have 2 upstreams");
    let backend_up = parsed.upstreams.iter().find(|u| u.name == "backend");
    assert!(backend_up.is_some(), "backend upstream should exist");
    if let Some(bu) = backend_up {
        assert_eq!(bu.strategy, "ip_hash");
        assert_eq!(bu.servers.len(), 2, "backend should have 2 servers");
        let srv1 = &bu.servers[0];
        assert_eq!(srv1.address, "10.0.0.1");
        assert_eq!(srv1.port, 8080);
        assert_eq!(srv1.weight, 5);
        let srv2 = &bu.servers[1];
        assert!(srv2.backup, "second server should be backup");
    }
    let api_up = parsed.upstreams.iter().find(|u| u.name == "api");
    assert!(api_up.is_some(), "api upstream should exist");
    if let Some(au) = api_up {
        assert_eq!(au.strategy, "least_conn");
        assert_eq!(au.servers.len(), 1);
    }

    // Servers
    assert_eq!(parsed.servers.len(), 2, "should have 2 servers");

    // Server 1 (SSL)
    let srv1 = parsed
        .servers
        .iter()
        .find(|s| s.server_name == "example.com");
    assert!(srv1.is_some(), "example.com server should exist");
    if let Some(s1) = srv1 {
        assert_eq!(s1.listen, "443");
        assert!(s1.def, "should be default_server");
        assert!(s1.ipv6, "should have ipv6 listen");
        assert_eq!(s1.ssl, 1);
        // Server 1 has 4 locations
        assert_eq!(s1.locations.len(), 4, "server 1 should have 4 locations");
        let root_loc = s1.locations.iter().find(|l| l.path == "/");
        assert!(root_loc.is_some(), "root location '/' should exist");
        if let Some(rl) = root_loc {
            assert_eq!(rl.loc_type, "proxy_pass");
            assert_eq!(rl.upstream_id, "backend");
        }
        let api_loc = s1.locations.iter().find(|l| l.path == "/api");
        assert!(api_loc.is_some(), "api location should exist");
        if let Some(al) = api_loc {
            assert_eq!(al.upstream_id, "api");
            assert!(al.cros, "api location should have CORS");
        }
        let static_loc = s1.locations.iter().find(|l| l.path == "/static");
        assert!(static_loc.is_some(), "static location should exist");
        if let Some(sl) = static_loc {
            assert_eq!(sl.loc_type, "root");
        }
        let redirect_loc = s1.locations.iter().find(|l| l.path == "/old");
        assert!(redirect_loc.is_some(), "redirect location should exist");
    }

    // Server 2 (plain HTTP)
    let srv2 = parsed
        .servers
        .iter()
        .find(|s| s.server_name == "plain.example.com");
    assert!(srv2.is_some(), "plain.example.com server should exist");
    if let Some(s2) = srv2 {
        assert_eq!(s2.listen, "80");
        assert_eq!(s2.ssl, 0);
        assert_eq!(s2.locations.len(), 1, "server 2 should have 1 location");
        assert_eq!(s2.locations[0].path, "/");
    }

    // Streams
    assert_eq!(parsed.streams.len(), 2, "should have 2 streams");
    let stream1 = parsed.streams.iter().find(|s| s.listen == "1234");
    assert!(stream1.is_some(), "stream on port 1234 should exist");
    if let Some(st1) = stream1 {
        assert_eq!(st1.proxy_pass, "10.0.0.1:5678");
    }
    let stream2 = parsed.streams.iter().find(|s| s.listen == "1235");
    assert!(stream2.is_some(), "stream on port 1235 should exist");
}

#[test]
fn test_round_trip_decomposed() {
    let (conn, preset_id) = setup_full_db();

    // Generate decomposed config
    let result =
        supertool_core::logic::nginx_generator::generate_nginx_config_decomposed(&conn, &preset_id)
            .expect("generate_nginx_config_decomposed should succeed");

    // Main config should contain includes
    assert!(
        result.main_config.contains("http {"),
        "main config should have http block"
    );
    assert!(
        result.main_config.contains("include conf.d/"),
        "main should include subfiles"
    );

    // Should have sub-files
    assert!(
        !result.sub_files.is_empty(),
        "should have sub-files in decomposed mode"
    );

    // Parse the full combined config (main + all subfiles) to verify it's valid
    // Stream sub-files need to be wrapped in stream { } to be parsed correctly
    // 判断某子文件属于 stream 还是 http：看它的 include 行出现在主配置的
    // 哪个区块内。原先按文件名前缀 "stream-" 判断——但该前缀已按原版改为
    // "{tcp|udp}.{listen}.conf"，前缀判断会失效（且 "upstreams." 前缀被
    // http/stream 共用，无法仅凭文件名区分）。
    let stream_includes: Vec<String> = {
        let mut set = Vec::new();
        if let Some(pos) = result.main_config.find("stream {") {
            for line in result.main_config[pos..].lines() {
                if let Some(rest) = line.trim().strip_prefix("include conf.d/") {
                    set.push(rest.trim_end_matches(';').to_string());
                }
            }
        }
        set
    };

    let mut full_config = result.main_config.clone();
    for sf in &result.sub_files {
        full_config.push_str("\n");
        if stream_includes.contains(&sf.filename) {
            full_config.push_str(&format!("stream {{\n{}\n}}\n", sf.content));
        } else {
            full_config.push_str(&sf.content);
        }
    }

    let parsed = supertool_core::logic::nginx_parser::parse_nginx_config(&full_config)
        .expect("combined decomposed config should be parseable");

    // Should have the same number of servers and upstreams
    assert_eq!(
        parsed.servers.len(),
        2,
        "should have 2 servers after combining"
    );
    assert_eq!(
        parsed.upstreams.len(),
        2,
        "should have 2 upstreams after combining"
    );
    assert!(
        parsed
            .servers
            .iter()
            .any(|s| s.server_name == "example.com")
    );
    assert!(
        parsed
            .servers
            .iter()
            .any(|s| s.server_name == "plain.example.com")
    );
}

#[test]
fn test_generate_and_parse_round_trip_preserves_structure() {
    let (conn, preset_id) = setup_full_db();

    // Generate
    let generated =
        supertool_core::logic::nginx_generator::generate_nginx_config(&conn, &preset_id)
            .expect("generate should succeed");

    // Parse
    let parsed = supertool_core::logic::nginx_parser::parse_nginx_config(&generated)
        .expect("parse should succeed");

    // Count checks
    assert_eq!(parsed.upstreams.len(), 2, "upstream count preserved");
    assert_eq!(parsed.servers.len(), 2, "server count preserved");
    assert_eq!(parsed.streams.len(), 2, "stream count preserved");

    // Server location counts
    for srv in &parsed.servers {
        match srv.server_name.as_str() {
            "example.com" => assert_eq!(
                srv.locations.len(),
                4,
                "example.com should have 4 locations"
            ),
            "plain.example.com" => assert_eq!(
                srv.locations.len(),
                1,
                "plain.example.com should have 1 location"
            ),
            _ => panic!("unexpected server name: {}", srv.server_name),
        }
    }

    // Upstream server counts
    for up in &parsed.upstreams {
        match up.name.as_str() {
            "backend" => assert_eq!(up.servers.len(), 2, "backend should have 2 servers"),
            "api" => assert_eq!(up.servers.len(), 1, "api should have 1 server"),
            _ => panic!("unexpected upstream name: {}", up.name),
        }
    }

    // Re-generate from the parsed data? We can't directly do that since the
    // generator reads from DB, not from parsed structs. But we can verify
    // that the parsed output contains all key expected content.
    let upstream_names: Vec<&str> = parsed.upstreams.iter().map(|u| u.name.as_str()).collect();
    assert!(upstream_names.contains(&"backend"));
    assert!(upstream_names.contains(&"api"));

    let server_names: Vec<&str> = parsed
        .servers
        .iter()
        .map(|s| s.server_name.as_str())
        .collect();
    assert!(server_names.contains(&"example.com"));
    assert!(server_names.contains(&"plain.example.com"));

    // Check location path content
    let example_srv = parsed
        .servers
        .iter()
        .find(|s| s.server_name == "example.com")
        .unwrap();
    let paths: Vec<&str> = example_srv
        .locations
        .iter()
        .map(|l| l.path.as_str())
        .collect();
    assert!(paths.contains(&"/"));
    assert!(paths.contains(&"/api"));
    assert!(paths.contains(&"/static"));
    assert!(paths.contains(&"/old"));
}

#[test]
fn test_generate_from_empty_db_round_trip() {
    // Just a preset, no other data
    let conn = Connection::open_in_memory().unwrap();
    supertool_core::db::init_db(&conn).unwrap();
    let preset_id = "minimal";
    let now = "2025-01-01T00:00:00Z";
    conn.execute(
        "INSERT INTO nginx_presets (id, name, serverId, configPath, description, groupName, isActive, createdAt, updatedAt)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![preset_id, "minimal", "", "/etc/nginx/nginx.conf", "", "default", 0, now, now],
    ).unwrap();

    let generated = supertool_core::logic::nginx_generator::generate_nginx_config(&conn, preset_id)
        .expect("generate should succeed even with minimal data");

    // Should still produce the http block with mime types
    assert!(generated.contains("http {"));
    assert!(generated.contains("mime.types"));

    // Parsing should work
    let parsed = supertool_core::logic::nginx_parser::parse_nginx_config(&generated)
        .expect("generated minimal config should parse");
    assert!(
        parsed.http_params.iter().any(|p| p.name == "include"),
        "include directive should be in http_params"
    );
}

#[test]
fn test_round_trip_with_cert_and_password() {
    let conn = Connection::open_in_memory().unwrap();
    supertool_core::db::init_db(&conn).unwrap();

    let preset_id = "auth-test";
    let now = "2025-01-01T00:00:00Z";

    conn.execute(
        "INSERT INTO nginx_presets (id, name, serverId, configPath, description, groupName, isActive, createdAt, updatedAt)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![preset_id, "auth-test", "", "/etc/nginx/nginx.conf", "", "default", 1, now, now],
    ).unwrap();

    // Add a certificate
    let cert_id = "cert-auth";
    conn.execute(
        "INSERT INTO nginx_certs (id, presetId, name, pem, key, domain, createdAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
        rusqlite::params![
            cert_id,
            preset_id,
            "test-cert",
            "/etc/ssl/certs/test.pem",
            "/etc/ssl/private/test.key",
            "secure.example.com",
            now
        ],
    )
    .unwrap();

    // Add a password
    let pw_id = "pw-auth";
    conn.execute(
        "INSERT INTO nginx_passwords (id, presetId, name, pass, descr, path, createdAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
        rusqlite::params![
            pw_id,
            preset_id,
            "htpasswd",
            "",
            "Protected Area",
            "/etc/nginx/.htpasswd",
            now
        ],
    )
    .unwrap();

    // Add a server with SSL + auth
    conn.execute(
        "INSERT INTO nginx_servers (id, presetId, proxyType, listen, ip, def, ipv6, proxyProtocol,
         serverName, ssl, certId, rewrite, rewriteListen, http2, protocols,
         passwordId, denyAllow, denyId, allowId, proxyUpstreamId,
         descr, enabled, sort, paramJson, createdAt, updatedAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,
                 ?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26)",
        rusqlite::params![
            "srv-auth-1",
            preset_id,
            0,
            "443",
            "",
            0,
            0,
            0,
            "secure.example.com",
            1,
            cert_id,
            0,
            "443",
            1,
            "TLSv1.2 TLSv1.3",
            pw_id,
            0,
            "",
            "",
            "",
            "Secure with auth",
            1,
            0,
            "",
            now,
            now
        ],
    )
    .unwrap();

    // Add a location
    conn.execute(
        "INSERT INTO nginx_locations (id, serverId, enabled, path, locType, value,
         upstreamType, upstreamId, upstreamPath, rootPath, rootPage, rootType,
         header, websocket, cros, headerHost, returnUrl, returnPath, paramJson, sort, descr, createdAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)",
        rusqlite::params!["loc-auth-1", "srv-auth-1", 1, "/", 0, "",
         0, "backend-auth", "/", "", "", "",
         1, 0, 0, "", "", 0, "", 0, "auth proxy", now],
    ).unwrap();

    let generated = supertool_core::logic::nginx_generator::generate_nginx_config(&conn, preset_id)
        .expect("generate should succeed with SSL + auth");

    // Should contain SSL cert references
    assert!(
        generated.contains("ssl_certificate"),
        "should have ssl_certificate"
    );
    assert!(
        generated.contains("ssl_certificate_key"),
        "should have ssl_certificate_key"
    );
    assert!(
        generated.contains("ssl_protocols"),
        "should have ssl_protocols"
    );
    assert!(generated.contains("auth_basic"), "should have auth_basic");
    assert!(
        generated.contains("auth_basic_user_file"),
        "should have auth_basic_user_file"
    );
    assert!(
        generated.contains("Protected Area"),
        "should have auth realm"
    );
    assert!(
        generated.contains("listen 443 ssl http2"),
        "should have old-style http2 on listen line"
    );

    // Parse and verify
    let parsed = supertool_core::logic::nginx_parser::parse_nginx_config(&generated)
        .expect("generated config should parse");

    assert_eq!(parsed.servers.len(), 1);
    let srv = &parsed.servers[0];
    assert_eq!(srv.server_name, "secure.example.com");
    assert_eq!(srv.ssl, 1);
    assert!(srv.pem.contains("test.pem"));
    assert!(srv.key.contains("test.key"));
}

#[test]
fn test_round_trip_with_deny_allow() {
    let conn = Connection::open_in_memory().unwrap();
    supertool_core::db::init_db(&conn).unwrap();

    let preset_id = "da-test";
    let now = "2025-01-01T00:00:00Z";

    conn.execute(
        "INSERT INTO nginx_presets (id, name, serverId, configPath, description, groupName, isActive, createdAt, updatedAt)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![preset_id, "da-test", "", "/etc/nginx/nginx.conf", "", "default", 1, now, now],
    ).unwrap();

    // Add a deny_allow entry (blacklist)
    let deny_id = "deny-1";
    conn.execute(
        "INSERT INTO nginx_deny_allows (id, presetId, name, ip, createdAt)
         VALUES (?1,?2,?3,?4,?5)",
        rusqlite::params![deny_id, preset_id, "bad-ips", "10.0.0.1\n10.0.0.2", now],
    )
    .unwrap();

    // Add server with deny_allow = 1 (blacklist)
    conn.execute(
        "INSERT INTO nginx_servers (id, presetId, proxyType, listen, ip, def, ipv6, proxyProtocol,
         serverName, ssl, certId, rewrite, rewriteListen, http2, protocols,
         passwordId, denyAllow, denyId, allowId, proxyUpstreamId,
         descr, enabled, sort, paramJson, createdAt, updatedAt)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,
                 ?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26)",
        rusqlite::params![
            "srv-da-1",
            preset_id,
            0,
            "80",
            "",
            0,
            0,
            0,
            "restricted.example.com",
            0,
            "",
            0,
            "",
            0,
            "",
            "",
            1,
            deny_id,
            "",
            "",
            "Restricted",
            1,
            0,
            "",
            now,
            now
        ],
    )
    .unwrap();

    let generated = supertool_core::logic::nginx_generator::generate_nginx_config(&conn, preset_id)
        .expect("generate should succeed with deny_allow");

    // Should contain deny directives
    assert!(generated.contains("deny 10.0.0.1;"), "should deny first IP");
    assert!(
        generated.contains("deny 10.0.0.2;"),
        "should deny second IP"
    );
    assert!(generated.contains("allow all;"), "should allow all at end");

    // Parse and verify
    let parsed = supertool_core::logic::nginx_parser::parse_nginx_config(&generated)
        .expect("generated config should parse");
    assert_eq!(parsed.servers.len(), 1);
    // The generator outputs "deny <IP>; allow all;" for deny_allow=1 (blacklist mode).
    // When parsed, "allow all;" sets deny_allow to 2 because the parser only sets
    // deny_allow to 2 when it sees "allow all;" and deny_allow is still 0.
    // This means the parser cannot perfectly round-trip the deny_allow value,
    // because "allow all;" is the distinguishing marker for both modes.
    // The generated config is semantically correct; the limitation is in the parser.
    assert_eq!(
        parsed.servers[0].deny_allow, 2,
        "parser sets deny_allow=2 for 'allow all;'"
    );
}

#[test]
fn test_real_world_config_parse() {
    let text = include_str!("../../testdata/nginx.conf");
    let config = supertool_core::logic::nginx_parser::parse_nginx_config(text)
        .expect("Failed to parse real-world nginx.conf");

    // Basic settings: worker_processes, error_log, pid, load_module x2, events block
    assert!(
        config.basic_settings.len() >= 5,
        "Should have basic settings"
    );

    // HTTP params: mime.types, default_type, sendfile, tcp_nopush, ...
    assert!(config.http_params.len() >= 5, "Should have http params");

    // Upstreams: 4 inside http + 1 inside stream (redis_cluster).
    // Parser intentionally extracts stream upstreams too (proxy_type=1).
    assert_eq!(
        config.upstreams.len(),
        5,
        "Should have 5 upstreams (4 http + 1 stream)"
    );

    // Servers: 4 (main SSL, redirect, admin, static)
    assert_eq!(config.servers.len(), 4, "Should have 4 server blocks");

    // Stream servers: 3 (mysql, redis, ssl)
    assert_eq!(config.streams.len(), 3, "Should have 3 stream servers");

    // Verify specific server details
    let main_srv = config
        .servers
        .iter()
        .find(|s| s.server_name.contains("www.example.com"));
    assert!(main_srv.is_some(), "www.example.com should exist");
    let main = main_srv.unwrap();
    assert_eq!(main.ssl, 1, "Main server should have SSL");
    assert!(main.def, "Main server should be default_server");
    assert!(main.ipv6, "Main server should have IPv6 listen");
    assert_eq!(
        main.locations.len(),
        6,
        "Main server should have 6 locations"
    );
    assert_eq!(main.http2, 1, "Old-style http2 on listen");

    // Verify upstream details
    let backend = config
        .upstreams
        .iter()
        .find(|u| u.name == "backend_api")
        .unwrap();
    assert_eq!(
        backend.servers.len(),
        3,
        "backend_api should have 3 servers"
    );
    assert_eq!(
        backend.strategy, "",
        "backend_api should have default polling strategy"
    );
    assert!(
        backend.servers[2].backup,
        "Third backend server should be backup"
    );

    let ws = config
        .upstreams
        .iter()
        .find(|u| u.name == "websocket_servers")
        .unwrap();
    assert_eq!(ws.strategy, "least_conn");

    // Verify admin server (with deny/allow)
    let admin = config
        .servers
        .iter()
        .find(|s| s.server_name == "admin.example.com")
        .unwrap();
    assert_eq!(admin.ip, "127.0.0.1");
    assert_eq!(admin.listen, "8080");
    assert_eq!(admin.deny_allow, 1, "deny all sets deny_allow=1");

    // Verify plain redirect server
    let redirect = config
        .servers
        .iter()
        .find(|s| s.listen == "80" && s.ssl == 0);
    assert!(
        redirect.is_some(),
        "Plain HTTP redirect server should exist"
    );

    // Verify stream
    let redis_stream = config.streams.iter().find(|s| s.listen == "6379").unwrap();
    assert_eq!(redis_stream.proxy_upstream_id, "redis_cluster");
    assert_eq!(redis_stream.proxy_pass, "redis_cluster");

    let mysql_stream = config.streams.iter().find(|s| s.listen == "3306").unwrap();
    assert!(mysql_stream.proxy_upstream_id.is_empty());
    assert_eq!(mysql_stream.proxy_pass, "10.0.10.1:3306");
}

#[test]
fn test_production_config() {
    let test_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("testdata");
    let path = test_dir.join("nginx_production.conf");
    let text = std::fs::read_to_string(&path).expect("Cannot read nginx_production.conf");

    let config = supertool_core::logic::nginx_parser::parse_nginx_config(&text)
        .expect("Production config should parse");

    eprintln!(
        "[production] basic={} http={} upstream={} server={} stream={}",
        config.basic_settings.len(),
        config.http_params.len(),
        config.upstreams.len(),
        config.servers.len(),
        config.streams.len()
    );

    // Basic settings: worker_processes, events block, load_module
    assert!(
        config.basic_settings.len() >= 3,
        "Should have basic settings"
    );

    // HTTP params: include, default_type, log_format (geo blocks are block directives, not http_param entries)
    assert!(
        config.http_params.len() >= 3,
        "Should have at least 3 http params (include, default_type, log_format)"
    );

    // Upstreams: 10 (5 prod + 5 gray)
    assert_eq!(config.upstreams.len(), 10, "Should have 10 upstreams");

    // Servers: 9
    assert_eq!(config.servers.len(), 9, "Should have 9 server blocks");

    // Streams: 0
    assert_eq!(config.streams.len(), 0, "Should have 0 streams");

    // Verify regex server_name server
    let topup = config
        .servers
        .iter()
        .find(|s| s.server_name.starts_with('~'));
    assert!(topup.is_some(), "Regex server_name should exist");
    if let Some(p) = topup {
        assert_eq!(
            p.locations.len(),
            6,
            "topup server should have 6 locations"
        );
        assert_eq!(p.ssl, 1, "topup should have SSL");
        assert_eq!(p.http2, 1, "topup should have http2");
    }

    // Verify api-shop server
    let api_shop = config
        .servers
        .iter()
        .find(|s| s.server_name == "api-shop.example.net");
    assert!(api_shop.is_some(), "api-shop.example.net should exist");
    if let Some(a) = api_shop {
        assert_eq!(a.locations.len(), 4, "api-shop should have 4 locations");
        assert_eq!(a.ssl, 1, "api-shop should have SSL");
        assert_eq!(
            a.http2, 0,
            "api-shop should NOT have http2 (listen 443 ssl)"
        );
    }

    // All servers should have listen port
    for srv in &config.servers {
        if !srv.server_name.starts_with('~') && !srv.server_name.is_empty() {
            assert!(
                !srv.listen.is_empty(),
                "server {} should have listen port",
                srv.server_name
            );
        }
    }
}

fn parse_and_count(
    name: &str,
    text: &str,
) -> supertool_core::logic::nginx_parser::ParsedNginxConfig {
    let config = supertool_core::logic::nginx_parser::parse_nginx_config(text)
        .unwrap_or_else(|e| panic!("{}: parse failed: {}", name, e));
    eprintln!(
        "[{}] basic={} http={} upstream={} server={} stream={}",
        name,
        config.basic_settings.len(),
        config.http_params.len(),
        config.upstreams.len(),
        config.servers.len(),
        config.streams.len()
    );
    config
}

#[test]
fn test_all_scenario_configs() {
    let test_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("testdata");
    let files = [
        ("nginx_simple.conf", 1, 0, 0, 1, 0),
        ("nginx_single_domain.conf", 0, 0, 0, 2, 0),
        ("nginx_multi_domain.conf", 0, 0, 4, 3, 0),
        ("nginx_port_forward.conf", 0, 0, 0, 1, 6),
        ("nginx_reverse_proxy.conf", 0, 0, 4, 2, 0),
        ("nginx_complex_app.conf", 0, 0, 3, 5, 1),
    ];

    let mut total = 0;
    for (filename, min_bs, min_hp, exact_up, exact_srv, exact_st) in &files {
        let path = test_dir.join(filename);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("Cannot read {}: {}", filename, e));
        let config = parse_and_count(filename, &text);

        if *min_bs > 0 {
            assert!(
                config.basic_settings.len() >= *min_bs,
                "{}: expected basic_settings >= {}",
                filename,
                min_bs
            );
        }
        if *min_hp > 0 {
            assert!(
                config.http_params.len() >= *min_hp,
                "{}: expected http_params >= {}",
                filename,
                min_hp
            );
        }
        if *exact_up > 0 {
            assert_eq!(
                config.upstreams.len(),
                *exact_up,
                "{}: upstream count mismatch",
                filename
            );
        }
        if *exact_srv > 0 {
            assert_eq!(
                config.servers.len(),
                *exact_srv,
                "{}: server count mismatch",
                filename
            );
        }
        if *exact_st > 0 {
            assert_eq!(
                config.streams.len(),
                *exact_st,
                "{}: stream count mismatch",
                filename
            );
        }

        // Verify no server has empty listen unless it's a redirect-only server
        for srv in &config.servers {
            if srv.server_name.is_empty() {
                // Stream servers parsed as HTTP servers would have no server_name — skip
                continue;
            }
            assert!(
                !srv.listen.is_empty(),
                "{}: server {} should have listen port",
                filename,
                srv.server_name
            );
        }

        total += 1;
    }

    eprintln!("✅ All {} scenario configs parsed successfully", total);
    assert_eq!(total, 6, "Should have tested exactly 6 files");
}

/// Full round-trip test: parse production config -> insert into DB -> generate -> compare
fn setup_empty_db_for_import() -> (rusqlite::Connection, String) {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    supertool_core::db::init_db(&conn).unwrap();
    let preset_id = "prod-test-1";
    let now = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();
    conn.execute(
        "INSERT INTO nginx_presets (id, name, serverId, configPath, description, groupName, isActive, createdAt, updatedAt) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        rusqlite::params![preset_id, "prod-test", "", "/etc/nginx/nginx.conf", "", "default", 0, now, now],
    ).unwrap();
    (conn, preset_id.to_string())
}

/// Insert parsed config into DB using direct SQL (simplified import)
fn insert_parsed_to_db(
    conn: &rusqlite::Connection,
    preset_id: &str,
    config: &supertool_core::logic::nginx_parser::ParsedNginxConfig,
) {
    let now = chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string();

    // Basic settings
    for (i, bs) in config.basic_settings.iter().enumerate() {
        let id = format!("bs-{}", i);
        conn.execute(
            "INSERT OR IGNORE INTO nginx_basic_settings (id, presetId, name, value, sort, createdAt) VALUES (?1,?2,?3,?4,?5,?6)",
            rusqlite::params![id, preset_id, bs.name, bs.value, i as i64, now],
        ).unwrap();
    }

    // HTTP params
    for (i, p) in config.http_params.iter().enumerate() {
        let id = format!("hp-{}", i);
        conn.execute(
            "INSERT OR IGNORE INTO nginx_http_params (id, presetId, name, value, enabled, sort, createdAt) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            rusqlite::params![id, preset_id, p.name, p.value, 1, i as i64, now],
        ).unwrap();
    }

    // Upstreams
    for (ui, up) in config.upstreams.iter().enumerate() {
        let up_id = format!("up-{}", ui);
        conn.execute(
            "INSERT OR IGNORE INTO nginx_upstreams (id, presetId, name, strategy, proxyType, descr, paramJson, sort, createdAt, updatedAt) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            // 必须沿用 parser 判定的类型（0=HTTP / 1=Stream）——硬编码 0 会让
            // stream upstream 被写进 http 块，掩盖真实导入路径的同类缺陷。
            rusqlite::params![up_id, preset_id, up.name, up.strategy, up.proxy_type, "", "", ui as i64, now, now],
        ).unwrap();
        for (si, srv) in up.servers.iter().enumerate() {
            let srv_id = format!("up-{}-srv-{}", ui, si);
            let (host, port) = if let Some(pos) = srv.address.rfind(':') {
                (&srv.address[..pos], &srv.address[pos + 1..])
            } else {
                (srv.address.as_str(), "80")
            };
            conn.execute(
            "INSERT OR IGNORE INTO nginx_upstream_servers (id, upstreamId, address, port, weight, maxFails, failTimeout, maxConns, backup, down, sort, enabled, param) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                rusqlite::params![srv_id, up_id, srv.address, srv.port, srv.weight, srv.max_fails, srv.fail_timeout, srv.max_conns, if srv.backup { 1 } else { 0 }, if srv.down { 1 } else { 0 }, si as i64, 1, ""],
            ).unwrap();
        }
    }

    // Servers with locations
    // First collect unique certs from SSL servers **and SSL streams**
    // （生产导入路径同样两类都收：stream 走独立的 stream_cert_map。
    //   原先只收 servers，导致 stream 的证书未注册、生成时解析不到，
    //   产出 `listen X ssl;` 而无 ssl_certificate —— 与生产行为不一致。）
    let mut cert_map: Vec<(String, String, String)> = Vec::new();
    for srv in &config.servers {
        if srv.ssl != 0 && !srv.pem.is_empty() && !srv.key.is_empty() {
            let key = format!("{}|{}", srv.pem, srv.key);
            if !cert_map.iter().any(|(k, _, _)| k == &key) {
                cert_map.push((key, srv.pem.clone(), srv.key.clone()));
            }
        }
    }
    for st in &config.streams {
        if st.ssl != 0 && !st.pem.is_empty() && !st.key.is_empty() {
            let key = format!("{}|{}", st.pem, st.key);
            if !cert_map.iter().any(|(k, _, _)| k == &key) {
                cert_map.push((key, st.pem.clone(), st.key.clone()));
            }
        }
    }
    let mut cert_lookup: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    for (idx, (pem_key, pem_path, key_path)) in cert_map.iter().enumerate() {
        let cert_id = format!("icert-{}", idx);
        conn.execute(
            "INSERT OR IGNORE INTO nginx_certs (id, presetId, name, pem, key, domain, createdAt) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            rusqlite::params![cert_id, preset_id, format!("imported_{}", idx), pem_path, key_path, "imported", now],
        ).unwrap();
        cert_lookup.insert(pem_key.clone(), cert_id);
    }

    for (si, srv) in config.servers.iter().enumerate() {
        let srv_id = format!("srv-{}", si);
        let resolved_cert_id = if srv.ssl != 0 && !srv.pem.is_empty() && !srv.key.is_empty() {
            let key = format!("{}|{}", srv.pem, srv.key);
            cert_lookup.get(&key).cloned().unwrap_or_default()
        } else {
            String::new()
        };
        // 与生产 import 路径一致（core/src/logic/nginx.rs:1381）：
        // server 级未识别指令（ssl_ciphers / client_max_body_size / if 块等）存入 paramJson。
        // 此前这里硬编码为 ""，导致测试无法发现这类指令丢失。
        let srv_param_json = if srv.extra_params.is_empty() {
            String::new()
        } else {
            serde_json::to_string(&srv.extra_params).unwrap_or_default()
        };
        conn.execute(
            "INSERT OR IGNORE INTO nginx_servers \
             (id, presetId, proxyType, listen, ip, def, ipv6, proxyProtocol, serverName, ssl, \
              certId, rewrite, rewriteListen, http2, protocols, passwordId, denyAllow, denyId, allowId, \
              proxyUpstreamId, descr, enabled, sort, paramJson, createdAt, updatedAt) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26)",
            rusqlite::params![
                srv_id, preset_id, 0,
                srv.listen, srv.ip,
                if srv.def { 1 } else { 0 },
                if srv.ipv6 { 1 } else { 0 },
                0,
                srv.server_name, srv.ssl,
                resolved_cert_id,
                if srv.rewrite { 1 } else { 0 },
                srv.rewrite_listen.clone(),
                srv.http2, srv.protocols,
                "", srv.deny_allow, "", "",
                "", "", 1, si as i64, srv_param_json, now, now,
            ],
        ).unwrap();

        for (li, loc) in srv.locations.iter().enumerate() {
            let loc_id = format!("srv-{}-loc-{}", si, li);

            // Extract modifier from path (e.g., "^~ /prefix" -> modifier="^~", path="/prefix")
            let (modifier, loc_path) = if loc.path.starts_with("^~ ") {
                ("^~", loc.path[3..].to_string())
            } else if loc.path.starts_with("= ") {
                ("=", loc.path[2..].to_string())
            } else if loc.path.starts_with("~ ") {
                ("~", loc.path[2..].to_string())
            } else if loc.path.starts_with("~* ") {
                ("~*", loc.path[3..].to_string())
            } else {
                ("", loc.path.clone())
            };

            // locType in DB = modifier type: 0=none, 1=^~, 2==, 3=~, 4=~*
            let db_loc_type = match modifier {
                "^~" => 1,
                "=" => 2,
                "~" => 3,
                "~*" => 4,
                _ => 0,
            };

            // ⚠️ 这里把「指令类型」塞进 upstreamType，是**明知不对但必须保留**的
            // 权宜，不是笔误（我一度以为是笔误并「修正」，结果生成出
            // `proxy_pass 200;` 这种非法指令）。
            //
            // 根因在本 helper 的下一行注释：它把 location 的 **modifier**
            // （^~ / = / ~ / ~*）存进了 DB 的 `locType` 列，而 `locType` 在生产
            // 语义里是**指令类型**（0=proxy / 1=static / 3=blank / 4=return）。
            // 于是指令类型没地方放，只能借 upstreamType 承载；生成端也依赖
            // 这个值跳过 proxy_pass 分支（`upstream_type == 0 && !value.is_empty()`）。
            //
            // 后果：本 helper 的数据形态与生产导入（import_nginx_config，它按
            // loc.loc_type 正确映射指令类型）**不一致**。要修应修 modifier 的
            // 存放位置，而不是改这里的 upstreamType。
            // 参见 test_production_import_preserves_proxy_pass_protocol
            // —— 那条走的是真实生产路径。
            let upstream_type = match loc.loc_type.as_str() {
                "root" => 1,
                "return" => 4,
                _ => 0, // proxy_pass or default
            };

            // Convert extra_params to paramJson
            let param_json = if loc.extra_params.is_empty() {
                String::new()
            } else {
                serde_json::to_string(&loc.extra_params).unwrap_or_default()
            };

            conn.execute(
                "INSERT OR IGNORE INTO nginx_locations \
                 (id, serverId, enabled, path, locType, value, upstreamType, upstreamId, upstreamPath, \
                  rootPath, rootPage, rootType, header, websocket, cros, headerHost, returnUrl, returnPath, \
                  paramJson, sort, descr, createdAt) \
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)",
                rusqlite::params![
                    loc_id, srv_id, 1,
                    loc_path, db_loc_type,
                    loc.value, upstream_type,
                    loc.upstream_id, loc.upstream_path,
                    loc.root_path, "", "",
                    if loc.header { 1 } else { 0 },
                    if loc.websocket { 1 } else { 0 },
                    if loc.cros { 1 } else { 0 },
                    "", loc.return_url, 0,
                    param_json, li as i64, loc.descr, now,
                ],
            ).unwrap();
        }
    }

    // Streams
    for (sti, st) in config.streams.iter().enumerate() {
        let st_id = format!("stream-{}", sti);
        // 与生产导入路径一致：按 pem|key 查已注册的证书 id。
        // 原先硬编码 ""，导致 SSL stream 生成时无 ssl_certificate，
        // 产出 `listen X ssl;` 的非法配置（nginx -t 报错）。
        let resolved_cert_id = if st.ssl != 0 && !st.pem.is_empty() {
            cert_lookup
                .get(&format!("{}|{}", st.pem, st.key))
                .cloned()
                .unwrap_or_else(|| st.cert_id.clone())
        } else {
            st.cert_id.clone()
        };
        conn.execute(
            "INSERT OR IGNORE INTO nginx_streams (id, presetId, listen, proxyUpstreamId, proxyPass, ssl, certId, protocol, descr, enabled, sort, paramJson, createdAt, updatedAt) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
            rusqlite::params![st_id, preset_id, st.listen, st.proxy_upstream_id, st.proxy_pass, if st.ssl != 0 { 1 } else { 0 }, resolved_cert_id, st.protocol, "", 1, sti as i64, "", now, now],
        ).unwrap();
    }
}

#[test]
fn test_production_round_trip_generate() {
    use std::io::Write;

    let test_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("testdata");
    let path = test_dir.join("nginx_production.conf");
    let original = std::fs::read_to_string(&path).expect("Cannot read nginx_production.conf");

    // Step 1: Parse
    let parsed = supertool_core::logic::nginx_parser::parse_nginx_config(&original)
        .expect("Production config should parse");

    // Step 2: Insert into DB
    let (conn, preset_id) = setup_empty_db_for_import();
    insert_parsed_to_db(&conn, &preset_id, &parsed);

    let generated =
        supertool_core::logic::nginx_generator::generate_nginx_config(&conn, &preset_id)
            .expect("Should generate config from imported data");

    // Write generated config BEFORE parsing (so we can inspect it if parsing fails)
    {
        let out_path = test_dir.join("nginx_production_generated.conf");
        let mut f = std::fs::File::create(&out_path).unwrap();
        f.write_all(generated.as_bytes()).unwrap();
        eprintln!("\n✅ Generated config written to: testdata/nginx_production_generated.conf");
    }

    // Show first 30 lines for debugging
    eprintln!("--- GENERATED (first 30 lines) ---");
    for line in generated.lines().take(30) {
        eprintln!("{}", line);
    }

    // Step 4: Parse generated config too for structural comparison
    let parsed_gen = supertool_core::logic::nginx_parser::parse_nginx_config(&generated)
        .expect("Generated config should parse");

    // Print comparison report
    eprintln!(
        "
============= PRODUCTION CONFIG ROUND-TRIP REPORT ============="
    );
    eprintln!(
        "Original size: {} bytes, {} lines",
        original.len(),
        original.lines().count()
    );
    eprintln!(
        "Generated size: {} bytes, {} lines",
        generated.len(),
        generated.lines().count()
    );
    eprintln!();

    // Basic settings
    eprintln!("--- Basic Settings ---");
    eprintln!("  Original: {}", parsed.basic_settings.len());
    eprintln!("  Generated: {}", parsed_gen.basic_settings.len());
    for bs in &parsed.basic_settings {
        let in_gen = parsed_gen.basic_settings.iter().any(|g| g.name == bs.name);
        if !in_gen {
            eprintln!("  ❌ MISSING: {} {};", bs.name, bs.value);
        }
    }
    for gs in &parsed_gen.basic_settings {
        let in_orig = parsed.basic_settings.iter().any(|b| b.name == gs.name);
        if !in_orig {
            eprintln!("  ❌ EXTRA: {} {};", gs.name, gs.value);
        }
    }

    // HTTP params
    eprintln!(
        "
--- HTTP Params ---"
    );
    eprintln!(
        "  Original: {} (including geo blocks)",
        parsed.http_params.len()
    );
    eprintln!("  Generated: {}", parsed_gen.http_params.len());

    // Upstreams comparison
    eprintln!(
        "
--- Upstreams ---"
    );
    eprintln!("  Original: {} upstreams", parsed.upstreams.len());
    eprintln!("  Generated: {} upstreams", parsed_gen.upstreams.len());
    for up in &parsed.upstreams {
        let matched = parsed_gen.upstreams.iter().find(|g| g.name == up.name);
        match matched {
            Some(g) => {
                let srv_match = if g.servers.len() == up.servers.len() {
                    "✅"
                } else {
                    "❌"
                };
                let strategy = if g.strategy == up.strategy {
                    "✅"
                } else {
                    "❌"
                };
                eprintln!(
                    "  {} {} ({} servers, strategy={})",
                    if srv_match == "✅" && strategy == "✅" {
                        "✅"
                    } else {
                        "❌"
                    },
                    up.name,
                    up.servers.len(),
                    strategy
                );
            }
            None => eprintln!("  ❌ MISSING: {}", up.name),
        }
    }

    // Servers comparison
    eprintln!(
        "
--- Servers ---"
    );
    eprintln!("  Original: {} servers", parsed.servers.len());
    eprintln!("  Generated: {} servers", parsed_gen.servers.len());
    for srv in &parsed.servers {
        let name = if srv.server_name.starts_with('~') {
            "(regex preay)"
        } else {
            &srv.server_name
        };
        let matched = parsed_gen
            .servers
            .iter()
            .find(|g| g.server_name == srv.server_name);
        match matched {
            Some(g) => {
                let ssl = if g.ssl == srv.ssl { "✅" } else { "❌" };
                let locs = if g.locations.len() == srv.locations.len() {
                    "✅"
                } else {
                    "❌"
                };
                eprintln!(
                    "  ✅ {} SSL={} locations={} ({})",
                    name,
                    ssl,
                    locs,
                    srv.locations.len()
                );
            }
            None => eprintln!("  ❌ MISSING: {} ({} locations)", name, srv.locations.len()),
        }
    }

    // Streams
    eprintln!(
        "
--- Streams ---"
    );
    eprintln!("  Original: {} streams", parsed.streams.len());
    eprintln!("  Generated: {} streams", parsed_gen.streams.len());

    // Write the generated config to a file for manual inspection
    let out_path = test_dir.join("nginx_production_generated.conf");
    let mut f = std::fs::File::create(&out_path).unwrap();
    f.write_all(generated.as_bytes()).unwrap();
    eprintln!(
        "
✅ Generated config written to: testdata/nginx_production_generated.conf"
    );

    // Show first 20 lines of each for quick visual comparison
    eprintln!("\n============= FIRST 20 LINES COMPARISON =============");
    eprintln!("--- ORIGINAL ---");
    for line in original.lines().take(20) {
        eprintln!("{}", line);
    }
    eprintln!("--- GENERATED ---");
    for line in generated.lines().take(20) {
        eprintln!("{}", line);
    }

    // Key structural assertions
    assert_eq!(
        parsed_gen.upstreams.len(),
        parsed.upstreams.len(),
        "Generated should have same number of upstreams"
    );
    assert_eq!(
        parsed_gen.servers.len(),
        parsed.servers.len(),
        "Generated should have same number of servers"
    );

    // Verify each original upstream exists in generated
    for up in &parsed.upstreams {
        let gen_up = parsed_gen.upstreams.iter().find(|g| g.name == up.name);
        assert!(
            gen_up.is_some(),
            "Upstream {} should be in generated config",
            up.name
        );
        if let Some(g) = gen_up {
            assert_eq!(
                g.servers.len(),
                up.servers.len(),
                "Upstream {} should have same number of servers",
                up.name
            );
        }
    }
}

#[test]
fn test_prod2_round_trip_generate() {
    use std::io::Write;

    let test_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("testdata");
    let path = test_dir.join("nginx_prod2.conf");
    let original = std::fs::read_to_string(&path).expect("Cannot read nginx_prod2.conf");

    eprintln!(
        "Loading nginx_prod2.conf: {} bytes, {} lines",
        original.len(),
        original.lines().count()
    );

    // Step 1: Parse
    let parsed = supertool_core::logic::nginx_parser::parse_nginx_config(&original)
        .expect("nginx_prod2.conf should parse");

    eprintln!(
        "Parsed: {} upstreams, {} servers, {} http_params, {} basic_settings",
        parsed.upstreams.len(),
        parsed.servers.len(),
        parsed.http_params.len(),
        parsed.basic_settings.len()
    );

    // Step 2: Insert into DB
    let (conn, preset_id) = setup_empty_db_for_import();
    insert_parsed_to_db(&conn, &preset_id, &parsed);

    // Step 3: Generate
    let generated =
        supertool_core::logic::nginx_generator::generate_nginx_config(&conn, &preset_id)
            .expect("Should generate config from imported data");

    // Write generated config
    {
        let out_path = test_dir.join("nginx_prod2_generated.conf");
        let mut f = std::fs::File::create(&out_path).unwrap();
        f.write_all(generated.as_bytes()).unwrap();
        eprintln!("✅ Generated config written to: testdata/nginx_prod2_generated.conf");
    }

    // Step 4: Parse generated config too
    let parsed_gen = supertool_core::logic::nginx_parser::parse_nginx_config(&generated)
        .expect("Generated config should parse");

    // Report
    eprintln!("\n============= PROD2 ROUND-TRIP REPORT =============");
    eprintln!(
        "Original: {} upstreams, {} servers, {} http_params, {} basic_settings",
        parsed.upstreams.len(),
        parsed.servers.len(),
        parsed.http_params.len(),
        parsed.basic_settings.len()
    );
    eprintln!(
        "Generated: {} upstreams, {} servers, {} http_params, {} basic_settings",
        parsed_gen.upstreams.len(),
        parsed_gen.servers.len(),
        parsed_gen.http_params.len(),
        parsed_gen.basic_settings.len()
    );

    // Check missing upstreams
    for up in &parsed.upstreams {
        let found = parsed_gen.upstreams.iter().any(|g| g.name == up.name);
        if !found {
            eprintln!("  ❌ MISSING upstream: {}", up.name);
        }
    }

    // Check missing servers
    for srv in &parsed.servers {
        let name = if srv.server_name.is_empty() {
            &srv.listen
        } else {
            &srv.server_name
        };
        let found = parsed_gen
            .servers
            .iter()
            .any(|g| g.server_name == srv.server_name);
        if !found {
            eprintln!("  ❌ MISSING server: {} (listen={})", name, srv.listen);
        }
    }

    // Assert
    assert_eq!(
        parsed_gen.upstreams.len(),
        parsed.upstreams.len(),
        "Same upstream count"
    );
    assert_eq!(
        parsed_gen.servers.len(),
        parsed.servers.len(),
        "Same server count"
    );
}

#[test]
fn test_prod3_round_trip_generate() {
    use std::io::Write;

    let test_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("testdata");
    let path = test_dir.join("nginx_prod3.conf");
    let original = std::fs::read_to_string(&path).expect("Cannot read nginx_prod3.conf");

    eprintln!(
        "Loading nginx_prod3.conf: {} bytes, {} lines",
        original.len(),
        original.lines().count()
    );

    // Step 1: Parse
    let parsed = supertool_core::logic::nginx_parser::parse_nginx_config(&original)
        .expect("nginx_prod3.conf should parse");

    eprintln!(
        "Parsed: {} upstreams, {} servers, {} http_params, {} basic_settings, {} streams",
        parsed.upstreams.len(),
        parsed.servers.len(),
        parsed.http_params.len(),
        parsed.basic_settings.len(),
        parsed.streams.len()
    );

    // Step 2: Insert into DB
    let (conn, preset_id) = setup_empty_db_for_import();
    insert_parsed_to_db(&conn, &preset_id, &parsed);

    // DEBUG: Verify data was stored correctly
    eprintln!("\n--- DB Verification: First few locations ---");
    let db_locs: Vec<(String, String, String, String)> = conn
        .prepare("SELECT path, locType, upstreamType, rootPath FROM nginx_locations LIMIT 10")
        .unwrap()
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?.to_string(),
                row.get::<_, i64>(2)?.to_string(),
                row.get::<_, String>(3)?,
            ))
        })
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    for (path, loc_type, upstream_type, root_path) in db_locs {
        eprintln!(
            "  DB: path='{}' locType={} upstreamType={} rootPath='{}'",
            path, loc_type, upstream_type, root_path
        );
    }

    // Step 3: Generate
    let generated =
        supertool_core::logic::nginx_generator::generate_nginx_config(&conn, &preset_id)
            .expect("Should generate config from imported data");

    // Write generated config
    {
        let out_path = test_dir.join("nginx_prod3_generated.conf");
        let mut f = std::fs::File::create(&out_path).unwrap();
        f.write_all(generated.as_bytes()).unwrap();
        eprintln!("✅ Generated config written to: testdata/nginx_prod3_generated.conf");
    }

    // Step 4: Parse generated config too
    let parsed_gen = supertool_core::logic::nginx_parser::parse_nginx_config(&generated)
        .expect("Generated config should parse");

    // Report
    eprintln!("\n============= PROD3 ROUND-TRIP REPORT =============");
    eprintln!(
        "Original: {} upstreams, {} servers, {} http_params, {} basic_settings, {} streams",
        parsed.upstreams.len(),
        parsed.servers.len(),
        parsed.http_params.len(),
        parsed.basic_settings.len(),
        parsed.streams.len()
    );
    eprintln!(
        "Generated: {} upstreams, {} servers, {} http_params, {} basic_settings, {} streams",
        parsed_gen.upstreams.len(),
        parsed_gen.servers.len(),
        parsed_gen.http_params.len(),
        parsed_gen.basic_settings.len(),
        parsed_gen.streams.len()
    );

    // Check missing upstreams
    for up in &parsed.upstreams {
        let found = parsed_gen.upstreams.iter().any(|g| g.name == up.name);
        if !found {
            eprintln!("  ❌ MISSING upstream: {}", up.name);
        }
    }

    // Check missing servers
    for srv in &parsed.servers {
        let name = if srv.server_name.is_empty() {
            &srv.listen
        } else {
            &srv.server_name
        };
        let found = parsed_gen
            .servers
            .iter()
            .any(|g| g.server_name == srv.server_name);
        if !found {
            eprintln!("  ❌ MISSING server: {} (listen={})", name, srv.listen);
        }
    }

    // Check missing streams
    for st in &parsed.streams {
        let found = parsed_gen.streams.iter().any(|g| g.listen == st.listen);
        if !found {
            eprintln!("  ❌ MISSING stream: listen={}", st.listen);
        }
    }

    // Detailed location count comparison
    eprintln!("\n--- Server Location Counts ---");
    for srv in &parsed.servers {
        eprintln!(
            "  Server: {} ({} locations)",
            srv.server_name,
            srv.locations.len()
        );
        for loc in &srv.locations {
            eprintln!(
                "    [{}] path='{}' loc_type='{}' root_path='{}' upstream_id='{}' extra_params={}",
                srv.server_name,
                loc.path,
                loc.loc_type,
                loc.root_path,
                loc.upstream_id,
                loc.extra_params.len()
            );
        }
        let gen_srv = parsed_gen
            .servers
            .iter()
            .find(|g| g.server_name == srv.server_name);
        match gen_srv {
            Some(g) => {
                if g.locations.len() != srv.locations.len() {
                    eprintln!(
                        "  ❌ {} locations: original={}, generated={}",
                        srv.server_name,
                        srv.locations.len(),
                        g.locations.len()
                    );
                    // Show missing locations
                    for loc in &srv.locations {
                        let found = g.locations.iter().any(|l| l.path == loc.path);
                        if !found {
                            eprintln!("    ❌ MISSING location: {}", loc.path);
                        }
                    }
                } else {
                    // Show location details for debugging
                    for loc in &srv.locations {
                        let gen_loc = g.locations.iter().find(|l| l.path == loc.path);
                        if let Some(gl) = gen_loc {
                            if loc.root_path != gl.root_path {
                                eprintln!(
                                    "    ⚠️  {} root_path mismatch: orig='{}' gen='{}'",
                                    loc.path, loc.root_path, gl.root_path
                                );
                            }
                            if loc.extra_params.len() != gl.extra_params.len() {
                                eprintln!(
                                    "    ⚠️  {} extra_params count: orig={} gen={}",
                                    loc.path,
                                    loc.extra_params.len(),
                                    gl.extra_params.len()
                                );
                                // Show original extra_params
                                for ep in &loc.extra_params {
                                    eprintln!("      orig: {} {}", ep.name, ep.value);
                                }
                            }
                        }
                    }
                }
            }
            None => {}
        }
    }

    // Assert
    assert_eq!(
        parsed_gen.upstreams.len(),
        parsed.upstreams.len(),
        "Same upstream count"
    );
    assert_eq!(
        parsed_gen.servers.len(),
        parsed.servers.len(),
        "Same server count"
    );
    assert_eq!(
        parsed_gen.streams.len(),
        parsed.streams.len(),
        "Same stream count"
    );
}

/// Generic round-trip test for any nginx config file
fn round_trip_test_config(filename: &str) {
    use std::io::Write;

    let test_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("testdata");
    let path = test_dir.join(filename);

    if !path.exists() {
        eprintln!("⚠️  File not found: {}", filename);
        return;
    }

    let original = std::fs::read_to_string(&path).unwrap_or_default();
    if original.is_empty() {
        eprintln!("⚠️  Empty file: {}", filename);
        return;
    }

    eprintln!("\n========== Testing {} ==========", filename);
    eprintln!(
        "Size: {} bytes, {} lines",
        original.len(),
        original.lines().count()
    );

    // Skip generated files
    if filename.contains("_generated") {
        eprintln!("⏭️  Skipping generated file");
        return;
    }

    // Step 1: Parse
    let parsed = match supertool_core::logic::nginx_parser::parse_nginx_config(&original) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("❌ Parse failed: {}", e);
            panic!("{} failed to parse: {}", filename, e);
        }
    };

    eprintln!(
        "Parsed: {} upstreams, {} servers, {} http_params, {} basic_settings, {} streams, {} locations total",
        parsed.upstreams.len(),
        parsed.servers.len(),
        parsed.http_params.len(),
        parsed.basic_settings.len(),
        parsed.streams.len(),
        parsed
            .servers
            .iter()
            .map(|s| s.locations.len())
            .sum::<usize>()
    );

    // Step 2: Insert into DB
    let (conn, preset_id) = setup_empty_db_for_import();
    insert_parsed_to_db(&conn, &preset_id, &parsed);

    // Step 3: Generate
    let generated =
        match supertool_core::logic::nginx_generator::generate_nginx_config(&conn, &preset_id) {
            Ok(g) => g,
            Err(e) => {
                eprintln!("❌ Generate failed: {}", e);
                panic!("{} failed to generate: {}", filename, e);
            }
        };

    // Step 4: Parse generated
    let parsed_gen = match supertool_core::logic::nginx_parser::parse_nginx_config(&generated) {
        Ok(p) => p,
        Err(e) => {
            panic!("{} generated config parse error: {}", filename, e);
        }
    };

    // Compare counts
    let upstream_match = parsed_gen.upstreams.len() == parsed.upstreams.len();
    let server_match = parsed_gen.servers.len() == parsed.servers.len();
    let stream_match = parsed_gen.streams.len() == parsed.streams.len();
    let http_param_match = parsed_gen.http_params.len() == parsed.http_params.len();
    let basic_match = parsed_gen.basic_settings.len() == parsed.basic_settings.len();

    // Count total locations
    let orig_locs = parsed
        .servers
        .iter()
        .map(|s| s.locations.len())
        .sum::<usize>();
    let gen_locs = parsed_gen
        .servers
        .iter()
        .map(|s| s.locations.len())
        .sum::<usize>();
    let loc_match = orig_locs == gen_locs;

    eprintln!(
        "Result: upstreams {} | servers {} | streams {} | http_params {} | basic {} | locations {}",
        if upstream_match { "✅" } else { "❌" },
        if server_match { "✅" } else { "❌" },
        if stream_match { "✅" } else { "❌" },
        if http_param_match { "✅" } else { "❌" },
        if basic_match { "✅" } else { "❌" },
        if loc_match { "✅" } else { "❌" }
    );

    if !upstream_match {
        eprintln!(
            "  Upstreams: orig={}, gen={}",
            parsed.upstreams.len(),
            parsed_gen.upstreams.len()
        );
    }
    if !server_match {
        eprintln!(
            "  Servers: orig={}, gen={}",
            parsed.servers.len(),
            parsed_gen.servers.len()
        );
    }
    if !stream_match {
        eprintln!(
            "  Streams: orig={}, gen={}",
            parsed.streams.len(),
            parsed_gen.streams.len()
        );
    }
    if !loc_match {
        eprintln!("  Locations: orig={}, gen={}", orig_locs, gen_locs);
        // Show per-server breakdown
        for srv in &parsed.servers {
            let gen_srv = parsed_gen
                .servers
                .iter()
                .find(|g| g.server_name == srv.server_name);
            let gen_count = gen_srv.map(|g| g.locations.len()).unwrap_or(0);
            if srv.locations.len() != gen_count {
                eprintln!(
                    "    Server '{}': orig={} locs, gen={} locs",
                    srv.server_name,
                    srv.locations.len(),
                    gen_count
                );
            }
        }
    }

    // Write generated for inspection
    let gen_filename = filename.replace(".conf", "_generated.conf");
    let out_path = test_dir.join(&gen_filename);
    let mut f = std::fs::File::create(&out_path).unwrap();
    f.write_all(generated.as_bytes()).unwrap();

    // Assert
    assert!(upstream_match, "{}: upstream count mismatch", filename);
    assert!(server_match, "{}: server count mismatch", filename);
    assert!(stream_match, "{}: stream count mismatch", filename);
    assert!(loc_match, "{}: location count mismatch", filename);
}



/// `proxy_pass https://…` 的协议信息在「解析 → 入库」后仍要保留。
///
/// 澄清（避免夸大）：**生成结果本身不会因此丢协议**——解析器把完整 URL
/// （含 `https://`）存进了 `location.value`，生成端首分支 `upstream_type == 0
/// && !value.is_empty()` 会原样输出 value，协议由 value 兜住。
///
/// 真实缺口在**编辑路径**：UI 的负载均衡分支（locType=2）只填
/// `upstreamId`/`upstreamPath`，**没有 value 输入**，故 value 为空、走第二分支，
/// 此时协议完全由 `upstream_type` 决定。而 `ParsedLocation` 原先无该字段、
/// 导入路径又硬编码 0，于是「导入 → 在 UI 里改选 upstream → 保存」会变成 http。
#[test]
fn test_proxy_pass_protocol_round_trip() {
    let text = r#"
http {
  upstream backend { server 127.0.0.1:8000; }
  server {
    listen 80;
    server_name t.com;
    location / {
        proxy_pass https://backend/api;
    }
    location /plain {
        proxy_pass http://backend/plain;
    }
  }
}
"#;
    // ① 解析：协议要落到 upstream_type
    let parsed = supertool_core::logic::nginx_parser::parse_nginx_config(text).unwrap();
    let https_loc = parsed.servers[0]
        .locations
        .iter()
        .find(|l| l.path == "/")
        .expect("应有 location /");
    assert_eq!(
        https_loc.upstream_type, 1,
        "proxy_pass https://… 解析后 upstream_type 应为 1（原先是缺字段/恒 0）"
    );
    let http_loc = parsed.servers[0]
        .locations
        .iter()
        .find(|l| l.path == "/plain")
        .expect("应有 location /plain");
    assert_eq!(http_loc.upstream_type, 0, "http:// 应为 0");

    // ② 生成：协议不能丢
    let (conn, preset_id) = setup_empty_db_for_import();
    insert_parsed_to_db(&conn, &preset_id, &parsed);
    let generated =
        supertool_core::logic::nginx_generator::generate_nginx_config(&conn, &preset_id).unwrap();
    assert!(
        generated.contains("proxy_pass https://backend/api;"),
        "https 协议在往返后不得丢失:\n{}", generated
    );
    assert!(
        generated.contains("proxy_pass http://backend/plain;"),
        "http 协议应保持:\n{}", generated
    );
}


/// **生产导入路径**的协议保真（与上一条互补：上一条经测试 helper，
/// 本条的 import_nginx_config 是 GUI/CLI/MCP 实际调用的入口）。
///
/// 这条测试是有必要的：测试 helper 与生产路径是**两套实现**，
/// 曾经 helper 正确而生产路径硬编码 upstream_type=0（反之亦有先例）。
#[test]
fn test_production_import_preserves_proxy_pass_protocol() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let dir = std::env::temp_dir().join(format!("nx_imp_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("t.db");
        let _ = std::fs::remove_file(&db_path);
        let db = supertool_core::db::Database::new(&db_path).unwrap();
        let core = supertool_core::CoreService::new(db, dir.clone());

        let preset_id = core
            .add_nginx_preset(supertool_core::db::nginx::NginxPreset {
                id: String::new(),
                name: "imp".into(),
                server_id: String::new(),
                config_path: "/etc/nginx/nginx.conf".into(),
                description: String::new(),
                group_name: String::new(),
                is_active: true,
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
            })
            .await
            .unwrap()
            .data
            .unwrap()
            .id;

        let text = r#"
http {
  upstream backend { server 127.0.0.1:8000; }
  server {
    listen 80;
    server_name t.com;
    location /s {
        proxy_pass https://backend/api;
    }
  }
}
"#;
        core.import_nginx_config(&preset_id, text).await.unwrap();

        let generated = core.generate_nginx_config(&preset_id).await.unwrap().data.unwrap();
        assert!(
            generated.contains("proxy_pass https://backend/api;"),
            "生产导入路径同样不得丢失 https 协议:\n{}", generated
        );
    });
}


/// `cert_target_server_id` 必须解析出**签发/续签实际会操作的那台服务器**。
///
/// 这是 Issue/Renew 审批门禁的基础：门禁查的是「这台机器是否标记为生产」，
/// 若解析结果与实际执行目标不一致，门禁就会**放行错误的机器**（或误拦）。
/// 解析规则（与 `resolve_cert_server_id` 同源，不能各写一份）：
///   证书自带 serverId 优先；为空则回落到所属 preset 的 serverId。
#[tokio::test]
async fn test_cert_target_server_id_matches_operation_target() {
    use supertool_core::db::nginx::*;
    use supertool_core::logic::CoreService;

    let db_path = std::env::temp_dir().join(format!("ng_cert_srv_{}.db", uuid::Uuid::new_v4()));
    let db = supertool_core::db::Database::new(&db_path).expect("create db");
    let dir = std::env::temp_dir().join(format!("ng_cert_srv_dir_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let svc = CoreService::new(db, dir.clone());

    let now = "2026-01-01T00:00:00Z".to_string();
    svc.db_write(|conn| -> Result<(), String> {
        conn.execute(
            "INSERT INTO servers (id,name,host,port,username,requiresApproval,createdAt,updatedAt)
             VALUES ('srv-prod','生产机','127.0.0.1',22,'root',1,'n','n')",
            [],
        ).map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO servers (id,name,host,port,username,requiresApproval,createdAt,updatedAt)
             VALUES ('srv-dev','测试机','127.0.0.1',22,'root',0,'n','n')",
            [],
        ).map_err(|e| e.to_string())?;
        Ok(())
    }).expect("db_write").expect("insert servers");

    // 预设绑定到「生产机」
    let preset = svc
        .add_nginx_preset(NginxPreset {
            id: String::new(),
            name: "p1".into(),
            server_id: "srv-prod".into(),
            config_path: "/etc/nginx/nginx.conf".into(),
            description: String::new(),
            group_name: String::new(),
            is_active: true,
            created_at: now.clone(),
            updated_at: now.clone(),
        })
        .await
        .unwrap()
        .data
        .unwrap();

    // 情况 A：证书**未填** serverId（真实库里该列全为空）→ 应回落到 preset 的服务器
    let c1 = NginxCert::manual(
        "cert-fallback".into(),
        preset.id.clone(),
        "a.example.com".into(),
        String::new(),
        String::new(),
        String::new(),
        now.clone(),
    );
    svc.add_nginx_cert(&c1).await.ok();
    let got = svc.cert_target_server_id("cert-fallback").await;
    assert_eq!(
        got.as_deref(),
        Ok("srv-prod"),
        "serverId 为空时应回落到 preset 的服务器（否则门禁会漏拦生产机），实际: {:?}",
        got
    );

    // 情况 B：证书自带 serverId → 以证书为准
    let mut c2 = NginxCert::manual(
        "cert-own".into(),
        preset.id.clone(),
        "b.example.com".into(),
        String::new(),
        String::new(),
        String::new(),
        now.clone(),
    );
    c2.server_id = "srv-dev".into();
    svc.add_nginx_cert(&c2).await.ok();
    assert_eq!(
        svc.cert_target_server_id("cert-own").await.as_deref(),
        Ok("srv-dev"),
        "证书自带 serverId 时应以证书为准"
    );

    // 情况 C：不存在的证书 → 报错（不能静默返回空串，否则门禁形同虚设）
    assert!(
        svc.cert_target_server_id("nope").await.is_err(),
        "证书不存在时必须报错，不能放行"
    );
}

#[test]
fn test_all_nginx_configs() {
    let configs = [
        "nginx.conf",
        "nginx_simple.conf",
        "nginx_production.conf",
        "nginx_prod2.conf",
        "nginx_prod3.conf",
        "nginx_single_domain.conf",
        "nginx_multi_domain.conf",
        "nginx_reverse_proxy.conf",
        "nginx_port_forward.conf",
        "nginx_complex_app.conf",
    ];

    for config in &configs {
        round_trip_test_config(config);
    }

    eprintln!("\n========== All configs tested ==========");
}

// ============================================================================
// P0-4 回归测试：upstream server 参数「显式等于默认值」必须被忠实复现
// ============================================================================
//
// 背景：生成器原先用 `值 != 默认值` 决定是否输出参数，导致用户显式写的
// `max_fails=3`（恰等于默认值 3）被静默丢弃，配置无法忠实复现。
// 该缺陷曾长期未被发现：既有集成测试只校验「生成结果可解析回同结构」，
// 不校验「生成文本是否忠实于输入」。
//
// 修复：引入 *_explicit 标记，区分「用户没填」与「用户填了默认值」。

/// 显式填写 max_fails=3（等于默认值）时，必须原样输出
#[test]
fn test_p04_explicit_default_max_fails_is_emitted() {
    let (conn, preset_id) = setup_full_db();

    // 模拟「用户显式填了 max_fails=3」：值与默认值相同，但 explicit=true
    conn.execute(
        "UPDATE nginx_upstream_servers SET maxFails = 3, maxFailsExplicit = 1 WHERE id = 'us-1'",
        [],
    )
    .unwrap();

    let generated =
        supertool_core::logic::nginx_generator::generate_nginx_config(&conn, &preset_id).unwrap();

    // 找到 us-1 对应的 server 行并断言 max_fails=3 出现
    let line = generated
        .lines()
        .find(|l| l.contains("max_fails=3"))
        .unwrap_or_else(|| {
            panic!(
                "P0-4 回归：显式的 max_fails=3 被丢弃。生成内容:\n{}",
                generated
            )
        });
    assert!(
        line.contains("max_fails=3"),
        "max_fails=3 未出现在行内: {}",
        line
    );
}

/// 未显式填写且等于默认值时，不应输出（保持配置简洁，行为不变）
#[test]
fn test_p04_non_explicit_default_max_fails_is_suppressed() {
    let (conn, preset_id) = setup_full_db();

    conn.execute(
        "UPDATE nginx_upstream_servers SET maxFails = 3, maxFailsExplicit = 0 WHERE id = 'us-1'",
        [],
    )
    .unwrap();

    let generated =
        supertool_core::logic::nginx_generator::generate_nginx_config(&conn, &preset_id).unwrap();

    // 逐行检查：us-1 是 10.0.0.1:8080，未显式时不应输出 max_fails=3
    let offending: Vec<&str> = generated
        .lines()
        .filter(|l| {
            l.trim_start().starts_with("server ")
                && l.contains("10.0.0.1:8080")
                && l.contains("max_fails=3")
        })
        .collect();
    assert!(
        offending.is_empty(),
        "非显式的默认 max_fails 不应输出，但出现了: {:?}",
        offending
    );
}

/// 完整往返：解析含 max_fails=3 的配置 → 生成 → 仍含 max_fails=3
#[test]
fn test_p04_round_trip_preserves_explicit_default() {
    let src = r#"
events { worker_connections 1024; }
http {
    upstream backend {
        server 10.0.0.1:8080 weight=5 max_fails=3 fail_timeout=30s;
    }
    server {
        listen 80;
        server_name example.com;
        location / {
            proxy_pass http://backend;
        }
    }
}
"#;

    let parsed = supertool_core::logic::nginx_parser::parse_nginx_config(src).unwrap();
    let srv = &parsed.upstreams[0].servers[0];
    assert!(
        srv.max_fails_explicit,
        "解析器应标记 max_fails 为显式填写"
    );
    assert_eq!(srv.max_fails, 3);

    // 存入库后再生成，确认往返不丢失
    let (conn, preset_id) = setup_full_db();
    conn.execute(
        "UPDATE nginx_upstream_servers SET maxFails = ?1, maxFailsExplicit = ?2 WHERE id = 'us-1'",
        rusqlite::params![srv.max_fails, srv.max_fails_explicit as i64],
    )
    .unwrap();

    let generated =
        supertool_core::logic::nginx_generator::generate_nginx_config(&conn, &preset_id).unwrap();
    assert!(
        generated.contains("max_fails=3"),
        "往返后 max_fails=3 丢失。生成内容:\n{}",
        generated
    );
}

// ============================================================================
// B 领域回归测试：upstream 节点保真
// ============================================================================

/// IPv6 upstream 节点必须用方括号包裹，否则生成非法 nginx 语法
/// （`2001:db8::1:8080` 是歧义字面量，会导致 nginx -t 失败并触发部署回滚）
#[test]
fn test_ipv6_upstream_node_is_bracketed() {
    let src = r#"
http {
    upstream backend {
        server [2001:db8::1]:8080 weight=5;
        server [::1]:9090;
    }
}
"#;
    let parsed = supertool_core::logic::nginx_parser::parse_nginx_config(src).unwrap();
    assert_eq!(parsed.upstreams[0].servers[0].address, "2001:db8::1");
    assert_eq!(parsed.upstreams[0].servers[0].port, 8080);

    let (conn, preset_id) = setup_full_db();
    conn.execute("DELETE FROM nginx_upstream_servers", []).unwrap();
    for (i, s) in parsed.upstreams[0].servers.iter().enumerate() {
        conn.execute(
            "INSERT INTO nginx_upstream_servers (id, upstreamId, address, port, weight, maxFails, failTimeout, maxConns, backup, down, sort, enabled, param)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
            rusqlite::params![format!("us-v6-{}", i), "up-1", s.address, s.port, 5, 3, "10s", 0, 0, 0, i as i64, 1, ""],
        ).unwrap();
    }

    let generated =
        supertool_core::logic::nginx_generator::generate_nginx_config(&conn, &preset_id).unwrap();

    assert!(
        generated.contains("[2001:db8::1]:8080"),
        "IPv6 节点必须方括号包裹，实际:\n{}",
        generated
    );
    assert!(
        generated.contains("[::1]:9090"),
        "IPv6 缩写形态也必须方括号包裹，实际:\n{}",
        generated
    );
    // 反向：不得出现未包裹的形态
    assert!(
        !generated.contains("server 2001:db8::1:8080"),
        "出现了未包裹的 IPv6 节点（nginx 非法）:\n{}",
        generated
    );
}

/// upstream 策略为自由字符串，非白名单值不得被丢弃
#[test]
fn test_upstream_strategy_free_text_is_preserved() {
    for (src_strategy, expect) in [
        ("least_time header", "least_time header;"),
        ("hash $request_uri consistent", "hash $request_uri consistent;"),
        ("random two least_conn", "random two least_conn;"),
        ("ip_hash", "ip_hash;"),
    ] {
        // 注意：nginx 要求策略指令以分号结尾，否则会吞掉后续指令
        let src = format!(
            "http {{\n    upstream backend {{\n        {};\n        server 10.0.0.1:8080;\n    }}\n}}\n",
            src_strategy
        );
        let parsed = supertool_core::logic::nginx_parser::parse_nginx_config(&src).unwrap();
        assert_eq!(
            parsed.upstreams[0].strategy, src_strategy,
            "解析器应完整保留策略文本"
        );

        let (conn, preset_id) = setup_full_db();
        conn.execute(
            "UPDATE nginx_upstreams SET strategy = ?1 WHERE id = 'up-1'",
            rusqlite::params![parsed.upstreams[0].strategy],
        )
        .unwrap();

        let generated =
            supertool_core::logic::nginx_generator::generate_nginx_config(&conn, &preset_id)
                .unwrap();
        assert!(
            generated.contains(expect),
            "策略 `{}` 应原样输出为 `{}`，实际:\n{}",
            src_strategy,
            expect,
            generated
        );
    }
}

// ============================================================================
// B 领域调查：server 级未识别指令（如 ssl_ciphers）是否丢失
// ============================================================================

// ============================================================================
// 测试基建回归：server 级未识别指令必须能落到 paramJson 并原样生成
// ============================================================================
//
// 背景：insert_parsed_to_db 曾把 server 的 paramJson 硬编码为 ""，
// 导致 ssl_ciphers / client_max_body_size / if 块这类"未识别指令"
// 在往返测试中被静默丢弃，测试却全绿——掩盖了真实生成能力。
// 本测试锁定该路径：解析出的 extra_params 必须能落库并生成回来。

#[test]
fn test_server_extra_params_survive_round_trip() {
    let src = r#"
http {
    server {
        listen 443 ssl;
        server_name example.com;
        ssl_certificate /etc/nginx/ssl/fullchain.pem;
        ssl_certificate_key /etc/nginx/ssl/privkey.pem;
        ssl_ciphers HIGH:!aNULL:!MD5;
        client_max_body_size 20M;
        location / { root /var/www/html; }
    }
}
"#;
    let parsed = supertool_core::logic::nginx_parser::parse_nginx_config(src).unwrap();
    let srv = &parsed.servers[0];

    // 解析阶段必须捕获为 extra_params
    for expect in ["ssl_ciphers", "client_max_body_size"] {
        assert!(
            srv.extra_params.iter().any(|e| e.name == expect),
            "解析器应把 {} 捕获为 extra_params",
            expect
        );
    }

    // 走完整往返：解析 → 落库 → 生成
    let (conn, preset_id) = setup_empty_db_for_import();
    insert_parsed_to_db(&conn, &preset_id, &parsed);
    let generated =
        supertool_core::logic::nginx_generator::generate_nginx_config(&conn, &preset_id).unwrap();

    for expect in ["ssl_ciphers", "client_max_body_size"] {
        assert!(
            generated.contains(expect),
            "server 级指令 {} 应在生成结果中保留，实际:\n{}",
            expect,
            generated
        );
    }
}

// ============================================================================
// upstream 节点健康监控（对齐 nginxWebUI Upstream.monitor / monitorStatus）
// ============================================================================

/// monitorStatus 列存在且默认 -1（未检测），可回写 0/1
#[test]
fn test_upstream_monitor_status_round_trip() {
    let (conn, _preset_id) = setup_full_db();

    // 初始默认 -1
    let v: i64 = conn
        .query_row(
            "SELECT monitorStatus FROM nginx_upstream_servers WHERE id='us-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(v, -1, "新节点 monitorStatus 应为 -1（未检测）");

    // 模拟探测回写
    conn.execute(
        "UPDATE nginx_upstream_servers SET monitorStatus=1 WHERE id='us-1'",
        [],
    )
    .unwrap();
    let v: i64 = conn
        .query_row(
            "SELECT monitorStatus FROM nginx_upstream_servers WHERE id='us-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(v, 1, "探测可达应回写 1");

    // 旧库 NULL 兼容：row mapper 应给 -1 而非 panic
    conn.execute("UPDATE nginx_upstream_servers SET monitorStatus=NULL WHERE id='us-1'", [])
        .unwrap();
    let servers = supertool_core::db::nginx::get_upstream_servers(&conn, "up-1").unwrap();
    assert_eq!(servers[0].monitor_status, -1, "NULL 应映射为 -1");
}

// ============================================================================
// 节点监控开关（对齐 nginxWebUI Upstream.monitor）：默认关，开启后才探测
// ============================================================================

/// monitor 默认 false，且能持久化为 true（防止对未授权节点发起探测）
#[test]
fn test_upstream_monitor_flag_default_and_persist() {
    let (conn, _preset_id) = setup_full_db();

    // 默认应为 0（关）—— monitor 是 upstream 级开关
    let ups = supertool_core::db::nginx::get_upstreams_by_preset(&conn, "integration-test-preset")
        .unwrap();
    assert!(
        ups.iter().all(|u| !u.monitor),
        "新建的 upstream 默认不应开启节点监控（避免对未授权节点发起探测）"
    );

    // 开启后持久化
    conn.execute("UPDATE nginx_upstreams SET monitor=1 WHERE id='up-1'", [])
        .unwrap();
    let ups = supertool_core::db::nginx::get_upstreams_by_preset(&conn, "integration-test-preset")
        .unwrap();
    let up1 = ups.iter().find(|u| u.id == "up-1").expect("应有 up-1");
    assert!(up1.monitor, "monitor=1 应被读回为 true");
}

// ============================================================================
// 多服务器同步（一键同步）：目标解析与去重
// ============================================================================

/// set/get preset targets 往返，且删除 preset 时级联清理
#[test]
fn test_preset_targets_crud_and_cascade() {
    let (conn, preset_id) = setup_full_db();

    // 初始为空
    let t0 = supertool_core::db::nginx::get_preset_targets(&conn, &preset_id).unwrap();
    assert!(t0.is_empty(), "初始不应有同步目标");

    // 写入两个目标
    let now = "2025-06-01T00:00:00Z";
    let targets = vec![
        supertool_core::db::nginx::NginxPresetTarget {
            id: "pt-1".into(),
            preset_id: preset_id.to_string(),
            server_id: "srv-2".into(),
            config_path: String::new(),
            sort: 0,
            created_at: now.into(),
        },
        supertool_core::db::nginx::NginxPresetTarget {
            id: "pt-2".into(),
            preset_id: preset_id.to_string(),
            server_id: "srv-3".into(),
            config_path: "/etc/nginx/nginx.conf".into(),
            sort: 1,
            created_at: now.into(),
        },
    ];
    supertool_core::db::nginx::set_preset_targets(&conn, &preset_id, &targets).unwrap();

    let got = supertool_core::db::nginx::get_preset_targets(&conn, &preset_id).unwrap();
    assert_eq!(got.len(), 2, "应读回 2 个目标");
    assert_eq!(got[0].server_id, "srv-2");
    assert_eq!(got[1].config_path, "/etc/nginx/nginx.conf");

    // 整体替换：只留一个
    let one = vec![supertool_core::db::nginx::NginxPresetTarget {
        id: "pt-3".into(),
        preset_id: preset_id.to_string(),
        server_id: "srv-9".into(),
        config_path: String::new(),
        sort: 0,
        created_at: now.into(),
    }];
    supertool_core::db::nginx::set_preset_targets(&conn, &preset_id, &one).unwrap();
    let got = supertool_core::db::nginx::get_preset_targets(&conn, &preset_id).unwrap();
    assert_eq!(got.len(), 1, "整体替换后应只剩 1 个");
    assert_eq!(got[0].server_id, "srv-9");

    // 级联：删 preset 后目标应一并清除（preset 删除是手动级联，新增表必须列进去）
    // 注意 delete_nginx_preset 走 Database（含事务），需用临时库文件
    drop(conn);
    let tmp = std::env::temp_dir().join(format!("nginx_targets_{}.db", uuid::Uuid::new_v4()));
    let mut db = supertool_core::db::Database::new(&tmp).expect("建库");
    db.conn()
        .execute(
            "INSERT INTO nginx_presets (id,name,serverId,configPath,description,groupName,isActive,createdAt,updatedAt)
             VALUES (?1,'t','srv-1','/etc/nginx/nginx.conf','','',1,'t','t')",
            rusqlite::params![preset_id],
        )
        .unwrap();
    supertool_core::db::nginx::set_preset_targets(db.conn(), &preset_id, &one).unwrap();
    assert_eq!(
        supertool_core::db::nginx::get_preset_targets(db.conn(), &preset_id)
            .unwrap()
            .len(),
        1
    );

    let resp = supertool_core::db::nginx::delete_nginx_preset(&mut db, &preset_id);
    assert!(resp.success, "删除 preset 应成功");
    let after = supertool_core::db::nginx::get_preset_targets(db.conn(), &preset_id).unwrap();
    assert!(
        after.is_empty(),
        "删除 preset 后同步目标必须级联清理（否则残留孤儿行）"
    );
    drop(db);
    let _ = std::fs::remove_file(&tmp);
}

// ============================================================================
// ACME 证书：schema 与凭据加密（安全关键）
// ============================================================================

/// 凭据落库必须加密，读取时解密还原；且不得污染空字段
#[test]
fn test_cert_dns_credentials_encrypted_at_rest() {
    let (conn, preset_id) = setup_full_db();

    let mut cert = supertool_core::db::nginx::NginxCert::manual(
        "cert-acme".into(),
        preset_id.clone(),
        "acme-test".into(),
        String::new(),
        String::new(),
        "example.com".into(),
        "2025-06-01T00:00:00Z".into(),
    );
    cert.cert_type = 1; // ACME
    cert.dns_type = "ali".into();
    cert.encryption = "RSA".into();
    cert.auto_renew = true;
    cert.ali_key = "LTAI_SECRET_KEY_ID".into();
    cert.ali_secret = "SUPER_SECRET_VALUE".into();
    // 未填写的服务商凭据应保持为空，不应被写成密文空串
    cert.cf_token = String::new();

    // 模拟 add_nginx_cert 的加密步骤（encrypt_cert_secrets 是私有函数，
    // 此处直接用等价逻辑验证落库/读回的行为）
    let mut to_store = cert.clone();
    for field in supertool_core::db::nginx::CERT_SECRET_FIELDS {
        let cur = to_store.secret_by_name(field).unwrap_or_default().to_string();
        if cur.is_empty() { continue; }
        let enc = supertool_core::encryption::encrypt_password_sync(&cur).unwrap();
        to_store.set_secret_by_name(field, enc);
    }

    supertool_core::db::nginx::add_nginx_cert(&conn, &to_store).unwrap();

    // 直接读库：应为密文（不等于明文）
    let raw = supertool_core::db::nginx::get_certs_by_preset(&conn, &preset_id).unwrap();
    let stored = raw.iter().find(|c| c.id == "cert-acme").expect("应有 cert-acme");
    assert_ne!(
        stored.ali_secret, "SUPER_SECRET_VALUE",
        "凭据绝不可以明文落库"
    );
    assert!(
        !stored.ali_secret.is_empty(),
        "已填写的凭据应被加密保存（非空）"
    );
    assert!(
        stored.cf_token.is_empty(),
        "未填写的凭据应保持为空，不应被写成密文空串"
    );

    // 解密还原
    let mut back = stored.clone();
    for field in supertool_core::db::nginx::CERT_SECRET_FIELDS {
        let cur = back.secret_by_name(field).unwrap_or_default().to_string();
        if cur.is_empty() { continue; }
        let plain = supertool_core::encryption::try_decrypt_password(&cur);
        back.set_secret_by_name(field, plain);
    }
    assert_eq!(back.ali_secret, "SUPER_SECRET_VALUE", "解密应还原明文");
    assert_eq!(back.ali_key, "LTAI_SECRET_KEY_ID");

    // ACME 字段往返
    assert_eq!(stored.cert_type, 1);
    assert_eq!(stored.dns_type, "ali");
    assert!(stored.auto_renew);
    assert_eq!(stored.domain, "example.com");
}

/// 旧库（新列缺失/NULL）读取不应 panic，且有合理默认
#[test]
fn test_cert_new_columns_defaults() {
    let (conn, preset_id) = setup_full_db();
    // 模拟旧数据：只填旧列，新列留 DB 默认（迁移时 ALTER 加的是 NOT NULL DEFAULT，
    // 故实际库中不会是 NULL；这里显式验证「未设置 → 合理默认」）
    conn.execute(
        "INSERT INTO nginx_certs (id, presetId, name, pem, key, domain, createdAt)
         VALUES ('legacy','integration-test-preset','legacy','/a.pem','/a.key','old.com','t')",
        [],
    )
    .unwrap();

    let certs = supertool_core::db::nginx::get_certs_by_preset(&conn, &preset_id).unwrap();
    let c = certs.iter().find(|c| c.id == "legacy").expect("应能读出旧数据");
    assert_eq!(c.cert_type, 0, "NULL certType → 手动模式 0");
    assert_eq!(c.encryption, "RSA", "NULL encryption → RSA 默认");
    assert!(!c.auto_renew);
    assert_eq!(c.make_time, 0);
    assert!(c.dns_type.is_empty());
}

/// ACME 命令构造用的凭据必须是明文（库中是密文），
/// 否则 acme.sh 会拿到密文当 API Key，签发必然失败。
/// 本测试锁定「读回解密」这一层契约。
#[test]
fn test_cert_loads_decrypted_for_acme_command() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    supertool_core::db::init_db(&conn).unwrap();
    conn.execute(
        "INSERT INTO nginx_presets (id,name,serverId,configPath,description,groupName,isActive,createdAt,updatedAt)
         VALUES ('p1','t','srv-1','/etc/nginx/nginx.conf','','',1,'t','t')",
        [],
    ).unwrap();

    let mut cert = supertool_core::db::nginx::NginxCert::manual(
        "cert-1".into(), "p1".into(), "acme".into(),
        String::new(), String::new(), "a.com".into(), "t".into(),
    );
    cert.cert_type = 1;
    cert.dns_type = "ali".into();
    cert.ali_key = "PLAIN_KEY_123".into();
    cert.ali_secret = "PLAIN_SECRET_456".into();

    // 直接存密文（等价于 add_nginx_cert 的落库路径）
    let mut to_store = cert.clone();
    for f in supertool_core::db::nginx::CERT_SECRET_FIELDS {
        let cur = to_store.secret_by_name(f).unwrap_or_default().to_string();
        if cur.is_empty() { continue; }
        to_store.set_secret_by_name(f, supertool_core::encryption::encrypt_password_sync(&cur).unwrap());
    }
    supertool_core::db::nginx::add_nginx_cert(&conn, &to_store).unwrap();

    // 库中确实是密文
    let raw = supertool_core::db::nginx::get_cert_by_id(&conn, "cert-1").unwrap().unwrap();
    assert_ne!(raw.ali_secret, "PLAIN_SECRET_456", "落库应为密文");

    // 按 id 读取（ACME 路径用的就是这个）后解密可得明文，可安全用于构造命令
    let mut for_acme = raw.clone();
    for f in supertool_core::db::nginx::CERT_SECRET_FIELDS {
        let cur = for_acme.secret_by_name(f).unwrap_or_default().to_string();
        if cur.is_empty() { continue; }
        let plain = supertool_core::encryption::try_decrypt_password(&cur);
        for_acme.set_secret_by_name(f, plain);
    }
    assert_eq!(for_acme.ali_key, "PLAIN_KEY_123", "解密后应还原明文供 acme.sh 使用");
    assert_eq!(for_acme.ali_secret, "PLAIN_SECRET_456");

    // 用解密后的证书构造命令：凭据值只能出现在 heredoc(stdin)，不能在 argv
    let cmd = supertool_core::logic::nginx_acme::build_issue_cmd(&for_acme, "acme.sh").unwrap();
    let argv_part = cmd.rsplit("rm -f /tmp/.st_acme_env.$$; ").next().unwrap_or(&cmd);
    assert!(!argv_part.contains("PLAIN_SECRET_456"), "凭据泄露进 acme.sh 参数: {}", argv_part);
    // 凭据以 KEY='VALUE' 形式进 heredoc（单引号包裹防展开执行）
    assert!(
        cmd.contains("Ali_Secret='PLAIN_SECRET_456'"),
        "凭据应以明文、带引号进 heredoc"
    );
}

// ============================================================================
// 静态站点目录（www）
// ============================================================================

#[test]
fn test_www_dir_crud_and_cascade() {
    let tmp = std::env::temp_dir().join(format!("nginx_www_{}.db", uuid::Uuid::new_v4()));
    let mut db = supertool_core::db::Database::new(&tmp).expect("建库");
    let pid = "www-preset";
    db.conn()
        .execute(
            "INSERT INTO nginx_presets (id,name,serverId,configPath,description,groupName,isActive,createdAt,updatedAt)
             VALUES (?1,'t','srv-1','/etc/nginx/nginx.conf','','',1,'t','t')",
            rusqlite::params![pid],
        )
        .unwrap();

    let item = supertool_core::db::nginx::NginxWwwDir {
        id: "www-1".into(),
        preset_id: pid.into(),
        name: "官网".into(),
        dir: "/var/www/example".into(),
        descr: "静态站".into(),
        server_id: String::new(), // 跟随预设
        last_upload_at: String::new(),
        created_at: "t".into(),
    };
    supertool_core::db::nginx::add_nginx_www_dir(db.conn(), &item).unwrap();

    let got = supertool_core::db::nginx::get_www_dirs_by_preset(db.conn(), pid).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].dir, "/var/www/example");
    assert!(got[0].server_id.is_empty(), "未指定服务器时应为空（由预设回落）");

    // 更新
    let mut upd = item.clone();
    upd.name = "官网 v2".into();
    upd.last_upload_at = "2026-10-12 12:00:00".into();
    supertool_core::db::nginx::update_nginx_www_dir(db.conn(), &upd).unwrap();
    let one = supertool_core::db::nginx::get_www_dir_by_id(db.conn(), "www-1")
        .unwrap()
        .expect("应存在");
    assert_eq!(one.name, "官网 v2");
    assert_eq!(one.last_upload_at, "2026-10-12 12:00:00");

    // 级联：删除 preset 时静态站点记录一并清理
    let resp = supertool_core::db::nginx::delete_nginx_preset(&mut db, pid);
    assert!(resp.success, "删除 preset 应成功");
    let after = supertool_core::db::nginx::get_www_dirs_by_preset(db.conn(), pid).unwrap();
    assert!(
        after.is_empty(),
        "删除 preset 后静态站点记录必须级联清理（否则残留孤儿行）"
    );
    drop(db);
    let _ = std::fs::remove_file(&tmp);
}

// ============================================================================
// nginx 日志登记
// ============================================================================

#[test]
fn test_nginx_log_crud_and_cascade() {
    let tmp = std::env::temp_dir().join(format!("nginx_log_{}.db", uuid::Uuid::new_v4()));
    let mut db = supertool_core::db::Database::new(&tmp).expect("建库");
    let pid = "log-preset";
    db.conn()
        .execute(
            "INSERT INTO nginx_presets (id,name,serverId,configPath,description,groupName,isActive,createdAt,updatedAt)
             VALUES (?1,'t','srv-1','/etc/nginx/nginx.conf','','',1,'t','t')",
            rusqlite::params![pid],
        )
        .unwrap();

    let item = supertool_core::db::nginx::NginxLogEntry {
        id: "log-1".into(),
        preset_id: pid.into(),
        name: "access".into(),
        path: "/var/log/nginx/access.log".into(),
        log_type: "access".into(),
        descr: "主站访问日志".into(),
        server_id: String::new(),
        sort: 0,
        created_at: "t".into(),
    };
    supertool_core::db::nginx::add_nginx_log(db.conn(), &item).unwrap();

    let got = supertool_core::db::nginx::get_logs_by_preset(db.conn(), pid).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].path, "/var/log/nginx/access.log");
    assert_eq!(got[0].log_type, "access");

    // 更新
    let mut upd = item.clone();
    upd.log_type = "error".into();
    upd.path = "/var/log/nginx/error.log".into();
    supertool_core::db::nginx::update_nginx_log(db.conn(), &upd).unwrap();
    let one = supertool_core::db::nginx::get_log_by_id(db.conn(), "log-1")
        .unwrap()
        .expect("应存在");
    assert_eq!(one.log_type, "error");
    assert_eq!(one.path, "/var/log/nginx/error.log");

    // 级联
    let resp = supertool_core::db::nginx::delete_nginx_preset(&mut db, pid);
    assert!(resp.success);
    let after = supertool_core::db::nginx::get_logs_by_preset(db.conn(), pid).unwrap();
    assert!(after.is_empty(), "删除 preset 后日志登记必须级联清理");
    drop(db);
    let _ = std::fs::remove_file(&tmp);
}

/// tail 命令构造：路径引号与 ~ 展开必须与 log_stream 一致（复用同一实现）
#[test]
fn test_nginx_log_tail_cmd_quoting() {
    // nginx 侧的 build_nginx_log_tail_cmd 直接复用本函数，
    // 故此处校验的即是 nginx 日志 tail 的实际命令形状。
    let cmd = supertool_core::logic::log_stream::build_stream_command(&serde_json::json!({
        "logType": "file",
        "logPath": "/var/log/nginx/access.log",
        "maxLines": 200,
    }));
    assert!(cmd.starts_with("tail -n 200 -f"), "应生成 tail 命令: {}", cmd);
    assert!(cmd.contains("'/var/log/nginx/access.log'"), "路径应被单引号包裹");

    // 多路径（每行一个）
    let cmd2 = supertool_core::logic::log_stream::build_stream_command(&serde_json::json!({
        "logType": "file",
        "logPath": "/var/log/nginx/access.log\n/var/log/nginx/error.log",
        "maxLines": 50,
    }));
    assert!(cmd2.contains("access.log") && cmd2.contains("error.log"), "多路径都应包含");

    // 含单引号的路径必须被正确转义（防注入）
    let cmd3 = supertool_core::logic::log_stream::build_stream_command(&serde_json::json!({
        "logType": "file",
        "logPath": "/tmp/a'b.log",
        "maxLines": 10,
    }));
    assert!(cmd3.contains("'\\''"), "单引号应被转义: {}", cmd3);
}

/// 端到端注入验证：把 build_issue_cmd 生成的真实命令交给真实 sh 执行，
/// 断言凭据中的恶意 payload **没有**被执行。
/// （仅校验 env 注入段：把 acme.sh 换成读取变量并打印，避免真的调网络）
#[test]
fn test_generated_env_hydration_is_injection_safe_end_to_end() {
    let mut cert = supertool_core::db::nginx::NginxCert::manual(
        "c1".into(), "p1".into(), "t".into(),
        String::new(), String::new(), "a.com".into(), "t".into(),
    );
    cert.cert_type = 1;
    cert.dns_type = "ali".into();
    // 恶意 payload：若被 source 执行，会创建该文件
    let marker = std::env::temp_dir().join(format!("PWNED_{}", uuid::Uuid::new_v4()));
    let marker_s = marker.to_string_lossy().to_string();
    cert.ali_key = format!("abc$(touch {})", marker_s);
    cert.ali_secret = "plain".into();

    let full = supertool_core::logic::nginx_acme::build_issue_cmd(&cert, "ACME_SH_PLACEHOLDER").unwrap();

    // 只取 hydration 段 + 用一个只回显变量的假 acme.sh 替换真实调用
    let hydration = full.split("ACME_SH_PLACEHOLDER").next().unwrap_or(&full);
    let script = format!("{} echo \"KEY=$Ali_Key\"", hydration);

    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(&script)
        .output()
        .expect("应能执行 sh");

    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !marker.exists(),
        "命令替换被实际执行——存在命令注入！stdout={}",
        stdout
    );
    // 变量应被原样赋值（字面量），而不是被求值
    assert!(
        stdout.contains("abc$(touch"),
        "凭据应作为字面量赋值，实际 stdout={}",
        stdout
    );
    let _ = std::fs::remove_file(&marker);

    // 同时锁定 HOME 真实展开（若被引号包住会变成字面量 "$HOME"）
    let out2 = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!(r#"{} echo "RESOLVED=$HOME""#, hydration))
        .output()
        .expect("应能执行 sh");
    let home = String::from_utf8_lossy(&out2.stdout).to_string();
    assert!(
        home.contains("RESOLVED=/") && !home.contains("RESOLVED=$HOME"),
        "HOME 应展开为真实路径，实际: {}",
        home.trim()
    );
}

/// 端到端：生成的命令里恶意凭据不被执行，且 HOME 正常展开。
/// （回归防护：曾因给所有值统一加引号，把 HOME='$HOME' 变成字面量，
///  导致 acme.sh 状态目录错位。）
#[test]
fn test_generated_env_home_expands_and_payload_inert() {
    let mut cert = supertool_core::db::nginx::NginxCert::manual(
        "c1".into(), "p1".into(), "t".into(),
        String::new(), String::new(), "a.com".into(), "t".into(),
    );
    cert.cert_type = 1;
    cert.dns_type = "ali".into();
    cert.ali_key = "x$(touch /tmp/PWNED_HOMECASE)".into();
    cert.ali_secret = "s".into();

    let full = supertool_core::logic::nginx_acme::build_issue_cmd(&cert, "ACME_SH_X").unwrap();
    let hydration = full.split("ACME_SH_X").next().unwrap_or(&full);
    let script = format!("{} echo \"HOMEVAL=$HOME KVAL=$Ali_Key\"", hydration);

    let _ = std::fs::remove_file("/tmp/PWNED_HOMECASE");
    let out = std::process::Command::new("sh").arg("-c").arg(&script).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();

    assert!(
        !std::path::Path::new("/tmp/PWNED_HOMECASE").exists(),
        "payload 被执行了：{}",
        stdout
    );
    // HOME 应展开成真实路径（不含字面量 "$HOME"）
    assert!(
        stdout.contains("HOMEVAL=") && !stdout.contains("HOMEVAL=$HOME"),
        "HOME 未展开（会被 acme.sh 当字面量目录）：{}",
        stdout
    );
    assert!(
        stdout.contains("KVAL=x$(touch /tmp/PWNED_HOMECASE)"),
        "凭据应作为字面量保留：{}",
        stdout
    );
}

/// 签发/续签的写回必须保持「凭据只加密一层」。
///
/// 回写走 db 层 update_nginx_cert（原样写入），因为传入的 cert 来自
/// get_cert_by_id（库中已是密文）。若将来有人改用逻辑层
/// CoreService::update_nginx_cert（会再加密一次），凭据会被二次加密，
/// 解密只得一层 → acme.sh 拿到密文，签发静默失败。本测试锁定该不变量。
#[test]
fn test_issue_writeback_keeps_credentials_single_encrypted() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    supertool_core::db::init_db(&conn).unwrap();
    conn.execute(
        "INSERT INTO nginx_presets (id,name,serverId,configPath,description,groupName,isActive,createdAt,updatedAt)
         VALUES ('p1','t','srv-1','/etc/nginx/nginx.conf','','',1,'t','t')",
        [],
    ).unwrap();

    // 模拟落库路径：明文 → 加密 → 写入（等价 CoreService::add_nginx_cert）
    let mut plain = supertool_core::db::nginx::NginxCert::manual(
        "c1".into(), "p1".into(), "n".into(),
        String::new(), String::new(), "a.com".into(), "t".into(),
    );
    plain.cert_type = 1;
    plain.dns_type = "ali".into();
    plain.ali_key = "MY_KEY".into();
    plain.ali_secret = "MY_SECRET".into();

    let mut to_store = plain.clone();
    for f in supertool_core::db::nginx::CERT_SECRET_FIELDS {
        let cur = to_store.secret_by_name(f).unwrap_or_default().to_string();
        if cur.is_empty() { continue; }
        to_store.set_secret_by_name(f, supertool_core::encryption::encrypt_password_sync(&cur).unwrap());
    }
    supertool_core::db::nginx::add_nginx_cert(&conn, &to_store).unwrap();

    // 读回（密文）→ apply_issue_result → 原样写回（db 层，不再加密）
    let stored = supertool_core::db::nginx::get_cert_by_id(&conn, "c1").unwrap().unwrap();
    let enc_before = stored.ali_secret.clone();
    assert_ne!(enc_before, "MY_SECRET", "库中应为密文");

    let (updated, _pem, _key) =
        supertool_core::logic::nginx_acme::apply_issue_result(&stored, 123);
    assert_eq!(updated.ali_secret, enc_before, "回写对象不应改变凭据");

    supertool_core::db::nginx::update_nginx_cert(&conn, &updated).unwrap();
    let after = supertool_core::db::nginx::get_cert_by_id(&conn, "c1").unwrap().unwrap();
    assert_eq!(after.ali_secret, enc_before, "写回后密文应完全一致（未被二次加密）");

    // 且仍可正确解密回明文
    let decrypted = supertool_core::encryption::try_decrypt_password(&after.ali_secret);
    assert_eq!(decrypted, "MY_SECRET", "解密应还原明文，acme.sh 才能正确使用");
    assert_eq!(after.make_time, 123, "签发时间应已更新");
}

/// SFTP 删除路径护栏：根目录/过浅/穿越路径必须被拒。
/// 这是「服务端不假设调用方正确」的防线——`rm -rf '/'` 一旦发生即删整台服务器。
#[test]
fn test_sftp_delete_path_guard_blocks_dangerous_paths() {
    // 危险路径
    for bad in ["/", "//", "", "  ", "/tmp", "/etc", "relative/path", "/a/../etc"] {
        assert!(
            supertool_core::logic::nginx::validate_delete_path(bad).is_err(),
            "{:?} 必须被拒（rm -rf 该路径会造成严重后果）",
            bad
        );
    }
    // 正常 SFTP 路径（前端 currentPath + '/' + name 的产物）
    assert_eq!(
        supertool_core::logic::nginx::validate_delete_path("/var/www/site/dist").unwrap(),
        "/var/www/site/dist"
    );
    assert_eq!(
        supertool_core::logic::nginx::validate_delete_path("/home/user/logs/").unwrap(),
        "/home/user/logs"
    );
}

/// 审批只拦一层：Nginx 部署只认 `nginx_requires_approval`。
///
/// `servers.requiresApproval` 的语义是「这台机器禁止 server 类直连操作」，
/// **不得**穿透到 Nginx 部署（2026-11-25 用户明确要求；同类穿透此前导致
/// 「服务器开了审批、CICD 没开审批却无法部署」）。本测试直调 core 双向锁定：
/// 1. 只有服务器级标记 → 放行（错误只能来自后续 SSH 阶段）；
/// 2. 模块级开关打开 → 仍然拦截（一层之内不能失效）；
/// 3. 模块级开关 + confirmed=true → 放行。
#[tokio::test]
async fn test_nginx_deploy_gate_only_checks_module_switch() {
    use supertool_core::logic::CoreService;

    let db_path = std::env::temp_dir().join(format!("ng_gate_{}.db", uuid::Uuid::new_v4()));
    let db = supertool_core::db::Database::new(&db_path).expect("create db");
    let dir = std::env::temp_dir().join(format!("ng_gate_dir_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let svc = CoreService::new(db, dir.clone());

    svc.db_write(|conn| -> Result<(), String> {
        conn.execute(
            "INSERT INTO servers (id,name,host,port,username,requiresApproval,createdAt,updatedAt)
             VALUES ('srv-prod','生产机','127.0.0.1',22,'root',1,'n','n')",
            [],
        )
        .map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO servers (id,name,host,port,username,requiresApproval,createdAt,updatedAt)
             VALUES ('srv-dev','测试机','127.0.0.1',22,'root',0,'n','n')",
            [],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    })
    .expect("db_write")
    .expect("insert");

    // 1) 服务器级标记不得穿透：模块开关关闭时，生产机也必须放行。
    //    放行后会尝试 SSH（127.0.0.1 通常连不上），错误不得是审批相关。
    let prod = svc
        .deploy_nginx_config("srv-prod", "/etc/nginx/nginx.conf", "x", None)
        .await;
    if let Err(e) = prod {
        assert!(
            !e.contains("审批"),
            "服务器级 requiresApproval 不得穿透到 Nginx 部署，实际: {}",
            e
        );
    }

    // 2) 模块级开关打开：必须拦截，且错误来自 Nginx 自己的开关
    svc.set_setting("nginx_requires_approval", "true")
        .await
        .expect("set setting");
    let err = svc
        .deploy_nginx_config("srv-prod", "/etc/nginx/nginx.conf", "x", None)
        .await
        .expect_err("Nginx 开启部署审批后必须拒绝");
    assert!(
        err.contains("Nginx") && err.contains("部署审批"),
        "错误应指明 Nginx 模块级审批，实际: {}",
        err
    );

    // 2b) 模块级开关对全部目标一致生效（与服务器是否标记生产无关）
    let dev = svc
        .deploy_nginx_config("srv-dev", "/etc/nginx/nginx.conf", "x", None)
        .await
        .expect_err("模块级开关应对所有目标生效");
    assert!(
        dev.contains("Nginx") && dev.contains("部署审批"),
        "未标记生产的服务器同样受模块级开关约束，实际: {}",
        dev
    );

    // 3) confirmed=true（GUI 二次确认）放行——错误不应再是审批相关
    let confirmed = svc
        .deploy_nginx_config("srv-prod", "/etc/nginx/nginx.conf", "x", Some(true))
        .await;
    if let Err(e) = confirmed {
        assert!(
            !e.contains("审批"),
            "confirmed=true 时不应再被审批拦截，实际: {}",
            e
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_file(&db_path);
}

/// 主键兜底：CLI / 任何后端调用方传空 id 时，db 层必须自动生成。
///
/// 背景：GUI 由前端生成 id，掩盖了「db 层不生成 id」的事实；CLI 的
/// `nginx add` 传 `id: String::new()`，记录会以**空主键**落库——
/// 表现为无法编辑/删除，也无法按 id 关联子表（实际发生过）。
#[test]
fn test_add_functions_generate_id_when_empty() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    supertool_core::db::init_db(&conn).unwrap();

    // 需要 &mut Database，这里用文件库
    let path = std::env::temp_dir().join(format!("ngid_{}.db", uuid::Uuid::new_v4()));
    let mut db = supertool_core::db::Database::new(&path).unwrap();

    let now = "2025-01-01T00:00:00Z".to_string();
    let preset = supertool_core::db::nginx::NginxPreset {
        id: String::new(), // 模拟 CLI 传空
        name: "空id预设".into(),
        server_id: "s1".into(),
        config_path: "/etc/nginx/nginx.conf".into(),
        description: String::new(),
        group_name: String::new(),
        is_active: false,
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    let resp = supertool_core::db::nginx::add_nginx_preset(&mut db, preset);
    assert!(resp.success, "插入应成功: {:?}", resp.error);
    let saved = resp.data.expect("应回传生成的记录");
    assert!(
        !saved.id.trim().is_empty(),
        "预设 id 不应为空（空主键会导致无法编辑/删除）"
    );

    // 库中确实落了非空 id
    let stored: String = db
        .conn()
        .query_row("SELECT id FROM nginx_presets LIMIT 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(stored, saved.id, "落库 id 应与返回值一致");
    assert!(!stored.trim().is_empty());

    // 配置版本同样兜底
    let ver = supertool_core::db::nginx::NginxConfigVersion {
        id: String::new(),
        preset_id: saved.id.clone(),
        content: "worker_processes 1;".into(),
        checksum: "x".into(),
        comment: String::new(),
        is_current: true,
        created_at: now,
    };
    let vresp = supertool_core::db::nginx::add_config_version(&mut db, ver);
    assert!(vresp.success, "版本插入应成功: {:?}", vresp.error);
    let vsaved = vresp.data.expect("应回传版本");
    assert!(!vsaved.id.trim().is_empty(), "版本 id 不应为空");

    let _ = std::fs::remove_file(&path);
}

/// 验证 `add_nginx_location` 真的可用——源码注释称其有「列/参数不匹配」
/// （nginx_generator.rs:2114 因此改用裸 SQL）。若注释已过时，应能正常插入。
#[test]
fn test_add_nginx_location_works() {
    let path = std::env::temp_dir().join(format!("loc_{}.db", uuid::Uuid::new_v4()));
    let mut db = supertool_core::db::Database::new(&path).unwrap();

    let now = "2025-01-01T00:00:00Z".to_string();
    db.conn()
        .execute(
            "INSERT INTO nginx_presets (id,name,serverId,configPath,description,groupName,isActive,createdAt,updatedAt)
             VALUES ('p1','t','s1','/etc/nginx/nginx.conf','','',1,'n','n')",
            [],
        )
        .unwrap();
    let srv = supertool_core::db::nginx::NginxServer {
        id: "srv1".into(),
        preset_id: "p1".into(),
        proxy_type: 0,
        listen: "80".into(),
        ip: "".into(),
        def: false,
        ipv6: false,
        proxy_protocol: false,
        server_name: "a.com".into(),
        ssl: false,
        cert_id: "".into(),
        rewrite: false,
        rewrite_listen: "".into(),
        http2: 0,
        protocols: "".into(),
        password_id: "".into(),
        deny_allow: 0,
        deny_id: "".into(),
        allow_id: "".into(),
        proxy_upstream_id: "".into(),
        descr: "".into(),
        key: "".into(),
        pem: "".into(),
        enabled: true,
        sort: 0,
        param_json: "".into(),
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    supertool_core::db::nginx::add_nginx_server(db.conn(), &srv).expect("插 server");

    let loc = supertool_core::db::nginx::NginxLocation {
        id: "loc1".into(),
        server_id: "srv1".into(),
        enabled: true,
        path: "/api".into(),
        loc_type: 0,
        value: "http://127.0.0.1:9000".into(),
        upstream_type: 0,
        upstream_id: "".into(),
        upstream_path: "".into(),
        root_path: "".into(),
        root_page: "".into(),
        root_type: "".into(),
        header: false,
        websocket: false,
        cros: false,
        header_host: "".into(),
        return_url: "".into(),
        return_path: false,
        param_json: "".into(),
        sort: 0,
        descr: "".into(),
        created_at: now,
    };
    let r = supertool_core::db::nginx::add_nginx_location(db.conn(), &loc);
    assert!(
        r.is_ok(),
        "add_nginx_location 应能正常插入（若确有不匹配，错误应在此暴露）: {:?}",
        r.err()
    );
    let n: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM nginx_locations", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);

    let _ = std::fs::remove_file(&path);
}
