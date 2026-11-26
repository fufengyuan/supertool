# 08 · 局域网 IM — 资源泄漏与无限增长审查

> 审查范围：`core/src/lan.rs`（约 3600 行，审计结束时 3648 行）、`core/src/commands_lan.rs`、`core/src/db/lan.rs`、`core/src/db/im.rs`、`core/src/commands_im.rs`、`src/views/lan/*.vue`、`src/views/im/*.vue`、`src/utils/tauri-api.ts`
> 方式：**只读审查**，未修改任何源码。本文件为唯一产出。未触碰 `~/.supertool`，全部验证在 `/tmp` 隔离目录完成。
> 场景假设：长期运行的桌面应用（用户可能开着好几天不关）。
> 结论分级：**确认缺陷**（代码可证 / 本机实测）/ **可达但有前置条件** / **已核实有界**。

**行号基准**：`core/src/lan.rs` 当前工作树版本（`001ba979` 之上）。审计期间该文件被**并发修改两次**（3380 → 3571 → 3648 行，另一会话在同一工作树提交 `001ba979` 等改动）。本篇所有行号在**最终 3648 行版本**上逐条重新核验（46 处 `lan.rs` 引用全部非空且语义匹配）；若后续该文件再被修改，请以函数名为准定位。

---

## 1. 一句话结论

**10 处无界增长（2 处在内存、2 处在数据库、6 处在磁盘），5 处线程/句柄泄漏，3 处锁内阻塞（含 1 处锁内网络 I/O）。**
最严重的两条：
① **内存**：`message_history` 与 `file_transfers` 两个容器**只 push 从不 remove**（全文件 `grep "\.remove("` 零命中）。24h 挂机的客户端按 1000 条/天算，一年 **128 MiB**（`message_history`）+ 数万条 `file_transfers` 残留；消息内容在接收侧**无长度上限**，最坏情况可到 **GB 级**。
② **线程/端口**：`stop()` 从不关闭 UDP/TCP socket、也不 join 任何线程。因 `TcpListener` 是线程闭包内的局部变量、`LanService` 根本没有句柄，**重启后 `bind(0.0.0.0:49154)` 必然失败**（本机实测 `os error 48`）→ **文件接收功能在第一次 `stop()`→`start()` 后永久失效**，而界面仍显示「运行中」，用户完全无感知。每次重启还泄漏 **4 个僵尸线程 + 2 个 fd**。

`log_buffer`（500 条上限）、`peers`（`stop()` 时 clear + 展示层 30 天陈旧过滤）**已核实有界**，但两者都有独立缺陷（见 §2.2、§2.3）。

---

## 2. 无界集合清单

### 2.1 汇总表

| # | 位置 | 元素类型 | 唯一 push/insert 点 | 任何 remove/clear/truncate 点 | 增长速度估算 | 一年后大小 | 判定 | 修法 |
|---|------|----------|--------------------|------------------------------|-------------|-----------|------|------|
| **A** | `message_history: Arc<Mutex<Vec<LanMessage>>>`<br>`lan.rs:120` | `LanMessage`（**实测 248 B** 结构体 + 堆上字符串） | **两处**：`lan.rs:891`（UDP 收到）<br>`lan.rs:1948`（自己发送） | **无**。全文件无 `.remove()` / `.retain()` / `.truncate()` / `.drain()` 作用于该字段 | 1000 条/天 ≈ **350 KiB/天**<br>重度群聊 1 万条/天 ≈ **3.5 MiB/天** | 1000 条/天 → **128 MiB/年**<br>1 万条/天 → **1.28 GiB/年** | **无界，真问题** | **直接删字段**（DB 已优先，`commands_lan.rs:865`）；若保留 fallback 则加 `MAX=1000` + `drain`（照抄 `log_buffer` 写法） |
| **B** | `file_transfers: Arc<Mutex<HashMap<String, FileTransfer>>>`<br>`lan.rs:119` | `FileTransfer`（**实测 256 B** + 6 个堆字符串） | **两处**：`lan.rs:1159`（收到 `file_start`）<br>`lan.rs:2334`（`send_file`） | **无**。全文件无任何 remove（`get_file_transfer_history` 只读不删，`lan.rs:2688`） | 每传 1 文件 +1 条，**永久保留**（含 `file_path` 全路径） | 20 个/天 → **7300 条/年** ≈ 2.6 MiB 结构体 + 路径串 | **无界，真问题** | 内存 Map 只留「进行中」；完成/失败后 `remove`，历史查询走 DB；或保留最近 200 条 |
| **C** | `chat_messages` 表<br>DDL `db/mod.rs:333` | 数据库行（**无任何索引**） | `db/lan.rs:242` `insert_chat_message` | **全仓库无 `DELETE FROM chat_messages`** | 每收发一条 +1 行 | 1000 条/天 → **36.5 万行 / 82 MB**（实测 §2.4）<br>1 万条/天 → **365 万行 / 820 MB** | **无界，真问题** | ① 加保留策略（删除 90 天前）；② **必须建索引** `(fromUserId,toUserId,createdAt)`（实测 279 ms → 20.6 ms）；③ `lan_get_message_history` 改成 SQL `LIMIT/OFFSET` |
| **D** | `file_transfers` 表 | 数据库行 | `db/lan.rs:273` `insert_file_transfer` | **全仓库无 `DELETE FROM`** | 每传 1 文件 +1 行（收发各一条） | 20 个/天 → **7300 行/年** | **无界**（体量小） | 与 C 同款保留策略；建 `(fromUserId,toUserId,createdAt)` 索引 |
| **E** | `users` 表 | 发现的每台主机 | `db/lan.rs:182` `insert_user`（`INSERT OR REPLACE` 按 id 收敛） | **无删除** | 每遇新主机 +1 行 | 增长极慢 | **实际有界**（id 去重） | 加 `DELETE ... WHERE lastSeen < now-90d`；展示层已有 30 天过滤（`lan.rs:2099`） |
| **F** | `received_files/` | 接收到的文件 | `lan.rs:1529` `fs::File::create` | **无任何清理** | 每收 1 文件 +1 | 单文件上限 500 MiB（`lan.rs:1464`），**无总量上限** | **无界，真问题** | ① **失败必须删半截文件**（见 §3.4 / P0-3）；② 加 7~30 天自动清理或「已接收」管理界面 |
| **G** | `lan_temp/` | 粘贴/拖拽临时文件 | `lan.rs:2726` `save_temp_file` | **无任何清理** | 每次粘贴 +1 | 永不删 | **无界，真问题** | 发送成功后删临时文件；或启动时清理 N 天前的 `lan_temp/*` |
| **H** | `avatars/` | 头像文件 | `commands_lan.rs:519`（`avatar_<时间戳>.<ext>`，**时间戳命名必新增**）<br>`lan.rs:1003`（`peer_<id>.<ext>`，按 id 覆盖） | **无任何清理** | 自己每换头像 +1（旧的永不删） | 换 50 次 → 50 个文件 | **无界**（自己那一路）；对端头像**有界** | 自己头像改用固定文件名（或换头像时删除旧文件）；对端注意扩展名变化产生的孤儿 |
| **I** | `im/`（IM 上传源） | 上传的原始文件 | `commands_im.rs:315` | 仅 `cancel` 时删（`commands_im.rs:549`） | 每发 1 文件 +1（≤100 MB） | 无总量上限 | **无界**（完成后不删，设计如此） | 提供 IM 存储用量展示 + 一键清理；或 N 天后清理未被引用的文件 |
| **J** | `im_received/` | IM 收到的文件 | `commands_im.rs:685` `fs::copy` | **无任何清理** | 每收 1 个 +1 | 无总量上限 | **无界，真问题** | 同 F：加保留策略与管理入口 |
| **K** | `logs/supertool-YYYY-MM-DD.log` | 按天分文件 | `system_logger.rs:19-33` | **无轮转、无删除** | LAN 是重日志源（每消息 2-4 行 INFO） | 按天累积**永不删除** | **无界，真问题** | 加按天清理（保留 7/30 天）或大小上限；同时把日志正文截断到 200 字符（`lan.rs:941` 现拼完整 message content） |

### 2.2 逐个核实：「唯一 push 点 + 所有 remove 点」

**A. `message_history` — 无界（确认缺陷）**

```
写入点 1：lan.rs:891   msg_history.lock().unwrap().push(msg.clone());     // UDP 收到消息
写入点 2：lan.rs:1948  self.message_history.lock().unwrap().push(...);    // 自己发送消息
读取点：  lan.rs:2695  get_message_history()  → 仅 .iter().rev().take(limit)
```

`grep -n "\.remove(\|\.retain(\|\.truncate(\|\.drain(" core/src/lan.rs` 对该字段**零命中**。
唯一可能清空它的是 `stop()`（`lan.rs:604`），但 `stop()` **只 clear `peers`**（`lan.rs:613`），**不碰 `message_history`**。

- 更糟：`message_history` 是**冗余数据**。`commands_lan.rs:854` 的 `lan_get_message_history` 优先从 DB 读（`:865`），只有 **DB 锁失败** 时才回退到内存（`:886`）。也就是说这个容器在 99.99% 的时间里**只写不读**，纯粹占内存。
- 量级：1000 条/天、每条 248 B 结构体 + 约 120 B 堆 → **352 KiB/天 ≈ 128 MiB/年**。若对方发满 UDP（65507 B 载荷，**接收侧无长度上限**，见 `lan.rs:891` 附近，与发送侧 `lan.rs:1902` 的 4 KiB 限制不对称）→ 单条可达 65 KB，**1 万条/天 = 6.5 GB/年**。
- **修法**：直接删除该字段（DB 是唯一权威源）；若必须保留作 fallback，加 `MAX_MEMORY_MESSAGES = 1000` + `drain(0..len - MAX)`，与 `log_buffer` 同款。

**B. `file_transfers` — 无界（确认缺陷）**

```
写入点 1：lan.rs:1159  .insert(file_id.to_string(), transfer);   // 收到 file_start
写入点 2：lan.rs:2334  .insert(file_id.clone(), transfer);       // send_file
读取点：  lan.rs:2688  get_file_transfer_history()  → 只读
状态更新：lan.rs:1665 / :2601（status = "completed"，条目仍在）
```

`grep -n "\.remove(" core/src/lan.rs` → **全文件零命中**。完成的传输记录永久留在 HashMap 里。
- 量级：条目数无界（每文件一条），每条约 256 B + 6 个字符串（含 `file_path` 绝对路径）。每天 20 个文件 → 7300 条/年 ≈ 2.6 MiB。**字节数增长慢，但条目数真无界**，且每次 `get_file_transfer_history` 都要全量 `values().cloned()` 再排序（`lan.rs:2689`）。
- 修法：完成/失败后延迟移除（保留最近 N 条，例如 200），或只在 DB 里留历史、内存 Map 只存「进行中」的传输。

**C. `log_buffer` — 已核实有界（500 条）**

```
写入点：lan.rs:1778 add_log_static → push
裁剪点：lan.rs:1788 buf.drain(0..len - MAX_LOG_ENTRIES)   // MAX_LOG_ENTRIES = 500（lan.rs:102）
```
**已核实有界**：唯一写入路径是 `add_log_static`，里面有硬裁剪。`drain(0..len-500)` 语义正确（保留最新 500 条）。
- ⚠️ 但注意：**条目数有界 ≠ 字节数有界**。日志内容含完整消息正文（`lan.rs:941-947` 拼接 `Message from <id>: <完整 content>`），而接收侧 content 无上限（单条可达 65 KB UDP 载荷）。最坏情况 **500 × 65 KB ≈ 31 MiB**，属「有界但可能异常大」。建议对日志正文按 `chars().take(200)` 截断（项目内已有 `lan.rs:929` 的同款正确写法）。

**D/E. `peers` — 已核实有界（`stop()` clear），但两处独立缺陷**

```
写入点：lan.rs:769  peers_map.insert(peer_id, peer);   // 按 id 覆盖，天然去重
清理点：lan.rs:613  self.peers.lock().unwrap().clear(); // stop() 时
展示过滤：lan.rs:2051 get_all_peers + lan.rs:2099 is_stale_user（30 天）
```
- **有界**：`HashMap` 按 `peer_id` 覆盖写，同一主机的多次心跳只更新不新增；`stop()` 会整体 clear。
- ⚠️ **缺陷 1（离线 peer 永不移除）**：`check_offline_peers`（`lan.rs:1746`）只把 `online` 置 `false`，**从不删除条目**。长期运行不 stop 的话，所有曾经出现过的主机（换 IP 的、重装系统的、临时来过的同事设备）**全部常驻内存**，且每次心跳线程 5 秒遍历一遍全部条目。每天遇到 1 台新主机 → 一年 365 条，每条 160 B ≈ 58 KiB（字节量小，但遍历成本线性增长）。
- ⚠️ **缺陷 2（`get_all_peers` 有 O(n) 次 DB 往返）**：`lan.rs:2051` 每次调用都读 DB 全表 `users`，对每个不在内存里的历史主机做时间解析判断。目前靠 `is_stale_user`（30 天）限制了展示量，**属「展示层有界、存储层无界」**——DB 里的 `users` 行永不删（无 `DELETE FROM users`），只是不显示了。
- **修法**：离线超过 N 小时（如 24h）的 peer 从内存 Map 移除（DB 仍留记录）；`users` 表加定期 `DELETE ... WHERE lastSeen < now-90d`。

### 2.3 其他容器：已核实有界

| 容器 | 位置 | 判定 |
|------|------|------|
| `udp_socket: Mutex<Option<Arc<UdpSocket>>>` | `lan.rs:112` | **有界**（Option，只有一个） |
| `emitter: Arc<Mutex<Option<Arc<dyn LanEmitter>>>>` | `lan.rs:144` | **有界**（Option，只有一个） |
| `components_im` 的 `UPLOAD_CHUNKS` / `UPLOAD_RECEIVERS` | `commands_im.rs:22,25` | **有界**（`start` 时 insert，`complete`/`cancel` 时 `remove`，路径闭合；但**上传中途崩溃/用户关窗不走 cancel 时永不清理**，属「崩溃泄漏」） |
| 前端 `imWsHandlers: Map<string, Set<handler>>` | `tauri-api.ts:193` | **有界**（unlisten 时 `delete`，只在当前 handler 集合为 0 时不删 key 但空 Set 无害） |
| 前端 `webHandlers: Map` | `tauri-api.ts:254` | **有界**（`webListen` 返回的 unlisten 正确 `delete`，见 `tauri-api.ts:307-320`） |

### 2.4 数据库规模实测（C 项量化）

在 `/tmp` 造了一份 36.5 万行（= 1000 条/天 × 1 年）的 `chat_messages` 实测：

| 指标 | 结果 |
|------|------|
| 库体积（365k 行、100 B 正文） | **82.4 MB** |
| `get_messages_between` 翻第 1 页（LIMIT 50） | **279 ms**（无索引） |
| 同查询加 `(fromUserId,toUserId,createdAt)` 索引后 | **20.6 ms**（**13 倍差距**） |
| `get_all_chat_messages` 全表解码 | **16.7 秒** |

**关键事实：`chat_messages` 与 `file_transfers` 在 `db/mod.rs` 里都没有建任何索引**（`grep "INDEX.*chat_messages"` 零命中）。而 `ChatPanel.vue:809` 的兜底轮询是**每 4 秒**调一次 `lanGetMessagesBetween`（`LATEST_POLL_MS = 4000`，`ChatPanel.vue:662`）→ 对话框开着时，**常驻 25% 单核 CPU 花在 279 ms 的全表扫描上**。这是「长期运行后越来越卡」的直接成因之一。

---

## 3. 线程 / 句柄泄漏清单

### 3.1 `thread::spawn` 全量清单（`core/src/lan.rs`）

| # | 行号 | 线程 | 循环条件检查 stop？ | 可否被反复创建？ |
|---|------|------|---------------------|------------------|
| T1 | `lan.rs:307` | UDP 接收 | ✅ `while !stop.load()`（`:312`） | 每次 `start()` 一个 |
| T2 | `lan.rs:432` | 心跳广播 | ✅ `if hb_stop.load() { break }`（`:453`） | 每次 `start()` 一个 |
| T3 | `lan.rs:539` | peer 超时巡检 | ✅ `while !heartbeat_stop.load()`（`:540`） | 每次 `start()` 一个 |
| T4 | `lan.rs:563` | TCP accept | ⚠️ **只在 accept 返回后才检查**（`:576-579`） | 每次 `start()` 一个 |
| T5 | `lan.rs:590` | **每条 TCP 连接一个**（在 `listener.incoming()` 循环体内 spawn） | ❌ 不检查 stop | **每来一条连接就 +1** |
| T6 | `lan.rs:2445` | 文件发送 | ❌ 不检查 stop | **每发一个文件 +1** |

**T5 是循环体内的 `thread::spawn`** —— 问题要求特别核查的项，确实存在。它本身合理（每连接一个线程），但配合下一条就危险：

### 3.2 ★ 关键缺陷：`stop()` 不 join、不关 socket，每次重启都泄漏 4 个线程 + 1 个 socket

```rust
// lan.rs:604
pub fn stop(&self) {
    self.is_running.store(false, SeqCst);
    self.stop_flag.store(true, SeqCst);
    if let Some(udp) = self.udp_socket.lock().unwrap().take() {
        let _ = udp.connect("127.0.0.1:1");   // 只是让 recv 提前失败
        drop(udp);                             // Arc 引用计数 -1，但线程里还有 Arc 副本
    }
    self.peers.lock().unwrap().clear();
    self.add_log("info", "LAN service stopped");
}
```

`stop()` **没有保存任何 JoinHandle**，因此：
1. **线程不会被回收**——只能靠 `stop_flag` 让它们自己退出，而 `stop()` 返回时**并不等待**它们退出；
2. **TCP listener 句柄泄漏**：`TcpListener` 是 `lan.rs:564` 里在**线程闭包内部**创建的局部变量，**`LanService` 无任何字段持有它**，`stop()` 无法关闭它。线程在阻塞在 `listener.incoming()` 时**永远不会看到 `stop_flag`**（因为检查在循环体里、accept 之后）。
3. **UDP socket 也不会因 `drop` 立即关闭**——`Arc<UdpSocket>` 在 T1 闭包里还有一份（`lan.rs:303` 的 `recv_udp`），只有 T1 退出后引用才归零。

#### 本机实测（`/tmp`，Rust 原生验证）

```
first TcpListener::bind OK (std sets SO_REUSEADDR on unix)
second bind FAILED while l1 alive: Address already in use (os error 48)
after dropping l1, rebind = Ok("OK")
```

**结论（确认缺陷）**：`stop()` → `start()` 之后，`TcpListener::bind(0.0.0.0:49154)`（`lan.rs:565`）**必然失败**（旧 listener 仍被旧线程持有）。失败分支只记一条日志就 `return`（`lan.rs:565-574`），于是：
- **文件接收功能永久失效**（直到进程重启）；
- 但 LAN 状态仍显示「正在运行」，因为 `is_running=true` 且 UDP 线程正常 → **用户完全无感知，只会觉得「文件传输用不了了」**。

而 `ensure_running()`（`lan.rs:653`）恰恰会走这条路：

```rust
// lan.rs:655-664
if self.is_running.load(SeqCst) {
    if self.receive_thread_alive() { return Ok(()); }
    self.is_running.store(false, SeqCst);
    self.stop_flag.store(true, SeqCst);
    std::thread::sleep(Duration::from_millis(200));   // ★ 且这是在持有全局 LAN 锁时 sleep
    self.stop_flag.store(false, SeqCst);
}
self.start()
```

只要**接收线程真的死过一次**（历史事故：中文消息 panic 杀死接收线程），或 `recv_tick_ts` 因系统休眠/调度抖动判定失败，就会执行上述重启 → **泄漏 4 个线程 + 1 个 UDP socket + 1 个 TCP listener**。`LanUsers.vue:596` 每 12 秒调一次 `ensureLanRunningAndProbe()`，**一旦进入这个状态就会持续累积**。

**量化**：每次重启泄漏约 4 线程 × 8 MB（默认栈，实际按需提交，常驻约几十 KB~1 MB）+ 2 个 fd。若因休眠唤醒/网络切换触发 10 次/天 → **每天 40 个僵尸线程、20 个僵尸 fd**，一周后进程内有数百线程。

### 3.3 锁内 sleep 与锁内网络 I/O

| 位置 | 持有锁 | 阻塞操作 | 后果 |
|------|--------|---------|------|
| `lan.rs:662` | **全局 LAN 锁**（`commands_lan.rs:160` `with_lan` 先 `svc.lock()`，再在其内调 `ensure_running()`） | `sleep(200ms)` | **所有 LAN 命令被阻塞 200ms+**。<br>注：`receive_thread_alive()` 已在 `001ba979` 改为非阻塞（`lan.rs:633`，好改动），但 `ensure_running` 里这 200ms sleep **仍在锁内**（`commands_lan.rs:289-291` `lan_start_if_stopped` 直接持锁调用） |
| `lan.rs:1910-2005` | `peers` 读锁 | **`send_message` 全程持有 `peers` 锁**，期间做 **DB 写入**（`:1941`）与 **TCP `TcpStream::connect`**（`:2020`，**无超时**） | ★ **本机实测：对不可达地址 `connect()` 默认阻塞 75 秒**（macOS）。这 75 秒内 **心跳线程（T3/`lan.rs:1753`）、TCP 来源校验（`lan.rs:1333`）、`get_all_peers` 全部阻塞在 `peers` 锁上** → 界面「所有主机变灰 + 无法收发」，直到超时 |
| `lan.rs:744-772` | `peers` 写锁 | 持锁期间做 `db_conn.lock()` + `INSERT OR REPLACE`（`:772-780`） | 每次心跳（每台主机每 5 秒）在 peers 锁内做一次 DB 写。多主机时锁竞争放大 |
| `lan.rs:1753` / `lan.rs:1728` | `peers` 写锁 | 持锁遍历 + 内层 `db_conn.lock()` | 同上，5 秒一次 |

⚠️ **注意锁顺序**：`lan.rs:744`（peers → db）与 `lan.rs:1914`（peers → db）顺序一致，**目前无死锁**；但 `lan.rs:1600`/`lan.rs:1675`（`update_file_transfer` 在 db 锁内，未同时持 peers 锁）与 peers 锁无交叉，也安全。**结论：暂无锁序反转，但「持 peers 锁做 DB 写 + 网络 I/O」是明确的阻塞放大器**。

### 3.4 文件句柄 / 半截文件

| 项 | 位置 | 判定 |
|---|------|------|
| `File::create` 接收文件 | `lan.rs:1529` | ✅ 错误路径直接 `return`，`File` 由 Drop 关闭，**无泄漏** |
| `File::open` 发送文件 | `lan.rs:2534` | ✅ 同理 |
| `TcpStream::try_clone()` | `lan.rs:1352` | ✅ 有 Drop；但注意 `try_clone().unwrap()`——**scoped thread 已持有 stream，克隆失败就 panic**（概率极低） |
| `Box::leak` / `mem::forget` / `into_raw_fd` | 全 `core/` 搜索 | ✅ **LAN 模块零命中**（仅 `wireguard_tunnel.rs:761` 有 `ManuallyDrop`，与 LAN 无关） |
| TCP 来源校验 `return` 分支 | `lan.rs:1339-1350` | ✅ **socket 正常关闭**（`stream` 由 Drop 关闭）。**已核实无泄漏** |
| **半截文件清理** | `lan.rs:1529` 创建 → 接收循环 `lan.rs:1549` → **任何中断路径都不删文件** | ❌ **确认缺陷**：180s 空闲超时（`lan.rs:1560`）、对端断开 `Ok(0)`（`lan.rs:1567`）、读错误（`lan.rs:1626`）三条路径全部 `break` 出循环后**直接走到「Update in-memory transfer status」并把 status 标记为 `"completed"`、`progress = 100`**（`lan.rs:1663-1671`），**半截文件永久留在 `received_files/` 且被当作成功** |

**半截文件实证路径**（代码可证）：`lan.rs:1646` 只在**不完整时记一条日志**，随后 `:1663` 无条件 `t.status = "completed"`。于是：
- 对端发 100 MB、在 60 MB 时拔网线 → 本机留一个 60 MB 垃圾文件，UI 显示「已完成」，`chat_messages.filePath` 指向该文件（`:1694`）；
- 用户点开 → 图片打不开 / 文件损坏；
- **磁盘只增不减**，且用户不知道哪些是坏文件。

这是「接收失败时留垃圾」的确凿证据，**且比问题描述更严重：它连"失败"都没标记**。

### 3.5 线程结论

- ✅ 「有无 `thread::spawn` 在循环体内」→ **有，`lan.rs:590`（TCP accept 循环）**，属正常设计，但无并发上限：**对端循环连 49154 即可无限 spawn 线程**（每条连接一个线程 + 一个 fd，来源校验只查 IP 在不在 peers 里，而 peers 内容可被任意 UDP 心跳注入 → **同网段任意主机可耗尽本机线程/内存**）。
- ❌ 「`stop()` 后线程真的会退出吗」→ **T1/T2/T3 会（检查了 stop）；T4/T5/T6 不会**（T4 阻塞在 accept，T5/T6 根本不检查 stop）。
- ❌ 「反复 spawn 但永不 join」→ **T5、T6 都是**（T6 每发一个文件一个线程，且无超时/无取消）。

---

## 4. 数据库连接与锁

### 4.1 `busy_timeout` 核实

**全仓库源码零命中**：`grep -rn "busy_timeout" --include=*.rs .` 只命中 `target/` 下的 libsqlite3-sys 绑定声明，**项目源码一处都没有设置**。

**但实际不会因此立刻 `SQLITE_BUSY`**，因为 `rusqlite 0.32.1` 在 `Connection::open` 时**默认注入 5000ms**：

```rust
// rusqlite-0.32.1/src/inner_connection.rs:119
let r = ffi::sqlite3_busy_timeout(db, 5000);
```

**判定：已核实有隐式 5 秒超时，属「能工作但不可控」**。LAN 用的是 `Connection::open(db_path)`（`commands_lan.rs:36`、`:222`），**没有** `PRAGMA journal_mode=WAL`（只有 `db/mod.rs:1194` 的 `Database::new` 设了 WAL）。既然主库已把库设为 WAL（journal_mode 是**持久化在库文件里**的属性），LAN 的独立连接也自动处于 WAL 模式 → **读不阻塞写，写与写互斥且 5 秒超时**。

本机实测（WAL 模式、`timeout=0` 模拟无 busy handler）：

```
writer vs writer -> database is locked
WAL: reader does NOT block writer (expected)
```

→ **结论**：LAN 独立连接与主库连接**存在真实写-写竞争**（两者都写 `chat_messages`/`file_transfers`/`users`），靠 rusqlite 隐式 5 秒才没炸。但有个更严重的问题（见 4.4）：LAN 在**持有 `db_conn` 锁**期间做网络 I/O 之外的长时间操作时，主库那边也在等。

⚠️ **更值得警惕**：`commands_lan.rs:36`/`:222` 各自 `Connection::open` 一个**全新连接**，`init_lan_node_from_db` 与 `lan_start` 各开一个 → **同一进程内至少 2~3 个连接同时写同一个库**。加上 `busy_timeout` 隐式 5 秒，**一个慢写会让另一个卡满 5 秒再报错**。

### 4.2 `with_lan()` — 全局 LAN 锁覆盖范围过大

```rust
// commands_lan.rs:155
fn with_lan<F, T>(f: F) -> Option<T> {
    let guard = svc.lock().ok()?;          // ★ 全局 Mutex<Option<LanService>>
    if let Some(lan) = guard.as_ref() {
        return Some(f(lan));               // ★ 闭包内做 DB 查询 / 网络 I/O / sleep
    }
}
```

`lan_get_message_history`（`commands_lan.rs:854`）在 `with_lan` 闭包内调 `get_all_chat_messages(&conn)`（**全表解码，实测 16.7 秒 @ 365k 行**）。这 16.7 秒内，**任何** LAN 命令（发消息、取 peers、取日志）都在等这把锁。

**结论（确认缺陷）**：`with_lan` 把「全局服务锁」与「业务执行」耦合在一起，任何慢操作都阻塞全部 LAN IPC。

### 4.3 `ensure_running()` — 持锁 sleep

`lan_start_if_stopped`（`commands_lan.rs:289`）持全局锁调 `ensure_running()`，其中 `lan.rs:662` 有 `sleep(200ms)`。**每 12 秒**（`LanUsers.vue:596`）会走一次这条路径。正常情况 `receive_thread_alive()` 提前返回（`lan.rs:655`），但**一旦判定为死**，就是「持全局锁 sleep 200ms + start()（内含多次 socket bind、`fs::create_dir_all`、`detect_local_ipv4()` 枚举网卡）」，全程阻塞所有 LAN 命令。

### 4.4 缺索引导致的长期退化（与磁盘增长耦合）

| 查询 | 调用点 | 365k 行实测 | 频率 |
|------|--------|------------|------|
| `get_messages_between`（无索引全表扫） | `ChatPanel.vue:809` 轮询 | **279 ms** | 每 4 秒（对话框打开时） |
| `get_all_chat_messages`（全表解码） | `commands_lan.rs:865` | **16.7 秒** | 每次调 `lan_get_message_history` |
| `get_all_file_transfers`（全表） | `commands_lan.rs:916` | 随行数线性增长 | 同上 |

`lan_get_message_history` 虽然 `limit` 只取 100 条，但**先全表读进内存再 `skip/take`**（`commands_lan.rs:868-871`）→ 一年后这个命令要 17 秒才返回，**且全程持全局 LAN 锁**。

---

## 5. 前端监听 / 定时器清单

| # | 文件:行 | 资源 | 注册 | 解绑 | 判定 |
|---|---------|------|------|------|------|
| F1 | `views/lan/ChatPanel.vue:669-806` | 7 个 IPC 监听 | `onMounted` push 到 `cleanupFns` | `onUnmounted`（`:815-818`）逐个调用 | ✅ **正确** |
| F2 | `views/lan/ChatPanel.vue:809` | `latestPollTimer` 4s 轮询 | `onMounted` | `:816` `clearInterval` | ✅ **正确** |
| F3 | `views/lan/ChatPanel.vue:794` | 原生拖拽监听 | `onDropEvent` | `:806` push → `:817` 调用 | ✅ **正确** |
| F4 | `views/lan/LanUsers.vue:596` | `reconnectTimer` 12s | `onMounted` | `:660` `clearInterval` | ✅ **正确** |
| F5 | `views/lan/LanUsers.vue:631` | `peerLostRetryTimer` | 事件回调内 | `:661` `clearTimeout` | ✅ **正确** |
| F6 | `views/lan/LanUsers.vue:649` | `unreadRefreshTimer` | 事件回调内 | `:662` `clearTimeout` | ✅ **正确** |
| F7 | `views/lan/LanUsers.vue:647` | `lanOnMessage` | `onMounted` | `:663` `cleanupIpcListeners.forEach` | ✅ **正确** |
| F8 | `views/lan/LanUsers.vue:594-595` | `window.addEventListener('online'/'offline')` | `onMounted` | `:658-659` `removeEventListener` | ✅ **正确** |
| F9 | `views/lan/LanUsers.vue:477` | `setTimeout(() => scanning=false, 3000)` | `refreshDiscovery()` **每次点击都新建** | ❌ **从不清理** | ⚠️ **轻微**：3 秒后自然结束，最多一个挂起；但**组件卸载后仍会跑**，写一个已卸载组件的 ref（Vue 3 不会崩，只是无效工作） |
| F10 | `views/lan/ChatInput.vue:115` | `setTimeout(autoResize, 0)` | `onMounted` | `onUnmounted` 只解绑 `document` 监听（`:129-130`），**不清理该 timer** | ⚠️ **轻微**（0ms 已执行完） |
| F11 | `views/lan/ChatInput.vue:130` | `document.addEventListener('mousedown')` | `onMounted` | ✅ `:130` `removeEventListener` | ✅ **正确** |
| F12 | `views/im/ChatWindow.vue:444` | 3 个 IM 监听 | `onMounted` | `:453` `unsubs.forEach` | ⚠️ **有竞态**：`onMounted` 是 `async`，若组件在 `await api.imOnMessage(...)`（`:408`）期间被卸载，`unsubs` 尚未赋值（`:444` 才赋值）→ `onUnmounted` 遍历空数组 → **监听永不释放**，回调继续操作已销毁组件。见下方说明 |
| F13 | `views/im/ImView.vue:296` | 3 个 IM 监听 | `initImSession()` | `:304` `unsubs.forEach` | ⚠️ **同类竞态**（`await` 内赋值），且 `initImSession` 若被调用两次会**覆盖** `unsubs` 而不解绑旧的 |
| F14 | `views/im/ImView.vue:299-300` | `__imTimer` 30s 轮询 | `initImSession` | `:305` `clearInterval` | ⚠️ **挂在 `window` 全局**（`(window as any).__imTimer`）——多个 ImView 实例（keep-alive 多标签/重新挂载）会**互相覆盖**，前一个 timer 永不清理 → **每重进一次 IM 页多一个 30s 定时器** |

### 5.1 WebSocket 重连：最大隐患（`tauri-api.ts:201-224`）

```ts
async function imConnect() {
  if (imWs && (imWs.readyState === OPEN || imWs.readyState === CONNECTING)) return
  if (isTauri() && !imBaseResolved) {
    if (!(await resolveImBase())) {
      if (imWsRetryTimer) clearTimeout(imWsRetryTimer)
      imWsRetryTimer = setTimeout(() => { void imConnect() }, 3000)   // ①
      return
    }
  }
  imWs = new WebSocket(imWsUrl())
  ...
  imWs.onclose = () => {
    if (imWsRetryTimer) clearTimeout(imWsRetryTimer)
    imWsRetryTimer = setTimeout(() => { void imConnect() }, 3000)   // ②
  }
}
```

**判定：`imWs` 从不主动 close，`imWsRetryTimer` 从不被清理，无「组件卸载/会话结束」概念——这是模块级单例，永不停止。**

- **① 分支**：探测失败时每 3 秒重试**永不放弃**。`imBaseResolved` 靠 `resolveImBase()` 置位；若本机 IM 服务根本没起（用户没登录 IM），就**永久每 3 秒一次 HTTP 探测（800ms 超时 + 可能 2 次重试）**，直到进程退出。这是**常驻轮询**，不属「越积越多」，但**永不停止**。
- **② 分支**：`onclose` 无条件重连，**没有重试上限、没有退避（固定 3s）、没有可见状态**。服务端重启期间每 3 秒建一次连接，日志与 TCP 握手持续产生。
- **「组件卸载后继续跑、越积越多」的准确回答**：**不会越积越多（每个 event 只有一个 timer，`clearTimeout` 正确前置），但会「永久跑」**。真正的「越积越多」风险在 F14（`__imTimer` 全局覆盖）与 F12/F13（竞态导致 unlisten 丢失 → 每进一次页面多一组 handler）：
  - 每次重进 IM 页，若发生 F13 竞态，则 `imWsHandlers` 里多一组 handler（`tauri-api.ts:232`，注销在 `:233`），且**永不删除** → 每来一条 `im:message` 就要执行 N 份回调 → **N 次 `loadConversations()`**（每次一次 DB 查询 + 一次网络请求）。这是**真正的越积越多**，量级 = 「进入 IM 页的次数」。

---

## 6. 磁盘增长清单（`~/.supertool`）

| 目录 / 文件 | 产生点 | 清理机制 | 判定 | 一年增长 |
|------------|--------|---------|------|---------|
| `received_files/` | `lan.rs:1529` | **无** | ❌ 无界 + **半截文件不删**（§3.4） | 取决于对端；上限 500 MiB/文件，**无总量上限** |
| `lan_temp/` | `lan.rs:2726` `save_temp_file` | **无** | ❌ 无界（每次粘贴图片留一份） | 每次粘贴 +1，永不删 |
| `avatars/`（自己的） | `commands_lan.rs:519` `avatar_<时间戳>.<ext>` | **无** | ❌ **确认缺陷**：时间戳命名 → **每次换头像必新增一个文件，旧的永不删** | 换头像 50 次 → 50 个文件 |
| `avatars/`（对端的） | `lan.rs:1003` `peer_<safe_id>.<ext>` | 按 id 覆盖写 | ✅ **已核实有界**（同一 peer 始终覆盖同一文件名） |
| `im/`（上传源） | `commands_im.rs:315` | 仅 `cancel` 时删（`commands_im.rs:549`） | ⚠️ **正常完成后不删**（设计如此，但无总量控制、无 UI 清理入口） | 每发一文件 +1（≤100 MB） |
| `im_received/` | `commands_im.rs:685` | **无** | ❌ 无界 | 每收一文件 +1 |
| `logs/supertool-*.log` | `system_logger.rs:19-33` | **无轮转、无删除** | ❌ **无界**（按天新文件，永不删） | LAN 是重日志源：每收发消息至少 2 行 INFO（`lan.rs:1991`、`:1998` 等）→ 每天 1000 条消息 ≈ 数千行 ≈ 每 KB 级；一年数百 MB（含其他模块） |
| `supertool.db` | 消息/传输记录 | 无删除 | ❌ 见 §2.4（82 MB/年 @1000 条/天） | 线性增长 + WAL 文件 |

**关于头像的准确结论**：问题里猜的「每次对方换头像就新增一个文件且旧的从不删」——**方向对但对象反了**。
- **对方换头像**：`lan.rs:1003` 用 `peer_<safe_from_id>.<ext>`，**同一 peer 恒定同名覆盖** → 不增长。但如果对端换了**扩展名**（png → jpg），会留下一个孤儿旧文件（`peer_x.png` 与 `peer_x.jpg` 并存）→ **缓慢泄漏**。
- **自己换头像**：`commands_lan.rs:519` 用 `avatars/avatar_<unix时间戳>.<ext>`，**每次上传必生成新文件**，`set_avatar` 只改 DB 里的引用 → **旧文件永久残留，这是确定的泄漏**。

---

## 7. 按严重度排序的修复建议

### P0 — 必须修（会导致「开着几天就废」）

1. **`stop()` / `start()` 的 socket 与线程生命周期**（§3.2）
   把 `TcpListener` 存进 `LanService`（`Mutex<Option<TcpListener>>`），`stop()` 里 `take()` + `drop()` 才能真正解绑端口；同时保存 4 个 `JoinHandle`，`stop()` 里 join（带超时）。
   **最小可行改法**：`TcpListener` 设为 `set_nonblocking(true)` + 循环里自己 sleep 轮询并检查 `stop_flag`，彻底解决「阻塞在 accept 看不到 stop」。
   *验证方法*：`stop()` → `start()` → 用 `nc -z 127.0.0.1 49154` 确认端口能重新 accept。

2. **`message_history` 加裁剪或直接删除**（§2.2 A）
   DB 已是权威源且读取优先走 DB（`commands_lan.rs:865`），建议**直接删字段**；若要保留 fallback，加 `MAX_MEMORY_MESSAGES = 1000` + `drain`。

3. **接收文件失败时删除半截文件，且不要标记 completed**（§3.4）
   `lan.rs:1663` 的 `t.status = "completed"` 必须改成条件式：`if received == file_size && !truncated { completed } else { remove_file(&save_path); "error" }`。这是**用户会直接看到坏文件**的缺陷。

4. **给 `chat_messages` / `file_transfers` 建索引 + 分页下推到 SQL**（§2.4、§4.4）
   至少：`CREATE INDEX idx_chat_pair ON chat_messages(fromUserId, toUserId, createdAt)`。
   并把 `lan_get_message_history` 从「全表读再 skip/take」改成 SQL `LIMIT/OFFSET`。

5. **`send_message` 不要在持 `peers` 锁时做 TCP connect**（§3.3）
   锁内只取 peer 的 `address`/`port`（clone 出来）后**立即释放锁**，再做 connect；且 `TcpStream::connect` 必须换成 `connect_timeout`（本机实测无超时默认阻塞 **75 秒**）。

### P1 — 应该修（长期稳定性）

6. **数据保留策略**：给 `chat_messages` / `file_transfers` / `received_files` / `im_received` / `lan_temp` / `avatars` 加清理任务（例如启动时 + 每天一次：删除 N 天前的聊天记录、删除已引用之外的头像、删除 7 天前的 `lan_temp`）。
7. **`file_transfers` 内存 Map 只保留「进行中」项**，完成/失败后移除（历史查询走 DB）。
8. **离线 peer 从内存移除**（`lan.rs:1746` 只置 false 不删）；`users` 表加 `lastSeen` 过期清理。
9. **`ensure_running` 的 200ms sleep 移出锁外**（`lan.rs:662`）：改成先返回、后台重试（`auto_start_lan_core` 已有 10s 重试线程，可复用）。
10. **日志文件轮转**：`system_logger.rs` 加按天清理（保留 7/30 天）或大小上限。同时把 `log_buffer` 的正文截断到 200 字符。

### P2 — 建议修（健壮性）

11. **TCP 连接数上限**：`lan.rs:590` 每连接一线程，加信号量/计数器（如最多 16 并发），防同网段主机耗尽线程。
12. **`is_stale_user` 解析用 `for` 循环包 `filter`**（`lan.rs:2051`）：目前 `get_all_peers` 每次调用都读全表 `users` 并对每行做时间解析，改为在 SQL 里 `WHERE lastSeen > ?`。
13. **前端 IM 监听竞态**（F12/F13）：`onMounted` 里先赋值 `unsubs` 数组再 `push`（而非 `await` 后整体赋值），并在 `onUnmounted` 里判断 `unsubs` 是否为空。
14. **`__imTimer` 改为组件内变量**（`ImView.vue:300`），不要挂 `window` 全局。
15. **`imConnect` 加重试上限与退避**（`tauri-api.ts:208/222`）：3s 固定重试永不放弃，加指数退避 + 最大次数 + 可见状态。
16. **`avatars/avatar_<ts>` 命名改为固定名或旧文件删除**（`commands_lan.rs:519`）。

---

## 附：本次审查的方法与验证记录

| 验证项 | 方式 | 结果 |
|--------|------|------|
| 结构体真实大小 | `/tmp` 独立 Rust 程序 `size_of` | `Peer 160 B`、`LanMessage 248 B`、`FileTransfer 256 B`、`LanLogEntry 72 B` |
| TCP listener 无法重绑 | `/tmp` Rust 原生程序 | 旧 listener 存活时 `bind` 失败 `os error 48`；drop 后成功 |
| 无超时 `connect()` 时长 | `/tmp` Python 实连不可达地址 | **75.0 秒** |
| `busy_timeout` 隐式默认值 | 读 rusqlite 0.32.1 源码 `inner_connection.rs:119` | `sqlite3_busy_timeout(db, 5000)` |
| WAL 读写互斥行为 | `/tmp` 合成库实测 | 写-写报 `database is locked`；读不阻塞写 |
| 36.5 万行查询性能 | `/tmp` 合成 `chat_messages` | 无索引 279 ms / 加索引 20.6 ms / 全表解码 16.7 s / 库 82.4 MB |

**未触碰 `~/.supertool`**；所有实测均在 `/tmp/lan_size`、`/tmp/lanscale`、`/tmp/busy_test` 隔离目录完成，未修改任何源码。
