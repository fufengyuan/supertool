# 07 · 回归审计：四轮修复自身引入的缺陷

> **只读审计**，未修改任何源码。审计期间上游连续落入 `001ba979` → `592449f3` → `b6dc4c22`，
> 本文全部结论已**在 `b6dc4c22` 上逐条重新核对**（行号一致；A1 并用复刻程序实测复现）。
> 所有实测都在 `/tmp` 隔离目录，**未接触 `~/.supertool`**。
> 逐项对应提问中的 8 个怀疑点。分层：**A 确定 bug / B 可疑 / C 已核实无问题**。

---

## 0. 一句话结论

四轮修复的**主干方向全部正确**（`f64` 改造、路径护栏、按大小截断、单实例、错误不再吞掉），
但**修复周边确实引入了 7 个新缺陷**，其中 3 个会造成"界面显示正常、功能已死"的静默失效——
正是这一模块历史上最难排查的形态。最严重的两条互相关联：`ensure_running()` 复活路径
**不关 TCP 监听器**（`lan.rs:678-691`，对比 `stop()` 在 `:632` 关了），且**`start()` 每次都用默认目录
覆盖用户设的接收路径**（`:213`）——二者叠加使"自定义接收目录 + 任意一次自动复活"必然进入
"49154 无监听、文件接收永久失败" 的状态。

---

## A. 确定 bug

### A1 ★ 最严重：`ensure_running()` 复活时不关 TCP 监听器 → 文件接收永久失效

**位置**
- 复活路径：[`core/src/lan.rs:678-691`](../../core/src/lan.rs#L678-L691)（`ensure_running`）
- 对比正确的关闭处：[`core/src/lan.rs:632-635`](../../core/src/lan.rs#L632-L635)（`stop()` 里 `tcp_listener.take()`）
- 新线程的 bind：[`core/src/lan.rs:575-583`](../../core/src/lan.rs#L575-L583)
- accept 循环：[`core/src/lan.rs:592-594`](../../core/src/lan.rs#L592-L594)

**触发条件**
1. 接收线程因任何原因停滞 >3s（panic 后恒停、休眠唤醒墙钟跳变、或一次超长 GC/断点）；
2. 前端 12s 轮询（`LanUsers.vue:596`）或 10s 重试（`commands_lan.rs:126`）触发 `ensure_running()`；
3. `receive_thread_alive()` 返回 false → 走复活分支。

**后果**
复活分支只 `stop_flag = true` → `sleep(200ms)` → `stop_flag = false`，**从未 `take()` 过 `tcp_listener`**
（`stop()` 在 `:632-635` 做了 `take()`+`set_nonblocking`+`drop`，复活路径**没有**复用这套收尾）。
旧 accept 线程此时阻塞在 `listener.incoming()` 里（`lan.rs:592`），而 `stop_flag` 已被复位为 `false`，
它既不会 `break` 也不会释放监听器。随后 `start()` 起的新 TCP 线程执行
`TcpListener::bind("0.0.0.0:49154")` **必然失败**，只打一行 `add_log_static(..., "error", ...)` 就 `return`
（`lan.rs:577-583`）——**新线程直接死掉，且不设置任何可被 `receive_thread_alive()` 观测的标志**。
净效果：UDP 消息收发恢复正常（用户看到"在线、能聊天"），但 **49154 无任何有效的接收侧状态，
文件传输永久失败**，且 `is_running` 仍为 `true`，前端状态显示"运行中"。

实测佐证（`/tmp`，rustc 复刻完整链路：accept 线程阻塞在 `incoming()` → 只拨 `stop_flag` → 新线程 bind）：
**`Address already in use (os error 48)`**，确认 A1 成立。
附带核实：`stop()` 里 `take()` 出的是 `try_clone()` 的副本，而 `dup` 共享同一 socket，
因此 `drop` 副本**确实**能释放端口（已实测：clone 存活时重 bind 失败，drop 原 listener 后才成功）——
即 `stop()` 的修法有效，缺的只是 `ensure_running()` 没照做。

**建议修法**
复活分支必须复用 `stop()` 的收尾动作，而不是自己拼一个更弱的版本：

```rust
// ensure_running 里，sleep 之前
self.stop_flag.store(true, Ordering::SeqCst);
if let Some(l) = self.tcp_listener.lock().unwrap().take() {
    let _ = l.set_nonblocking(true);
    drop(l);                       // ★ 关键：释放 49154
}
std::thread::sleep(Duration::from_millis(200));
self.stop_flag.store(false, Ordering::SeqCst);
// 并把 bind 失败从"只打日志"升级为返回 Err + is_running=false，
// 让 receive_thread_alive()/前端能看见失败，而不是伪装成运行中。
```
更彻底的做法：把 `stop()` 的清理抽成 `fn shutdown_internals(&self)`，`stop()` 与 `ensure_running()`
都调用它，从根上消除"两份清理逻辑必然漂移"。

---

### A2 ★ `start()` 每次都覆盖用户设置的接收目录

**位置** [`core/src/lan.rs:211-217`](../../core/src/lan.rs#L211-L217)

```rust
// Setup receive path
let receive_path = crate::logic::data_dir::received_files_dir()   // ← 无条件默认值
    .to_string_lossy().to_string();
*self.receive_path.lock().unwrap() = receive_path.clone();        // ← 覆盖（:215）
```

**触发条件** 用户在 `LanUsers.vue:748-760` 用原生目录选择器设过接收目录
（`lanSetReceivePath` → 写入 `self.receive_path`）之后，**任何一次** `stop()`+`start()`
或 A1 描述的 `ensure_running()` 复活。

**后果** 用户自定义路径（如 `/Volumes/外置盘/接收`）被静默丢弃，回落到 `~/.supertool/.../received_files`。
用户下次收文件时"文件跑到系统盘去了"，界面上接收目录设置项**仍显示旧的自定义值**（它读的是内存
`receive_path`，只在被覆盖后才变），表现为设置无效但无任何报错。
注意这与本轮新增的 `is_under_allowed_root` 对 `/Volumes/` 的放行直接冲突：**放的行走不到**。

**回归性质** 该行为**修复前就存在**（`git show e899bc67:core/src/lan.rs:181-186` 同样无条件覆盖），
不是四轮修复引入；但四轮修复新增了"复活重启"路径与"外接卷放行"，把这个老缺陷的触发频率和
危害同时放大了（老版本只有手动 stop/start 才会丢路径）。**归为"修复放大的存量缺陷"**。

**建议修法** 改为"仅首次启动时初始化，之后保留用户值"：

```rust
let receive_path = {
    let mut cur = self.receive_path.lock().unwrap();
    if cur.trim().is_empty() {
        *cur = crate::logic::data_dir::received_files_dir().to_string_lossy().to_string();
    }
    cur.clone()
};
```
（`receive_path` 初值需改为空串而非默认目录，见 `:186` 附近构造处。）

---

### A3 A1 的第二后果：TCP 接收线程是"一次性"的，死了没有任何复活机制

**位置** [`core/src/lan.rs:572-588`](../../core/src/lan.rs#L572-L588)（新线程自 spawn 起）
对照 [`core/src/lan.rs:655-672`](../../core/src/lan.rs#L655-L672)（`receive_thread_alive` 只看 UDP tick）

**触发条件** 任意一次 `bind` 失败（A1 的情形、或端口被别的进程占）。

**后果** `receive_thread_alive()` 的唯一信号源是 `recv_tick_ts`，它由 **UDP 线程**刷新
（`lan.rs:417-418`）。TCP 线程无论死活都不影响该信号 → 一旦 TCP 线程因 bind 失败退出，
`ensure_running()` 会**一直认为一切正常**，永远不再尝试重开 TCP。
这是"能发能收消息、但文件永远传不进来"的第二个独立成因（与 A1 同表象、不同根因）。

**建议修法** TCP 与 UDP 各自维护心跳与存活判定；`start()` 里 bind 失败应向上返回 `Err`
（`start()` 本来就返回 `Result`），并置 `is_running=false`，让前端能看到并重试。

---

### A4 ★ 180s 空闲超时在"对端卡住"时是死代码（阻塞读没有超时）

**位置** 超时检查在 [`core/src/lan.rs:1596-1600`](../../core/src/lan.rs#L1596-L1600)，读取在
[`core/src/lan.rs:1602`](../../core/src/lan.rs#L1602)。全文件**无任何 `set_read_timeout`**
（已 grep 确认 0 处）。

**触发条件** 对端发出 `FILE` 头之后停止发送但**不关闭连接**（网络半开、对端进程挂起、
中间设备丢包静默）。

**后果** 超时判断发生在**阻塞的 `reader.read()` 之前**，而 `read` 在该情形下**永远不返回**，
循环体再也不会回到 `:1596`。于是：
- 180s 超时**永远不会触发**，"已中止"日志永远不会出现；
- 该 TCP 连接、其线程、以及已创建的目标文件句柄**永久泄漏**；
- 每个卡住的传输泄露一套，无上限。

实测佐证（`/tmp` python3）：对端不关闭 socket 且不再发数据时，`recv` 永不返回（`timeout 15` 强杀），
即"检查在循环顶部"这一写法对半开连接完全无效。

**建议修法** 建连后立刻设读超时，并把 `WouldBlock`/`TimedOut` 当作"本轮无数据"处理：

```rust
stream.set_read_timeout(Some(Duration::from_secs(5)))?;
// 循环内：
match reader.read(&mut buf) {
    Ok(0) => break,
    Ok(n) => { /* 正常，刷新 stalled */ }
    Err(e) if matches!(e.kind(), WouldBlock | TimedOut) => { /* 继续循环，让 180s 判定生效 */ }
    Err(_) => break,
}
```

---

### A5 `file_size` 解析失败 → 截断、进度、完成判定同时失效

**位置** [`core/src/lan.rs:1502`](../../core/src/lan.rs#L1502)
```rust
let file_size: u64 = parts[2].parse().unwrap_or(0);
```
连带：[`clamp_chunk_to_remaining` `:3166-3170`](../../core/src/lan.rs#L3166-L3170)（`size==0` 返回"不限量"）、
[`:1588`](../../core/src/lan.rs#L1588)（`file_size > 0` 才 break）、
[`is_complete` `:1701`](../../core/src/lan.rs#L1701)（`file_size == 0` 直接判完成）。

**触发条件** 对端发来畸形/旧版本头（如 `FILE name abc id`，size 非数字），或 size 字段缺失。

**后果** `file_size = 0` 一条链上三处全跳过：
1. 不再按声明大小截断 → 对端可持续写入，**写满磁盘**（这正是本轮截断想防的攻击）；
2. 不显示任何进度；
3. 循环因 `Ok(0)`（对端正常关闭）退出后，`is_complete = true`（因为 `file_size == 0`），
   **标记 "completed"、progress=100**——把"大小未知"呈现为"传输成功"。

即：畸形输入把"防磁盘写满"与"防假完成"两道新护栏同时旁路。

**建议修法** 不要 `unwrap_or(0)`：size 非法或为 0 时应**拒绝该传输**（`add_log_static("error")` + 断开），
或在协议层要求 size 必须为正整数。若确需保留"未知大小"通道，应**另设标志位**，
让它走独立的"不判完成"路径，而不是与 `file_size == 0` 这个"非法值"共用同一语义。

---

### A6 `ChatWindow.vue` `loadMore` 失败后 `loadingMore` 永久为 `true`

**位置** [`src/views/im/ChatWindow.vue:211-232`](../../src/views/im/ChatWindow.vue#L211-L232)
```js
async function loadMore() {
  if (loadingMore.value || noMore.value || !props.peer || !beforeId.value) return  // :212
  loadingMore.value = true                                                          // :213
  try { res = await api.imGetMessages(...) }
  catch (e) { loadError.value = ...; return }   // :218-221 ← 没有 loadingMore = false
  ...
  loadingMore.value = false                     // :232 只有成功才执行
}
```

**触发条件** `loadMore()` 期间 `imGetMessages` 抛错（后端不可达 / 服务未起）。
本轮新增的"失败必须 throw"（`tauri-api.ts:1519-1523`）恰好**让这条 dead 分支变成常态可达**。

**后果** `loadingMore` 永远 `true` → `:212` 的守卫永久短路 → **上滑加载历史彻底失效**，
且模板 `v-else-if="messages.length === 0 && !loadingMore"`（`:47`）也被卡住，
空列表时空态提示不显示，用户只看到转圈。**用户怀疑的"永久无法加载更多"确认为真**。
调用方无重试入口（`loadError` 的横幅只覆盖 `messages.length===0` 的情形）。

**建议修法** 用 `finally` 兜底（与同文件 `loadMessages` 的写法保持一致）：
```js
try { ... } catch (e) { loadError.value = ...; return } finally { loadingMore.value = false }
```
注意 `return` 在 `catch` 里指向 try 之后，`finally` 仍会执行——语义正确。

---

### A7 `ChatWindow.vue` 重试按钮对 `null` 的 `peer` 取 `.id` —— 可复现

**位置** 模板 [`src/views/im/ChatWindow.vue:43`](../../src/views/im/ChatWindow.vue#L43)
`@click="loadMessages(peer.id)"`；`peer` 由 [`ImView.vue:64`](../../src/views/im/ImView.vue#L64)
以 `:peer="activeConversation"` 传入，初值 `null`（`ImView.vue:123`）。
`ChatWindow` **无任何 `v-if` 守卫**（`ImView.vue:62-64` 只有 class 切换，组件始终渲染）。

**触发条件（全部为常规操作，无需异常环境）**
1. 任一 `loadMessages()` 失败 → `loadError` 被赋值、`messages` 已被清空（`ChatWindow.vue:181`）；
2. 用户点"返回"（移动端 `:69` `@back="activeConversation = null"`）或切到无会话态；
3. `watch(() => props.peer?.id)` 走 `else` 分支（`:450`），它只清 `messages`/`beforeId`/`noMore`，
   **不清 `loadError`**；
4. 此时 `loadError !== '' && messages.length === 0` → 错误模板（`:38`）仍然成立并渲染出"重试"按钮；
5. 用户点"重试" → `peer` 为 `null` → **`TypeError: Cannot read properties of null (reading 'id')`**。

**后果** 重试按钮完全失效（点了没反应，只在控制台报错）；且这是一个**永久陷阱**：
只要 `loadError` 不被清除，用户回到任何"无会话"状态都会看到这个点不动的重试按钮。
根因是"错误态"与"无会话态"两种语义共用同一模板，而 `loadError` 的清除点只写在
`loadMessages` 成功分支（`:193`），无会话分支漏清。

**为什么是确定 bug 而非可疑** 上述 5 步无一步依赖网络异常以外的假设，
且 `ImView.vue:62` 已确认组件无条件渲染，`watch` 的 `else` 分支已确认不清 `loadError`。

**建议修法** 两处都要改：
1. 模板加护栏并区分语义：`@click="peer && loadMessages(peer.id)"`，
   更好的是把错误模板也限制在 `peer` 存在时（`v-if="peer && loadError && messages.length === 0"`）；
2. `watch` 的 `else` 分支补 `loadError.value = ''`（无会话态不该保留上次会话的错误）。

## B. 可疑（需真机验证 / 依赖环境）

### B1 `receive_thread_alive()` 用墙钟判定 → 休眠唤醒后误判"线程已死"

**位置** [`core/src/lan.rs:658-672`](../../core/src/lan.rs#L658-L672)
```rust
let now = SystemTime::now().duration_since(UNIX_EPOCH)...;   // 墙钟
now.saturating_sub(last) <= 3
```

**触发条件** macOS 合盖休眠 / 系统时间被 NTP 大幅校正 / 用户手动改时间，且此时
`recv_tick_ts` 距"新 now"> 3s。

**后果** 线程其实**活得好好的**（UDP 每 100ms 就在刷 tick），却判定为死 → 走 A1 的复活分支 →
**亲手制造 A1 的 TCP 接收永久失效**。即一个本该无害的误判，经 A1 放大成功能性故障。
实测佐证（`/tmp`，rustc）：`alive(last=1000, now=1300)` → `false`，而线程完全正常。

**为什么只列"可疑"** 是否触发取决于休眠时长与 `recv_tick_ts` 的刷新时机；唤醒瞬间几百 ms 内
前端轮询恰好落在这个窗口的概率需要真机计时确认，我不敢断言必然复现。

**建议修法** 用单调时钟 `std::time::Instant` 存放 `recv_tick_instant`（`Mutex<Instant>` 或
原子化的单调秒），彻底避开墙钟跳变；`recv_tick`（计数）保留作辅助判据。

---

### B2 `catch_unwind` 隔离了 panic，但**不能**修复 Mutex 中毒 → 接收线程"假活"

**位置** catch_unwind 在 [`core/src/lan.rs:325`](../../core/src/lan.rs#L325)；`tick` 递增在其后
[`:417-418`](../../core/src/lan.rs#L417-L418)；循环体内有 `peers.lock().unwrap()`
[`:769`](../../core/src/lan.rs#L769) / [`:818`](../../core/src/lan.rs#L818) / [`:954`](../../core/src/lan.rs#L954) 等
**持锁可能 panic** 的路径。

**触发条件** 循环体在**持锁期间** panic（例如 `:818` 的 `peers_map.get(peer_id).unwrap()`
在 `is_new` 判定与该行之间被并发 `stop()` 清空 `peers` 时会 panic；`stop()` 会
`self.peers.lock().unwrap().clear()`）。

**后果** panic 被 `catch_unwind` 吃掉，`recv_tick` **照常递增**（它在 catch 之后，已实测确认），
所以 `receive_thread_alive()` 认为线程健康；但 `peers` 那个 `Mutex` 已**中毒**，此后每次
`peers.lock().unwrap()` 都 panic → 每个包都被 `catch_unwind` 吞掉 → **该包永不得到处理**。
表现为"进程活着、日志刷 panic、但所有入站消息/发现全部失效"，且**永不自我恢复**
（`ensure_running` 看到 tick 在涨，什么都不做）。

实测佐证（`/tmp`，rustc 复刻该结构）：第 1 轮持锁 panic 后，第 2、3 轮
`peers.lock().unwrap()` 均因 `PoisonError` panic，`is_poisoned() == true`，而 tick 一直递增。

**为什么只列"可疑"** 需要"持锁期间 panic"这一前提；`:818` 的 `unwrap()` 竞态窗口很窄。
但一旦命中，后果是永久性静默失效，值得按"确定 bug 的修法"预防。

**建议修法** 两件事：① 锁 poisoning 统一处理，改用 `lock().unwrap_or_else(|e| e.into_inner())`
（`add_log_static` 已在 `:1864` 用 `unwrap()`，同样问题）；② 消灭 `:818` 的
`get(peer_id).unwrap()`，改成 `let Some(peer_ref) = peers_map.get(peer_id) else { ... }`
（该行上文刚 `insert`，但并发 `stop()` 清空会打破假设）。

---

### B3 `update_file_transfer` 参数仍是 `i64`，与 `f64` 字段不对称

**位置** [`core/src/db/lan.rs:281-293`](../../core/src/db/lan.rs#L281-L293)（`progress: i64`）
对照 [`core/src/db/lan.rs:154`](../../core/src/db/lan.rs#L154)（`FileTransfer.progress: f64`）
与 [`core/src/lan.rs:84`](../../core/src/lan.rs#L84)（**内存版** `FileTransfer.progress: i64`）

**触发条件** 目前无——所有调用方都传整数（`lan.rs:1640` 传 `progress_pct: i64`、
`:1723`/`:2572` 传 `0`、`:1763` 传 `100`）。

**后果** 当前不失效，但有三个隐患：
1. 结构体 `f64` / 写入口 `i64` / 内存版 `i64` **三种类型并存**，正是"六条硬约束"第 1 条
   要根除的形态；下一个改这段的人若照结构体写 `f64`，会编译不过（好）；若照函数签名改结构体回 `i64`，
   **Real 列解码立刻炸**（坏，就是历史空白 bug 的复现路径）。
2. 写入永远只有整数，`f64` 的精度**从未被使用**——`f64` 改造的价值目前仅体现在"读兼容"。
3. 同名 `FileTransfer` 两个结构体（`lan.rs:84` vs `db/lan.rs:154`）字段类型不一致，
   跨层赋值靠逐字段手抄，是纯粹的漂移风险。

**建议修法** 统一 `update_file_transfer(progress: f64)`；把 `lan.rs:84` 内存版也改 `f64`；
更好的做法是让内存版直接复用 `db::lan::FileTransfer`（若有生命周期/依赖顾虑，
至少用 `#[derive(From)]` 或一个显式 `fn to_db(&self)` 收敛转换点）。

---

### B4 `db/lan.rs:62` 的重复 DDL 仍写 `INTEGER`

**位置** [`core/src/db/lan.rs:62`](../../core/src/db/lan.rs#L62) `progress INTEGER DEFAULT 0`
对照 [`core/src/db/lan.rs:47`](../../core/src/db/lan.rs#L47) 与
[`core/src/db/mod.rs:345`/`:360`](../../core/src/db/mod.rs#L360) 的 `REAL DEFAULT 0`

**触发条件** 当前不触发——`init_lan_tables` 的 `CREATE TABLE IF NOT EXISTS` 因 `db/mod.rs:1136`
先建表而永不生效（详见 [06-ddl-migration.md](./06-ddl-migration.md)）。

**后果** 纯潜伏：一旦 `db/mod.rs` 的表定义被改动或执行顺序被调整，新鲜库会建出 `INTEGER` 列，
而结构体是 `f64`（`FromSql for f64` 兼容 Integer，**这次不会炸**；但如果哪天把结构体改回 `i64`
就会重演历史空白 bug）。这属于"两份 DDL 不一致"留下的地雷，与本轮修复的目标直接相悖。

**建议修法** 把 `db/lan.rs` 里 4 张重复表的 DDL 整体删除（改为注释指向 `db/mod.rs`），
从根上消除两份定义漂移的可能。若因历史原因必须保留，至少同步改成 `REAL` 并加注释说明"不得生效"。

---

### B5 `imInvoke` 无缓存时每次调用都重探 5 个端口（失败路径）

**位置** [`src/utils/tauri-api.ts:157-176`](../../src/utils/tauri-api.ts#L157-L176)

**触发条件** 内置服务确实不可用（或 5 个候选端口全不通）时，`resolveImBase()` 失败
**不写缓存**（`:63` 只在成功时赋值），于是下一次 `imInvoke` 再次全量探测。

**后果** 单次 `imInvoke` 最坏耗时 = 5 端口 × 800ms 超时 + 600ms 退避重试 ≈ **4.6s 以上**；
若多个组件并发发起（`imGetConversations` + `imGetOnlineUsers` + `imHasIdentity`），
前端表现为长时间无响应、请求堆积。**不会无限递归**（`resolveImBase` 缓存命中即返回，
已在 `:56-72` 核实），但失败态没有负缓存 = 每次都要重新付出全量探测代价。

**建议修法** 失败也写一个短 TTL 的负缓存（如 3s），避免并发风暴；或把
`resolveImBase()` 的 in-flight promise 共享（同一时刻只探测一次）。

---

### B6 `imGetUsers` 仍返回 `[]`，与已改 `throw` 的兄弟方法语义不一致

**位置** [`src/utils/tauri-api.ts:1507-1511`](../../src/utils/tauri-api.ts#L1507-L1511)
对照 `imGetConversations:1512-1519`、`imGetMessages`、`imGetOnlineUsers`（均 `throw`）

**触发条件** `imInvoke` 返回 `success:false`（服务不可达）。

**后果** 同一"读取失败"在四个方法里有两种语义：三个抛错、一个静默返回空数组。
调用方若依赖"空数组 = 没数据"，`imGetUsers` 的失败会被当作"没有用户"，界面显示空列表
而不报错——正是"六条硬约束"第 5/12 条明确禁止的形态。属于本轮修复**只改了三个、漏了第四个**。

**建议修法** `imGetUsers` 同样 `throw new Error(res.error || '读取用户列表失败')`，
并检查所有调用方是否有 `try/catch`（`grep imGetUsers` 确认调用点）。

---

## C. 已核实无问题

以下 8 项是提问中明确怀疑、我逐条实测/读码后**确认当前无缺陷**的，如实记录以免后续重复排查。

| # | 怀疑点 | 核实结论 | 依据 |
|---|--------|---------|------|
| C1 | `progress` 改 `f64` 后旧 INTEGER 库能否读 | **兼容，无需迁移** | rusqlite `FromSql for f64` 同时接受 `Integer`/`Real`（而 `i64` 遇 `Real` 报 `InvalidType`）→ `f64` 是超集，老库新库都对 |
| C2 | 前端 `progress` 需不需要取整 | **当前不需要** | 所有写入端都产出整数（`as i64` / 字面量 `0`/`100`），`ChatMessage.vue:45` 直接打印 `{{ progress }}%` 不会出现小数。**但**若按 B3 放开 `f64` 写小数，前端必须同步取整 |
| C3 | `Path::starts_with` 前缀绕过（`/Users/foo` vs `/Users/foobar`） | **不存在** | `starts_with` 是**按路径分量**比较，非字符串前缀；实测 `/Users/foobar/x`.starts_with(`/Users/foo`) == `false` |
| C4 | `validate_local_dir_path` 向上找祖先会否死循环 | **不会** | `while !probe.exists()` 到 `/` 时 `parent()` 返回 `None`，`_ =>` 分支 `return Err` 终止（`lan.rs:3293-3300`） |
| C5 | `catch_unwind` 后 `recv_tick` 会不会被跳过（误判线程死） | **不会** | `recv_tick.fetch_add` 与 `recv_tick_ts.store` 都在 `if tick.is_err()` **之后**（`lan.rs:417-418`），panic 后照常执行 |
| C6 | `receive_thread_alive()` 是否持锁阻塞 600ms | **已修好** | 已在 `001ba979` 改为纯原子读、**零 sleep**（对比 `stop()` 的 150ms）；我最初基于旧基线判定的"锁内 sleep"已失效 |
| C7 | 单实例插件会影响 `stool` CLI 吗 | **不影响** | `stool` 是**独立 crate/二进制**（`cli/Cargo.toml`），根本不走 `tauri/src/main.rs`；`main.rs:161-300` 的四个 `wg-*` 模式也在 `tauri::Builder` **之前**返回，同样绕过插件 |
| C8 | `imInvoke` → `resolveImBase()` 会不会无限递归 | **不会** | `resolveImBase` 成功即写 `imBaseResolved`（`tauri-api.ts:63`），后续调用直接命中缓存返回 |

### 补充核实（提问未列，但属"修复自身引入"的边界）

| # | 项 | 结论 |
|---|-----|------|
| C9 | `stop()` 是否释放 49154 | **是**（`lan.rs:632-635` 已 `tcp_listener.take()` + `set_nonblocking(true)` + `drop`），A1 的问题**只存在于 `ensure_running()` 复活路径** |
| C10 | 单实例插件注册顺序 | **正确**：`main.rs:310` 是 `.plugin()` 链首个，且 Tauri 2.12 的 `initialize_plugins`（`app.rs:2607`）确实早于 `setup()` 里的窗口创建（`app.rs:2691-2693`），`tauri/tests/single_instance_guard.rs` 三项测试均可锁定 |
| C11 | 第二轮 `handle_tcp_connection` 来源校验 | **有效**：`lan.rs:1375` 只放行回环或 `peers` 表中 IP 匹配者，其余直接断开 |
| C12 | `sanitize_file_name` 拒绝 `../` 与绝对路径 | **有效**：拒绝空/`.`/`..`/分隔符/盘符/控制字符（`lan.rs:3100`），且刻意不用 `file_name()` 兜底（避免把越权意图静默降级） |
| C13 | Windows 是否可编译 | **仍不可**（与四轮修复无关的存量问题）：`logic/mod.rs:18` 的 `pub mod wireguard;` **未按 unix 门控**，而其 `wireguard.rs:3` 无条件 `use std::os::unix::io::{AsRawFd,...}`；另 `wireguard_tunnel_stub.rs` **缺 `pub async fn run_tunnel`**（真模块在 `wireguard_tunnel.rs:649`，被 `tauri/src/main.rs:178`、`cli/src/main.rs:226` **无条件**调用）→ 非 Unix 构建必然缺符号。CLAUDE.md 中"Windows 可编译"的说法不成立 |

---

## D. 修复优先级建议

| 优先级 | 项 | 理由 |
|--------|-----|------|
| P0 | **A1** `ensure_running` 不关 TCP 监听器 | 一次自动复活即导致文件接收永久失效，且界面显示"运行中"，是纯静默故障 |
| P0 | **A2** `start()` 覆盖接收路径 | 用户设置失效且无报错；与 A1 叠加后"自定义目录 + 复活"必坏 |
| P1 | **A4** 阻塞读使 180s 超时失效 | 半开连接永久泄漏线程+fd+半截文件，可被外部触发 |
| P1 | **A5** `file_size` 解析失败旁路护栏 | 畸形头可写满磁盘 / 谎报成功，是本轮护栏的正面绕过 |
| P1 | **A7** 重试按钮对 `null` 取 `.id` | 常规操作即可复现，按钮失效且永久陷阱；两行改动 |
| P1 | **A6** `loadMore` 卡死 | 用户可直接感知（上滑不加载、转圈不停），修复成本极低（`finally`） |
| P2 | **A3** TCP 线程无存活判定 | 与 A1 同表象，但需先修 A1 才有意义（可一并做） |
| P2 | **B1** 墙钟判定 | 休眠唤醒场景，会触发 A1；改单调时钟即可 |
| P2 | **B2** Mutex 中毒 | 命中概率低但后果永久；改 `into_inner()` + 去 `unwrap()` 成本低 |
| P3 | **B3/B4** 类型与 DDL 不对称 | 不改不会炸，但正是历史空白 bug 的温床 |
| P3 | **B5/B6** 前端一致性 | 体验/健壮性问题 |

---

## E. 复现与验证方法（供后续回归）

```bash
# 1) 全部 lan 单测（b6dc4c22 上 37 项全绿 —— 说明 A1~A7 均不在测试覆盖内）
cargo test -p supertool-core --lib lan::   # 当前 b6dc4c22: 37 passed

# 2) A1 的关键实验：accept 线程阻塞在 incoming() → 只拨 stop_flag（不 take listener）
#    → 新线程 bind 报 Address already in use (os error 48)
#    （已用 rustc 复刻完整链路实测通过，无需项目依赖）

# 3) A4 的关键实验：对端不发数据也不关连接时阻塞 recv 永不返回
#    → timeout 15 强杀

# 4) A5 手工构造：向 49154 发 "FILE a b c\n" 后持续发数据
#    → 观察是否无进度、无截断、最终标记 completed
```

**注意**：以上实验全部在 `/tmp` 隔离目录，`TcpListener`/`UdpSocket` 用临时端口，
**不接触 `~/.supertool`，也不占用真实的 49152/49154**，不影响用户正在运行的实例。

---

*审计方法：读码 + `cargo check/test` + `/tmp` 隔离复现。未修改任何源码，仅新增本文件。*
