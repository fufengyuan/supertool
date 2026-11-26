# 05 · 局域网 IM — 网络层与跨平台审查

> 审查范围：`core/src/lan.rs`、`core/src/commands_lan.rs`、`core/src/db/lan.rs`、`tauri/src/commands/lan.rs`、`tauri/src/embedded_web.rs`、前端 `src/views/lan/*`、`src/utils/tauri-api.ts`
> 方式：**只读审查**，未修改任何源码。本文件为唯一产出。
> 结论分级：**确认缺陷**（代码可证）/ **待验证**（需实机或需另一环境）。

---

## 0. 结论摘要（先看这一节）

用户症状「他能发出去、对方能收到，但他自己的对话框空白」——本次审查找到**五条互相独立的成因**，任一条都足以单独造成该症状，而且它们在代码里同时存在。

> **排查顺序建议：先 R0，再 R1，再 R4，最后 R2/R3。** R0 是唯一能解释「只有新装的机器出问题、老机器正常」的一条，与用户描述最贴合。

| # | 根因 | 症状对应 | 证据强度 |
|---|------|----------|----------|
| **R0** ★ | **全新安装的库 `chat_messages.progress` 列亲和性是 `REAL`**（`db/mod.rs:345` 先建表），而 `db/lan.rs:125/149` 把该列声明并读取为 `i64`；rusqlite 的 `as_i64()` 遇到 Real 存**直接 `Err(InvalidType)`**，`rows.collect()` 让整条查询失败 → 前端拿空数组 → **对话框永久空白**。写入不受影响，事件通道也不受影响，所以"对方能收到"照旧。**只打新装机器，老库（INTEGER）不复现。** | 「刚装好 → 他空白」+「对方能收到」 | **确认缺陷**（§4.6，本机 DB 对比实测） |
| **R1** | UDP 49152 用了 `SO_REUSEADDR` + macOS `SO_REUSEPORT`，**同机多开（含内置 Web 服务那份 LAN 节点）时两个 socket 都能绑定成功，内核把全部包只投给其中一个**。谁的接收线程抢到，谁的界面就有消息，另一个永远空白。 | 「他发出去对方能收到」+「他自己界面空白」 | **确认缺陷**（本机实测复现，见 §1.3） |
| **R2** | 「本机显示的 IP」与「实际用于收包的网卡」不是同一个概念，`detect_local_ip()` 取枚举到的**第一个**非虚拟 IPv4；`lan_get_network_info` 把这个 IP 当作"本机地址"展示，但它与内核实际选路/收包的接口可能不同 → 对方按这个 IP 回连到错误网卡 → 半通。 | 单向通 / 半通 | **确认缺陷**（逻辑可证，见 §2） |
| **R3** | 消息通道**发送走"我主动连对方"，接收却依赖"对方连我"的同一个 UDP 端口**；UDP 无连接、无重传、无到达确认，`send_to` 返回成功只代表**本机协议栈接受**，不代表对方收到。发送侧却据此返回 `sent: true`。 | 界面显示"已发送"但实际未达 | **确认缺陷**（见 §4） |
| **R4** | **Windows 版根本无法编译**：`core` 有 3 处未加 `cfg` 门控的 `std::os::unix::*` 导入。若"同事的 Windows"能装上运行，说明它跑的不是当前这份源码（或是旧版/另一分支产物）。 | 平台支持判断 | **确认缺陷**（见 §3.1） |

> ⚠️ 对 R4 的解读很关键：**当前代码不支持 Windows**。若同事确实在 Windows 上跑起来了，必须先确认他装的是哪个版本/从哪构建的，否则后续所有 Windows 假设都建立在错误前提上（标注**需实机确认**）。

### ★★ 关于 R0（优先级最高）

`progress` 列的建表亲和性与 Rust 侧读取类型不一致，导致**新装库的整行消息读取全部失败**。详见 §4.6 —— 那里给出了完整证据链（DDL 执行顺序、SQLite 亲和性、rusqlite 源码、DB 实测对比）与 30 秒验证命令。

**请先用 §4.6 的两条 `sqlite3` 命令确认对方库是 `REAL` 还是 `INTEGER`**：
- 输出 `REAL` → 命中 R0，直接修这个，不必再查 R1/R2；
- 输出 `INTEGER` → R0 不适用，转向 R1（§7.1 查 socket 数量）与 R4（§7.3 查身份）。

---

## 1. 端口与绑定

### 1.1 端口清单（代码事实）

| 用途 | 端口 | 协议 | 绑定地址 | 出处 |
|------|------|------|----------|------|
| UDP 发现心跳 + **文本消息** + 头像/协作广播 | **49152** | UDP | `0.0.0.0`（`Ipv4Addr::UNSPECIFIED`） | `core/src/lan.rs:95`、`:192`、`:221`、`:235` |
| TCP 文件传输 + **超过 800 字节的文本消息** | **49154** | TCP | `0.0.0.0` | `core/src/lan.rs:96`、`:512` |
| 内置 Web 服务（IM 中转 / HTTP + WS） | **14200** → 14999..15006 | TCP | `0.0.0.0` | `tauri/src/embedded_web.rs:15`、`:18`、`:85-88` |

两条通道**端口不重叠**：LAN IM 用 49152/49154，内置 Web 用 14200+，所以任务书第 5 问担心的"端口被占 → IM 起不来"在端口号层面**不成立**。真正的冲突在 §1.3（同一个 49152 被同一进程绑定两次）。

### 1.2 绑定地址：**不是** loopback，但也没有按网卡绑定

```rust
// core/src/lan.rs:192
let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), DISCOVERY_PORT);
// :221
sock.bind(&addr.into())
// :235
log::info!("[LAN] UDP socket bound on 0.0.0.0:{}", DISCOVERY_PORT);
```

```rust
// core/src/lan.rs:512
match std::net::TcpListener::bind(format!("0.0.0.0:{}", tcp_port_val)) {
```

**结论**：绑定的是 `0.0.0.0`，**没有**误绑 `127.0.0.1`。所以"只有本机能连"这个最常见病因**不成立**——任务书里担心的 loopback 混用问题可以排除。

但另有一个**真实的 loopback 混用点**：`core/src/lan.rs:244`

```rust
let local_ip = Self::detect_local_ip().unwrap_or_else(|| "127.0.0.1".to_string());
```

`detect_local_ip()` 失败时回退成 `127.0.0.1`，这个值会被 `lan_get_network_info` 直接展示给用户（§2.3），也会被用于计算定向广播地址（§2.2）。此时显示"本机 IP = 127.0.0.1"，而 socket 实际绑在 `0.0.0.0` 上——**显示与监听不一致**。

### 1.3 R1：49152 被重复绑定，内核只把包投给其中一个

`core/src/lan.rs:199-220`：

```rust
sock.set_reuse_address(true)...          // :199  SO_REUSEADDR
sock.set_broadcast(true)...              // :201  SO_BROADCAST
#[cfg(target_os = "macos")]
{
    // SO_REUSEPORT on macOS for UDP broadcast/multicast receiving
    libc::setsockopt(raw_fd, SOL_SOCKET, libc::SO_REUSEPORT, ...)   // :204-219
}
```

这些选项的本意是"允许多个进程各自收到广播/组播"。但在**同一个进程内多次 `LanService::start()`**、或同机跑两份 LAN 节点时，后果是负面的：

**本机实测（macOS，复刻上述绑定序列，未改动任何源码）**：

```
双实例均绑定成功: ('0.0.0.0', 49444) ('0.0.0.0', 49444)
A 收到: 60 条 ['peer0', 'peer1', 'peer2']
B 收到: 0 条 []
=> 同一源端的包固定落到同一 socket: True
```

即：**两个 socket 都 `bind` 成功、都不报错，但所有包只进 A，B 一条都收不到。** 这不是"负载均衡"，而是内核把全部流量固定投给其中一个（同源端保持一致）。这正好解释了症状的形状：

- 抢到 socket 的那份实例：能收消息 → 界面正常；
- 没抢到的那份实例：`recv_from` 永远空转 → **界面永远空白**；
- 但它的**发送**用的是自己的 socket 发往对方 49152，`send_to` 走的是内核选路，**不依赖是否抢到接收队列** → 对方能收到。

**"能发出去、但收不到回来"——语义完全吻合。**

同机产生两份 LAN 节点是**代码的正常路径**，不是异常操作：

```rust
// tauri/src/main.rs:401-403  —— 桌面端启动时 auto_start
crate::commands::lan::init_lan_service_with_db(&db_path_str);
crate::commands::lan::auto_start_lan(app.handle());
```

```rust
// webserver/src/dispatch.rs:420-442 —— 任何 lan_* 命令都会触发 lan_ensure
fn lan_ensure(state: &AppState) {
    if core_lan::get_lan_service().is_some() { ... return; }
    let db_path = state.data_dir.join("supertool.db");
    let _ = core_lan::init_lan_service_with_db(...);
    ...
    let _ = core_lan::auto_start_lan_core(None);
}
```

`LAN_SERVICE` 是 `OnceLock` 单例（`core/src/commands_lan.rs:9`），理论上桌面端与内置 Web 服务共用一份——**但前提是两者的 db 路径相同**。`init_lan_service_with_db` 用 `OnceLock::set` 且**只认第一次调用**（`commands_lan.rs:23-27`），第二次调用会返回 `Err("DB path already set")` 并被 `let _ =` 吞掉。若两条路径算出的 data_dir 不同（自定义 `~/.supertool_dir`、或内置 Web 用 `state.data_dir` 而桌面端用 `supertool_dir`），就会出现"路径设置失败但无人察觉"，进而各自 `auto_start_lan_core`。

**另一条必然导致重复绑定的路径**（与"socket 泄漏"叠加）：

- `LanService::start()` 在 `:240` 就把 `is_running` 置 `true`，而 **TCP 监听线程在 `:510` 之后才 `bind`，失败时只 `return`**（`:514-521`）——TCP 失败不会回滚 `is_running`，服务"看起来在跑"但 49154 上没有监听。此时 `ensure_running()`（`:569-574`）认为一切正常，实际文件传输和大消息永久失败。
- `stop()` 只是 `drop` 掉 UDP socket 并置标志（`:550-561`），**没有 join 线程，也没有等端口释放**。快速 stop→start（前端 `lanStartIfStopped` 每 12 秒调用一次，`LanViews` 的 `AUTO_RECONNECT_MS`）时旧 socket 可能仍在飞，`SO_REUSEADDR` 让新 socket **绑定必然成功**，于是又形成 §1.3 的抢包格局。

**判定：确认缺陷。** 这在 macOS 上危害最大（`SO_REUSEPORT` 只在 macOS 分支开启，`:204`）；Windows/Linux 上 `SO_REUSEADDR` 的语义是"允许多个 socket 绑同一端口但不独占收包"，行为依平台而异——**需实机确认**。

### 1.4 端口冲突无重试/无回退（与内置 Web 服务形成对比）

| 通道 | 端口冲突时的行为 |
|------|------------------|
| LAN UDP 49152 | `set_reuse_address` + `SO_REUSEPORT` → **几乎永不失败**，静默与别的实例共享端口（即 §1.3） |
| LAN TCP 49154 | `bind` 失败 → 写一条日志后 `return`，**`start()` 仍返回 `Ok(())`**（`:514-521` vs `:547`） |
| 内置 Web | **有完整回退**：14200 → 14999..15006 逐个探测（`embedded_web.rs:84-92`） |

LAN 通道完全**没有**"探测下一个可用端口 + 通过心跳把真实端口告诉对方"的机制。而心跳里写的是**硬编码常量**而非实际端口：

```rust
// core/src/lan.rs:415（心跳）与 :781（discovery 回复）
"messagePort": DISCOVERY_PORT,   // 恒为 49152
```

接收侧也照抄这个值（`:628-631`）：

```rust
let message_port = data["messagePort"].as_u64().map(|p| p as u16)
    .unwrap_or(addr.port());
```

**两边固定端口一致（都是 49152），这点没问题**；但也意味着"端口可变"这个设计从未存在——只要 49152 抢不到接收队列，就永久失效。

### 1.5 附加：文件传输完全忽略对端通告的端口

`send_file` 把 `peer.message_port` 读出来传进 `do_send_file`（`lan.rs:2082`、`:2096`），但接收端参数被写成 `_peer_tcp_port`（下划线＝**故意不用**，`:2137`）：

```rust
// core/src/lan.rs:2137
fn do_send_file(
    peer_addr: &str,
    _peer_tcp_port: u16,      // ★ 传进来但完全不使用
    ...
```

实际连接用的是**编译期常量**：

```rust
// core/src/lan.rs:2158-2163
let mut stream = TcpStream::connect_timeout(
    &format!("{}:{}", peer_addr, FILE_TRANSFER_PORT)   // ★ 恒为 49154
        .parse()...,
    Duration::from_secs(10),
)
```

**后果**：只要两端 `FILE_TRANSFER_PORT` 一致（当前都是 49154）就没事；但它彻底堵死了"端口回退"的可能性——无法通过心跳通告真实端口来实现动态端口。同时 `:2094` 的日志仍打印 `FILE_TRANSFER_PORT`，**日志与实际行为一致但都错误地忽略了配置**，排障时容易误判。

**判定：确认缺陷**（设计僵化，非本次症状直接成因）。

### 1.6 附带：前端端口候选列表比后端回退窗口窄

| 侧 | 端口范围 | 出处 |
|----|----------|------|
| 后端绑定 | 14200, 14999..**15006**（8 个） | `embedded_web.rs:15-18`、`:86-88` |
| 前端探测 | 14200, 14999, 15000, 15001, **15002**（仅 5 个） | `src/utils/tauri-api.ts:52-58` |

若 14999–15002 全被占用、后端落到 15003–15006，**前端永远探测不到** → `resolveImBase()` 返回 `null` → `ensureImToken()` 打印 `'[IM] 桌面端未发现本机内置 Web 服务（候选端口均未响应）'`（`tauri-api.ts:122`）→ **IM 功能整体不可用，但 LAN IM 不受影响**。

**判定：确认缺陷**（影响 IM 页，不影响 LAN 面板；与本次症状无关，但同为"界面空白"的独立成因）。

---

## 2. 多网卡选择（任务书要求优先排查的一条）

### 2.1 `detect_local_ip()` 只取"第一个"，不判断接口能力

```rust
// core/src/lan.rs:1582-1605
fn detect_local_ip() -> Option<String> {
    if let Ok(interfaces) = if_addrs::get_if_addrs() {
        for iface in interfaces {
            if iface.is_loopback() { continue; }                    // :1585
            let name = iface.name.to_lowercase();
            if name.starts_with("tun")  || name.starts_with("tap")
            || name.starts_with("utun") || name.starts_with("docker")
            || name.starts_with("br-")  || name.starts_with("veth")
            || name.starts_with("virbr")                            // :1589-1595
            { continue; }
            if let if_addrs::IfAddr::V4(v4) = iface.addr {
                return Some(v4.ip.to_string());                     // :1600  ★ 第一个就返回
            }
        }
    }
    None
}
```

问题有四层：

1. **只返回第一个**（`:1600` 直接 `return`），不做"哪个是默认路由出口"的判断。
2. **黑名单靠接口名前缀**：`tun/tap/utun/docker/br-/veth/virbr`。**本机实测**（`ifconfig`）：
   ```
   en0:     192.168.1.69     ← 真实局域网
   utun4:   10.8.0.20        ← OpenVPN 隧道（已被前缀过滤，侥幸正确）
   ```
   但 macOS 的 `bridge0`、`ap1`、`awdl0`、`anpi0/1`、`en1..en4` 都**不在黑名单**里，且都可能持有 IPv4。Windows 上真正的受限网络适配器名形如「以太网 2」「本地连接」、Hyper-V 的 `vEthernet (Default Switch)`、VMware 的 `VMware Network Adapter VMnet8`、WSL 的 `vEthernet (WSL)`——**这套前缀黑名单对 Windows 基本无效**。
3. **不检查接口是否 `UP`**：`if_addrs` 会把 down 掉的接口也列出来，一个已断开的 Wi-Fi 残留地址可能被选中。
4. **不检查地址是否可路由**：链路本地 `169.254.x.x`、CGNAT `100.64/10` 都没排除（对比 `embedded_web.rs` 的 `is_pairing_reachable_ip` **做了**这些排除，两处逻辑不一致）。

### 2.2 定向广播按"假设 /24"计算

```rust
// core/src/lan.rs:389-397
let directed_broadcast = if let Some(octets) = Self::ip_to_octets(&hb_local_ip) {
    // Assume /24 subnet: x.y.z.255
    Some(SocketAddr::new(
        IpAddr::V4(Ipv4Addr::new(octets[0], octets[1], octets[2], 255)),
        DISCOVERY_PORT,
    ))
} else { None };
```

`/16`（如 `172.20.0.0/16`）、`/22`、`/23` 的办公网里，`x.y.z.255` **不是该子网的广播地址**，包会发到不存在的地址或被丢弃。代码里 `if_addrs` 明明提供了 `v4.broadcast`（`lan.rs:252-253` 就打印了它），却没用它来算定向广播——**已有信息未使用**。

好消息是心跳同时发了三个目标（`:423` 受限广播 `255.255.255.255`、`:429` 组播 `239.255.0.1`、`:435` 定向广播），只要有一路成功就算"网络可用"（`:422-441`）。这掩盖了定向广播算错的问题，但也意味着**失败原因被 `any_success` 静默吞掉**。

### 2.3 ★ R2：`lan_get_network_info` 展示的 IP 与实际收包网卡可能不一致

```rust
// core/src/commands_lan.rs:437-451
pub fn lan_get_network_info() -> Result<serde_json::Value, String> {
    let result = with_lan(|lan| {
        serde_json::json!({
            "address": lan.get_local_ip(),          // ← 来自 detect_local_ip() 的快照
            "ports": "49152/49154",                 // ← 硬编码字符串
            "version": env!("CARGO_PKG_VERSION"),
        })
    });
```

这个 `address` 只是 `start()` 那一刻 `detect_local_ip()` 的**一次性快照**（`lan.rs:244-245`），之后再不更新：

- **不随网络切换更新**：Wi-Fi 断开换有线、VPN 拔插、DHCP 换址，`local_ip` 还是旧值。前端 `LanUsers.vue:541` 只在 `onMounted` 时读一次（`networkInfo.value = await ...lanGetNetworkInfo()`），之后再没人刷新 → 用户看到的是**开机时的 IP**。
- **与监听 socket 无关联**：socket 绑 `0.0.0.0`（所有网卡），而展示的是"某一时刻枚举到的第一个地址"。二者语义不同，代码里没有任何机制保证一致。
- **`ports` 是写死的字符串**：`:442` 和 `:448` 两处都是 `"49152/49154"`，不反映任何运行时状态。若 49154 实际 `bind` 失败（§1.4），界面依然显示"端口 49152/49154"，**用户完全无感**。

**半通的机制**：对方收到这个 IP 后，把 `peer.address` 记成它（`lan.rs:670`: `address: addr.ip().to_string()`）——注意 `addr.ip()` 是**包实际来源地址**，这部分是对的；但用户拿界面上那个"本机 IP"去做排查/手工连通性测试时，测的是一个**可能不在监听的那个网卡**上的地址，于是得到"我能连他、他连不上我"的错觉。

**判定：确认缺陷**（展示与事实脱钩）；"该 IP 导致对方回连失败"的具体影响程度**需实机确认**（因为实际收发都用 `addr.ip()` 回填，不直接依赖这个展示值）。

### 2.4 收到非预期接口的广播：**不丢弃**（这是对的，但带来一个隐患）

```rust
// core/src/lan.rs:288-289
let is_local = addr.ip().to_string() == recv_local_ip || addr.ip().is_loopback();
```

这个 `is_local` **只用于日志标注**（`:307-320` 决定是否打 `*** EXTERNAL ***`），**没有任何过滤作用**。所以：

- ✅ 好处：多网卡环境下收到的广播不会被误丢，这是正确的保守策略；
- ⚠️ 隐患：任何能到达 49152 的 UDP 包都会被当作 peer 处理，`handle_udp_message` 里只校验 `userId` 非空且不等于自己（`:609-617`），**无来源校验、无鉴权、无签名**。同一广播域内任何人都能伪造 peer、注入消息、触发头像写入磁盘（`:880-881`）。属安全面问题，非本次症状主因，但一并记录。

---

## 3. 跨平台风险清单

### 3.1 Windows：**当前代码无法编译**（★ 确认缺陷）

`core` 中三处 `std::os::unix` 导入**没有 `#[cfg(unix)]` 门控**，而 `core/src/logic/mod.rs` 无条件 `pub mod wireguard; pub mod wireguard_tunnel;`：

| 文件 | 行 | 导入 |
|------|-----|------|
| `core/src/lan.rs` | **8** | `use std::os::unix::io::AsRawFd;` |
| `core/src/logic/wireguard.rs` | 3 | `use std::os::unix::io::{AsRawFd, FromRawFd, RawFd};` |
| `core/src/logic/wireguard_tunnel.rs` | 10 | `use std::os::unix::io::{AsRawFd, RawFd};` |

`core/Cargo.toml` 中**没有** `[target.'cfg(...)'.dependencies]` 段，`libc` 是全平台依赖。

**影响判定**：

- `lan.rs:8` 的 `AsRawFd` 是**唯一**服务于 `#[cfg(target_os = "macos")]` 块（`:204-220`）的导入，对它加 `#[cfg(unix)]` 就能修掉 lan 这一处；但 `wireguard*.rs` 是 core 的常驻模块，需要整体门控。
- 因此 Windows 构建会在 **core 编译阶段**失败，`tauri/src/main.rs:1` 那句 `windows_subsystem = "windows"` 只是表明"曾经打算支持 Windows"，不代表现在能构建。
- `tauri/tauri.conf.json` 的 `bundle.targets` 含 `"msi"` / `"nsis"`，`targets` 还含 `"deb"`——**打包目标声明了 Windows/Linux，但源码路径没跟上**。

> **需实机确认**：请确认同事机器上装的 SuperTool 是哪个版本、从哪构建的。若它真能在 Windows 运行，那它**不是当前这份源码**编译出来的，本次所有 Windows 代码级结论都要按"那个版本"重新核对。

### 3.2 Windows：若将来要让 LAN 可用，需补的平台事项

| 事项 | 现状 | 判定 |
|------|------|------|
| `SO_BROADCAST` | ✅ 已设（`lan.rs:201` `set_broadcast(true)`），Windows 同样必需 | 正确 |
| `SO_REUSEADDR` | ⚠️ 已设（`:199`）。**Windows 上语义与 Unix 完全不同**：Windows 的 `SO_REUSEADDR` 允许**完全劫持**已被占用的端口（相当于 Linux 的 `SO_REUSEPORT` 加强版），会加剧 §1.3 的抢包问题。Windows 推荐 `SO_EXCLUSIVEADDRUSE` 来固化端口所有权 | **确认缺陷**（放大 R1，需实机确认程度） |
| `SO_REUSEPORT` | macOS 专用 `cfg`，Windows 无此选项 → 编译/运行都不受影响（该块被 `cfg` 排除） | 无风险 |
| 组播 | `join_multicast_v4(239.255.0.1, UNSPECIFIED)`（`:228`）。Windows 上应显式指定**加入哪个接口**（第二参数用该网卡 IP 而非 `0.0.0.0`），否则在多网卡机器上可能加入错误的接口 | **待验证** |
| `ifconfig` 解析 | `commands_lan.rs:780` `Command::new("ifconfig")`，失败回退 `ip -4 addr`（`:784`）。**Windows 两个命令都不存在** → `get_local_ipv4_addrs()` 返回 `Err`，`lan_check_network_permission` 退化为只用 `255.255.255.255` 一个目标（`:721-727`、`:741`） | **确认缺陷**（Windows 上网卡枚举完全失效） |
| 截图 | `lan.rs:2347-2350` 只试 `screencapture`(macOS)/`gnome-screenshot`/`scrot`/`import`，**全是 Unix 工具**，Windows 全失败并返回 `Err("截图失败：未找到可用的截图工具")`（`:2360`） | **确认缺陷**（非致命，功能不可用） |
| 防火墙 | 代码中 **0 处** `netsh advfirewall` 或任何防火墙规则注册（`grep` 全仓库无命中）。Windows Defender 首次运行会为 `supertool.exe` 弹窗，**用户点"取消"后规则被记为阻止且不再弹窗** → 入站 UDP 49152、TCP 49154 永久静默丢弃 | **确认缺陷**（见 §3.4） |
| 单实例 | **无** `tauri-plugin-single-instance`（`tauri/Cargo.toml:13-19` 插件列表无此项，`main.rs:311-316` 无 `.plugin(...)`）→ 用户可双击启动多个实例，**每个实例都会抢 49152** → 直接触发 R1 | **确认缺陷** |

### 3.3 macOS

| 事项 | 现状 | 判定 |
|------|------|------|
| Local Network 隐私权限 | `core/src/lan.rs` 无 `NSLocalNetworkUsageDescription`（全仓库 grep 无命中），`tauri.conf.json` 也无 `Info.plist` 注入。macOS 14+ 首次访问局域网会弹「允许 SuperTool 查找本地网络设备？」，**拒绝后同样不再询问** | **确认缺陷**（与 Windows 弹窗同构） |
| 权限自检 | `lan_check_network_permission`（`commands_lan.rs:716-774`）**只用 `send_to` 探测**，即"能广播出去"≠"能收到入站"。macOS 的 Local Network 权限同时拦入站与出站，但 `PermissionDenied` 只在**极少数**场景返回；多数情况下 `send_to` 成功而 `recv` 从未到达 → **自检报"granted"，实际收不到** | **确认缺陷**（自检覆盖不到 R1/R2 的失效模式） |
| 组播/广播接收 | `SO_REUSEPORT` 已加（`:204-220`）—— 但它同时是 R1 的放大器 | 见 §1.3 |
| Entitlements | `tauri/SuperTool.entitlements` 已声明 `network.client` / `network.server` / `network.multicast` | 正确（但 DMG 分发若未签名/未公证，TCC 行为另说，**需实机确认**） |
| `utun` 过滤 | 前缀黑名单覆盖 `utun`/`tun`/`tap` → 本机实测 OpenVPN 的 `10.8.0.20` 被正确跳过 | 有效（但见 §2.1 其它漏洞） |

### 3.4 Linux

| 事项 | 现状 | 判定 |
|------|------|------|
| 端口/绑定 | 同上，`0.0.0.0` 绑定正确 | 无风险 |
| `SO_REUSEPORT` | 仅 macOS `cfg` 开启，Linux 走 `SO_REUSEADDR`。Linux 的 `SO_REUSEADDR` 对 UDP **允许多个 socket 绑同端口，但只有最后一个生效**，同样会造成"收不到" | **待验证** |
| 网卡枚举 | `ifconfig` 失败回退 `ip -4 addr`（`commands_lan.rs:783-787`）。**但解析逻辑只认 `inet ` 前缀行**（`:794`），而 `ip -4 addr` 的输出里 `inet` 前有缩进（`trim()` 后能匹配 ✅） | 大概率可用，**待验证** |
| 防火墙 | 无 `ufw`/`firewalld` 规则注册；`deb` 安装后不自动放行 | **确认缺陷** |
| 桌面环境 | `screenshot()` 依赖 `gnome-screenshot`/`scrot`/`import`，现代 GNOME 默认都**没装** | **确认缺陷**（非致命） |

### 3.5 权限配置（`tauri/capabilities/default.json`）

`capabilities` 只约束 **IPC 权限**（前端能调哪些 Tauri API），**不约束 socket 能力**——socket 由 Rust 后端直接使用，不受 capabilities 限制。检查结果：

- `windows` 列表含 `main` / `floating-todo` / `floating-assistant`，本地域 `local: true`；
- 与网络相关的 IPC 命令（`lan_*`）都是自定义 `#[tauri::command]`，**不需要**在 capabilities 里单独授权（自定义命令默认对 `local` 域开放）；
- **结论：capabilities 不是本次故障原因**，无需为 LAN 加权限项。

> 唯一相关的一条：`shell:allow-open` / `opener:allow-open-path` 已授权，LAN 的"打开文件夹"功能不受限。

---

## 4. 消息传输通道 —— 为什么"单向通"在架构上就有保证

### 4.1 通道拓扑

```
        A（发送方）                              B（接收方）
   ┌──────────────┐                        ┌──────────────┐
   │ UDP socket   │ ── 49152 ────────────▶ │ UDP socket   │  ≤800 字节文本 / 心跳 / 广播
   │ 0.0.0.0:49152│                        │ 0.0.0.0:49152│
   └──────────────┘                        └──────────────┘
   ┌──────────────┐                        ┌──────────────┐
   │ TcpStream    │ ── 49154 ────────────▶ │ TcpListener  │  >800 字节文本 / 文件
   │ 主动 connect │                        │ 0.0.0.0:49154│
   └──────────────┘                        └──────────────┘
```

**不存在**"长连接"：每条消息都是**新的、无状态的**出站动作。文本走 UDP（`lan.rs:1679-1709`），超过 800 字节走 TCP（`:1668-1677` → `send_message_tcp` `:1713`）。

### 4.2 ★ R3：发送成功 ≠ 送达，但接口谎报成功

```rust
// core/src/lan.rs:1696-1705
match udp.send_to(data.as_bytes(), &target) {
    Ok(sent_bytes) => {
        log::info!("[LAN] UDP sent {} bytes (payload {})", sent_bytes, data_len);
        return Ok(msg_id.clone());          // ← 只要本机协议栈接受就报成功
    }
    Err(e) => { ... return Err(format!("UDP 发送失败: {}", e)); }
}
```

`send_to` 返回 `Ok` **只表示包被交给本机网络栈**。UDP 无握手、无 ACK、无重传、无应用层回执。因此：

- 对方防火墙丢包 → 这边**依然** `sent: true`；
- 对方没抢到 49152 的接收队列（R1）→ 这边**依然** `sent: true`；
- 对方进程已退出 → 这边**依然** `sent: true`（发往本网段不存在的 IP 也不会立即报错）。

前端照单全收（`src/utils/tauri-api.ts:1310-1317`）：

```ts
const data = unwrapLanPayload(res.data)
const ok = !!res.success && (data as any)?.success !== false && (data as any)?.sent === true
return { success: ok, sent: ok, messageId: ok ? ... : undefined, ... }
```

`ChatPanel.vue:483` 在 `result.success` 时把消息插进本地气泡列表 → **用户看到"已发送"，但对方可能从未收到**。任务书里"他发消息，对方能收到"说明这一次真的到了；但**同样的代码在丢包/抢队列时也会显示"已发送"**，导致排障时无法区分"发了但没到"和"发了没发出去"。

### 4.3 接收侧：落库 + 事件双写，任一环断裂即"空白"

```rust
// core/src/lan.rs:793-851  "message" 分支
msg_history.lock().unwrap().push(msg.clone());          // 内存
...
if let Ok(conn) = db_conn.lock() {
    let _ = lan::insert_chat_message(&conn, &chat_msg);  // :822  ★ 错误被吞
}
...
if let Some(em) = emitter {
    let _ = em.emit("lan-message-received", data.clone()); // :850  ★ 前端靠这个刷新
}
```

两个关键缺陷：

1. **DB 错误被 `let _ =` 完全吞掉**（`:822`，全文共 17 处同类 `let _ = lan::*`）。若落库失败（见 §4.4 的锁竞争），消息只存在于内存 `message_history`，而 UI 一律查 DB（`lan_get_messages_between` → `db::get_messages_between`），**界面就是空的**，且**日志里一个字都没有**。
2. **UI 的实时刷新完全依赖 `lan-message-received` 事件**。这个事件的送达依赖 emitter 链路：`LanService.emitter` ← `set_lan_emitter` ← Tauri `app.emit` / Web `EventBus`。历史上这里出过两次事故（`lanRealtimeWiring.test.ts` 有记录：emitter 被启动快照成 `None`）。当前已改为运行时现读（`:324`、`:492`、`:535`），**这条修得对**。

**兜底机制**：`ChatPanel.vue:809-812` 每 4 秒调 `refreshLatestMessages()` 从 DB 拉最新一页。这意味着**即使事件全丢，只要消息落库了，最多 4 秒后也会出现**。反过来说——

> **界面持续空白 = 消息根本没落库，或用户身份变了导致查不到。** 这是本次排查最重要的判据（见 §6 验证方法）。

### 4.4 ★ 身份不一致 → 查不到自己该看的消息

消息按 `(fromUserId, toUserId)` 双向查询（`core/src/db/lan.rs:294-300`）：

```sql
SELECT * FROM chat_messages
WHERE (fromUserId = ?1 AND toUserId = ?2) OR (fromUserId = ?2 AND toUserId = ?1)
```

而 `?1` 是**前端传来的** `myUserInfo.value.id`（`ChatPanel.vue:178-183`）：

```ts
const history = await getTauriAPI().lanGetMessagesBetween(
  myUserInfo.value.id,        // ← 来自 getUserInfo()
  props.peer.id, PAGE_SIZE, currentPage.value * PAGE_SIZE
);
```

`myUserInfo` 的初始化有**兜底值 `'unknown'`**（`ChatPanel.vue:131-138`）：

```ts
myUserInfo.value = await getTauriAPI().getUserInfo();
} catch (error) {
  myUserInfo.value = { id: 'unknown', name: 'Unknown', avatar: DEFAULT_LAN_AVATAR };
}
```

同时 `MainLayout.vue:423-426` 在服务未初始化时会**伪造一个随机 id**：

```ts
const userInfo = await api.lanGetUserInfo().catch(() => ({ id: '', name: '' }))
const userId = userInfo.id || `user_${crypto.randomUUID().slice(0, 8)}`   // ★ 随机 id
await api.startLan(userId, userName)
```

而 `LanService::new()` **不把 user_id 写入 DB**（`lan.rs:135-174` 全文无 `save_lan_setting` 调用）——只有 `init_lan_node_from_db` 会生成并持久化 `my_user_id`（`commands_lan.rs:39-47`）。两条启动路径产生的身份**可能不同且不持久**：

- `auto_start_lan_core` → 走 `init_lan_node_from_db` → 持久化 `user_xxx`，**稳定**；
- `lan_start(userId, userName)`（`MainLayout.toggleLan` 调）→ 直接 `LanService::new(user_id, ...)`，**用前端传来的值**，若前端拿到空则用随机 `user_<8位>`，**每次点开 LAN 面板都可能变一个新身份**。

身份一变：
- 自己发出的消息记在 `fromUserId = 旧id`；
- 现在查 `(新id, peer.id)` → **一条都查不到** → **对话框空白**；
- 但发送时用的是新 id，对方收到的 `from` 是新 id，对方能正常显示 → **"他能发出去，对方能收到，他自己空白"**。

**这条与 R1 症状完全重合，必须同时排查。** 判定：**确认缺陷**（无持久化保证 + 前端随机兜底）。

### 4.5 附加：TCP 大消息丢发送方名字

```rust
// core/src/lan.rs:1242-1244（接收侧）
let chat_msg = ChatMessage {
    from_user_id: sender_id.to_string(),
    from_user_name: sender_id.to_string(),   // ★ 用 id 当显示名
```

UDP 路径有 `fromName`（`:1683-1684`），TCP 路径只在握手行传 `LAN-SEND <user_id>`（`:1733`），**不带昵称**。所以超过 800 字节的消息在接收方显示的是 `user_xxxx` 而非昵称；且发事件时 `fromName` 也填 `sender_id`（`:1279`）。属**确认缺陷**（非本次主因）。

### 4.6 ★★ 全新安装库：`progress` 列 REAL 亲和 + 按 i64 读取 → **整行消息读取失败 → 对话框永久空白**

这是本次审查**末期发现、且与症状吻合度最高**的一条。它只打**新装机器**，完美解释"同事新装 → 他空白；我本机老库 → 正常"。

#### 证据链

**第 1 步：两张表的 DDL 存在两份，且类型不同**

| 位置 | `progress` 类型 | 实际执行顺序 |
|------|------------------|--------------|
| `core/src/db/mod.rs:345`（`chat_messages`）、`:360`（`file_transfers`） | **`REAL DEFAULT 0`** | `init_db` 开头的 `execute_batch`（`:104`–`:782`），**先执行** |
| `core/src/db/lan.rs:47`、`:62` | `INTEGER DEFAULT 0` | `lan::init_lan_tables(conn)`（`db/mod.rs:1136`），**后执行** |

**第 2 步：后执行的那份完全无效**

`lan.rs` 的建表语句是 `CREATE TABLE IF NOT EXISTS chat_messages (...)`（`db/lan.rs:35` 起）。既然 `db/mod.rs` 已经建过同名表，**`IF NOT EXISTS` 使整条语句被静默跳过**——`lan.rs` 里的 `INTEGER` 从未生效。

> 这与 CLAUDE.md 第 5 条（"`CREATE TABLE IF NOT EXISTS` 不会给已存在的表补列"）是同一类陷阱的变体：**它同样不会修正已存在表的列类型**。

**第 3 步：SQLite 按"列亲和性"转换写入值**

`REAL` 亲和性下，写 `0`（i64）会被存成 **Real** 存储类。**本机实测**：

```python
最终生效定义含 progress REAL : True
最终生效定义含 progress INTEGER: False
写入成功；存储类 = real
```

**第 4 步：rusqlite 的 `i64` 读取遇到 Real 直接报错**

`rusqlite-0.32.1/src/types/from_sql.rs:136-141`：

```rust
impl FromSql for i64 {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        value.as_i64()          // → ValueRef::Real(_) 落到 `_ => Err(FromSqlError::InvalidType)`
    }
}
```

`value_ref.rs:41-46`：

```rust
pub fn as_i64(&self) -> FromSqlResult<i64> {
    match *self {
        ValueRef::Integer(i) => Ok(i),
        _ => Err(FromSqlError::InvalidType),    // ★ Real 命中这里
    }
}
```

**第 5 步：HEAD 版本正是按 `i64` 读的**

```rust
// core/src/db/lan.rs:125 / :149  ——  HEAD 版本
pub progress: i64,

// core/src/db/lan.rs:229, 259        （get_all_chat_messages / 文件传输）
//              :320, 357             （get_messages_between / get_messages_with_file_transfers）
//              :440, 473             （按用户查询）
progress: row.get("progress")?,        // ★ 每一处读到了 Real 都 Err
```

**第 6 步：读取失败 → 整个查询返回 `Err` → 前端拿到空数组**

`get_messages_between` 用 `rows.collect()`（`db/lan.rs:324` 附近）——**任意一行解码失败，整个 `collect::<Result<Vec<_>>>()` 就返回 `Err`**，而不是跳过该行。于是：

```rust
// core/src/lan.rs  →  commands_lan.rs:699-708
match lan::get_messages_between(&conn, &user_id1, &user_id2, limit, offset) {
    Ok(msgs) => json!({ "success": true, "data": data }),
    Err(e) => json!({ "success": false, "error": e.to_string() }),   // ★ 走这里
}
```

前端 `tauri-api.ts:1288-1294`：

```ts
const res = await tauriInvoke<any>('lan_get_messages_between', {...})
if (res.success && res.data) { return res.data as any[] }
return []          // ★ 静默返回空数组
```

**`ChatPanel.vue:178-190` 把 `[]` 当"没有历史消息"** → 界面上一条都不显示 → **对话框空白**。而且 `loadMessageHistory` 的 `catch` 只捕获**抛异常**的情况（`tauri-api` 这里返回 `[]` 而非抛错），**连错误提示都不会弹**。

#### 为什么"对方能收到"仍然成立

发送路径里，消息**先落库**（`lan.rs:1663-1665` `insert_chat_message`）、**再发 UDP**（`:1696`）。

- **写入不受影响**：写入绑的是 `i64`，`REAL` 亲和性会把 `0` 转成 `0.0` 存下，**INSERT 成功**。
- **对端也正常**：对端读库时若同样命中 Real 也会失败，但**实时消息走事件**（`lan_message_received` 事件带的是 UDP 原始 payload，**不经过 DB 解码**），所以只要事件到达，气泡就能显示。
- 但**自己的界面**依赖"打开对话框 → 查库"，一次查询失败就空白；4 秒兜底轮询（`ChatPanel.vue:809-812`）也查库，**同样失败**，而且失败被 `catch {}` 静默（`:240-242`）。

> 于是形成与症状完全一致的不对称：
> **能发（写库成功 + UDP 发出）→ 对方能收到（事件/或对方读库正常）→ 自己查库失败 → 自己的对话框永远空白。**

#### 为什么本机不复现

**本机实测**（`~/.supertool/supertool.db`）：

```
chat_messages 的 progress 存储类 = integer
file_transfers 的 progress 定义  = progress INTEGER DEFAULT 0
```

我的库是**早期版本建的**（那时 `lan::init_lan_tables` 的 `INTEGER` 先落地，或 `db/mod.rs` 尚无这两张表），所以亲和性是 INTEGER，`row.get::<i64>` 正常 → **我这边一切正常**。而**全新安装**走的是 §4.6 第 1 步的顺序，得到 REAL → **新人必挂**。

**这完全解释了"同事新装 → 他空白，对方（我）正常"**，且与操作系统无关（macOS/Windows/Linux 都一样）。

#### 判定与验证

**判定：确认缺陷**（类型亲和性 + rusqlite 严格类型校验，两处可证）。

**快速验证**（在空白那台执行，最直接）：

```bash
# ① 看该库 progress 的实际亲和性（★ 新装机器应为 REAL，老库为 INTEGER）
sqlite3 ~/.supertool/supertool.db \
  "SELECT name, sql FROM sqlite_master WHERE name IN ('chat_messages','file_transfers');" \
  | grep -i progress
#   期望输出 REAL  → 命中本缺陷
#   输出 INTEGER   → 本缺陷不适用，回去查 R1/R2/R4

# ② 看实际存储类（REAL 亲和下必为 real）
sqlite3 ~/.supertool/supertool.db "SELECT typeof(progress) FROM chat_messages LIMIT 3;"
#   输出 real → 命中；输出 integer → 不命中
```

**应用日志验证**：`lan_get_messages_between` 失败时 core 会返回 `{"success":false,"error":"Invalid column type Real ..."}`（错误串含 `Invalid column type`），但前端**不打印**。抓包/看 IPC 原始返回最可靠：

```js
// 开发者工具 Console
await window.__TAURI_INTERNALS__.invoke('lan_get_messages_between',
  { userId1: '<我的id>', userId2: '<对方id>', limit: 50, offset: 0 })
// 命中缺陷时返回：{ success: false, error: "Invalid column type Real at index ..." }
```

#### 修复方向

1. **两份 DDL 合一**：`db/lan.rs` 的 `chat_messages` / `file_transfers` 建表语句与 `db/mod.rs` 的版本**必须一致**（当前是两份、类型还不一样）。最好的做法是**只保留一处**（集中在 `db/mod.rs`），`db/lan.rs` 删除重复建表。
2. **读取端用 `f64` 而非 `i64`**：既然实际亲和性是 `REAL`，结构体字段与 `row.get` 都应用 `f64`（progress 本来就是百分比，`f64` 语义更对）。
3. **老库不需要强制迁移（但可选做）**：`i64 → f64` 之后，`FromSql for f64` 同时吃 Integer 与 Real（`from_sql.rs:154-162`），所以**老库（INTEGER）与新库（REAL）都能正常读**，迁移不是必须的。若追求 schema 一致，可做一次性迁移，但**优先级低于第 1、2、4、5 条**——迁移本身有风险（重建表时 `localUserId` 等列易漏，参见 `db/lan.rs:517` 记录的历史事故）。
4. **读取要能容错**：`rows.collect()` 让一行坏掉就全盘失败。建议逐行 `filter_map(|r| r.ok())` 或至少把失败行**打日志**，别让"一行类型不符"变成"整个对话框空白"。
5. **前端不要静默吞错**：`tauri-api.ts:1291` 的 `return []` 与 `ChatPanel` 的 `catch {}` 让这个缺陷**在 UI 层完全无声**。至少 `console.error` 一次。

> ✅ **并行会话已在修这条**：审查期间 `core/src/db/lan.rs` 与 `core/src/lan.rs` 被另一会话改动（`progress: i64 → f64`、`100 → 100.0`、`(x*100.0) as i64 → *100.0`），时间戳 12:02/12:05，晚于我读取的 11:10。**本报告的所有行号以 HEAD（`git show HEAD:`）为准。**
>
> **该修复方向正确，且不会把故障转移到老库** —— 我核对了 rusqlite 源码：`FromSql for f64`（`from_sql.rs:154-162`）**同时接受 Integer 与 Real**：
> ```rust
> impl FromSql for f64 {
>     fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
>         match value {
>             ValueRef::Integer(i) => Ok(i as f64),   // ★ 老库（INTEGER）也能读
>             ValueRef::Real(f) => Ok(f),             // ★ 新库（REAL）能读
>             _ => Err(FromSqlError::InvalidType),
>         }
>     }
> }
> ```
> 对比 `i64` 版本只接受 `Integer`（`ValueRef::Real` 直接 Err）。所以 **`i64 → f64` 恰好同时兼容新老两种库**，是正确的最小修复。
>
> ⚠️ 仍需注意两点：
> 1. 该修复**没有统一两份 DDL**（`db/lan.rs:47` 已改 `REAL`，但 `:62` 的 `file_transfers` 仍是 `INTEGER`）——因 `IF NOT EXISTS` 二者都不生效，纯粹是无害的"假一致性"，但会误导后续维护者。建议直接删掉 `db/lan.rs` 里这两段重复建表，只留 `db/mod.rs`。
> 2. 修复**未补回归测试**。§4.6 这类"SQL 字符串 + 类型亲和"缺陷，`cargo check` 永远发现不了，必须有"用真实 `Database::new` 建库 → 写入 → 读出"的端到端用例（`db/lan.rs:517` 已有的 `file_transfer_schema_tests` 是正确范式，照抄一份针对 `progress` 的即可）。

---

## 5. 与内置 Web 服务（14200）的关系

### 5.1 端口不重叠

LAN IM 走 49152/49154，内置 Web 走 14200+（`embedded_web.rs:15`、`:85-88`）。**不会互相占用端口**，任务书第 5 问的"端口被占 → IM 起不来"不成立。

### 5.2 但存在**进程内两份 LAN 节点**的真实风险（放大器）

两条独立启动路径都会拉起 LAN：

| 路径 | 触发时机 | 代码 |
|------|----------|------|
| 桌面端 | 应用启动 | `tauri/src/main.rs:401-403` |
| Web/IM | **任何** `lan_*` 命令 | `webserver/src/dispatch.rs:467-468` → `lan_ensure` |

`LAN_SERVICE` 是 `OnceLock` 单例（`commands_lan.rs:9`），正常应共用。但：

```rust
// core/src/commands_lan.rs:23-27
pub fn init_lan_service_with_db(db_path: &str) -> Result<(), String> {
    LAN_SERVICE.get_or_init(|| Arc::new(Mutex::new(None)));
    LAN_DB_PATH.set(db_path.to_string())
        .map_err(|_| "DB path already set".to_string())    // ★ 第二次调用必定失败
}
```

调用方全部用 `let _ = ` 吞掉这个错误（`tauri/src/commands/lan.rs:25-27`、`webserver/src/dispatch.rs:432`）。**若桌面端与内置 Web 算出的 data_dir 不同**（自定义 `~/.supertool_dir` 时极易发生——`main.rs:330-350` 读该文件，而 `state.data_dir` 来自 webserver 自己的 config），则 `LAN_DB_PATH` 保持第一个值，第二份节点仍会 `init_lan_node_from_db` 并在**同一端口**起第二套 socket → 直接触发 R1。

### 5.3 IM 通道（14200）与 LAN 通道是两套并行体系

- IM：HTTP + WS 经 14200，消息落 `im_messages` 表，服务端中转，**跨网可用**；
- LAN：UDP/TCP 直连，消息落 `chat_messages` 表，**同网段可用**。

两者**不共享消息表、不互相同步**。用户在「消息」页（`/messages` → `ImView.vue`）看到的是 IM；在侧栏 LAN 面板看到的是 LAN。**若同事以为在用 IM、实际点开的是 LAN 面板（或反之），就会出现"我发了但界面没有"的错觉** —— 这个「两个 IM 入口」的产品问题是症状的可能来源之一，**需实机确认用户点的是哪个入口**。

---

## 6. 端口 / 防火墙清单

### 6.1 必须放行的端口

| 端口 | 协议 | 方向 | 用途 | 缺失后果 |
|------|------|------|------|----------|
| **49152** | UDP | 入站 + 出站 | 发现心跳、≤800B 文本消息、头像、协作广播 | 看不到任何 peer；收不到短消息 |
| **49154** | TCP | 入站 + 出站 | 文件传输、>800B 文本消息 | 长消息/文件失败（静默，`start()` 不报错） |
| **14200** | TCP | 入站（局域网） | 内置 Web 服务 / IM 中转 / 手机端接入 | IM 页不可用、手机连不上 |
| 14999–15006 | TCP | 入站 | 14200 被占时的回退 | 仅当 14200 冲突时相关 |

> 组播：若依赖 `239.255.0.1`（`lan.rs:227`、`:387`），需放行 **UDP 49152 到 239.255.0.1/32**（多数系统随 UDP 规则自动覆盖）。
> 广播：需放行 **UDP 49152 到子网广播地址**（如 `192.168.1.255`）与受限广播 `255.255.255.255`。

### 6.2 各平台放行命令

```bash
# ── macOS（应用级，TCC）──
# 系统设置 → 隐私与安全性 → 本地网络 → 勾选 SuperTool
# 查询（需 sudo）：
sudo /usr/libexec/ApplicationFirewall/socketfilterfw --getglobalstate
sudo /usr/libexec/ApplicationFirewall/socketfilterfw --listapps | grep -i supertool

# ── Windows（需管理员 PowerShell）──
netsh advfirewall firewall add rule name="SuperTool UDP 49152" dir=in action=allow protocol=UDP localport=49152
netsh advfirewall firewall add rule name="SuperTool TCP 49154" dir=in action=allow protocol=TCP localport=49154
netsh advfirewall firewall add rule name="SuperTool TCP 14200" dir=in action=allow protocol=TCP localport=14200
# 查看是否已被"拒绝"规则挡住（首次弹窗点取消会留下 Block 规则）：
netsh advfirewall firewall show rule name=all | findstr /i supertool

# ── Linux ──
sudo ufw allow 49152/udp
sudo ufw allow 49154/tcp
sudo ufw allow 14200/tcp
# firewalld 环境：
sudo firewall-cmd --add-port=49152/udp --permanent && sudo firewall-cmd --reload
```

---

## 7. 验证方法（可执行）

### 7.0 判定"是不是 R0（新库 progress 亲和）"——**先做这一步，30 秒**

见 §4.6「判定与验证」的两条 `sqlite3` 命令。**R0 只打新装机器**，与用户描述最贴合，且验证成本最低。

```bash
# ★ 一条命令定性：REAL → R0 成立，直接修；INTEGER → R0 不适用，往下走
DB=~/.supertool/supertool.db
sqlite3 "$DB" "SELECT name, sql FROM sqlite_master WHERE name IN ('chat_messages','file_transfers');" | grep -i progress
sqlite3 "$DB" "SELECT typeof(progress) FROM chat_messages LIMIT 3;"
```

### 7.1 判定"是不是 R1（抢包）"

两端都执行，**重点是同事那台（界面空白的那台）**：

```bash
# ① 该端口有几个 socket 在监听？★ 关键：应当只有 1 行
#    macOS/Linux:
lsof -nP -iUDP:49152
#    Windows:
netstat -ano -p UDP | findstr 49152
# ② 应用开了几个进程？★ 应当只有 1 个
pgrep -fl supertool            # Windows: tasklist | findstr /i supertool
```

**判读**：
- 出现 **2 行及以上** UDP 49152 → **R1 成立**（同机多份 socket 抢包，必有一方收不到）。
- 进程数 > 1 → 无单实例保护（§3.2），必然触发 R1。

```bash
# ③ 直接探对方的接收活不活（绕开应用层，看内核是否回 ICMP 端口不可达）
#    在"能发出去"的那台，向空白那台发包后立刻抓包看有无响应
sudo tcpdump -n -i any 'udp port 49152' -c 20
```

### 7.2 判定"是不是 R2（网卡/IP 不一致）"

```bash
# macOS
ifconfig | awk '/^[a-z]/{i=$1} /inet /{if($2!="127.0.0.1") print i, $2}'
route -n get default | grep interface          # 真实默认出口
netstat -rn -f inet | head -5

# Linux
ip -4 -o addr show
ip route get 8.8.8.8                            # 真实出口接口

# Windows
ipconfig /all
route print -4 | findstr /i "0.0.0.0"
```

把输出的「默认出口接口 IP」与 **UI 里 LAN 面板「网络信息 → 本机 IP」** 对比（`LanUsers.vue:212-223`）：

- **不一致** → R2 成立。
- 特别注意 VPN（本机实测有 `utun4: 10.8.0.20`）与 Docker/VirtualBox/VMware/WSL 的虚拟网卡。

### 7.3 判定"是不是 R4（身份不一致查不到消息）"

这是区分 R1/R2 与"接口空白但其实有消息"的关键。

**打开 SQLite 看消息到底有没有落库**（这是最权威的判据）：

```bash
# 桌面端库路径：~/.supertool/supertool.db（或 ~/.supertool_dir 指定的目录）
sqlite3 ~/.supertool/supertool.db <<'SQL'
.headers on
.mode column
-- ① 最近 10 条聊天记录（有没有落库？）
SELECT id, fromUserId, toUserId, substr(content,1,20) AS content, createdAt
FROM chat_messages ORDER BY createdAt DESC LIMIT 10;

-- ② 我自己的身份（★ 和 UI 显示的对不对得上？应只有一条）
SELECT key, value FROM lan_settings WHERE key LIKE 'my_user_id%' OR key LIKE 'my_user_name%';

-- ③ 已发现的 peer 及其记录的端口
SELECT id, name, ip, port, isOnline, lastSeen FROM users;
SQL
```

**判读矩阵**：

| `chat_messages` 有记录 | UI 空白 | 结论 |
|---|---|---|
| ✅ 有，且 `toUserId` = 当前 `my_user_id` | 是 | **R4**：前端 `myUserInfo.id` 与库中身份不一致（`ChatPanel` 用了 `'unknown'` 或随机 id） |
| ✅ 有，但 `toUserId` ≠ 当前 `my_user_id` | 是 | **R4 铁证**：身份漂移，历史消息挂在旧身份下 |
| ❌ 一条都没有 | 是 | **R1**（没抢到接收队列）/ 防火墙丢包 / 对端没发 |
| ✅ 有，UI 也有 | — | 症状已恢复，记录日志备查 |

**再看前端实际用的 id**（开发者工具 Console，`pnpm tauri dev` 或 devtools 开启时）：

```js
// 在 LAN 面板打开、对话框打开的状态下
await window.__TAURI_INTERNALS__.invoke('lan_get_user_info')
// 期望 { id: 'user_xxxx', name: '...' }
// 若 id 为空字符串 '' 或 'unknown' → R4 成立
```

以及 ChatPanel 实际传参（`ChatPanel.vue:178`）——临时在 console 打：

```js
// 若 myUserInfo 被兜底成 'unknown'，查询条件 (fromUserId='unknown' OR toUserId='unknown') 必然空集
```

### 7.4 抓包（最直接的通/不通证据）

```bash
# macOS/Linux：同时看进出
sudo tcpdump -n -i any -vv 'udp port 49152' 2>&1 | tee /tmp/lan-49152.log

# 只看某个对端
sudo tcpdump -n -i any 'host 192.168.1.50 and (udp port 49152 or tcp port 49154)'

# Windows（需 Npcap + Wireshark 自带 dumpcap）
"C:\Program Files\Wireshark\dumpcap.exe" -i 1 -f "udp port 49152" -w C:\temp\lan.pcap
```

**判读**：
- 空白那台**只看得到 `Out`、看不到 `In`** → 入站被丢（防火墙 / R1 抢包）。
- 空白那台**能看到 `In`**（tcpdump 收到了）→ 包到了内核，但**应用没读走** → **R1 铁证**（另一个 socket 抢走了）。
- 两端都看到 `In` → 网络没问题，问题在应用层（R4 身份 / DB 落库 / 事件桥）。

### 7.5 日志关键字（`log::info!` / `log::warn!`）

日志位置：`~/.supertool/logs/`。按以下关键字 grep：

| 关键字 | 含义 | 异常判读 |
|--------|------|----------|
| `[LAN] UDP socket bound on 0.0.0.0:49152` | UDP 绑定成功 | 出现 **>1 次** → R1 |
| `[LAN] TCP file transfer on port 49154` | TCP 端口日志 | 后面紧跟 `TCP listen failed` → 49154 被占，长消息/文件永久失败 |
| `TCP listen failed: ` | TCP 绑定失败（**`start()` 仍返回 Ok**） | 出现即确认 §1.4 |
| `[UDP RECV] EXTERNAL packet #` | 收到**非本机**包 | **长时间不出现 → 收不到任何外部包（R1/R2/防火墙）** ★最关键 |
| `[UDP RECV] idle \d+s, no EXTERNAL packets` | 30 秒无外部包自检（`lan.rs:355-360`） | 反复出现 → 确认收不到 |
| `[LAN] HB#\d+ sent to` | 心跳已发出 | 出现但无 `EXTERNAL packet` → **能发不能收**（R1/R3 铁证） |
| `[LAN] HB#\d+ broadcast FAILED` | 广播失败 | 少量正常（`:419-421` 注释说明）；全部失败 → 网络权限被拒 |
| `连续多次广播失败` | 5 次全路失败告警 | 权限/网络问题 |
| `[LAN] Peer discovered:` | 发现 peer | 无此条 → 发现阶段就失败 |
| `Peer offline:` | peer 超时（30s） | **反复 discovered/offline 抖动** → 单向通（收不到心跳，只发出） |
| `[LAN] send_message UDP: \d+ bytes ->` | 发送动作 | 仅有此条、无对应 `Message from` → **单向通** ★ |
| `Message from <id>:` | 收到消息 | — |
| `[LAN] Dropping own heartbeat` | 过滤自己 | — |
| `[LAN] Dropping heartbeat: empty userId` | 空 userId 包 | 反复出现 → 有异常来源 |
| `[LAN] JSON parse failed` | 报文格式错 | 版本不兼容 |

**最快的一行判定**：

```bash
grep -E "\[UDP RECV\] EXTERNAL|HB#[0-9]+ sent to" ~/.supertool/logs/*.log | tail -20
# 只有 "HB sent to"、没有 "EXTERNAL" ⇒ 我能发、收不到 ⇒ 就是本案症状
```

---

## 8. 修复方向（只给方向，不改代码）

### 8.1 针对 R1（最高优先级）

1. **取消 UDP 端口的"可共享"语义**：既然设计上"这台机器只有一个 LAN 节点"，就不该加 `SO_REUSEADDR`/`SO_REUSEPORT`。让第二个实例 `bind` **直接失败并明确报错**，比"绑定成功却收不到包"好得多。
   - 若确需多进程收广播，应该改架构（见第 2 点），不要依赖内核的复用语义。
2. **明确"单实例"与"单 LAN 节点"不变量**：
   - 引入 `tauri-plugin-single-instance` 保证一个用户会话只有一个进程；
   - 进程内把 `LAN_SERVICE` 做成真正的**幂等单例**，并让 `init_lan_service_with_db` 的路径冲突**显式报错**而不是 `let _ =` 吞掉；
   - 桌面端与内置 Web 必须传**同一个** data_dir（这本身是个独立的正确性要求）。
3. **`start()` 失败要可回滚**：TCP `bind` 失败时不应让 `start()` 返回 `Ok`（`lan.rs:510-546`）。把 `is_running=true` 挪到**所有监听都成功之后**，失败则回滚并返回 `Err`，让前端 `lanStartIfStopped` 的自动重连真正有意义。
4. **`stop()` 要真正停止**：join 接收线程 / 等端口释放后再允许重启，避免 stop→start 竞态制造双 socket。

### 8.2 针对 R2（网卡与展示一致性）

1. **`detect_local_ip` 改用"默认路由出口 IP"**：`UdpSocket::bind("0.0.0.0:0")` + `connect("8.8.8.8:80")` + `local_addr()` —— 这与 `embedded_web.rs` 的 `lan_bases_for_port`（`:180-190`）已经是同一套思路，**两处应统一**（现有两份实现，一份带 VPN 过滤一份不带，是明确的不一致）。
2. **广播走"每块网卡各发一次"**：用 `if_addrs` 拿每块 `UP` 且非虚拟接口的 `(ip, netmask, broadcast)`，快照**真实** `v4.broadcast`（现在打印了却没用），向每个广播地址各发一次，而不是假设 `/24`。
3. **`lan_get_network_info` 返回"全部候选接口 + 各自状态"**，而不是单个可能过期的 `address`；前端展示"默认出口"并标注来源接口名。`ports` 不要写死字符串，应反映运行时真实监听状态（49154 是否 bind 成功）。
4. **缓存失效**：`local_ip` 应在网络变化（`online`/`offline` 事件、或心跳连续失败）时重算，而非 `start()` 一次性快照。

### 8.3 针对 R3（发送成功语义）

1. **引入应用层回执**：接收方收到 `message` 后回一个 `message_ack{messageId}`，发送方 UI 分三态：`已发送(本地)` → `已送达(收到 ack)` → `超时未达`。这是唯一能根治"UI 说发了但没到"的办法。
2. 在 ack 机制到位前，**UI 文案不要写"已发送"**，改成中性的"已发出"，避免误导排障。
3. UDP 短消息可考虑重发（2–3 次 + 去重），或统一走 TCP（有握手、有失败感知）——`send_message` 已有 TCP 分支（`:1668-1677`），只是阈值设在 800 字节。

### 8.4 针对 R4（身份一致性）

1. **`LanService::new()` 必须把 `user_id` 持久化**（与 `init_lan_node_from_db` 一致），否则 `lan_start` 路径的身份是易失的。
2. **删掉前端的随机 id 兜底**（`MainLayout.vue:425` 的 `user_${randomUUID().slice(0,8)}`）：身份拿不到就应该**明确报错**，而不是编一个。编出来的 id 会让历史消息在下次启动后**全部失联**。
3. **删掉 `'unknown'` 兜底**（`ChatPanel.vue:136`）：查不到自己身份时，`loadMessageHistory` 应直接提示错误，而不是用一个必然查不到任何东西的 id 去查。
4. **`lan_get_messages_between` 的 `user1` 参数应由后端自己取 `self.user_id`**，而不是信任前端传值——身份是服务端已知的事实，让前端传只是给了它出错的机会。

### 8.5 针对 DB 静默失败（横切）

1. `lan.rs` 里 17 处 `let _ = lan::*`（`:681, 822, 1037, 1069, 1147, 1258, 1387, 1442, 1525, 1664, 1820, 1827, 2005, 2033, 2117, 2216, 2252`）**至少要 `log::error!`**。现在"消息收不到且库里有错"是**完全没有痕迹**的，这直接导致本次问题难以定位。
2. `Database::new` 只设了 `journal_mode=WAL` / `foreign_keys=ON`（`core/src/db/mod.rs:1161-1166`），**从未设置 `busy_timeout`**（全仓库 grep 无命中）。WAL 下多连接并发写仍会 `SQLITE_BUSY`。LAN 的 `db_conn`（`commands_lan.rs:218` 独立 `Connection::open`）与主库、与内置 Web 的连接**三方并发**，写失败概率不低 —— 而失败又被 `let _ =` 吞掉。**这是 R4 之外"消息没落库"的第二条静默路径。**
3. 局域网消息的**实时性不应依赖事件桥**：现有 4 秒兜底轮询（`ChatPanel.vue:809-812`）方向正确，建议保留并明确文档化；同时**未打开对话框时**也应该有轻量刷新（现在只有未读徽标刷新 `LanUsers.vue` 的 `lanOnMessage`）。

### 8.6 针对跨平台

1. **先决定 Windows 是否真的支持**。若支持：
   - 给三处 `std::os::unix` 加 `#[cfg(unix)]`，`wireguard*` 整体门控或换跨平台实现；
   - `get_local_ipv4_addrs` 增加 Windows 分支（`ipconfig` 解析或直接用 `if_addrs`，后者更稳）；
   - `screenshot` 增加 Windows 实现；
   - `SO_REUSEADDR` 在 Windows 上应改为 `SO_EXCLUSIVEADDRUSE`（或干脆不加）；
   - 打包时注册防火墙规则（NSIS 安装脚本可调 `netsh`）。
2. 若**不支持** Windows：把 `bundle.targets` 里的 `msi`/`nsis` 去掉，避免给用户"支持 Windows"的错误预期。
3. **权限自检要覆盖"能收"**（现在只测"能发"，`commands_lan.rs:746-770`）：改为"绑定 + 让对端回一个包"的双向探测，或至少在 UI 上把"能广播"和"能接收"分开陈述。

### 8.7 产品层（症状的可能来源之一，需实机确认）

「消息」页（IM，`/messages`，走 14200 中转）与侧栏 LAN 面板（走 49152 直连）是**两套互不同步的世界**。建议：

- 明确区分命名（如「团队消息（服务器）」vs「局域网协作」）；
- 或在 LAN 面板里显式提示"与「消息」页不是同一套"；
- 排查时**先问用户点的是哪个入口**——这一条可能比所有代码问题都更直接。

---

## 9. 附：证据索引（文件:行号）

| 编号 | 主题 | 位置 |
|------|------|------|
| E1 | `std::os::unix` 无 cfg 门控（Windows 编译阻断） | `core/src/lan.rs:8`、`core/src/logic/wireguard.rs:3`、`core/src/logic/wireguard_tunnel.rs:10` |
| E2 | 端口常量 | `core/src/lan.rs:95`、`:96` |
| E3 | UDP 绑 `0.0.0.0` + REUSEADDR + BROADCAST | `core/src/lan.rs:192`、`:199`、`:201`、`:221`、`:235` |
| E4 | macOS SO_REUSEPORT | `core/src/lan.rs:204-220` |
| E5 | 组播加入 | `core/src/lan.rs:227-232` |
| E6 | 心跳硬编码 `messagePort: 49152` | `core/src/lan.rs:415`、`:781` |
| E7 | 定向广播假设 /24 | `core/src/lan.rs:389-397` |
| E8 | 三路广播任意成功即算可用 | `core/src/lan.rs:422-441` |
| E9 | `is_running` 早于 TCP bind 置位 | `core/src/lan.rs:240` vs `:510-522` |
| E10 | TCP bind 失败只 return，start 仍 Ok | `core/src/lan.rs:512-521`、`:547` |
| E11 | `is_local` 仅用于日志，不过滤 | `core/src/lan.rs:288-320` |
| E12 | 心跳线程快照 avatar/status/local_ip | `core/src/lan.rs:377`、`:378`、`:380` |
| E13 | `detect_local_ip` 第一个即返回 + 前缀黑名单 | `core/src/lan.rs:1582-1605` |
| E14 | 兜底 `127.0.0.1` | `core/src/lan.rs:244` |
| E15 | UDP `send_to` Ok 即报成功 | `core/src/lan.rs:1696-1705` |
| E16 | 800B 阈值切 TCP | `core/src/lan.rs:1668-1677`、`:1713` |
| E17 | TCP 握手不带昵称 | `core/src/lan.rs:1733`、`:1242-1244`、`:1279` |
| E18 | DB 写错误被 `let _ =` 吞（17 处） | `core/src/lan.rs:681,822,1037,1069,1147,1258,1387,1442,1525,1664,1820,1827,2005,2033,2117,2216,2252` |
| E19 | 消息落库 + 事件双写 | `core/src/lan.rs:793-851` |
| E20 | peer 上线事件仅 is_new 时发 | `core/src/lan.rs:653`、`:750-769` |
| E21 | 30s peer 超时 | `core/src/lan.rs:98`、`:1520` |
| E22 | `lan_get_network_info` 展示快照 IP + 硬编码端口串 | `core/src/commands_lan.rs:437-451` |
| E23 | 「本机IP」仅 onMounted 读一次 | `src/views/lan/LanUsers.vue:541`、模板 `:212-223` |
| E24 | 权限自检只测出站 | `core/src/commands_lan.rs:716-774` |
| E25 | `ifconfig`/`ip` 平台命令 | `core/src/commands_lan.rs:776-805` |
| E26 | 截图仅 Unix 工具 | `core/src/lan.rs:2343-2361` |
| E27 | 无单实例插件 | `tauri/Cargo.toml:13-19`、`tauri/src/main.rs:311-316` |
| E28 | capabilities 内容 | `tauri/capabilities/default.json` |
| E29 | 打包目标含 msi/nsis/deb | `tauri/tauri.conf.json` `bundle.targets` |
| E30 | entitlements 网络三项 | `tauri/SuperTool.entitlements:5-10` |
| E31 | 内置 Web 端口回退 | `tauri/src/embedded_web.rs:15-18`、`:84-92` |
| E32 | 前端端口候选只到 15002（后端到 15006） | `src/utils/tauri-api.ts:52-58` vs `embedded_web.rs:18` |
| E33 | 两条 LAN 启动路径 | `tauri/src/main.rs:401-403`、`webserver/src/dispatch.rs:420-442`、`:467-468` |
| E34 | `LAN_DB_PATH.set` 二次失败被吞 | `core/src/commands_lan.rs:23-27` |
| E35 | `LanService::new` 不持久化 user_id | `core/src/lan.rs:135-174` |
| E36 | 前端随机 userId 兜底 | `src/layouts/MainLayout.vue:423-426` |
| E37 | 前端 `'unknown'` 兜底 | `src/views/lan/ChatPanel.vue:131-138` |
| E38 | 按 (from,to) 双向查消息 | `core/src/db/lan.rs:294-300` |
| E39 | ChatPanel 传 myUserInfo.id 查历史 | `src/views/lan/ChatPanel.vue:178-183`、`:227` |
| E40 | 4 秒兜底轮询 | `src/views/lan/ChatPanel.vue:662`、`:809-812` |
| E41 | `sent:true` 透传前端 | `src/utils/tauri-api.ts:1310-1317` |
| E42 | 发送成功即插气泡 | `src/views/lan/ChatPanel.vue:483` |
| E43 | 无 busy_timeout | `core/src/db/mod.rs:1161-1166`（全仓库无命中） |
| E44 | LAN 独立 DB 连接 | `core/src/commands_lan.rs:218`、`:36` |
| E45 | IM 与 LAN 两套入口 | `src/router/index.ts:36-39`、`src/layouts/MainLayout.vue:144-145`、`:376` |
| **E0-1** | `chat_messages`/`file_transfers` 的 `progress` 亲和性：`db/mod.rs` 为 **REAL**、`db/lan.rs` 为 INTEGER（后者被 `IF NOT EXISTS` 跳过） | `core/src/db/mod.rs:345`、`:360`（batch 起点 `:104`，终点 `:782`）vs `core/src/db/lan.rs:47`、`:62`（执行点 `db/mod.rs:1136`） |
| **E0-2** | Rust 侧把 progress 声明/读取为 `i64`（HEAD） | `core/src/db/lan.rs:125`、`:149`、`:229`、`:259`、`:320`、`:357`、`:440`、`:473` |
| **E0-3** | rusqlite `i64` 读取拒绝 Real 存储类 | `rusqlite-0.32.1/src/types/from_sql.rs:136-141`、`src/types/value_ref.rs:41-46` |
| **E0-4** | 读取失败 → 整条查询 Err → 前端静默返回 `[]` | `core/src/commands_lan.rs:696-713`、`src/utils/tauri-api.ts:1288-1294`、`src/views/lan/ChatPanel.vue:178-190`、`:240-242` |
| E46 | 文件传输忽略对端端口（`_peer_tcp_port` 未用） | `core/src/lan.rs:2137`、`:2158-2163`、调用处 `:2096` |
| E47 | 前端端口候选窄于后端回退窗口 | `src/utils/tauri-api.ts:52-58` vs `embedded_web.rs:15-18`、`:86-88`；报错处 `tauri-api.ts:122` |
| E48 | 权限自检只测出站（重复强调） | `core/src/commands_lan.rs:746-770` |
| E49 | 前端自动重连 12 秒（触发 stop/start 竞态） | `src/views/lan/LanUsers.vue:473`、`:574` |
| E50 | `ip -4 addr` 缩进解析（`trim()` 后可匹配） | `core/src/commands_lan.rs:790-795` |

---

## 10. 需实机确认的事项（不可从代码断定）

1. **同事机器的操作系统与 SuperTool 版本来源** —— 因 §3.1（Windows 无法编译），若他确实在 Windows 运行，装的不是当前源码产物。请提供：安装包文件名、`Help → About` 版本号、或构建来源。
2. **同事机器上 49152 的 socket 数量**（§7.1）—— 是 R1 是否成立的决定性证据。
3. **同事库中 `chat_messages` 是否有记录**（§7.3）—— 区分 R1（没落库）与 R4（落库但查不到）。
4. **同事 UI 上「本机 IP」与 `ifconfig`/`ipconfig` 默认出口是否一致**（§7.2）。
5. **用户实际点的是「消息」页（IM）还是侧栏 LAN 面板**（§8.7）。
6. **两端的防火墙状态、是否有安全软件额外拦截**。
7. **双方是否在同一子网**（跨 VLAN / 跨 AP 隔离时广播天然不通，但 TCP 可能通——这会形成另一种形态的单向通）。
