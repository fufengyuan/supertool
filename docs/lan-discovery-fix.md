# 局域网「发现不了彼此」根因与修复（2026-12-07）

> 用户报障：「这些局域网功能都无法发现彼此，功能完全是不可用状态」，并追问
> 「原版为什么没问题，移植到 supertool 里面之后就一堆问题」。

## 一、现象与实测证据

本机（macOS，en0 = 192.168.1.69/24）运行的是 **12-06 15:37 安装的旧版**。

| 检查项 | 结果 | 来源 |
|---|---|---|
| 应用进程 & 端口 | `supertool` PID 16374，UDP `*:18146`、TCP `*:18145 (LISTEN)` | 实测 `lsof` |
| 以 reuse 方式再绑 18146 | **失败** `Address already in use (os error 48)` | 实测（Python + Rust 各一次） |
| 自主广播 255.255.255.255:18146 | 15s 内自收 **0 包** | 实测 |
| 接口广播地址 | `en0: 192.168.1.69 netmask 0xffffff00 broadcast 192.168.1.255` | 实测 `ifconfig` |
| 设备身份 | `resolve_device_id() = 7d:d4:d5:b3:8d:99`（用 IOPlatformUUID 兜底，非 MAC） | 数据 `lanchat-identity-diag.txt` |

**结论**：旧版监听 socket 未开 `SO_REUSEADDR/SO_REUSEPORT`，任一进程抢先绑上 18146 后，整机其它实例静默失联。

## 二、四条断点（按影响排序）

### 1. UDP 发现端口独占 + 一次失败永久放弃（主因）

`network.rs::start_udp_presence_listener` 原实现：

```rust
let socket = UdpSocket::bind(("0.0.0.0", UDP_PRESENCE_PORT)).await
    .map_err(...)?;                      // ① 裸 bind，独占端口
...
let (size, addr) = socket.recv_from(&mut buf).await
    .map_err(...)?;                      // ② 一次错误就 return，静默死亡
```

- ① 同机第二份 SuperTool、旧版本残留、原版 lanchat.app 都会抢同一端口；后启动者永久收不到宣告。
  这正是 localsend 在 2026-12-06 修过的同一问题（`tauri/src/commands/localsend.rs:1205`）。
- ② 会失败的是 spawn 出去的闭包，`?` 之后没有任何重试路径，端口被释放但不再 rebuild。

### 2. 广播只发全局地址

`send_to(..., ("255.255.255.255", 18146))`：依赖路由表的有限广播，/16、/23 网段与隔离型 AP 会丢；
多网卡时只走默认路由那块；周期 30s，丢一个包对端就要多等 30s（75s 判离线，两次丢包即闪下限）。

### 3. 连上之后不再重连

只在 `store_peer_update` 成功那一刻 spawn 一次 `connect_peer`；对端重启 → 离线清理 →
即使随后 UDP 宣告恢复，`senders` 已被移除却**没有重连触发器**。首次连接若撞在对方还没
`TcpListener::bind` 的瞬间（同时开机），双方就永久「在线但连不上」，私聊报「对方已离线」。

### 4. 设备身份被「可用 MAC」强行覆盖

`resolve_device_id` 第 1 层只要拿到的不是占位 MAC 就直接采用；macOS 当前给的就是
`02:00:00:00:00:00`（占位，被排掉）→ 走到 IOPlatformUUID 兜底（实测成立）。
但用户**关闭「限制追踪 IP 地址 / 私有 Wi-Fi 地址」**后，系统会改成真实 MAC →
`resolve_profile_device_id` 判定「解析出可用身份」→ **device_id 静默变更**，对端视为新设备，
历史会话全部失效。这是潜在雷，非本次主因。

## 三、「原版没问题、移植后一堆问题」的结构性原因

| 维度 | 原版 lanchat.app | 移植进 SuperTool | 后果 |
|---|---|---|---|
| 进程 | 独立进程，独占 18145/18146 | 与 SuperTool 同进程 | 任何抢占 18146 的进程都会互相破坏 |
| 故障可见性 | 线程 panic → 进程退出，立刻可见 | Tauri `catch_unwind` 吞掉，**功能悄悄失效** | 「看起来正常但发现不了」 |
| 初始化失败 | 必须成功才能启动 | `init_lanchat_state` 失败只 `log::error!` 一行，应用照常启动 | 用户看不到任何提示 |
| 网络环境 | 开发者的干净局域网 | 用户机器上有 VPN(utun×4)、AWDL、多个网桥、多份安装 | 全局广播更容易被丢 |
| 数据目录 | `com.lanchat.desktop` | `~/.supertool` 下的 `lanchat.sqlite3` | 与原版共存时两边各有一套身份，互相可见但**不是同一套会话** |

再加一层：**旧版二进制仍在运行**（12-06 15:37 安装，12-07 10:38 的提交没装上去），
即使代码已修，用户感知到的仍是旧行为。

## 四、本次修复（`third_party/lanchat/src-tauri/src/network.rs`）

1. `bind_reuse_udp(port)`：socket2 开 `SO_REUSEADDR + SO_REUSEPORT + SO_BROADCAST`，
   主循环 `bind` 失败每 5s 重试，`recv_from` 错误只记日志、退避递增、连续 20 次才重建 socket。
   > 已知边界：**别人（旧版/原版）已独占时，reuse 也绑不上**——macOS 要求在 bind 之前设置，
   > 抢占方不配合就无法加入。这类实例会被 `panic_guard::record("udp-dead", …)` 留痕，异常在日志可见。
2. `broadcast_to_lan()` + `broadcast_targets_from()`：枚举接口算 `ip | ~mask` 定向广播，
   排除回环/链路本地/awdl/llw/nan/utun/tun/tap/gif/stf/lo/点对点；全部失败再兜底全局广播。
3. 广播周期 30s → **8s**（单测 `broadcast_period_tolerates_packet_loss` 锁「周期 × 3 < 离线阈值」）。
4. `start_reconnect_sweeper`：每 20s 对「online 且 last_seen ≤ 60s 且无活连接」的设备重连，单轮上限 8 个。
5. `local_ip_address()` 改为打分选择（名称像 en/eth/wlan + 私有地址优先，排除 bridge/vmnet/anpi/utun），
   避免 mDNS 注册到虚拟机网段。
6. 新增 `panic_guard.rs`：链式 panic hook 写 `<数据目录>/lanchat-panic.log` 并保留原 hook。
7. `third_party/lanchat/src-tauri/Cargo.toml` 增加 `socket2 = "0.5"`（与 tauri crate 同版本，Cargo 去重为一份）。

## 五、验证

- `cargo check -p lanchat` / `cargo check -p supertool --bin supertool`：0 error。
- `cargo test -p lanchat --lib`：**197 passed, 0 failed**；其中 network 模块 10 项，新增 5 项：
  - `presence_socket_allows_second_binder`（同端口两次 reuse 绑定都成功）
  - `plain_bind_is_exclusive_control_group`（对照组：不开 reuse 的裸绑必须失败——证明问题真实存在）
  - `broadcast_targets_are_unicast_sane` / `p2p_and_airdrop_interfaces_are_excluded`
  - `broadcast_period_tolerates_packet_loss`
- 未做：真机双设备互通验证（需要两台机器同时装新包）；本机单实例无法验证「同端口第二监听者能收到广播」。

## 六、遗留与后续建议

1. **必须在两台设备上都装新包**（旧版仍在跑就永远是旧行为）。
2. 若用户在「私有 Wi-Fi 地址」关闭前后观察到设备「变成新设备」，需要把 device_id 改为
   **持久化随机 UUID**（不随网卡变化），涉及 `profiles` 迁移，单独排期。
3. mDNS 的 `SERVICE_TYPE` 是 `_lanchat._tcp.local.`，与原版兼容；若要支持跨版本，保持不动。
4. scapy/容器等重度网络环境（多网卡、DLNA 限速）仍可能需要「手动连接 IP:18145」兜底。
