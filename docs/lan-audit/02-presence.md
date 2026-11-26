# 局域网 IM ——「在线/离线状态失真」专项审查报告

> 范围：`core/src/lan.rs`（发现 / 心跳 / 状态机）、`core/src/db/lan.rs`（持久化）、
> `core/src/commands_lan.rs`（命令与生命周期）、`src/stores/lanStore.ts`、
> `src/views/lan/LanUsers.vue`（前端状态聚合）。
> 方式：**只读审查**，未修改任何源码。所有结论附 `文件:行号`。

---

## 结论

在线/离线失真不是单点 bug，而是**五处独立缺陷叠加**。按对用户可见症状的影响排序：

### 根因 1（致命）：接收线程存在 panic 路径，一旦触发则**永久收不到任何心跳**，而 `is_running` 仍为 `true`，所有自愈机制都不会触发

`handle_udp_message` 的 `message` 分支用**字节切片**截断 UTF-8 字符串：

```rust
// core/src/lan.rs:841-845
let content_preview = msg
    .content
    .as_deref()
    .map(|c| if c.len() > 100 { &c[..100] } else { c })
    .unwrap_or("");
```

`c.len()` 是**字节数**，`&c[..100]` 按**字节下标**切。只要消息正文的第 100 字节落在某个多字节字符内部，就会 panic
（`byte index 100 is not a char boundary`）。已实测复现：

```
$ cat bcheck.rs   # "测"×34 = 102 bytes
let c: String = "测".repeat(34);
let r = std::panic::catch_unwind(|| { let _ = &c[..100.min(c.len())]; });
println!("panicked = {}", r.is_err());

len=102
is_char_boundary(100)=false
slicing c[..100] panicked = true
```

中文一个字 3 字节，100 不是 3 的倍数 → **任意一条正文「第 34 个汉字附近」的中文消息都会命中**。
对中文用户这不是边角情况，而是日常路径。

**为什么这是"永久离线"**：panic 发生在 `thread::spawn` 出来的接收线程内部（`core/src/lan.rs:279` 起），
而该线程是整个服务**唯一**读取 UDP 的地方：

- 没有 `catch_unwind`，没有 panic hook，spawn 的 `JoinHandle` 全部被丢弃（未保存、从未 `.join()`）——
  全文件 `grep -n "catch_unwind\|panic::set_hook\|\.join()"` 为空。
- 线程 panic 后静默死亡，但 `is_running` 是独立 `AtomicBool`（`core/src/lan.rs:119`、`240`），
  只在 `start()` 置 `true`、`stop()` 置 `false`（`core/src/lan.rs:551`），**线程死了没人改它**。
- 于是 `ensure_running()` 只是读这个 flag：

```rust
// core/src/lan.rs:569-574
pub fn ensure_running(&self) -> Result<(), String> {
    if self.is_running.load(Ordering::SeqCst) {
        return Ok(());          // ← flag 仍为 true，直接返回，永不重启
    }
    self.start()
}
```

- 前端的自动重连循环依赖的正是它（`src/views/lan/LanUsers.vue:496` 调 `lanStartIfStopped`
  → `core/src/commands_lan.rs:282` → `ensure_running`），拿到 `Ok(())` 后认为一切正常，
  **不会重建线程**。`core/src/commands_lan.rs:90-100` 的 10 秒重试线程同理。

结果：**本机仍能发消息（发送不经过接收线程），但再也收不到任何心跳**。
本机视角里所有 peer 在 30 秒后统一翻成离线并**永久保持**；
对端因为本机心跳仍在发（`core/src/lan.rs:383` 的心跳线程是**另一个**线程，未受影响），
反而看着本机还是"在线"——**完全符合用户报告的"人明明在线（还在发消息），界面显示离线"**。

同一 bug 还让入站消息全部丢失（消息根本进不了 `msg_history` / DB），只是用户先注意到的是状态。

> 对照：`core/src/lan.rs:1276` 的 TCP 分支写对了（`content.chars().take(100).collect()`），
> 说明这是 UDP 路径上的**疏漏**而非有意设计。

### 根因 2：`last_seen` 只在「收到心跳包」时刷新，收到**消息**不刷新 → 活跃用户被误判离线

`last_seen` 全文件只有两处写入：

```rust
// core/src/lan.rs:673  —— 唯一刷新点，位于 "heartbeat" | "discovery" 分支
last_seen: now,
// core/src/lan.rs:688  —— 写 DB 时的独立时间戳
```

`message` 分支（`core/src/lan.rs:793` 起）与入站 TCP 分支 `handle_tcp_connection`
（`core/src/lan.rs:1168` 起）**从不触碰 `peers` 里的 `last_seen`**：
在 793–960 区间 grep `peers` 只命中 `884-885`（头像分支），TCP 分支内 grep `peers|last_seen` 为空。

判离线的依据恰好就是这个字段：

```rust
// core/src/lan.rs:1517-1521
let now = chrono::Utc::now().timestamp_millis();
for peer in peers_map.values_mut() {
    if peer.online && (now - peer.last_seen) > (PEER_TIMEOUT_SECS as i64 * 1000) {
        peer.online = false;
```

**后果**：单播消息（`send_message` 走 `udp.send_to` 到对方 `peer.message_port`，`core/src/lan.rs:1689-1695`）
是"半通"的典型场景——两人正聊得火热，但若心跳广播因为下面根因 3 的网卡/广播问题丢包，
`last_seen` 不前进，30 秒后照样翻离线，**而此时两人仍在正常收发消息**。
这正是"还在发消息，界面显示离线"的第二条独立成因。

正确语义应是：**收到该 peer 的任意有效报文（心跳、消息、文件握手）都算存活证据**。

### 根因 3：广播只从"猜出来的一个网卡"发，且定向广播硬编码 `/24` —— 多网卡必现半通

`detect_local_ip()` 返回**第一个**匹配的 IPv4 就 `return`：

```rust
// core/src/lan.rs:1582-1604
fn detect_local_ip() -> Option<String> {
    if let Ok(interfaces) = if_addrs::get_if_addrs() {
        for iface in interfaces {
            if iface.is_loopback() { continue; }
            let name = iface.name.to_lowercase();
            if name.starts_with("tun") || ... { continue; }   // 过滤 VPN/Docker
            if let if_addrs::IfAddr::V4(v4) = iface.addr {
                return Some(v4.ip.to_string());               // ← 只取第一个
            }
        }
    }
    None
}
```

然后**只用这一个 IP** 推导定向广播，并假定子网是 `/24`：

```rust
// core/src/lan.rs:388-394
let directed_broadcast = if let Some(octets) = Self::ip_to_octets(&hb_local_ip) {
    // Assume /24 subnet: x.y.z.255
    Some(SocketAddr::new(
        IpAddr::V4(Ipv4Addr::new(octets[0], octets[1], octets[2], 255)),
```

问题有三层：

1. **枚举顺序不确定**：`if_addrs::get_if_addrs()` 的顺序由系统决定。笔记本同时有 Wi-Fi / 有线 / VPN / Docker
   时，谁排第一不可控。若选中的是 Wi-Fi 而同事实现在有线网段（或反之），定向广播发到**不存在的网段**，
   广播包无处可去。
2. **未按网卡发送**：全文件 `grep -n "MULTICAST_IF\|multicast_if\|set_multicast\|SO_BINDTODEVICE"`
   **为空**。socket 在 `0.0.0.0` 上用 `set_broadcast(true)`（`core/src/lan.rs:201`（`set_broadcast(true)`）），
   由内核按路由表**自行选出口**——应用层以为自己发到了"Wi-Fi 网段"，实际可能从 VPN 或 Docker 桥出去。
   注意启动时明明打印了 netmask/broadcast（`core/src/lan.rs:248-256`），**读完就扔，从未参与计算**。
3. **组播加入也没有指定接口**：`join_multicast_v4(&mc_addr, &Ipv4Addr::UNSPECIFIED)`
   （`core/src/lan.rs:228`）以 `UNSPECIFIED` 作为接口，多网卡下行为依赖内核默认路由。

叠加效果就是用户描述的**半通**：对方主动单播连过来（走 TCP/UDP 定向，能成功）→ 本机能收到消息；
但本机的**心跳广播出不去正确网段** → 对方收不到本机广播、本机也收不到对方广播
→ `last_seen` 停滞 → 30 秒后互相显示离线。**此时功能其实是有部分可用的**，用户感受正是"太脆弱"。

> 已排除的方向：组播 `239.255.0.1` 在两个方向都发（`core/src/lan.rs:423` 广播、`:429` 组播），
> 且加入组播失败只 warn 不致命（`core/src/lan.rs:228-231`），
> 所以**不是**"没加入组播"这么简单，而是**发送端出口网卡不受控**。

### 根因 4：单次超时即判离线，无任何抖动容忍；翻转不受抑制（flapping）

超时判定是**严格大于**阈值、**单次**满足即翻：

```rust
// core/src/lan.rs:97-98
const HEARTBEAT_INTERVAL_SECS: u64 = 5;
const PEER_TIMEOUT_SECS: u64 = 30;

// core/src/lan.rs:1520
if peer.online && (now - peer.last_seen) > (PEER_TIMEOUT_SECS as i64 * 1000) {
    peer.online = false;      // 一次判定，立即落地，无连续失败计数
```

- **没有失败计数器**：只要某次检查时距上次心跳 > 30 秒就翻离线。30 秒 = 6 个心跳周期，
  理论上有 6 次机会，但**丢包/广播丢失是累积的**——若广播连续丢失，30 秒一到即翻。
- **没有"恢复需连续 N 次成功"的滞回**：恢复靠下一次心跳直接置 `online: true`（`core/src/lan.rs:674`），
  于是**边界会来回抖**：网络丢几个包 → 离线 → 心跳回来 → 在线 → 再丢 → 离线。
  心跳每 5 秒一次，抖动窗口就是 5 秒级，用户体验为"状态疯狂闪"。
- **状态检查周期 = 心跳周期 = 5 秒**（`core/src/lan.rs:490` 的 sleep），
  而检查本身没有记录"这是第几次超时"，无法做退避。

对比：广播侧的失败处理反而做了容忍（`FAILURE_ALERT_THRESHOLD = 5`，`core/src/lan.rs:400`、`445-460`）——**同一份文件里两套标准**，说明作者意识到了抖动问题，只是没用到判定侧。

### 根因 5：前端状态机有三处独立缺陷，会把后端正确的状态也显示错

**(5a) 心跳刷新事件只在 `is_new` 时发送 —— 已有 peer 的状态永远不再推给前端**

```rust
// core/src/lan.rs:750-768
if is_new {                                   // ← 只有首次发现才发事件
    ...
    let payload = serde_json::json!({ ..., "online": true ... });   // 注意：payload 里根本没有 online 字段
    let _ = em.emit("lan-peer-discovered", payload);
}
```

后续心跳只更新内存与 DB（`core/src/lan.rs:677`、`680-694`），**不发任何事件**。
前端因此拿不到"重新上线"的通知：

```javascript
// src/views/lan/LanUsers.vue:602-606
cleanupIpcListeners.push(await getTauriAPI().onLanPeerLost((peer: any) => {
  const existing = peers.value.find((p) => p.id === peer.id);
  if (existing) {
    existing.online = false;      // 只处理「变离线」
  }
```

全项目 `grep -rn '"online": true\|peer-online\|peerOnline'` 在 core 侧**没有任何"上线"事件**。
一旦某 peer 被置 `online = false`，前端**没有任何事件能把 `online` 改回 `true`**——
只有整页重挂载时 `lanGetPeers()` 全量拉取（`src/views/lan/LanUsers.vue:546`）才会恢复。
而 `LanUsers` 挂在 `v-if="showLan"` 的侧栏里（`src/layouts/MainLayout.vue:136`），
用户不开合面板就一直看着离线。

**(5b) `lan-peer-discovered` 的 payload 缺 `lastSeen`，前端把 `undefined` 写进了 `lastSeen`**

```javascript
// src/views/lan/LanUsers.vue:592-593
exists.lastSeen = peer.lastSeen;   // payload 无此字段 → undefined
exists.online = peer.online;       // payload 无此字段 → undefined！
```

而 core 的 payload（`core/src/lan.rs:757-765`）只有 `id/userId/address/name/avatar/version/status/messagePort`，
**确实没有 `online` 和 `lastSeen`**。`exists.online = undefined` 之后，`getStatusClass` 的判断是：

```javascript
// src/views/lan/LanUsers.vue:384-394
if (peer.online === false) {return 'offline';}   // undefined !== false，漏判
const lastSeen = peer.lastSeen || lastSeenTimes.value[peer.id];
if (lastSeen) {
  const diff = Date.now() - lastSeen;
  if (diff > 5 * 60 * 1000) {return 'away';}      // undefined 时用后备表，可能算出巨大 diff
}
return 'online';
```

`undefined` 既不是 `false` 也不是有效时间戳，两种判断都走不到，最终落到 `return 'online'`——
**把后端的离线判成在线**（反向失真）。这条与根因 1/2 的"误判离线"方向相反，
正好解释了用户说的"**或者反过来**"。

**(5c) 时间戳：UTC 毫秒 vs 本地毫秒的混用风险（部分已排除，但有隐藏陷阱）**

- `last_seen` 用 `chrono::Utc::now().timestamp_millis()`（`core/src/lan.rs:651`）——**UTC 毫秒**，
  与前端 `Date.now()`（也是 UTC 毫秒）**同基准，这一层没有时区错位**。
  → 该项**已排除**，不是时区混用导致。
- 但 DB 侧存的是**格式化字符串**且带 `Z`：

```rust
// core/src/lan.rs:688-690
last_seen: chrono::Utc::now()
    .format("%Y-%m-%dT%H:%M:%S%.3fZ")
    .to_string(),
```

  而内存/前端用的 `last_seen` 是 `i64` 毫秒（`core/src/lan.rs:33`、`651`）。
  **同一语义两种类型**，`get_all_peers` 回填历史 peer 时直接把 `last_seen` 写成 `0`：

```rust
// core/src/lan.rs:1770-1779
result.push(Peer {
    ...
    last_seen: 0,        // ← 历史 peer 一律 0
    online: false,
```

  前端收到 `lastSeen: 0` 走 `lastSeenTimes.value[p.id] = Date.now()` 兜底（`src/views/lan/LanUsers.vue:552-556`），
  于是**一个从未在本进程出现过的人，第一次渲染时就被打了"现在"的时间戳**——
  在 `getStatusClass` 里 `diff ≈ 0` → 显示**在线**（`src/views/lan/LanUsers.vue:393`）。
  但它是 `online: false`（`core/src/lan.rs:1778`）→ 先命中 `=== false` → 显示**离线**。
  两条分支互相打架，**取决于字段到达顺序**，是典型的"不确定显示"。
  这正是用户说的"启动后状态不符合实际"的初始化缺陷。

**(5d) 自动重连不重新同步 `peers` 列表**

```javascript
// src/views/lan/LanUsers.vue:493-505
async function ensureLanRunningAndProbe() {
  await getTauriAPI().lanStartIfStopped()      // 只拉起服务
  if (hasOfflinePeer() || peers.value.length === 0) {
    await silentProbe()                        // 只发广播，不重拉 peers
  }
  reconnecting.value = peers.value.length > 0 && hasOfflinePeer()
}
```

即使服务被成功拉起、对端心跳恢复，前端也**不会重新 `lanGetPeers()`**，
只能等 `lan-peer-discovered` 事件——而该事件只在 `is_new` 时发（根因 5a），
进程内 `peers` map 已存在该 peer，`is_new == false`，**事件永远不来**。
→ 自动重连只修好了"本机能发包"，**修不好"界面状态"**。

---

## 脆弱点清单（"太脆弱"的具体成因）

以下即使不是当前触发 bug，也是系统脆弱性的结构性来源。

| # | 脆弱点 | 证据 | 后果 |
|---|--------|------|------|
| 1 | **接收线程无 panic 隔离**，无 `catch_unwind`、无 panic hook、`JoinHandle` 全丢弃 | `core/src/lan.rs:279`；全文件无 `catch_unwind`/`.join()` | 任一报文处理 panic → 永久失聪，且不自知 |
| 2 | **线程死亡无监督**：没有"接收线程是否还活着"的探针，`is_running` 与线程实际状态解耦 | `core/src/lan.rs:119`、`240`、`551`、`570` | 死线程与健康状态不可区分 |
| 3 | **`unwrap()` 密集**，且都在报文处理路径上（锁 poisoned 即 panic） | `core/src/lan.rs:652`、`697`、`795` 等 `lock().unwrap()` | 一处 panic 连带毒化锁，后续 `unwrap` 连锁 panic |
| 4 | **截断用字节而非字符**（UDP 消息预览） | `core/src/lan.rs:844` | 中文用户必然踩中的 panic（见根因 1） |
| 5 | 截断用字节（JSON 解析失败日志） | `core/src/lan.rs:346` `&text[..len.min(100)]` | 同上，畸形报文可远程触发 |
| 6 | **单次超时即判离线**，无失败计数 | `core/src/lan.rs:1520` | 抖动直接翻转 |
| 7 | **无滞回**：恢复不需要连续成功 N 次 | `core/src/lan.rs:674` | 边界 5 秒级 flapping |
| 8 | **`last_seen` 语义过窄**（只认心跳） | `core/src/lan.rs:673` 唯一写入点 | 活跃用户被判离线 |
| 9 | **只发"离线"事件、不发"上线"事件** | `core/src/lan.rs:750` 的 `is_new` 门 + `:1535` | 状态单向翻转，前端无法恢复 |
| 10 | **事件 payload 与前端读取字段不匹配**（缺 `online`/`lastSeen`） | `core/src/lan.rs:757-765` vs `src/views/lan/LanUsers.vue:592-593` | 写入 `undefined`，状态判断失效 |
| 11 | **历史 peer 用 `last_seen: 0` + `online: false` 占位** | `core/src/lan.rs:1777-1778` | 初始化状态不可信 |
| 12 | 前端用 `Date.now()` 给"无时间戳"的 peer 打当前时间 | `src/views/lan/LanUsers.vue:555` | 掩盖真实新鲜度 |
| 13 | **广播出口网卡不受控**（无 `IP_MULTICAST_IF`/`SO_BINDTODEVICE`） | 全文件无相关调用 | 多网卡半通 |
| 14 | **定向广播硬编码 /24** | `core/src/lan.rs:389-394` | 非 /24 网段（/16、/22 常见于企业网）必然失效 |
| 15 | **只取第一个网卡 IP** | `core/src/lan.rs:1599-1601` | 枚举顺序决定成败 |
| 16 | netmask/broadcast **读出来只打日志，从不参与计算** | `core/src/lan.rs:248-256` | 明明有正确数据却用假设值替代 |
| 17 | **`chrono::Local` 与 `Utc` 在同一文件混用**（日志用 Local） | `core/src/lan.rs:1543`（`Local::now()`）vs `:651`（`Utc`） | 目前仅日志，属未来踩坑点 |
| 18 | DB `users` 表**同时存 `lastSeen TEXT` 与 `isOnline`**，二者可能互相矛盾 | `core/src/db/lan.rs:14-15`、`179-180`、`482-492` | 重启后读到过期 `isOnline` |
| 19 | `isOnline` **无启动重置**：进程重启后旧值残留 | 全库无 `UPDATE users SET isOnline = 0` 的启动清理 | 冷启动即失真 |
| 20 | `get_all_peers` 中 DB 兜底记录 `avatar/version/status` 全 `None` | `core/src/lan.rs:1773-1779` | 历史 peer 显示信息不全 |
| 21 | 自动重连**不重拉列表** | `src/views/lan/LanUsers.vue:493-505` | 重连成功但界面不更新 |
| 22 | `getStatusClass` **分支互相覆盖**（`online===false` 早于时间判断，但 `undefined` 落到 online） | `src/views/lan/LanUsers.vue:384-394` | 三种数据形态三种结论 |
| 23 | **服务停止即清空 `peers`**，历史 peer 只能从 DB 重建 | `core/src/lan.rs:559` | 每次重启都经历一次"全员离线→逐个恢复" |
| 24 | `hb_status`/`hb_avatar` 在**线程启动时快照**，之后修改状态不会广播 | `core/src/lan.rs:377-378` 快照，`:411-413` 使用 | 切换"忙碌/离开"对端看不到 |
| 25 | 心跳 payload 用 `self.user_name` 而非昵称（`refresh_discovery` 同） | `core/src/lan.rs:411`、`:1912` | 改了昵称后对端仍显示旧名 |

> 补充说明「24/25」的影响面：`set_status`（`core/src/lan.rs:1893`）与 `set_nickname`（`:1817`）
> 只改本进程字段，**心跳线程持的是启动时的快照**，所以"忙碌/离开"和改名**不会**被对端感知——
> 这会让对端看到的 `status` 永远是上线那一刻的值，进一步加剧"状态不符合实际"。

---

## 验证方法（可复现）

### V1 —— 复现根因 1（接收线程 panic → 永久离线）

1. 两台机器（或一台开两个实例，用户 ID 不同），确认面板都显示对方在线、能互发消息。
2. 从 A 向 B 发一条**纯中文、字数在 34 字以上**的消息，例如：
   `这是一条用来测试局域网在线状态判定链路是否会被字节切片截断而崩溃的中文消息`
   （正文第 100 字节必然落在汉字内部）。
3. 观察 B 的界面：**是否在 30 秒后把 A 显示为离线，且此后永不恢复**。
4. 关键佐证（区分"广播问题"还是"线程已死"）：
   - 在 B 上打开 `~/.supertool` 日志 / 开发者工具，查看 `[LAN] HB#N sent to ...` 是否**仍在持续打印**
     （`core/src/lan.rs:462-470` 的心跳线程独立，仍活着）。
   - 同时 B 应**完全收不到** A 的任何新消息（连历史也不应新增）。
   - 若"心跳日志正常 + 收不到任何入站包 + 对端显示自己在线"三者同时成立 → 接收线程已死，**确认根因 1**。
5. 反向确认：把中文消息换成 34 个 ASCII 字符（如 `a`×34，100 字节处是字符边界）→ 不触发 panic。
   这个对照能唯一锁定是字符边界问题。

> 也可只用 `RUST_LOG=debug` 观察：panic 会在线程内打印
> `byte index 100 is not a char boundary`，即使没有 B 面板也能确认。

### V2 —— 复现根因 2（发消息不刷新 last_seen）

1. 两台机器在**同一个 /24 网段**（确保广播正常，排除根因 3），确认互见在线。
2. **屏蔽心跳、只留单播**：用防火墙丢弃发往 `49152` 的**广播/组播**包但保留定向单播（或临时把
   `HEARTBEAT_INTERVAL_SECS` 调大——需改代码，仅作思路）。
3. 双方**持续互发单播消息**（每 5 秒一条），观察界面。
4. 预期：消息一切正常，但 **30 秒后一方被标离线**。若如此 → 确认 `last_seen` 只认心跳（根因 2）。

### V3 —— 复现根因 3（多网卡半通）

1. 笔记本同时接 Wi-Fi 与有线（两个不同网段），外加一个 Docker/VM 虚拟网卡。
2. 启动应用，读界面或 `lan_get_network_info` 的 `address`：记录它选了哪个 IP。
3. 对照 `core/src/lan.rs:248-256` 的启动日志 `Network interface:` 全量列表，
   确认被选中的是否**恰好是要通信的那个网段**。
4. 反复重启几次，观察 `detect_local_ip()` 的选择是否稳定——若**有时选 Wi-Fi 有时选有线**，
   且只有其中一种情况能互见，即确认根因 3/15。
5. 变体（验证 /24 硬编码）：把网段改成 `/16`（如 `10.1.0.0/16`，两台分别在 `10.1.2.5` 与 `10.1.3.7`），
   `directed_broadcast` 会算成 `10.1.2.255`，**发不到 `10.1.3.x`** → 确认根因 3/14。

### V4 —— 复现根因 4（flapping）

1. 正常互联后，用弱网工具（macOS 的 Network Link Conditioner）注入 **20%~30% 丢包**。
2. 观察状态是否在"在线 ↔ 离线"之间反复跳变（尤其间隔约 30~35 秒一次）。
3. 若跳变存在且没有任何"连续 N 次失败才离线"的缓冲 → 确认根因 4。

### V5 —— 复现根因 5a/5b（前端状态机）

1. 让某 peer 走到离线（可用 V1 或直接让对端退出）。
2. 让对端重新上线（重启应用），保持本机**不刷新页面、不开合 LAN 面板**。
3. 预期：本机界面**一直显示离线**（因为 `is_new == false`，`lan-peer-discovered` 不会发）。
4. 在 DevTools 里对 `onLanPeerDiscovered` 的回调打断点，观察 `peer.online` 与 `peer.lastSeen`
   是否为 `undefined` → 确认根因 5b。
5. 强制重新挂载 `LanUsers`（关掉再打开 `showLan` 侧栏）→ 状态立刻正确。
   这个"开关面板就好"是 5a/5d 的**判别性特征**。

### V6 —— 静态快速自查（无需第二台机器）

```bash
cd /Users/fufengyuan/WebstormProjects/supertool
# 1. 确认没有 panic 隔离 / 线程监督
grep -n "catch_unwind\|panic::set_hook\|\.join()" core/src/lan.rs core/src/commands_lan.rs   # 应为空
# 2. 确认没有网卡选择
grep -rn "MULTICAST_IF\|multicast_if\|SO_BINDTODEVICE" core/src/                              # 应为空
# 3. 确认 last_seen 只有心跳一处刷新
grep -n "last_seen" core/src/lan.rs     # 仅 673 / 688 / 1520 / 1777
# 4. 确认"上线"事件不存在
grep -rn '"online": true' core/src/lan.rs   # 仅 1533 是 false；无 true 事件
```

---

## 修复方向（仅方向，不改代码）

按**性价比 / 影响面**排序。前两条是止血，后几条是结构治理。

### P0 —— 立即止血（消除"永久离线"）

1. **消灭字节切片 panic**：所有 `&s[..N]` 改成字符安全截断
   （`s.chars().take(N).collect::<String>()`，与 `core/src/lan.rs:1276` 的既有正确写法对齐）。
   涉及 `core/src/lan.rs:844` 与 `:346`。→ 这一条即可消除最恶性的"永久失聪"。
2. **给接收线程加 panic 隔离 + 自愈**：
   - 循环体包 `catch_unwind`（`AssertUnwindSafe`），panic 后记 `error` 日志并 `continue`，不让线程退出；
   - 或把 `JoinHandle` 存起来，由心跳线程做 watchdog：`handle.is_finished()` 为真则重建接收线程；
   - 无论如何，**`is_running` 必须由线程真实存活状态驱动**，不能靠一个手动置位的 `AtomicBool`
     造成"自以为在运行"。这是所有自愈逻辑（`ensure_running`）能被信任的前提。

### P1 —— 修正存活语义（消除"活跃却被判离线"）

3. **`last_seen` 改为「收到该 peer 任意有效报文」都刷新**：
   在 `message` 分支、`avatar_update`、`handle_tcp_connection` 的握手中都更新对应 peer 的 `last_seen`
   （抽成一个 `touch_peer(peers, peer_id)` 小函数，统一入口）。
4. **引入抖动容忍与滞回**：
   - 连续 N 次（建议 ≥3，即约 15 秒）超时才判离线，而非单次；
   - 恢复在线要求连续 M 次心跳成功，避免边界 flapping；
   - 超时时长建议放宽到 `3 × 心跳周期` 以上，并考虑对"正在收发消息的 peer"豁免。
5. **补发"上线"事件**：`lan-peer-online`（或复用 `lan-peer-discovered` 但在 heartbeat 分支也发），
   且 payload **必须包含 `online: true` 与 `lastSeen`**，与前端读取字段严格对齐。

### P2 —— 网络层健壮性（消除"多网卡半通"）

6. **按网卡逐路广播**：枚举所有可用 IPv4 网卡（复用 `get_local_ipv4_addrs` 已有能力，
   `core/src/commands_lan.rs:777`），对**每一张**网卡用其**真实 netmask** 计算定向广播并发送，
   而不是猜一个 IP + 假设 /24。`if_addrs` 已经提供了 `netmask`/`broadcast`（`core/src/lan.rs:250-254`
   读到了却没用），直接用它。
7. **发送端绑定出口**：组播用 `IP_MULTICAST_IF` 指定接口；必要时每个网卡各建一个 socket。
8. **接收端不依赖单播地址**：已有 `0.0.0.0` 绑定是正确的，保留；
   但 `is_local` 判定（`core/src/lan.rs:288-289`）用单个 `recv_local_ip` 字符串比较，
   多网卡时会把"本机另一张网卡发出的包"误判为 external，建议改为**本机所有 IP 的集合**。
9. 心跳 payload 的 `status`/`avatar`/`userName` **改为每轮现读**（同 `refresh_discovery` 的做法），
   让状态切换与改名能实时传播（对应脆弱点 24/25）。

### P3 —— 状态一致性治理（让"显示"永远可信）

10. **DB 与内存单一事实来源**：`users.isOnline` 在**启动时统一重置为 0**，
   并以内存 `peers` 为唯一权威，避免重启后读到过期 `isOnline`。
11. **统一时间戳类型**：`last_seen` 全链路用 `i64` UTC 毫秒（内存 + 前端 + DB 都存整数），
    消除 `last_seen: 0` 与格式化字符串并存的歧义；若必须保留 TEXT，读取时显式解析而非置 0。
12. **前端不要伪造时间戳**：`lastSeen` 缺失时应显式视为"未知/离线"，
    不要用 `Date.now()` 兜底（`src/views/lan/LanUsers.vue:555`），
    否则"从未见过的人"会显示成"刚刚活跃"。
13. **自动重连后强制全量同步**：`ensureLanRunningAndProbe` 成功拉起服务后，
    若 `hasOfflinePeer()` 则再 `lanGetPeers()` 一次（或监听服务重启事件），
    让界面不依赖那个只在 `is_new` 时发的事件。
14. **把 `getStatusClass` 收敛成显式三态判定**（online / unknown / offline），
    明确 `online === undefined` 的处理，避免 `undefined` 落到 `online` 的反向失真。

### 建议补的回归测试（防止回归）

- **单测**：`handle_udp_message` 传入「中文 ≥34 字」与「畸形 JSON」消息，断言**不 panic**。
  当前该函数无任何单测，是最大的测试盲区。
- **单测**：`check_offline_peers` 的失败计数/滞回逻辑（构造时间戳序列，断言不 flapping）。
- **单测**：`detect_local_ip` 在多网卡（mock `if_addrs`）下的选择策略；
  定向广播在 `/16`、`/22` 网段下的计算正确性。
- **契约测试**：`lan-peer-discovered` / `lan-peer-lost` 的 payload 字段集
  必须与 `src/views/lan/LanUsers.vue` 读取的字段集一致（`online`、`lastSeen` 是当前缺失项）——
  这类"后端发 A、前端读 B"的静默失配，正是 CLAUDE.md 第 21/25 条教训的同类问题。

---

## 附：被证伪的假设

| 假设 | 结论 | 原因 |
|------|------|------|
| 「`last_seen` 用了本地时间，`Date.now()` 是 UTC，导致时区错位」 | **已排除** | `core/src/lan.rs:651` 用 `chrono::Utc::now().timestamp_millis()`，前端 `Date.now()` 同为 UTC 毫秒，基准一致。真正的问题是**类型/语义不统一**（`i64` vs 格式化字符串、历史 peer 置 0），不是时区。 |
| 「mDNS 发现失败导致找不到对方」 | **已排除** | 本实现**完全没用 mDNS**，发现只靠 UDP 广播 + 组播（`core/src/lan.rs:383-465`）。排查方向应放在广播出口网卡，而非 mDNS 解析。 |
| 「没加入组播组 239.255.0.1」 | **已排除** | 已在 `core/src/lan.rs:228` `join_multicast_v4` 加入，失败仅 `warn` 不致命。问题在**发送侧出口网卡不受控**，不在入组。 |
| 「心跳线程失败会永久停止」 | **部分证伪** | 心跳**广播**线程（`core/src/lan.rs:383`）有连续失败计数与恢复提示（`core/src/lan.rs:445-460`），socket 可自愈，**不会**因网络短暂失败而退出。真正会永久死的是**接收线程**（见根因 1），两者是不同的线程。 |
| 「服务启动失败后没有重启」 | **已排除** | `core/src/commands_lan.rs:110-145` 有每 10 秒的重试线程；前端另有 12 秒的 `AUTO_RECONNECT_MS`（`src/views/lan/LanUsers.vue:473`、`:574`）。**启动失败**有兜底；缺兜底的是**启动成功后线程猝死**（`ensure_running` 被 `is_running` 误导，见根因 1）。 |
| 「前端轮询有"旧事件覆盖新状态"的竞态」 | **部分证伪** | `LanUsers` **没有** peers 轮询（只有 `ChatPanel` 的消息增量轮询，`src/views/lan/ChatPanel.vue:809`，与在线状态无关）。真正的竞态不是"旧覆盖新"，而是**只有离线事件、没有上线事件**（根因 5a），以及 `undefined` 覆盖（5b）。 |
