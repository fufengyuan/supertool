//! 真机 E2E 测试：用真实配置连真实 WireGuard 服务端，验证
//! 「绕开 tun2 split.rs panic + 完成握手」。
//!
//! 需要 root（创建 TUN）+ 网络可达。默认 `#[ignore]`，显式运行：
//!   sudo -E cargo test -p supertool-core --test wg_live_e2e -- --ignored --nocapture
//!
//! 之所以放在集成测试：`run_tunnel_in_process` 需要真实 TUN fd，只能在真机跑。

use std::sync::{Arc, Mutex};

use supertool_core::logic::wireguard_tunnel as wgt;

const PRIVATE_KEY: &str = "eBSu/JLlrDJr2Iw/hmmqQBOBDdPWhbxdZDb/hu/a+k4=";
const PEER_PUBLIC_KEY: &str = "dbhuALtqL1e9j7jJy3pOBOXDcQdSwc6S1P9nbkZ7qEA=";
const ENDPOINT: &str = "203.56.169.105:51820";
const ADDRESS: &str = "172.0.0.2/32";
/// ⚠️ 安全：只路由隧道内网 172.0.0.0/24，**绝不**动默认路由（不影响用户上网）。
const ALLOWED_IPS: &str = "172.0.0.0/24";
/// 隧道内 VPS 地址（ping 通即证明数据面转发 OK）。
const PEER_TUN_IP: &str = "172.0.0.1";

/// 通过 `sudo <exe> wg-tunnel` 创建 TUN 并取回 fd（复刻主进程 connect 的提权链路）。
fn create_tun_fd_via_helper() -> std::os::fd::OwnedFd {
    use std::os::fd::{AsRawFd, FromRawFd};
    let exe = std::env::var("SUPERTOOL_TEST_BIN")
        .unwrap_or_else(|_| "./target/debug/supertool".to_string());
    let conf_path = format!("/tmp/supertool-wg-e2e-{}.json", std::process::id());
    let sock_path = format!("/tmp/supertool-wg-e2e-{}.sock", std::process::id());
    let conf = format!(
        r#"{{"configId":"e2e","configName":"e2e","privateKey":"{PRIVATE_KEY}",
        "peerPublicKey":"{PEER_PUBLIC_KEY}","peerEndpoint":"{ENDPOINT}",
        "presharedKey":"","address":"{ADDRESS}","mtu":1420,
        "peerAllowedIPs":"{ALLOWED_IPS}"}}"#
    );
    std::fs::write(&conf_path, conf).expect("写 conf");
    let _ = std::fs::remove_file(&sock_path);

    // 监听 unix socket 等待 helper 回传 fd
    let listener = std::os::unix::net::UnixListener::bind(&sock_path).expect("bind unix socket");
    // 以 root 启动 helper（测试进程已是 root，直接 spawn 即可）
    let mut child = std::process::Command::new(&exe)
        .args(["wg-tunnel", "--conf", &conf_path, "--socket", &sock_path])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::inherit())
        .spawn()
        .expect("启动 wg-tunnel helper");

    let (stream, _) = listener.accept().expect("accept helper 连接");
    // 复刻生产：socket 设非阻塞 + 重试 recv_fd（macOS 上 cmsg 可能稍后到达；
    // 无数据时 recv_fd 返回「未收到 fd」而非阻塞，需重试）。
    stream
        .set_nonblocking(true)
        .expect("set_nonblocking");
    let mut got: Option<i32> = None;
    for _ in 0..200 {
        match wgt::recv_fd(stream.as_raw_fd()) {
            Ok(fd) => {
                got = Some(fd);
                break;
            }
            Err(e) if e.contains("未收到 fd") || e.contains("os error 35") => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(e) => panic!("recv_fd 失败: {}", e),
        }
    }
    let raw = got.expect("接收 TUN fd");
    let owned = unsafe { std::os::fd::OwnedFd::from_raw_fd(raw) };
    // 诊断：先不 wait（保持 helper 存活），观察 poll 是否仍 NVAL
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    let _ = std::fs::remove_file(&conf_path);
    let _ = std::fs::remove_file(&sock_path);
    owned
}

#[test]
#[ignore = "需要 root + 真实 VPS 可达（sudo -E cargo test ... -- --ignored）"]
fn live_connect_handshake_succeeds() {
    // 非 root 直接跳过（TUN 创建需要 root）
    if unsafe { libc::geteuid() } != 0 {
        eprintln!("SKIP: 非 root，跳过真机 E2E");
        return;
    }

    let rt = tokio::runtime::Runtime::new().expect("runtime");
    rt.block_on(async {
        let conf = wgt::TunnelConfig {
            config_id: "e2e".into(),
            config_name: "e2e".into(),
            private_key: PRIVATE_KEY.into(),
            peer_public_key: PEER_PUBLIC_KEY.into(),
            peer_endpoint: ENDPOINT.into(),
            preshared_key: Some(String::new()),
            address: Some(ADDRESS.into()),
            mtu: Some(1420),
            peer_allowed_ips: Some(ALLOWED_IPS.into()),
            dns: Some("1.1.1.1".into()),
        };

        let tun_fd = create_tun_fd_via_helper();
        let status = Arc::new(Mutex::new(wgt::TunnelStatus::new()));

        // 启动隧道任务；给它 40s 内完成握手（含重试窗口）
        let st = status.clone();
        let handle = tokio::spawn(async move {
            wgt::run_tunnel_in_process(conf, "/tmp/nonexistent-sidecar.json", tun_fd, st).await
        });

        // 轮询状态，等待 connected=true（握手成功）或超时
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(40);
        let mut connected = false;
        while tokio::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            let s = status.lock().unwrap();
            if s.connected {
                connected = true;
                eprintln!("✅ 握手成功：{}", s.log.join(" | "));
                break;
            }
        }
        // 打印最终状态便于诊断
        {
            let s = status.lock().unwrap();
            eprintln!(
                "最终状态: connected={} handshaking={} link={:?} iface={:?}",
                s.connected, s.handshaking, s.link_state, s.tun_interface
            );
            eprintln!("日志尾部:\n{}", s.log.iter().rev().take(20).cloned().collect::<Vec<_>>().join("\n"));
        }

        // 数据面验证：ping 隧道内 VPS 地址（走 TUN↔socket 转发）。
        // 用 spawn_blocking 跑 ping，避免阻塞 runtime 工作线程（否则隧道 task 可能被卡）。
        if connected {
            let ip = PEER_TUN_IP.to_string();
            let out = tokio::task::spawn_blocking(move || {
                std::process::Command::new("ping")
                    .args(["-c", "3", "-t", "5", &ip])
                    .output()
            })
            .await;
            match out {
                Ok(Ok(o)) => {
                    let stdout = String::from_utf8_lossy(&o.stdout);
                    eprintln!("ping {} 输出:\n{}", PEER_TUN_IP, stdout);
                    if !o.status.success() {
                        eprintln!("⚠️ ping 失败——见下方 TUN read 诊断与隧道日志");
                    }
                }
                Ok(Err(e)) => eprintln!("执行 ping 失败: {}", e),
                Err(e) => eprintln!("ping join 失败: {}", e),
            }
            // ping 后 dump 诊断（TUN read 调用/返回值 + rx/tx）
            tokio::time::sleep(std::time::Duration::from_secs(4)).await;
            let s = status.lock().unwrap();
            eprintln!("=== ping 后 TunnelStatus ===");
            eprintln!("bytes_sent={} bytes_received={}", s.bytes_sent, s.bytes_received);
            eprintln!("日志尾部:\n{}", s.log.iter().rev().take(25).cloned().collect::<Vec<_>>().join("\n"));
        }

        // 主动断开（无论成败都要收尾，避免 fd/接口残留）
        if let Ok(mut s) = status.lock() {
            s.shutdown = true;
        }
        let _ = tokio::time::timeout(std::time::Duration::from_secs(3), handle).await;

        assert!(connected, "期望完成 WireGuard 握手（connected=true）");
    });
}
