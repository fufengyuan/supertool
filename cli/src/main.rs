mod commands;
mod guide;
mod output;
mod runtime;
mod types;
mod utils;

use clap::Parser;
use commands::*;
use output::print_error;
use runtime::CliRuntime;
use std::process;
use types::Cli;

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let code = run(&cli).await;
    process::exit(code);
}

/// 统一执行入口：所有命令的错误处理与 exit code 规范化都在这里收口。
/// - JSON 模式（全局 --json 或命令级 -j）下错误输出 `{"ok": false, "error": {...}}` 到 stderr
/// - exit code 规范：0=成功 1=业务错误 2=参数错误(clap) 3=需审批 4=连接失败 5=高危拦截
async fn run(cli: &Cli) -> i32 {
    // 全局 --json 开启时置位 JSON 模式（命令级 -j 由各命令内部处理）
    if cli.json {
        output::set_json_mode(true);
    }

    match dispatch(cli).await {
        Ok(()) => output::EXIT_OK,
        Err(e) => {
            let code = output::exit_code_for(&e);
            let raw = e.to_string();
            let msg = output::strip_error_code_prefix(&raw);
            if output::is_json_mode() {
                output::print_error_json(code, msg);
            } else {
                print_error(msg);
            }
            code
        }
    }
}

/// 命令分发（独立函数以便各分支使用 `?` 传播 init 错误）
async fn dispatch(cli: &Cli) -> Result<(), anyhow::Error> {
    match &cli.command {
        types::Commands::Version => {
            if output::is_json_mode() {
                output::print_json(&serde_json::json!({ "version": env!("CARGO_PKG_VERSION") }));
            } else {
                println!("SuperTool CLI v{}", env!("CARGO_PKG_VERSION"));
            }
            Ok(())
        }
        types::Commands::Guide => {
            guide::print_guide();
            Ok(())
        }
        types::Commands::Todo { action } => {
            let mut rt = init_rt(cli)?;

            let _audit_started = std::time::Instant::now();

            let result = cmd_todo(&mut rt, action).await;

            audit_record(&mut rt, &cli.command, &result, _audit_started.elapsed());

            result
        }
        types::Commands::Subtask { action } => {
            let mut rt = init_rt(cli)?;

            let _audit_started = std::time::Instant::now();

            let result = cmd_subtask(&mut rt, action).await;

            audit_record(&mut rt, &cli.command, &result, _audit_started.elapsed());

            result
        }
        types::Commands::Project { action } => {
            let mut rt = init_rt(cli)?;

            let _audit_started = std::time::Instant::now();

            let result = cmd_project(&mut rt, action).await;

            audit_record(&mut rt, &cli.command, &result, _audit_started.elapsed());

            result
        }
        types::Commands::Server { action } => {
            let mut rt = init_rt(cli)?;

            let _audit_started = std::time::Instant::now();

            let result = cmd_server(&mut rt, action).await;

            audit_record(&mut rt, &cli.command, &result, _audit_started.elapsed());

            result
        }
        types::Commands::Cicd { action } => {
            let mut rt = init_rt(cli)?;

            let _audit_started = std::time::Instant::now();

            let result = cmd_cicd(&mut rt, action).await;

            audit_record(&mut rt, &cli.command, &result, _audit_started.elapsed());

            result
        }
        types::Commands::Db { action } => {
            let mut rt = init_rt(cli)?;

            let _audit_started = std::time::Instant::now();

            let result = cmd_db(&mut rt, action).await;

            audit_record(&mut rt, &cli.command, &result, _audit_started.elapsed());

            result
        }
        types::Commands::Log { action } => {
            let mut rt = init_rt(cli)?;

            let _audit_started = std::time::Instant::now();

            let result = cmd_log(&mut rt, action).await;

            audit_record(&mut rt, &cli.command, &result, _audit_started.elapsed());

            result
        }
        types::Commands::Git { action } => {
            let mut rt = init_rt(cli)?;

            let _audit_started = std::time::Instant::now();

            let result = cmd_git(&mut rt, action).await;

            audit_record(&mut rt, &cli.command, &result, _audit_started.elapsed());

            result
        }
        types::Commands::Mfa { action } => {
            let mut rt = init_rt(cli)?;

            let _audit_started = std::time::Instant::now();

            let result = cmd_mfa(&mut rt, action).await;

            audit_record(&mut rt, &cli.command, &result, _audit_started.elapsed());

            result
        }
        types::Commands::Note { action } => {
            let mut rt = init_rt(cli)?;

            let _audit_started = std::time::Instant::now();

            let result = cmd_note(&mut rt, action).await;

            audit_record(&mut rt, &cli.command, &result, _audit_started.elapsed());

            result
        }
        types::Commands::Accounting { action } => {
            let mut rt = init_rt(cli)?;

            let _audit_started = std::time::Instant::now();

            let result = cmd_accounting(&mut rt, action).await;

            audit_record(&mut rt, &cli.command, &result, _audit_started.elapsed());

            result
        }
        types::Commands::Weekly { action } => {
            let mut rt = init_rt(cli)?;

            let _audit_started = std::time::Instant::now();

            let result = cmd_weekly(&mut rt, action).await;

            audit_record(&mut rt, &cli.command, &result, _audit_started.elapsed());

            result
        }
        types::Commands::Nginx { action } => {
            let mut rt = init_rt(cli)?;

            let _audit_started = std::time::Instant::now();

            let result = cmd_nginx(&mut rt, action).await;

            audit_record(&mut rt, &cli.command, &result, _audit_started.elapsed());

            result
        }
        types::Commands::Backup { action } => {
            let mut rt = init_rt(cli)?;

            let _audit_started = std::time::Instant::now();

            let result = cmd_backup(&mut rt, action).await;

            audit_record(&mut rt, &cli.command, &result, _audit_started.elapsed());

            result
        }
        types::Commands::Audit { action } => {
            let mut rt = init_rt(cli)?;
            cmd_audit(&mut rt, action).await
        }
        types::Commands::Mcp { action } => {
            let mut rt = init_rt(cli)?;
            cmd_mcp(&mut rt, action).await
        }
        types::Commands::WgTunnel { conf, socket } => {
            supertool_core::logic::wireguard_tunnel::run_tunnel(conf, socket)
                .await
                .map_err(|e| output::fail(output::EXIT_BUSINESS, format!("[wg-tunnel] {}", e)))
        }
        types::Commands::Serve { host, port } => {
            let rt = init_rt(cli)?;
            cmd_serve(rt, &host, *port).await
        }
    }
}

/// 启动 Web 服务
async fn cmd_serve(rt: CliRuntime, host: &str, port: u16) -> Result<(), anyhow::Error> {
    use supertool_webserver::{auth, ownership, state::AppState, build_router};

    // 初始化 users 表 + ownership 表
    {
        let db = rt.core.db().lock().map_err(|e| anyhow::anyhow!("数据库锁失败: {}", e))?;
        auth::init_users_table(&db.conn())?;
        ownership::init_ownership_table(&db.conn())?;

        // 首启引导：库中无任何账号 → 建 admin，随机密码打印到控制台。
        // **不走 HTTP 注册端点**（该端点已删除，公网无法自助开户）。
        match auth::bootstrap_admin(&db.conn()).map_err(|e| anyhow::anyhow!(e))? {
            Some(password) => {
                println!("  已自动创建管理员账号 admin，初始密码: {}", password);
                println!("  （请登录后尽快在「设置 → 账号管理」修改）");
            }
            None => {}
        }
    }

    let addr = format!("{}:{}", host, port);
    println!("SuperTool Web 服务启动中...");
    println!("  地址: http://{}", addr);
    println!("  数据目录: {}", rt.data_dir.display());
    println!("  账号由管理员在「设置 → 账号管理」维护（本服务不提供注册入口）");

    let state = AppState::with_remote(
        rt.core,
        rt.data_dir,
        std::env::var("SUPERTOOL_JWT_SECRET")
            .unwrap_or_else(|_| "supertool-dev-secret-change-me-please".to_string()),
        true,
        port,
    );

    // 远程访问：注入局域网基址（二维码可用的 IP 字面量）。
    // 仅当绑定全部网卡时才可构造局域网链接；回环绑定下二维码留待隧道提供。
    if let Some(remote) = state.remote.clone() {
        let lan = lan_bases_for_bind(host, port);
        if !lan.is_empty() {
            println!(
                "  远程访问: 已启用（手机可配对访问，{} 个局域网地址）",
                lan.len()
            );
        } else if host == "0.0.0.0" || host == "::" {
            println!("  远程访问: 已启用（局域网地址探测为空，可在设置中开启隧道）");
        } else {
            println!("  远程访问: 已启用（绑定回环，手机访问请开启隧道）");
        }
        remote.set_lan_bases(lan);
    }

    let app = build_router(state.clone());
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    // 绑定成功：回填真实监听端口（隧道转发目标依赖它；端口 0 时隧道必然起不来）
    state.set_remote_port(port);
    // with_connect_info：让 handler 能拿到客户端 IP（登录/注册限流按 IP 计数）
    let serve_future = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    );

    // RAII 守护：进程退出（含 Ctrl-C）时清理 cloudflared 子进程，防孤儿。
    let shutdown = async move {
        let _ = tokio::signal::ctrl_c().await;
        if let Some(remote) = state.remote.clone() {
            remote.shutdown();
        }
    };

    tokio::select! {
        result = serve_future => { result?; }
        _ = shutdown => {
            println!("\nSuperTool Web 服务已停止");
        }
    }

    Ok(())
}

/// 依据绑定地址枚举可构造二维码的局域网基址 `(IP 字面量, base_url)`。
///
/// `0.0.0.0` / `::` 表示监听全部网卡：枚举非回环的私有网卡地址。
/// 具体字面量绑定则直接使用该字面量（回环除外——回环地址对手机不可达）。
fn lan_bases_for_bind(host: &str, port: u16) -> Vec<(String, String)> {
    let is_wildcard = host == "0.0.0.0" || host == "::" || host == "[::]";
    if !is_wildcard {
        if host == "127.0.0.1" || host == "::1" || host == "localhost" {
            return Vec::new();
        }
        return vec![(host.to_string(), format!("http://{}:{}", host, port))];
    }
    local_ip_addresses()
        .into_iter()
        .map(|ip| (ip.clone(), format!("http://{}:{}", ip, port)))
        .collect()
}

/// 枚举本机非回环 IPv4 地址（局域网可达地址）。
///
/// 只用标准库的 UDP connect 技巧探测默认出口地址，不做任何网络配置改动。
fn local_ip_addresses() -> Vec<String> {
    let mut out = Vec::new();
    // 探测默认出口地址（不发送任何数据包，仅让内核选源地址）
    if let Ok(socket) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if socket.connect("8.8.8.8:80").is_ok() {
            if let Ok(local) = socket.local_addr() {
                let ip = local.ip();
                if !ip.is_loopback() {
                    out.push(ip.to_string());
                }
            }
        }
    }
    out
}

/// 初始化 runtime 并注入全局 --json 模式
fn init_rt(cli: &Cli) -> Result<CliRuntime, anyhow::Error> {
    let mut rt = CliRuntime::init()
        .map_err(|e| output::fail(output::EXIT_BUSINESS, format!("初始化失败: {}", e)))?;
    rt.json_mode = cli.json;
    Ok(rt)
}

/// 敏感/变更操作名单：审计所有可能影响系统状态（exec/deploy/写操作）或读取敏感内容
/// （server read/db query/nginx fetch 等）的命令；纯只读列表类命令不记，避免审计噪音
fn is_write_operation(cmd: &types::Commands) -> bool {
    use types::{
        AccountingCommands as A, BackupCommands as B, CicdCommands as C, Commands as Cmd,
        DbCommands as D, GitCommands as G, LogCommands as L, MfaCommands as M, NginxCommands as N,
        NoteCommands as NT, ProjectCommands as P, ServerCommands as S, SubtaskCommands as ST,
        TodoCommands as T, WeeklyCommands as W,
    };
    match cmd {
        Cmd::Todo { action } => matches!(
            action,
            T::Add { .. } | T::Complete { .. } | T::Uncomplete { .. } | T::Delete { .. } | T::Edit { .. } | T::Clear
        ),
        Cmd::Subtask { action } => matches!(action, ST::Add { .. } | ST::Complete { .. } | ST::Delete { .. }),
        Cmd::Project { action } => matches!(action, P::Add { .. } | P::Update { .. } | P::Delete { .. }),
        Cmd::Server { action } => matches!(
            action,
            S::Add { .. }
                | S::Delete { .. }
                | S::Exec { .. }
                | S::ExecBatch { .. }
                | S::Read { .. }
                | S::Download { .. }
                | S::Mkdir { .. }
                | S::Rm { .. }
                | S::JavaRestart { .. }
        ),
        Cmd::Cicd { action } => matches!(action, C::Deploy { .. } | C::Rollback { .. } | C::Cancel { .. }),
        Cmd::Db { action } => matches!(action, D::Query { .. } | D::Redis { .. } | D::Disconnect { .. }),
        Cmd::Log { action } => matches!(action, L::Add { .. } | L::Delete { .. }),
        Cmd::Git { action } => matches!(action, G::Pull { .. } | G::Push { .. } | G::Commit { .. } | G::Checkout { .. }),
        Cmd::Mfa { action } => matches!(action, M::Add { .. } | M::Delete { .. }),
        Cmd::Note { action } => matches!(
            action,
            NT::Add { .. }
                | NT::Update { .. }
                | NT::Delete { .. }
                | NT::AddGroup { .. }
                | NT::UpdateGroup { .. }
                | NT::DeleteGroup { .. }
        ),
        Cmd::Accounting { action } => matches!(
            action,
            A::Add { .. }
                | A::Update { .. }
                | A::Delete { .. }
                | A::AddCategory { .. }
                | A::DeleteCategory { .. }
                | A::AddBudget { .. }
                | A::DeleteBudget { .. }
        ),
        Cmd::Weekly { action } => matches!(action, W::Save { .. }),
        Cmd::Nginx { action } => matches!(
            action,
            N::Add { .. }
                | N::Update { .. }
                | N::Delete { .. }
                | N::Fetch { .. }
                | N::Test { .. }
                | N::Deploy { .. }
        ),
        Cmd::Backup { action } => matches!(action, B::Export { .. } | B::Import { .. } | B::ExportCsv),
        _ => false,
    }
}

/// 审计记录（仅写操作）：命令描述（含参数）经 log_sanitizer 脱敏后入库，
/// 审计失败静默忽略，不阻塞主流程
fn audit_record(
    rt: &mut CliRuntime,
    cmd: &types::Commands,
    result: &Result<(), anyhow::Error>,
    elapsed: std::time::Duration,
) {
    if !is_write_operation(cmd) {
        return;
    }
    let desc =
        supertool_core::logic::log_sanitizer::sanitize_string(&format!("{:?}", cmd));
    let desc: String = desc.chars().take(500).collect();
    let status = if result.is_ok() { "success" } else { "failed" };
    let _ = rt.core.record_audit(
        "cli",
        "",
        &desc,
        "",
        "",
        status,
        elapsed.as_millis() as i64,
    );
}
