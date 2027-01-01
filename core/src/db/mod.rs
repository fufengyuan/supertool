use rusqlite::{Connection, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub mod alert;
pub mod assistant_skills;
pub mod cicd;
pub mod cicd_tables;
pub mod database;
pub mod git_repo;
pub mod im;
pub mod nginx;

pub mod projects;
pub mod servers;
pub mod db_connections;
pub mod user_totp;
pub mod web_users;
pub mod wireguard;
pub use cicd::*;

/// 打开库前自动快照（防升级/迁移把数据弄丢）。
///
/// ## 2026-12-03 重写（用户报障："开关关了还在不断自动备份"）
///
/// 原实现有四个真问题，实测把用户 820MB 的库在 1 分钟内复制了 5 份（4GB）：
///
/// 1. **不可关闭**：无条件执行，**没有任何设置项控制**。用户在界面上关掉的是
///    「数据备份」里的自动备份（`auto_backup_*`），是**另一个功能**，
///    两者毫无关系 —— 这就是"开关是假的"的真实原因。
/// 2. **不限频**：每次 `Database::new()` 都复制一份。一次启动里若有多条
///    打开路径（首屏、后台任务、Web 服务各自建库），1 分钟内就会堆出好几份。
/// 3. **不防大库**：只要求 >100KB 就复制。主库到 820MB 时，5 份就是 4GB。
/// 4. **`fs::copy` 阻塞**：复制 820MB 期间启动界面卡住。
///
/// ## 新规则
///
/// - **可关闭**：同目录放 `.no-auto-bak` 文件即禁用（不需要能读库——
///   本函数在连接打开**之前**运行，查不了 `settings` 表，所以用文件标记）。
/// - **限频**：同一分钟内最多一份（用已存在的快照文件名判断，不依赖额外状态）。
/// - **大库上限**：超过 [`MAX_SNAPSHOT_BYTES`] 不再快照（复制成本 >> 收益，
///   且大库应当用「数据备份」功能做完整备份，而不是悄悄复制）。
/// - **数量**：保留 5 份不变。
/// - 任何失败都静默忽略——绝不能因为备份问题导致主库打不开。
fn snapshot_before_open(path: &Path) {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(_) => return, // 库不存在（新库）→ 无需备份
    };
    const MIN_BYTES: u64 = 100 * 1024;
    if meta.len() < MIN_BYTES {
        return; // 空库/极小库 → 无需备份
    }
    let dir = match path.parent() {
        Some(d) => d,
        None => return,
    };

    // ★ 1) 开关：存在 `.no-auto-bak` 即完全禁用（用户可手动创建/删除）
    if dir.join(".no-auto-bak").exists() {
        return;
    }

    // ★ 2) 大库不再自动快照：820MB 复制一份的代价远超收益。
    //    需要完整备份时走「数据备份」功能（可停写、可压缩、可校验）。
    if meta.len() > MAX_SNAPSHOT_BYTES {
        log::warn!(
            "[Database] 库已{}，超过自动快照上限 {}，跳过（请用「数据备份」功能）",
            format_size_human(meta.len()),
            format_size_human(MAX_SNAPSHOT_BYTES)
        );
        return;
    }

    let fname = match path.file_name().and_then(|s| s.to_str()) {
        Some(f) => f.to_string(),
        None => return,
    };
    let prefix = format!("{}.auto-bak-", fname);

    // 收集已有快照（复用给"限频"和"轮转"两处判断）
    let mut baks: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with(&prefix) {
                Some(e.path())
            } else {
                None
            }
        })
        .collect();
    baks.sort();

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let ts = format_ts(now);

    // ★ 3) 限频：同一分钟内已有快照就不再复制。
    //    精确到分钟是因为原实现按秒命名，同一分钟能堆出多份；
    //    而"启动了几次"并不构成需要多份快照的理由——内容几乎相同。
    // 用「yyyymmdd-HHMM」作为限频键：
    let minute_key = if ts.len() >= 13 { &ts[..13] } else { &ts[..] };
    let already_this_minute = baks.iter().any(|p| {
        p.file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.starts_with(&format!("{}{}", prefix, minute_key)))
            .unwrap_or(false)
    });
    if already_this_minute {
        log::debug!("[Database] 本分钟已有快照，跳过重复复制");
        return;
    }

    let bak = dir.join(format!("{}.auto-bak-{}", fname, ts));
    if std::fs::copy(path, &bak).is_err() {
        return; // 备份失败不阻塞启动
    }
    log::info!(
        "[Database] 升级前快照已创建: {}（{}）",
        bak.display(),
        format_size_human(meta.len())
    );

    // 清理：同前缀快照超过保留数时删最旧
    baks.push(bak);
    baks.sort();
    while baks.len() > MAX_SNAPSHOT_KEEP {
        let oldest = baks.remove(0);
        let _ = std::fs::remove_file(oldest);
    }
}

/// 自动快照的最大库体积：超过则跳过（改用「数据备份」功能）。
///
/// 取值理由：50MB 的库复制一份耗时 <100ms 且占用可接受；
/// 再大（如用户实测的 820MB）复制 5 份就是 4GB，纯属浪费磁盘，
/// 而这类大库本来就该用带压缩/校验的正规备份。
pub const MAX_SNAPSHOT_BYTES: u64 = 50 * 1024 * 1024;

/// 自动快照保留份数。
pub const MAX_SNAPSHOT_KEEP: usize = 5;

/// 人类可读的体积（仅用于日志，避免额外依赖）。
fn format_size_human(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} {}", bytes, UNITS[0])
    } else {
        format!("{:.1} {}", v, UNITS[i])
    }
}

/// 列出某库的自动快照明细（供界面展示与清理）。
pub fn list_auto_snapshots(path: &Path) -> Vec<(std::path::PathBuf, u64)> {
    let (dir, fname) = match (path.parent(), path.file_name().and_then(|s| s.to_str())) {
        (Some(d), Some(f)) => (d.to_path_buf(), f.to_string()),
        _ => return Vec::new(),
    };
    let prefix = format!("{}.auto-bak-", fname);
    let mut out: Vec<(std::path::PathBuf, u64)> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            if !n.starts_with(&prefix) {
                return None;
            }
            let size = e.metadata().ok().map(|m| m.len()).unwrap_or(0);
            Some((e.path(), size))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// 是否已通过 `.no-auto-bak` 标记关闭自动快照。
pub fn auto_snapshot_disabled(path: &Path) -> bool {
    path.parent()
        .map(|d| d.join(".no-auto-bak").exists())
        .unwrap_or(false)
}

/// 设置是否禁用自动快照（创建/删除标记文件）。
///
/// 为什么用标记文件而不是数据库设置：`snapshot_before_open` 在连接
/// 打开**之前**运行，那时读不了 `settings` 表——这正是原实现"关不掉"
/// 的结构性原因。标记文件是唯一能在此阶段生效的开关。
pub fn set_auto_snapshot_disabled(path: &Path, disabled: bool) -> Result<(), String> {
    let dir = path.parent().ok_or("无法确定数据库所在目录")?;
    let marker = dir.join(".no-auto-bak");
    if disabled {
        std::fs::write(&marker, b"disabled by user\n")
            .map_err(|e| format!("创建标记失败: {}", e))?;
    } else if marker.exists() {
        std::fs::remove_file(&marker).map_err(|e| format!("删除标记失败: {}", e))?;
    }
    Ok(())
}

/// 删除全部自动快照，返回释放的字节数与删除个数。
pub fn clear_auto_snapshots(path: &Path) -> (u64, usize) {
    let list = list_auto_snapshots(path);
    let mut freed = 0u64;
    let mut n = 0usize;
    for (p, size) in list {
        if std::fs::remove_file(&p).is_ok() {
            freed += size;
            n += 1;
        }
    }
    (freed, n)
}

/// 秒级时间戳 → "YYYYMMDD-HHMMSS"（UTC 简化版，仅用于快照命名去重排序）
fn format_ts(secs: u64) -> String {
    let days = secs / 86400;
    let rem = secs % 86400;
    let (h, mi, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // 以 1970-01-01 为基准累加天数（civil_from_days 算法）
    let (y, m, d) = civil_from_days(days as i64);
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", y, m, d, h, mi, s)
}

/// 天数 → (year, month, day)，Howard Hinnant 的 civil_from_days
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Initialize SQLite database with all required tables
pub fn init_db(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS projects (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL DEFAULT '',
            description TEXT NOT NULL DEFAULT '',
            color TEXT NOT NULL DEFAULT '#6366f1',
            repoPath TEXT,
            branch TEXT,
            repoPath2 TEXT,
            branch2 TEXT,
            gitUrl1 TEXT,
            gitUrl2 TEXT,
            category TEXT,
            createdAt TEXT NOT NULL,
            updatedAt TEXT NOT NULL,
            archived INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS servers (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL DEFAULT '',
            host TEXT NOT NULL DEFAULT '',
            port INTEGER NOT NULL DEFAULT 22,
            username TEXT NOT NULL DEFAULT '',
            sshKeyPath TEXT,
            password TEXT,
            description TEXT NOT NULL DEFAULT '',
            tags TEXT NOT NULL DEFAULT '',
            groupId TEXT,
            requiresApproval INTEGER NOT NULL DEFAULT 0,
            environment TEXT NOT NULL DEFAULT '',
            favorite INTEGER NOT NULL DEFAULT 0,
            lastConnectedAt TEXT NOT NULL DEFAULT '',
            createdAt TEXT NOT NULL,
            updatedAt TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS server_groups (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL DEFAULT '',
            description TEXT NOT NULL DEFAULT '',
            parentId TEXT,
            color TEXT NOT NULL DEFAULT '#6c63ff',
            createdAt TEXT NOT NULL,
            updatedAt TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS todos (
            id TEXT PRIMARY KEY,
            text TEXT NOT NULL DEFAULT '',
            completed INTEGER NOT NULL DEFAULT 0,
            priority TEXT NOT NULL DEFAULT 'medium',
            dueDate TEXT,
            description TEXT NOT NULL DEFAULT '',
            markdownDescription TEXT,
            tag TEXT,
            createdAt TEXT NOT NULL,
            updatedAt TEXT NOT NULL,
            completedAt TEXT,
            assignedTo TEXT,
            assignedBy TEXT,
            assignedAt TEXT,
            owner TEXT,
            orderNum INTEGER NOT NULL DEFAULT 0,
            repeatType TEXT,
            repeatInterval INTEGER,
            repeatEndDate TEXT,
            repeatCount INTEGER NOT NULL DEFAULT 0,
            parentTodoId TEXT,
            projectId TEXT
        );

        CREATE TABLE IF NOT EXISTS subtasks (
            id TEXT PRIMARY KEY,
            todoId TEXT NOT NULL,
            text TEXT NOT NULL DEFAULT '',
            description TEXT NOT NULL DEFAULT '',
            completed INTEGER NOT NULL DEFAULT 0,
            createdAt TEXT NOT NULL,
            updatedAt TEXT NOT NULL DEFAULT ''
        );

        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL DEFAULT ''
        );

        CREATE TABLE IF NOT EXISTS mfa_secrets (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL DEFAULT '',
            secret TEXT NOT NULL DEFAULT '',
            issuer TEXT,
            account TEXT,
            digits INTEGER NOT NULL DEFAULT 6,
            period INTEGER NOT NULL DEFAULT 30,
            algorithm TEXT NOT NULL DEFAULT 'SHA1',
            createdAt TEXT NOT NULL DEFAULT (datetime('now')),
            updatedAt TEXT NOT NULL DEFAULT (datetime('now'))
        );

        CREATE TABLE IF NOT EXISTS notes (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL DEFAULT '',
            groupId TEXT,
            pinned INTEGER NOT NULL DEFAULT 0,
            createdAt TEXT NOT NULL,
            updatedAt TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS note_groups (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL DEFAULT '',
            createdAt TEXT NOT NULL,
            updatedAt TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS weekly_reports (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            weekStart TEXT NOT NULL,
            weekEnd TEXT NOT NULL,
            content TEXT NOT NULL DEFAULT '',
            createdAt TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS accounting_categories (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL DEFAULT '',
            type TEXT NOT NULL DEFAULT 'expense',
            icon TEXT NOT NULL DEFAULT '',
            sortOrder INTEGER DEFAULT 0,
            createdAt TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS accounting_records (
            id TEXT PRIMARY KEY,
            date TEXT NOT NULL,
            type TEXT NOT NULL DEFAULT 'expense',
            category TEXT NOT NULL DEFAULT '',
            amount REAL NOT NULL DEFAULT 0,
            description TEXT DEFAULT '',
            status TEXT DEFAULT 'completed',
            attachmentPath TEXT,
            createdBy TEXT DEFAULT '',
            createdAt TEXT NOT NULL,
            updatedAt TEXT NOT NULL,
            voucher_number TEXT DEFAULT '',
            receipt_type TEXT DEFAULT '',
            receipt_path TEXT DEFAULT '',
            entity TEXT DEFAULT '',
            project TEXT DEFAULT '',
            supplier TEXT DEFAULT '',
            invoice_number TEXT DEFAULT '',
            tax_amount REAL,
            payment_method TEXT DEFAULT '',
            approver TEXT DEFAULT '',
            attachments_json TEXT DEFAULT ''
        );

        CREATE TABLE IF NOT EXISTS budgets (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL DEFAULT '',
            "limit" REAL NOT NULL DEFAULT 0,
            period TEXT NOT NULL DEFAULT 'monthly'
        );

        CREATE TABLE IF NOT EXISTS templates (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL DEFAULT ''
        );

        CREATE TABLE IF NOT EXISTS log_presets (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL DEFAULT '',
            serverIds TEXT NOT NULL DEFAULT '[]',
            logPath TEXT NOT NULL DEFAULT '',
            logType TEXT NOT NULL DEFAULT 'file',
            maxLines INTEGER NOT NULL DEFAULT 100,
            presetGroup TEXT,
            keywords TEXT NOT NULL DEFAULT '[]',
            createdAt TEXT DEFAULT (datetime('now')),
            updatedAt TEXT DEFAULT (datetime('now'))
        );

        -- 2026-08: OpenVPN 功能已移除（仅保留 WireGuard），清理历史表
        DROP TABLE IF EXISTS openvpn_configs;

        CREATE TABLE IF NOT EXISTS wireguard_configs (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL DEFAULT '',
            privateKey TEXT NOT NULL DEFAULT '',
            publicKey TEXT NOT NULL DEFAULT '',
            address TEXT NOT NULL DEFAULT '10.0.0.2/32',
            dns TEXT,
            mtu INTEGER DEFAULT 1420,
            peerPublicKey TEXT NOT NULL DEFAULT '',
            peerEndpoint TEXT NOT NULL DEFAULT '',
            peerAllowedIPs TEXT NOT NULL DEFAULT '0.0.0.0/0',
            peerPersistentKeepalive INTEGER DEFAULT 25,
            presharedKey TEXT,
            createdAt TEXT NOT NULL,
            updatedAt TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS tags (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT UNIQUE NOT NULL,
            createdAt TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS users (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            ip TEXT NOT NULL,
            port INTEGER NOT NULL,
            lastSeen TEXT NOT NULL,
            isOnline INTEGER DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS messages (
            id TEXT PRIMARY KEY,
            fromUserId TEXT NOT NULL,
            fromUserName TEXT NOT NULL,
            toUserId TEXT NOT NULL,
            toUserName TEXT NOT NULL,
            content TEXT NOT NULL DEFAULT '',
            type TEXT NOT NULL DEFAULT 'text',
            createdAt TEXT NOT NULL,
            read INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS chat_messages (
            id TEXT PRIMARY KEY,
            fromUserId TEXT NOT NULL,
            fromUserName TEXT NOT NULL,
            toUserId TEXT NOT NULL,
            toUserName TEXT NOT NULL,
            content TEXT NOT NULL DEFAULT '',
            type TEXT NOT NULL DEFAULT 'text',
            fileName TEXT,
            fileSize INTEGER,
            filePath TEXT,
            status TEXT NOT NULL DEFAULT 'pending',
            progress REAL DEFAULT 0,
            createdAt TEXT NOT NULL,
            read INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS file_transfers (
            id TEXT PRIMARY KEY,
            fromUserId TEXT NOT NULL,
            fromUserName TEXT NOT NULL,
            toUserId TEXT NOT NULL,
            toUserName TEXT NOT NULL,
            fileName TEXT NOT NULL DEFAULT '',
            fileSize INTEGER,
            filePath TEXT,
            status TEXT NOT NULL DEFAULT 'pending',
            progress REAL DEFAULT 0,
            createdAt TEXT NOT NULL,
            completedAt TEXT,
            localUserId TEXT
        );

        CREATE TABLE IF NOT EXISTS calculator_history (
            id TEXT PRIMARY KEY,
            expression TEXT NOT NULL DEFAULT '',
            result TEXT NOT NULL DEFAULT '',
            createdAt TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS api_requests (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            method TEXT NOT NULL DEFAULT 'GET',
            url TEXT NOT NULL DEFAULT '',
            headers TEXT NOT NULL DEFAULT '{}',
            body TEXT,
            statusCode INTEGER,
            responseTime INTEGER,
            createdAt TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS git_repos (
            id TEXT PRIMARY KEY,
            path TEXT NOT NULL DEFAULT '',
            remote TEXT,
            branch TEXT,
            lastOpened TEXT,
            createdAt TEXT NOT NULL,
            updatedAt TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS nginx_presets (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL DEFAULT '',
            serverId TEXT NOT NULL,
            configPath TEXT NOT NULL DEFAULT '/etc/nginx/nginx.conf',
            description TEXT NOT NULL DEFAULT '',
            groupName TEXT NOT NULL DEFAULT '未分组',
            isActive INTEGER NOT NULL DEFAULT 0,
            createdAt TEXT NOT NULL,
            updatedAt TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS nginx_config_versions (
            id TEXT PRIMARY KEY,
            presetId TEXT NOT NULL,
            content TEXT NOT NULL DEFAULT '',
            checksum TEXT NOT NULL DEFAULT '',
            comment TEXT NOT NULL DEFAULT '',
            isCurrent INTEGER NOT NULL DEFAULT 0,
            createdAt TEXT NOT NULL,
            FOREIGN KEY (presetId) REFERENCES nginx_presets(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS nginx_preset_targets (
            id TEXT PRIMARY KEY,
            presetId TEXT NOT NULL,
            serverId TEXT NOT NULL,
            configPath TEXT NOT NULL DEFAULT '',
            sort INTEGER NOT NULL DEFAULT 0,
            createdAt TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (presetId) REFERENCES nginx_presets(id) ON DELETE CASCADE
        );

        CREATE INDEX IF NOT EXISTS idx_nginx_preset_targets_preset ON nginx_preset_targets(presetId);

        CREATE INDEX IF NOT EXISTS idx_nginx_config_versions_preset ON nginx_config_versions(presetId);
        CREATE INDEX IF NOT EXISTS idx_nginx_config_versions_current ON nginx_config_versions(presetId, isCurrent);
        CREATE INDEX IF NOT EXISTS idx_nginx_presets_server ON nginx_presets(serverId);

        -- Nginx structured management tables
        CREATE TABLE IF NOT EXISTS nginx_servers (
            id TEXT PRIMARY KEY,
            presetId TEXT NOT NULL,
            proxyType INTEGER NOT NULL DEFAULT 0,
            listen TEXT NOT NULL DEFAULT '80',
            ip TEXT NOT NULL DEFAULT '',
            def INTEGER NOT NULL DEFAULT 0,
            ipv6 INTEGER NOT NULL DEFAULT 0,
            proxyProtocol INTEGER NOT NULL DEFAULT 0,
            serverName TEXT NOT NULL DEFAULT '',
            ssl INTEGER NOT NULL DEFAULT 0,
            certId TEXT NOT NULL DEFAULT '',
            pem TEXT NOT NULL DEFAULT '',
            key TEXT NOT NULL DEFAULT '',
            rewrite INTEGER NOT NULL DEFAULT 0,
            rewriteListen TEXT NOT NULL DEFAULT '80',
            http2 INTEGER NOT NULL DEFAULT 0,
            protocols TEXT NOT NULL DEFAULT '',
            passwordId TEXT NOT NULL DEFAULT '',
            denyAllow INTEGER NOT NULL DEFAULT 0,
            denyId TEXT NOT NULL DEFAULT '',
            allowId TEXT NOT NULL DEFAULT '',
            proxyUpstreamId TEXT NOT NULL DEFAULT '',
            descr TEXT NOT NULL DEFAULT '',
            enabled INTEGER NOT NULL DEFAULT 1,
            sort INTEGER NOT NULL DEFAULT 0,
            paramJson TEXT NOT NULL DEFAULT '',
            createdAt TEXT NOT NULL DEFAULT (datetime('now')),
            updatedAt TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (presetId) REFERENCES nginx_presets(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS nginx_locations (
            id TEXT PRIMARY KEY,
            serverId TEXT NOT NULL,
            enabled INTEGER NOT NULL DEFAULT 1,
            path TEXT NOT NULL DEFAULT '/',
            locType INTEGER NOT NULL DEFAULT 0,
            value TEXT NOT NULL DEFAULT '',
            upstreamType INTEGER NOT NULL DEFAULT 0,
            upstreamId TEXT NOT NULL DEFAULT '',
            upstreamPath TEXT NOT NULL DEFAULT '',
            rootPath TEXT NOT NULL DEFAULT '',
            rootPage TEXT NOT NULL DEFAULT '',
            rootType TEXT NOT NULL DEFAULT '',
            header INTEGER NOT NULL DEFAULT 0,
            websocket INTEGER NOT NULL DEFAULT 0,
            cros INTEGER NOT NULL DEFAULT 0,
            headerHost TEXT NOT NULL DEFAULT '',
            returnUrl TEXT NOT NULL DEFAULT '',
            returnPath INTEGER NOT NULL DEFAULT 0,
            paramJson TEXT NOT NULL DEFAULT '',
            sort INTEGER NOT NULL DEFAULT 0,
            descr TEXT NOT NULL DEFAULT '',
            createdAt TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (serverId) REFERENCES nginx_servers(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS nginx_upstreams (
            id TEXT PRIMARY KEY,
            presetId TEXT NOT NULL,
            name TEXT NOT NULL,
            proxyType INTEGER NOT NULL DEFAULT 0,
            strategy TEXT NOT NULL DEFAULT 'polling',
            descr TEXT NOT NULL DEFAULT '',
            paramJson TEXT NOT NULL DEFAULT '',
            sort INTEGER NOT NULL DEFAULT 0,
            monitor INTEGER NOT NULL DEFAULT 0,
            createdAt TEXT NOT NULL DEFAULT (datetime('now')),
            updatedAt TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (presetId) REFERENCES nginx_presets(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS nginx_upstream_servers (
            id TEXT PRIMARY KEY,
            upstreamId TEXT NOT NULL,
            address TEXT NOT NULL,
            port INTEGER NOT NULL,
            weight INTEGER NOT NULL DEFAULT 1,
            maxFails INTEGER NOT NULL DEFAULT 3,
            failTimeout TEXT NOT NULL DEFAULT '10s',
            maxConns INTEGER NOT NULL DEFAULT 0,
            backup INTEGER NOT NULL DEFAULT 0,
            down INTEGER NOT NULL DEFAULT 0,
            sort INTEGER NOT NULL DEFAULT 0,
            enabled INTEGER NOT NULL DEFAULT 1,
            param TEXT NOT NULL DEFAULT '',
            weightExplicit INTEGER DEFAULT 0,
            maxFailsExplicit INTEGER DEFAULT 0,
            failTimeoutExplicit INTEGER DEFAULT 0,
            maxConnsExplicit INTEGER DEFAULT 0,
            monitorStatus INTEGER DEFAULT -1,
            FOREIGN KEY (upstreamId) REFERENCES nginx_upstreams(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS nginx_http_params (
            id TEXT PRIMARY KEY,
            presetId TEXT NOT NULL,
            name TEXT NOT NULL,
            value TEXT NOT NULL DEFAULT '',
            enabled INTEGER NOT NULL DEFAULT 1,
            sort INTEGER NOT NULL DEFAULT 0,
            createdAt TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (presetId) REFERENCES nginx_presets(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS nginx_streams (
            id TEXT PRIMARY KEY,
            presetId TEXT NOT NULL,
            listen TEXT NOT NULL DEFAULT '0.0.0.0:80',
            proxyUpstreamId TEXT NOT NULL DEFAULT '',
            proxyPass TEXT NOT NULL DEFAULT '',
            ssl INTEGER NOT NULL DEFAULT 0,
            certId TEXT NOT NULL DEFAULT '',
            protocol TEXT NOT NULL DEFAULT 'TCP',
            descr TEXT NOT NULL DEFAULT '',
            enabled INTEGER NOT NULL DEFAULT 1,
            paramJson TEXT NOT NULL DEFAULT '',
            sort INTEGER NOT NULL DEFAULT 0,
            createdAt TEXT NOT NULL DEFAULT (datetime('now')),
            updatedAt TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (presetId) REFERENCES nginx_presets(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS nginx_certs (
            id TEXT PRIMARY KEY,
            presetId TEXT NOT NULL,
            name TEXT NOT NULL DEFAULT '',
            pem TEXT NOT NULL DEFAULT '',
            key TEXT NOT NULL DEFAULT '',
            domain TEXT NOT NULL DEFAULT '',
            sort INTEGER NOT NULL DEFAULT 0,
            certType INTEGER NOT NULL DEFAULT 0,
            serverId TEXT NOT NULL DEFAULT '',
            dnsType TEXT NOT NULL DEFAULT '',
            encryption TEXT NOT NULL DEFAULT 'RSA',
            autoRenew INTEGER NOT NULL DEFAULT 0,
            makeTime INTEGER NOT NULL DEFAULT 0,
            endTime TEXT NOT NULL DEFAULT '',
            aliKey TEXT NOT NULL DEFAULT '',
            aliSecret TEXT NOT NULL DEFAULT '',
            dpId TEXT NOT NULL DEFAULT '',
            dpKey TEXT NOT NULL DEFAULT '',
            tencentSecretId TEXT NOT NULL DEFAULT '',
            tencentSecretKey TEXT NOT NULL DEFAULT '',
            awsAccessKeyId TEXT NOT NULL DEFAULT '',
            awsSecretAccessKey TEXT NOT NULL DEFAULT '',
            ipv64Token TEXT NOT NULL DEFAULT '',
            cfEmail TEXT NOT NULL DEFAULT '',
            cfKey TEXT NOT NULL DEFAULT '',
            cfToken TEXT NOT NULL DEFAULT '',
            cfAccountId TEXT NOT NULL DEFAULT '',
            cfZoneId TEXT NOT NULL DEFAULT '',
            gdKey TEXT NOT NULL DEFAULT '',
            gdSecret TEXT NOT NULL DEFAULT '',
            hwUsername TEXT NOT NULL DEFAULT '',
            hwPassword TEXT NOT NULL DEFAULT '',
            hwDomainName TEXT NOT NULL DEFAULT '',
            createdAt TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (presetId) REFERENCES nginx_presets(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS nginx_templates (
            id TEXT PRIMARY KEY,
            presetId TEXT NOT NULL,
            name TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL DEFAULT '',
            sort INTEGER NOT NULL DEFAULT 0,
            createdAt TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (presetId) REFERENCES nginx_presets(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS nginx_basic_settings (
            id TEXT PRIMARY KEY,
            presetId TEXT NOT NULL,
            name TEXT NOT NULL,
            value TEXT NOT NULL DEFAULT '',
            sort INTEGER NOT NULL DEFAULT 0,
            createdAt TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (presetId) REFERENCES nginx_presets(id) ON DELETE CASCADE
        );

        CREATE INDEX IF NOT EXISTS idx_nginx_servers_preset ON nginx_servers(presetId);
        CREATE INDEX IF NOT EXISTS idx_nginx_locations_server ON nginx_locations(serverId);
        CREATE INDEX IF NOT EXISTS idx_nginx_upstreams_preset ON nginx_upstreams(presetId);
        CREATE INDEX IF NOT EXISTS idx_nginx_upstream_servers_upstream ON nginx_upstream_servers(upstreamId);
        CREATE INDEX IF NOT EXISTS idx_nginx_http_params_preset ON nginx_http_params(presetId);
        CREATE INDEX IF NOT EXISTS idx_nginx_streams_preset ON nginx_streams(presetId);
        CREATE INDEX IF NOT EXISTS idx_nginx_certs_preset ON nginx_certs(presetId);
        CREATE INDEX IF NOT EXISTS idx_nginx_templates_preset ON nginx_templates(presetId);
        CREATE INDEX IF NOT EXISTS idx_nginx_basic_settings_preset ON nginx_basic_settings(presetId);

        CREATE TABLE IF NOT EXISTS nginx_params (
            id TEXT PRIMARY KEY,
            presetId TEXT NOT NULL,
            serverId TEXT NOT NULL DEFAULT '',
            locationId TEXT NOT NULL DEFAULT '',
            upstreamId TEXT NOT NULL DEFAULT '',
            name TEXT NOT NULL DEFAULT '',
            value TEXT NOT NULL DEFAULT '',
            position INTEGER NOT NULL DEFAULT 0,
            templateValue TEXT NOT NULL DEFAULT '',
            sort INTEGER NOT NULL DEFAULT 0,
            createdAt TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (presetId) REFERENCES nginx_presets(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS nginx_deny_allows (
            id TEXT PRIMARY KEY,
            presetId TEXT NOT NULL DEFAULT '',
            name TEXT NOT NULL,
            ip TEXT NOT NULL DEFAULT '',
            createdAt TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (presetId) REFERENCES nginx_presets(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS nginx_passwords (
            id TEXT PRIMARY KEY,
            presetId TEXT NOT NULL DEFAULT '',
            name TEXT NOT NULL,
            pass TEXT NOT NULL DEFAULT '',
            descr TEXT NOT NULL DEFAULT '',
            path TEXT NOT NULL DEFAULT '',
            createdAt TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (presetId) REFERENCES nginx_presets(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS nginx_www_dirs (
            id TEXT PRIMARY KEY,
            presetId TEXT NOT NULL DEFAULT '',
            name TEXT NOT NULL DEFAULT '',
            dir TEXT NOT NULL DEFAULT '',
            descr TEXT NOT NULL DEFAULT '',
            serverId TEXT NOT NULL DEFAULT '',
            lastUploadAt TEXT NOT NULL DEFAULT '',
            sort INTEGER NOT NULL DEFAULT 0,
            createdAt TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (presetId) REFERENCES nginx_presets(id) ON DELETE CASCADE
        );

        CREATE INDEX IF NOT EXISTS idx_nginx_params_preset ON nginx_params(presetId);
        CREATE TABLE IF NOT EXISTS nginx_logs (
            id TEXT PRIMARY KEY,
            presetId TEXT NOT NULL DEFAULT '',
            name TEXT NOT NULL DEFAULT '',
            path TEXT NOT NULL DEFAULT '',
            logType TEXT NOT NULL DEFAULT 'access',
            descr TEXT NOT NULL DEFAULT '',
            serverId TEXT NOT NULL DEFAULT '',
            sort INTEGER NOT NULL DEFAULT 0,
            createdAt TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (presetId) REFERENCES nginx_presets(id) ON DELETE CASCADE
        );

        CREATE INDEX IF NOT EXISTS idx_nginx_www_dirs_preset ON nginx_www_dirs(presetId);
        CREATE INDEX IF NOT EXISTS idx_nginx_logs_preset ON nginx_logs(presetId);
        CREATE INDEX IF NOT EXISTS idx_nginx_deny_allows_preset ON nginx_deny_allows(presetId);
        CREATE INDEX IF NOT EXISTS idx_nginx_passwords_preset ON nginx_passwords(presetId);

        CREATE TABLE IF NOT EXISTS alert_email_config (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            smtp_host TEXT,
            smtp_port INTEGER DEFAULT 465,
            smtp_username TEXT,
            smtp_password TEXT,
            smtp_encryption TEXT DEFAULT 'starttls',
            from_email TEXT,
            to_email TEXT,
            updated_at TEXT DEFAULT (datetime('now'))
        );

        CREATE TABLE IF NOT EXISTS alert_services (
            id TEXT PRIMARY KEY,
            name TEXT,
            host TEXT,
            port INTEGER,
            check_interval INTEGER DEFAULT 60,
            timeout_seconds INTEGER DEFAULT 5,
            max_retries INTEGER DEFAULT 3,
            enabled INTEGER DEFAULT 1,
            last_check_at TEXT,
            last_status INTEGER,
            consecutive_failures INTEGER DEFAULT 0,
            alert_sent_at TEXT,
            created_at TEXT DEFAULT (datetime('now'))
        );

        CREATE TABLE IF NOT EXISTS alert_resources (
            id TEXT PRIMARY KEY,
            name TEXT,
            category TEXT,
            remark TEXT,
            expire_at TEXT,
            alert_advance_days INTEGER DEFAULT 30,
            enabled INTEGER DEFAULT 1,
            last_alert_sent_at TEXT,
            created_at TEXT DEFAULT (datetime('now'))
        );

        CREATE TABLE IF NOT EXISTS alert_history (
            id TEXT PRIMARY KEY,
            type TEXT,
            ref_id TEXT,
            ref_name TEXT,
            message TEXT,
            sent_at TEXT DEFAULT (datetime('now'))
        );

        CREATE TABLE IF NOT EXISTS db_connections (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            type TEXT NOT NULL DEFAULT 'mysql',
            host TEXT NOT NULL DEFAULT '',
            port INTEGER NOT NULL DEFAULT 3306,
            username TEXT NOT NULL DEFAULT '',
            password TEXT NOT NULL DEFAULT '',
            dbName TEXT,
            dbIndex INTEGER,
            path TEXT,
            createdAt TEXT NOT NULL,
            updatedAt TEXT NOT NULL
        );

        -- 操作审计：CLI/GUI/AI 的写操作记录（参数已脱敏）
        CREATE TABLE IF NOT EXISTS audit_logs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            actor_type TEXT NOT NULL DEFAULT 'cli',
            actor_name TEXT NOT NULL DEFAULT '',
            command TEXT NOT NULL,
            args_json TEXT NOT NULL DEFAULT '',
            target TEXT NOT NULL DEFAULT '',
            result TEXT NOT NULL DEFAULT 'success',
            duration_ms INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_audit_logs_created ON audit_logs(created_at);

        -- AI 配置助手：历史会话（消息 JSON 整体落库；敏感字段在写入前已由前端脱敏）
        CREATE TABLE IF NOT EXISTS assistant_sessions (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL DEFAULT '新会话',
            messages TEXT NOT NULL DEFAULT '[]',
            createdAt TEXT NOT NULL,
            updatedAt TEXT NOT NULL
        );

        "#,
    )?;
    // Migration: add keywords column for databases created before v3.1.9
    let _ = conn.execute(
        "ALTER TABLE log_presets ADD COLUMN keywords TEXT NOT NULL DEFAULT '[]'",
        [],
    );
    // Migration: add createdAt/updatedAt columns（add_log_preset 的 INSERT 一直依赖这两列，早期建表遗漏）
    let _ = conn.execute(
        "ALTER TABLE log_presets ADD COLUMN createdAt TEXT",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE log_presets ADD COLUMN updatedAt TEXT",
        [],
    );
    // Migration: mfa_secrets 早期版本缺失 updatedAt 列（add_mfa_secret 依赖）
    let _ = conn.execute(
        "ALTER TABLE mfa_secrets ADD COLUMN updatedAt TEXT DEFAULT (datetime('now'))",
        [],
    );
    // Migration: 回填 `deploy_step_logs.id` 的历史 NULL（2026-10-13）。
    //
    // 该表建的是 `id TEXT PRIMARY KEY`，但写入语句一直省略 id（见 db/cicd.rs 的
    // 说明：担心写整数被列亲和性转成文本）。SQLite 的 TEXT 主键**不隐含 NOT NULL**，
    // 于是 288 万行 id 全为 NULL。
    //
    // 后果不只是「排序失效」：
    //   · 备份 `merge` 模式按 id 判重 → `NULL = 'null'` 恒为假 → **每次都整表重复插入**
    //   · `INSERT OR IGNORE` 同样拦不住（SQLite 中 NULL 之间不冲突）
    // 两个防护同时失效，而 merge 是 `backup import` 的默认模式。
    //
    // 回填用 hex(randomblob(16))（32 位十六进制），文本形态对 TEXT 列无亲和性问题。
    // 单条 UPDATE，实测 288 万行约 20 秒。幂等：仅处理 NULL 行。
    let _ = conn.execute(
        "UPDATE deploy_step_logs SET id = lower(hex(randomblob(16))) WHERE id IS NULL",
        [],
    );
    // Migration: 审计来源信息（登录审计要记来源 IP 与是否公网）。
    // 幂等：列已存在时 execute 报错被忽略。
    let _ = conn.execute("ALTER TABLE audit_logs ADD COLUMN source_ip TEXT DEFAULT ''", []);
    let _ = conn.execute("ALTER TABLE audit_logs ADD COLUMN source_kind TEXT DEFAULT ''", []);
      // Migration: `file_transfers.localUserId`
      //
      // 背景（2026-10-14 扫描发现）：`FileTransfer` 结构体有 `local_user_id`、
      // `insert_file_transfer` 的 INSERT 也写了 `localUserId` 列，
      // 但**建表语句里没有这一列** → 每次插入文件传输记录都报
      //   `table file_transfers has no column named localUserId`
      // 即**局域网文件传输记录完全无法保存**。
      //
      // 按 CLAUDE.md 第 5 条：`CREATE TABLE IF NOT EXISTS` 不会给已存在的表
      // 补列，因此改建表语句**必须同时**加这条迁移，否则老库仍缺列。
      // 幂等：列已存在时 execute 报错被忽略。
      let _ = conn.execute("ALTER TABLE file_transfers ADD COLUMN localUserId TEXT", []);
    // Migration: `note_groups.updatedAt`（CLAUDE.md 第 5 条的标准程序）。
    //
    // 老库的 `note_groups` 是 `id, name, icon, sortOrder, createdAt`
    // （2026-10-16 在真实数据目录上确认），而现行
    //   `logic/notes.rs` 的 `add_note_group` 写的是
    //     INSERT INTO note_groups (id, name, createdAt, updatedAt) …
    //   且 `update_note_group` 用 `SET name=?2, updatedAt=?3`。
    // `CREATE TABLE IF NOT EXISTS` **不会**给已存在的表补列 →
    // 老库上**新建/改名笔记分组必失败**，报
    //   `table note_groups has no column named updatedAt`
    // （实测：真库上有 4 个分组、11 条笔记，用户无法再建分组）。
    //
    // ⚠️ 这里原先**只有建表语句、没有任何迁移** ——
    //   对比 `log_presets` / `mfa_secrets` 都有各自的 `updatedAt` 迁移，
    //   `note_groups` 是漏掉的那一个。加列后 `SELECT *` 也会多出该列，
    //   `get_all_note_groups` 的手工 `json!` 已按列名取值，不受影响。
    //
    // 幂等：列已存在时 execute 报错被忽略（`let _ =`）。
    let _ = conn.execute(
        "ALTER TABLE note_groups ADD COLUMN updatedAt TEXT NOT NULL DEFAULT ''",
        [],
    );
    // 回填：让存量分组有非空时间戳（否则 NOT NULL 语义下读到空串）。
    // 用 createdAt 作为近似值；仅在 updatedAt 为空时写，幂等。
    let _ = conn.execute(
        "UPDATE note_groups SET updatedAt = createdAt \
          WHERE COALESCE(updatedAt, '') = '' AND COALESCE(createdAt, '') != ''",
        [],
    );
    // 索引：聊天记录按「两人 + 时间」查询（2026-11-26 性能审计）。
    //
    // `get_messages_between` 的 WHERE 是
    //     (fromUserId=?1 AND toUserId=?2) OR (fromUserId=?2 AND toUserId=?1)
    // 且 `ChatPanel.vue` **每 4 秒**兜底刷新一次 → 无索引时必须全表扫描。
    // 实测 365k 行：无索引 279ms / 有索引 20.6ms（13 倍）。桌面端每次刷新都
    // 扫全表会明显拖慢界面，长期使用后越来越卡。
    //
    // 两个方向各建一个索引，让 OR 的两支都能走索引。
    let _ = conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_chat_messages_from_to_created \
           ON chat_messages(fromUserId, toUserId, createdAt DESC)",
        [],
    );
    let _ = conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_chat_messages_to_from_created \
           ON chat_messages(toUserId, fromUserId, createdAt DESC)",
        [],
    );
    // 会话列表 / 未读数统计也要按 toUserId + read 过滤
    let _ = conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_chat_messages_to_read \
           ON chat_messages(toUserId, read)",
        [],
    );

    // Migration: `note_groups.createdAt`（CLAUDE.md 第 5 条的标准程序）。
    //
    // 2026-11-26 审计实测发现：`2178b7df` 把 `createdAt` 加进了**建表语句**，
    // 但迁移区只加了 `updatedAt` —— 老库 `note_groups` 没有 `createdAt` 列，
    // 于是 `add_note_group` 的
    //     INSERT INTO note_groups (id, name, createdAt, updatedAt) …
    // 在老库上直接报 `table note_groups has no column named createdAt`，
    // **新建笔记分组每次必失败**。
    //
    // 为什么现有测试抓不到：`note_group_legacy_migration.rs` 的夹具恰好带了
    // `createdAt`，正好绕过了这个缺口（夹具比真实老库更"新"）。
    let _ = conn.execute(
        "ALTER TABLE note_groups ADD COLUMN createdAt TEXT NOT NULL DEFAULT ''",
        [],
    );
    // 回填存量分组：用 updatedAt 兜底，再退到当前时间，保证非空。
    let _ = conn.execute(
        "UPDATE note_groups SET createdAt = COALESCE(NULLIF(updatedAt, ''), datetime('now')) \
          WHERE COALESCE(createdAt, '') = ''",
        [],
    );

    // Migration: `nginx_locations.descr`（2026-11-26 审计实测发现）。
    //
    // `9aa70018` 把 `descr` 加进了建表语句，但该表**一条 ALTER 都没有**，
    // 老库上 `add_nginx_location` 的真实 SQL 报 `no column named descr`。
    let _ = conn.execute(
        "ALTER TABLE nginx_locations ADD COLUMN descr TEXT DEFAULT ''",
        [],
    );

    // Migration: `subtasks.description`（CLAUDE.md 第 5 条的标准程序）。
    //
    // 老库的 `subtasks` 是 `id, todoId, text, completed, orderNum, createdAt, updatedAt`
    // （2026-10-16 在真实数据目录上确认），而现行 `logic/todo.rs` 写的是
    //     INSERT INTO subtasks (id, todoId, text, description, completed, createdAt)
    //     UPDATE subtasks SET text=?2, description=?3, completed=?4 …
    // `CREATE TABLE IF NOT EXISTS` **不会**给已存在的表补列 →
    // 老库上**新增/编辑子任务必失败**，报
    //     `table subtasks has no column named description`。
    //
    // 与 `note_groups.updatedAt` 属同一批漏迁移（同一次 `sql_schema_check.py`
    // 扫描报出）：`note_groups` / `subtasks` 都是"建表语句有、迁移没有"。
    //
    // 幂等：列已存在时 execute 报错被忽略（`let _ =`）。
    let _ = conn.execute(
        "ALTER TABLE subtasks ADD COLUMN description TEXT NOT NULL DEFAULT ''",
        [],
    );
    // ⚠️ **仅有上面那条是不够的** —— 真库的 `subtasks` 是这样的：
    //   CREATE TABLE subtasks (…, createdAt TEXT NOT NULL,
    //                          updatedAt TEXT NOT NULL, …)
    //   即 `updatedAt` **NOT NULL 且没有默认值**，
    //   而 `add_subtask` 的 INSERT 原本只写 6 列、不含 `updatedAt`
    //   → 补了 description 之后仍然报
    //       `NOT NULL constraint failed: subtasks.updatedAt`
    //   （我的迁移测试就是这么抓出来的 —— 见
    //    `core/tests/subtask_legacy_migration.rs`）。
    //
    // 两类库的差异必须收敛到一处（CLAUDE.md 第 19 条）：
    //   · 老库：有 `updatedAt NOT NULL`（无默认）、缺 `description`
    //   · 现行 DDL：两列都有、都带默认
    // 做法：① 现行 DDL 补上 `updatedAt TEXT NOT NULL DEFAULT ''`；
    //       ② 这里给缺列的老库补 `updatedAt`（带默认，可安全 ALTER）；
    //       ③ `add_subtask` **显式写 `updatedAt`** ——
    //          这样"有该列"与"无该列"两种历史形态都能插入成功。
    let _ = conn.execute(
        "ALTER TABLE subtasks ADD COLUMN updatedAt TEXT NOT NULL DEFAULT ''",
        [],
    );
    // 回填：让老库里 `updatedAt` 为空（新补列）的行有非空时间戳。
    let _ = conn.execute(
        "UPDATE subtasks SET updatedAt = createdAt \
          WHERE COALESCE(updatedAt, '') = '' AND COALESCE(createdAt, '') != ''",
        [],
    );
    // Migration: add smtp_encryption column for databases created before v4.1
    let _ = conn.execute(
        "ALTER TABLE alert_email_config ADD COLUMN smtp_encryption TEXT NOT NULL DEFAULT 'starttls'",
        [],
    );
    // Migration: add pinned column to notes for databases created before pinned feature
    let _ = conn.execute(
        "ALTER TABLE notes ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0",
        [],
    );
    // Migration: 周报表的**旧列名**迁移（CLAUDE.md 第 5 条的标准程序）。
    //
    // 老库的 weekly_reports 是 `id, startDate, endDate, data, createdAt`
    // （2026-10-15 在真实数据目录上确认），而现行 `logic/weekly.rs` 读写的是
    // `weekStart / weekEnd / content`。`CREATE TABLE IF NOT EXISTS` **不会**
    // 给已存在的表补列 → 老库上任何周报写入都会 `no such column: weekStart` 失败。
    //
    // ⚠️ 这里原先只有一句
    //     DELETE FROM weekly_reports WHERE weekStart = ''
    //   作为"清理旧版字段名不匹配存的空串"的补丁 —— **那是删数据而不是迁移**：
    //   它把因键名错位产生的行直接抹掉，等于把症状藏起来
    //   （我排查时就因此一度看到 0 行）；而在老库上这句本身也会因缺列
    //   **静默失败**（`let _ =`），所以老库永远停在旧 schema。
    //
    // 正确做法：**先补列 → 再回填 → 最后才清理**。
    let _ = conn.execute(
        "ALTER TABLE weekly_reports ADD COLUMN weekStart TEXT",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE weekly_reports ADD COLUMN weekEnd TEXT",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE weekly_reports ADD COLUMN content TEXT",
        [],
    );
    // 回填：只在旧列真的存在时成功；失败（新库本就没有旧列）则静默跳过。
    // 用 COALESCE/NULLIF 保住已有新值，**有日期的行一条都不丢**。
    let _ = conn.execute(
        "UPDATE weekly_reports \
            SET weekStart = COALESCE(NULLIF(weekStart, ''), startDate), \
                weekEnd   = COALESCE(NULLIF(weekEnd, ''), endDate), \
                content   = COALESCE(NULLIF(content, ''), data) \
          WHERE startDate IS NOT NULL OR endDate IS NOT NULL OR data IS NOT NULL",
        [],
    );
    // 只清理回填后**仍然没有任何周次**的行（这类行来自 CLI 键名错位）。
    let _ = conn.execute(
        "DELETE FROM weekly_reports WHERE COALESCE(weekStart, '') = ''",
        [],
    );
    let _ = conn.execute(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_weekly_weekStart ON weekly_reports(weekStart)",
        [],
    );
    // Migration: add name column to git_repos for databases created before v4.1
    let _ = conn.execute(
        "ALTER TABLE git_repos ADD COLUMN name TEXT NOT NULL DEFAULT ''",
        [],
    );
    // Migration: git_repos 建表列曾为 lastCommit 而访问层（git_repo.rs）一直用 lastOpened，
    // 存量库可能出现 lastCommit 形态。统一为 lastOpened：有 lastCommit 无 lastOpened 时改列并搬数据。
    {
        let has_last_commit: bool = {
            let mut stmt = conn.prepare("PRAGMA table_info(git_repos)")?;
            let names: Vec<String> = stmt
                .query_map([], |r| r.get::<_, String>(1))?
                .filter_map(|r| r.ok())
                .collect();
            names.iter().any(|n| n == "lastCommit")
                && !names.iter().any(|n| n == "lastOpened")
        };
        if has_last_commit {
            conn.execute_batch(
                "ALTER TABLE git_repos RENAME COLUMN lastCommit TO lastOpened",
            )?;
        }
    }
    // Migration: add gitRepoId columns to projects
    let _ = conn.execute(
        "ALTER TABLE projects ADD COLUMN gitRepoId TEXT DEFAULT ''",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE projects ADD COLUMN gitRepoId2 TEXT DEFAULT ''",
        [],
    );
    // Migration: add gitRepoId column to cicd_configs
    let _ = conn.execute(
        "ALTER TABLE cicd_configs ADD COLUMN gitRepoId TEXT DEFAULT ''",
        [],
    );
    // Migration: add remark column to alert_resources for databases created before v4.1
    let _ = conn.execute("ALTER TABLE alert_resources ADD COLUMN remark TEXT", []);
    // Migration: add sort column to nginx_* tables for databases created before sort was added
    let _ = conn.execute(
        "ALTER TABLE nginx_basic_settings ADD COLUMN sort INTEGER NOT NULL DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE nginx_upstreams ADD COLUMN sort INTEGER NOT NULL DEFAULT 0",
        [],
    );
    // Migration: 节点监控开关（0=关 1=开，默认关，对齐 nginxWebUI Upstream.monitor）
    let _ = conn.execute(
        "ALTER TABLE nginx_upstreams ADD COLUMN monitor INTEGER NOT NULL DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE nginx_certs ADD COLUMN sort INTEGER NOT NULL DEFAULT 0",
        [],
    );
    // Migration: ACME 自动签发/续签所需字段（对齐 nginxWebUI Cert 模型）。
    // 凭据列存的是 encrypt_password 后的密文，绝不落明文。
    for (col, ddl) in [
        ("certType", "INTEGER NOT NULL DEFAULT 0"),
        ("serverId", "TEXT NOT NULL DEFAULT ''"),
        ("dnsType", "TEXT NOT NULL DEFAULT ''"),
        ("encryption", "TEXT NOT NULL DEFAULT 'RSA'"),
        ("autoRenew", "INTEGER NOT NULL DEFAULT 0"),
        ("makeTime", "INTEGER NOT NULL DEFAULT 0"),
        ("endTime", "TEXT NOT NULL DEFAULT ''"),
        ("aliKey", "TEXT NOT NULL DEFAULT ''"),
        ("aliSecret", "TEXT NOT NULL DEFAULT ''"),
        ("dpId", "TEXT NOT NULL DEFAULT ''"),
        ("dpKey", "TEXT NOT NULL DEFAULT ''"),
        ("tencentSecretId", "TEXT NOT NULL DEFAULT ''"),
        ("tencentSecretKey", "TEXT NOT NULL DEFAULT ''"),
        ("awsAccessKeyId", "TEXT NOT NULL DEFAULT ''"),
        ("awsSecretAccessKey", "TEXT NOT NULL DEFAULT ''"),
        ("ipv64Token", "TEXT NOT NULL DEFAULT ''"),
        ("cfEmail", "TEXT NOT NULL DEFAULT ''"),
        ("cfKey", "TEXT NOT NULL DEFAULT ''"),
        ("cfToken", "TEXT NOT NULL DEFAULT ''"),
        ("cfAccountId", "TEXT NOT NULL DEFAULT ''"),
        ("cfZoneId", "TEXT NOT NULL DEFAULT ''"),
        ("gdKey", "TEXT NOT NULL DEFAULT ''"),
        ("gdSecret", "TEXT NOT NULL DEFAULT ''"),
        ("hwUsername", "TEXT NOT NULL DEFAULT ''"),
        ("hwPassword", "TEXT NOT NULL DEFAULT ''"),
        ("hwDomainName", "TEXT NOT NULL DEFAULT ''"),
    ] {
        let _ = conn.execute(
            &format!("ALTER TABLE nginx_certs ADD COLUMN {} {}", col, ddl),
            [],
        );
    }
    let _ = conn.execute(
        "ALTER TABLE nginx_templates ADD COLUMN sort INTEGER NOT NULL DEFAULT 0",
        [],
    );
    // Migration: add pem and key columns to nginx_servers for databases created before these fields were added
    let _ = conn.execute(
        "ALTER TABLE nginx_servers ADD COLUMN pem TEXT NOT NULL DEFAULT ''",
        [],
    );
    // Migration (P0-4): 记录 upstream server 各参数是否由用户显式填写。
    // 旧逻辑用「值 != 默认值」判断是否输出，会把显式的 max_fails=3 静默丢弃。
    // NULL/0 → 退回旧行为，保证既有数据不变。
    let _ = conn.execute(
        "ALTER TABLE nginx_upstream_servers ADD COLUMN weightExplicit INTEGER DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE nginx_upstream_servers ADD COLUMN maxFailsExplicit INTEGER DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE nginx_upstream_servers ADD COLUMN failTimeoutExplicit INTEGER DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE nginx_upstream_servers ADD COLUMN maxConnsExplicit INTEGER DEFAULT 0",
        [],
    );
    // Migration: nginx upstream 节点健康状态（-1=未检测 0=不可达 1=可达），
    // 对齐 nginxWebUI UpstreamServer.monitorStatus
    let _ = conn.execute(
        "ALTER TABLE nginx_upstream_servers ADD COLUMN monitorStatus INTEGER DEFAULT -1",
        [],
    );
    // Migration: 静态站点目录表补 sort（通用按预设查询助手要求 ORDER BY sort）
    let _ = conn.execute(
        "ALTER TABLE nginx_www_dirs ADD COLUMN sort INTEGER NOT NULL DEFAULT 0",
        [],
    );
    // Migration: nginx 日志登记表补 sort
    let _ = conn.execute(
        "ALTER TABLE nginx_logs ADD COLUMN sort INTEGER NOT NULL DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE nginx_servers ADD COLUMN key TEXT NOT NULL DEFAULT ''",
        [],
    );
    // Migration: add account column to mfa_secrets
    let _ = conn.execute(
        "ALTER TABLE mfa_secrets ADD COLUMN account TEXT",
        [],
    );
    // Migration: add category/amount columns to budgets (was name/limit)
    let _ = conn.execute("ALTER TABLE budgets ADD COLUMN category TEXT DEFAULT ''", []);
    let _ = conn.execute("ALTER TABLE budgets ADD COLUMN amount REAL DEFAULT 0", []);
    // Migration: add structured columns to templates (was just id/name/content)
    let _ = conn.execute("ALTER TABLE templates ADD COLUMN type TEXT DEFAULT 'expense'", []);
    let _ = conn.execute("ALTER TABLE templates ADD COLUMN category TEXT DEFAULT ''", []);
    let _ = conn.execute("ALTER TABLE templates ADD COLUMN amount REAL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE templates ADD COLUMN description TEXT DEFAULT ''", []);
    let _ = conn.execute("ALTER TABLE templates ADD COLUMN entity TEXT DEFAULT ''", []);
    let _ = conn.execute("ALTER TABLE templates ADD COLUMN project TEXT DEFAULT ''", []);
    let _ = conn.execute("ALTER TABLE templates ADD COLUMN supplier TEXT DEFAULT ''", []);
    let _ = conn.execute("ALTER TABLE templates ADD COLUMN payment_method TEXT DEFAULT ''", []);
    let _ = conn.execute("ALTER TABLE templates ADD COLUMN tax_rate REAL DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE templates ADD COLUMN use_count INTEGER DEFAULT 0", []);
    let _ = conn.execute("ALTER TABLE templates ADD COLUMN created_at TEXT DEFAULT ''", []);

    // 清理存量脏数据：历史上「未配置密钥」的服务器把 sshKeyPath 存成了空字符串 ''。
    // 它既不是 NULL 也不是有效路径，会让 CLI 误判为「配了密钥」去打开空路径，
    // 报 Unable to open private key file，且因密钥认证先于密码认证而永远轮不到密码。
    // 统一规范成 NULL，与「未设置」语义对齐（幂等，每次启动执行一次）。
    let _ = conn.execute(
        "UPDATE servers SET sshKeyPath = NULL WHERE sshKeyPath IS NOT NULL AND TRIM(sshKeyPath) = ''",
        [],
    );
    // Migration: 服务器管理对齐 MyXterm 体验所需元数据：
    //   environment = 环境标签（''/prod/stg/lab，空表示未标记）
    //   favorite    = 收藏夹标记
    //   lastConnectedAt = 最近一次成功连接时间（用于「最近连接」分组）
    let _ = conn.execute(
        "ALTER TABLE servers ADD COLUMN environment TEXT NOT NULL DEFAULT ''",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE servers ADD COLUMN favorite INTEGER NOT NULL DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE servers ADD COLUMN lastConnectedAt TEXT NOT NULL DEFAULT ''",
        [],
    );

    cicd_tables::init_cicd_tables(conn)?;
    // 旧 LAN 表已废弃（2026-12-04 改用 lanchat，独立数据库）
    im::init_im_tables(conn)?;
    // 账号表：建表权归位到 core（此前由 webserver 建，导致 core 只能对 web_users
    // 做「弱耦合 SELECT」并声明「表由 webserver 建」）。任何构造 Database 的入口
    // （GUI / stool CLI / Web）都由这里自动建好，三个入口不再各自重复建表。
    web_users::init_users_table(conn)?;
    // 用户登录二次验证（TOTP）——与 mfa_secrets（第三方服务器凭据）语义不同，分表存
    user_totp::init_user_totp_table(conn)?;
    // AI 助手技能库：建表 + 内置技能 seed（缺 id 才插，不覆盖用户改动）
    assistant_skills::init_assistant_skills_table(conn)?;
    assistant_skills::seed_builtin_skills(conn)?;
    Ok(())
}

/// Database wrapper with a rusqlite Connection
pub struct Database {
    conn: Connection,
}

impl Database {
    pub fn new(path: &Path) -> Result<Self> {
        // 升级前自动快照：库已存在且非空时，先备份一份（防"版本升级/迁移把数据弄丢"）。
        // 仅在文件存在、体积 > 100KB（有真实数据）时备份，避免空库/新库产生垃圾。
        snapshot_before_open(path);
        let conn = Connection::open(path)?;
        conn.execute_batch(
            r#"
            PRAGMA journal_mode=WAL;
            PRAGMA foreign_keys=ON;
            "#,
        )?;
        init_db(&conn)?;
        Ok(Self { conn })
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }
}

// =================== Shared Types ===================

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub description: String,
    pub color: String,
    #[serde(rename = "repoPath")]
    pub repo_path: Option<String>,
    pub branch: Option<String>,
    #[serde(rename = "repoPath2")]
    pub repo_path2: Option<String>,
    pub branch2: Option<String>,
    #[serde(rename = "gitUrl1")]
    pub git_url1: Option<String>,
    #[serde(rename = "gitUrl2")]
    pub git_url2: Option<String>,
    #[serde(rename = "gitRepoId")]
    pub git_repo_id: Option<String>,
    #[serde(rename = "gitRepoId2")]
    pub git_repo_id2: Option<String>,
    pub category: Option<String>,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
    pub archived: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: i64,
    pub username: String,
    #[serde(rename = "sshKeyPath")]
    pub ssh_key_path: Option<String>,
    pub password: Option<String>,
    pub description: String,
    pub tags: Vec<String>,
    #[serde(rename = "groupId")]
    pub group_id: Option<String>,
    #[serde(rename = "requiresApproval")]
    pub requires_approval: bool,
    /// 环境标签：'' | 'prod' | 'stg' | 'lab'（对齐 MyXterm 的 environment 标记）
    #[serde(default)]
    pub environment: String,
    /// 收藏标记（对齐 MyXterm 的 favorites）
    #[serde(default)]
    pub favorite: bool,
    /// 最近一次成功连接时间（ISO8601，对齐 MyXterm 的 recent）
    #[serde(default, rename = "lastConnectedAt")]
    pub last_connected_at: String,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ServerGroup {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(rename = "parentId")]
    pub parent_id: Option<String>,
    pub color: String,
    #[serde(rename = "createdAt")]
    pub created_at: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ProjectStats {
    pub total: i64,
    pub completed: i64,
    pub progress: f64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ApiResponse<T: Serialize> {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl<T: Serialize> ApiResponse<T> {
    pub fn ok(data: T) -> Self {
        Self {
            success: true,
            data: Some(data),
            error: None,
        }
    }

    pub fn err(msg: impl Into<String>) -> Self {
        Self {
            success: false,
            data: None,
            error: Some(msg.into()),
        }
    }
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;

    #[test]
    fn civil_from_days_epoch() {
        // 1970-01-01
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        // 2026-09-13 = 距 epoch 20709 天
        let (y, m, d) = civil_from_days(20709);
        assert_eq!((y, m, d), (2026, 9, 13));
    }

    #[test]
    fn snapshot_skipped_for_missing_or_small() {
        let dir = std::env::temp_dir().join(format!("st-snap-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let db = dir.join("t.db");
        // 不存在 → 不备份
        snapshot_before_open(&db);
        assert!(std::fs::read_dir(&dir).unwrap().count() == 0);
        // 小文件（<100KB）→ 不备份
        std::fs::write(&db, vec![0u8; 1024]).unwrap();
        snapshot_before_open(&db);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1); // 只有 t.db
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn snapshot_created_and_pruned_to_5() {
        let dir = std::env::temp_dir().join(format!("st-snap2-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let db = dir.join("t.db");
        std::fs::write(&db, vec![0u8; 200 * 1024]).unwrap(); // >100KB
        // 造 8 个不同时间戳的既有快照
        for i in 0..8 {
            std::fs::write(dir.join(format!("t.db.auto-bak-2026010{}-000000", i)), b"x").unwrap();
        }
        snapshot_before_open(&db);
        let snaps: Vec<_> = std::fs::read_dir(&dir).unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".auto-bak-"))
            .collect();
        assert!(snaps.len() <= 5, "快照应prune到<=5，实际 {}", snaps.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ===== 2026-12-03 用户报障回归：「开关关了还在自动备份」=====
    //
    // 真实事故：主库长到 820MB 后，`snapshot_before_open` 在 1 分钟内
    // 复制了 5 份完整副本 = 4.0GB。用户以为界面上关掉「自动备份」就没事了，
    // 但那控制的是 `auto_backup_*`（另一个功能），两者毫无关系。

    /// ★ 大库不得被自动复制（这条是本次事故的核心）。
    #[test]
    fn large_db_is_not_snapshotted() {
        let dir = std::env::temp_dir().join(format!("st-snap-big-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let db = dir.join("t.db");
        {
            // 用稀疏文件模拟大库，不真占磁盘
            let f = std::fs::File::create(&db).unwrap();
            f.set_len(MAX_SNAPSHOT_BYTES + 1024).unwrap();
        }
        snapshot_before_open(&db);
        let baks = count_baks(&dir);
        assert_eq!(baks, 0, "超过上限的库不得自动快照（实测曾吃掉 4GB）");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `.no-auto-bak` 标记能彻底关闭。
    #[test]
    fn no_auto_bak_marker_disables_snapshot() {
        let dir = std::env::temp_dir().join(format!("st-snap-off-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let db = dir.join("t.db");
        std::fs::write(&db, vec![0u8; 200 * 1024]).unwrap();
        std::fs::write(dir.join(".no-auto-bak"), b"").unwrap();

        snapshot_before_open(&db);
        assert_eq!(count_baks(&dir), 0, ".no-auto-bak 存在时必须完全不快照");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 同一分钟内多次打开只产生一份（原实现每次 new 都复制）。
    #[test]
    fn same_minute_does_not_duplicate_snapshot() {
        let dir = std::env::temp_dir().join(format!("st-snap-rate-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let db = dir.join("t.db");
        std::fs::write(&db, vec![0u8; 200 * 1024]).unwrap();

        snapshot_before_open(&db);
        snapshot_before_open(&db);
        snapshot_before_open(&db);

        assert_eq!(count_baks(&dir), 1, "同一分钟多次打开只应有 1 份快照");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 小库仍要正常快照——限频不能把功能整体关死。
    #[test]
    fn small_db_still_snapshotted() {
        let dir = std::env::temp_dir().join(format!("st-snap-ok-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let db = dir.join("t.db");
        std::fs::write(&db, vec![0u8; 200 * 1024]).unwrap();

        snapshot_before_open(&db);
        assert_eq!(count_baks(&dir), 1, "小库应正常产生 1 份快照（保护不能被限频关死）");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn count_baks(dir: &std::path::Path) -> usize {
        std::fs::read_dir(dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .filter(|e| e.file_name().to_string_lossy().contains(".auto-bak-"))
                    .count()
            })
            .unwrap_or(0)
    }
}
