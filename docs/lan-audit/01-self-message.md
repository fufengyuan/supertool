# 01 · 「自己发的消息在自己的界面里看不到」专项审查报告

> 审查范围（发送 → 落库 → 读取 → 渲染全链路）：
> `src/views/lan/ChatInput.vue`、`src/views/lan/ChatPanel.vue`、`src/views/lan/ChatMessage.vue`、
> `src/views/lan/chatMerge.ts`、`src/stores/lanStore.ts`、`src/utils/tauri-api.ts`、
> `tauri/src/commands/lan.rs`、`tauri/src/main.rs`、`core/src/commands_lan.rs`、
> `core/src/lan.rs`、`core/src/db/lan.rs`、`core/src/db/mod.rs`。
>
> 审查方式：**只读**。所有可执行验证都在 `/tmp` 下的隔离库副本上完成，
> **未向 `~/.supertool/supertool.db` 写入任何数据**（对该真实库只做
> `?immutable=1&mode=ro` 的只读 `PRAGMA`/`COUNT`）。
>
> 基线说明：本报告的缺陷定位以 **`e899bc67`**（修复前）为基线取证，因为它才是用户报障时的代码状态。
> 审查进行期间，仓库已经把主根因修复并提交为 **`6111cf5a`**；第 4 节逐条核对了「已修 / 未修」，
> 第 5 节给出修复后的实测验证结果。

---

## 0. 结论速览

用户描述的现象是三条事实的组合：

1. 同事发消息 → **我能收到**（UDP/TCP 投递成功）
2. 同事**自己的对话框完全空白**（自己发的、收到的都看不见）
3. 同事的系统权限全部已授予

这三条指向的**不是发送链路，而是读取链路**：消息发出去了、也落库了，但**读回来时整行解码失败**，
错误在每一层都被「静默兜底」吃掉，最后前端拿到一个空数组，渲染成空白对话框。

**唯一能同时解释三条现象的主根因**：
`chat_messages.progress` 列在**新装库**里由 `core/src/db/mod.rs:345` 建成 `REAL`，
而 Rust 侧 `ChatMessage.progress` 是 `i64`（`core/src/db/lan.rs:129`，基线 `e899bc67`），
`row.get("progress")?` 遇到 Real 存储类**直接返回 Err**（rusqlite 不做隐式转换），
于是**整行**解码失败 → `get_messages_between` 返回 `Err` → 命令层回 `{success:false}` →
前端 `return []`（`src/utils/tauri-api.ts:1293`）→ 对话框空白。

「为什么只有同事那台坏」也有确定答案：`CREATE TABLE IF NOT EXISTS` **不会修改已存在表的列类型**。
老用户（含本机）的库是历史版本建的 `progress INTEGER`，`i64` 读得动，一切正常；
新装用户的库走 `mod.rs` 的 DDL 拿到 `REAL`，必坏。

### 问答：除 `progress` 类型外，这条链路上是否还有其他独立缺陷？

**有，但没有一个能单独造成「对话框空白」**。它们分别是（详见第 3 节）：

| # | 缺陷 | 位置 | 能否单独造成空白 |
|---|---|---|---|
| S-1 | 落库错误被 `let _ =` 吞掉，写失败时用户与日志都无感 | `core/src/lan.rs:1728`（基线 `1664`） | 否（叠加放大器） |
| S-2 | 命令层「读取失败」与「无消息」在前端不可区分，一律 `return []` | `src/utils/tauri-api.ts:1288-1294` | 否（是主根因的**放大器**，也是排查困难的直接原因） |
| S-3 | `to_value(...).unwrap_or_default()` 把序列化失败静默变成 `{}` | `core/src/commands_lan.rs:703, 843, 855, 880, 890` | 否（放大器） |
| S-4 | 发送侧不写 `message_history`，只写 SQLite；内存历史与库两套来源 | `core/src/lan.rs:1678-1745`（不 push）、`841`（仅接收侧 push） | 否（若主根因存在，会让"完全看不到"更彻底） |
| S-5 | `myUserInfo.id` 为空时把 `""` 当查询参数，且气泡左右判定依赖它 | `src/views/lan/ChatPanel.vue:133, 179` + `ChatMessage.vue:6` | 否（见 3.5，实际不可达） |
| S-6 | 分页「取最新 N 条」却用 `skip(offset).take(limit)` 取最旧 N 条，且据此断言"没有更多" | `core/src/commands_lan.rs:839-844` + `ChatPanel.vue:185` | 否（数据量大时首屏只剩最老消息） |

**明确排除的假设**（每条都给理由，见第 6 节）：conversationId 构造不一致、发送侧无本地回显、
前端 key/去重把己方消息过滤掉、`ChatInput.vue` 未触发发送、权限不足。

---

## 1. 主根因（D-1）：新装库 `chat_messages.progress` 亲和性为 REAL，读取侧按 i64 解码

### 1.1 两套 DDL 并存，谁先生效谁定义 schema

`init_db` 的主 `execute_batch` 在 `core/src/db/mod.rs:104` 开始，其中 **`:333-348`** 建 `chat_messages`：

```sql
-- core/src/db/mod.rs:333-348
CREATE TABLE IF NOT EXISTS chat_messages (
    id TEXT PRIMARY KEY,
    ...
    status TEXT NOT NULL DEFAULT 'pending',
    progress REAL DEFAULT 0,          -- ← :345  亲和性 REAL
    createdAt TEXT NOT NULL,
    read INTEGER NOT NULL DEFAULT 0
);
```

`lan::init_lan_tables` 在 **`core/src/db/mod.rs:1136`** 才被调用，是**之后**的事。
它自己也有一份 `chat_messages` DDL，声明的是 `progress INTEGER DEFAULT 0`（基线 `core/src/db/lan.rs:47`）：

```rust
// core/src/db/lan.rs:6  init_lan_tables → :35-50（基线）
CREATE TABLE IF NOT EXISTS chat_messages (
    ...
    status TEXT DEFAULT 'sent',
    progress INTEGER DEFAULT 0,      -- ← :47  永远不会生效
    ...
);
```

因为 `CREATE TABLE IF NOT EXISTS` 是 no-op，**新装库拿到的一定是 `mod.rs` 的 `REAL`**；
而老库里的表是历史版本建的 `INTEGER`，两条 DDL 都不会去改它。

实测（隔离 HOME，走应用真实建库入口）：

```
# 新装库（HOME=/tmp/lanaudit，stool todo list 触发建库）
$ sqlite3 "file:/tmp/lanaudit/.supertool/supertool.db?immutable=1&mode=ro" \
    "SELECT name, type FROM pragma_table_info('chat_messages');"
...
status|TEXT
progress|REAL              ← 新装 = REAL
createdAt|TEXT
read|INTEGER

# 本机真实库（老库）
$ sqlite3 "file:$HOME/.supertool/supertool.db?immutable=1&mode=ro" \
    "SELECT type FROM pragma_table_info('chat_messages') WHERE name='progress';
     SELECT count(*), typeof(progress) FROM chat_messages GROUP BY 2;"
INTEGER                    ← 老库 = INTEGER
247|integer                ← 247 行全部是 integer 存储类
```

### 1.2 rusqlite 不做隐式转换，`i64` 读 Real 直接报错

`rusqlite 0.32` 的 `FromSql for i64` 只接受 `ValueRef::Integer`，
遇到 `ValueRef::Real` 返回 `InvalidColumnType`，**既不截断也不报 0**。
读取侧 `ChatMessage.progress` 是 `i64`（基线 `core/src/db/lan.rs:129`），
六个读函数全部 `progress: row.get("progress")?`：

| 行号（基线 `e899bc67`） | 所属函数 |
|---|---|
| `core/src/db/lan.rs:229` | `get_all_chat_messages`（:214） |
| `:259` | `get_all_file_transfers`（:246） |
| `:320` | `get_messages_between`（:294） |
| `:357` | `get_messages_with_file_transfers`（:330） |
| `:440` | `get_chat_messages_for_user`（:415） |
| `:473` | `get_file_transfers_for_user`（:450） |

注意这些 `?` 是**在 `query_map` 的闭包内**：一行里任何一个字段解码失败，
`query_map` 产出的 `Result` 就是 `Err`，`rows.collect()` 直接把整个 `Vec` 变成 `Err`。
**不是跳过这一列，而是整行、整批全部读不出来。**

### 1.3 端到端实测复现（用应用自己建出来的库）

用 `supertool-core` 的真实 `Database::new` 建库，再完全照抄基线 `insert_chat_message`
与 `get_messages_between` 的 SQL/类型（`/tmp/lanproof/src/bin/head_read_path.rs`）：

```
[1] 新装库 chat_messages.progress 列声明类型 = REAL
[2] insert_chat_message 等价 INSERT = OK（写库成功）
[3] 落库后 typeof(progress) = real（行数 1）—— 数据确实在库里
[4] HEAD 行解码 = ERR：Invalid column type Real at index: 11, name: progress
    → get_messages_between 返回 Err → 命令回 {success:false} → 前端拿到 [] → 对话框空白
```

这四行正好逐条对上用户的三条现象：

- `[2]` 写入成功 ⇒ 数据真的进了库
- `[1][3]` 列是 REAL、值是 real ⇒ 只有新装库如此
- `[4]` 读整行失败 ⇒ 界面空白
- 而 UDP 投递与 DB 读取是两条完全独立的路径 ⇒ **对端照常收到**

### 1.4 影响面：文本与文件两条链一起坏

`file_transfers` 同样在 `core/src/db/mod.rs:360` 用了 `progress REAL DEFAULT 0`，
而 `FileTransfer.progress` 也是 `i64`（基线 `core/src/db/lan.rs:149`）。
所以**文件传输记录同样读不出来**——新装机器上文件消息也是空白。
实测新装库 `file_transfers.progress` 列类型 = `REAL`。

---

## 2. 证据链：为什么「对端能收到，自己界面全空」

```
用户点发送
  │
  ├─ ChatPanel.sendMessage()                 src/views/lan/ChatPanel.vue:429
  │    └─ lanSendMessage(peerId, content)    src/utils/tauri-api.ts:1295
  │         └─ invoke('lan_send_message')    tauri/src/commands/lan.rs
  │              └─ core: lan_send_message   core/src/commands_lan.rs:569
  │                   └─ LanService::send_message   core/src/lan.rs:1614(基线)
  │         ┌────────────────────────────┴───────────────────────────┐
  │         │ A. 先落库（为"自己回头看得到"）                        │ B. 再走 UDP/TCP 投递
  │         │    insert_chat_message                                 │    udp.send_to(...)
  │         │    core/src/lan.rs:1663-1665（基线）                    │    core/src/lan.rs:1696(基线)
  │         │    ✅ **成功**（列亲和性只影响读，不影响写）             │    ✅ **成功**
  │         │    返回 Ok(())                                          │    返回 Ok(msg_id)
  │         └────────────────────────────────────────────────────────┘
  │                                    │
  ▼                                    ▼
前端乐观气泡（用返回的 messageId）      对端 handle_udp_message 收到
ChatPanel.vue:469-483                  core/src/lan.rs:793 →
                                       落库(:822) + emit lan-message-received(:850)
  │                                    │
  │  ◀── 4s 兜底轮询 refreshLatestMessages (ChatPanel.vue:809)
  │      → lanGetMessagesBetween → core lan_get_messages_between
  │        (core/src/commands_lan.rs:684)
  │           → lan::get_messages_between (core/src/db/lan.rs:294)
  │              → progress: row.get("progress")?   ← ❌ Err(InvalidColumnType::Real)
  │           → 命令回 { success: false, error: "Invalid column type Real ..." }
  │      → tauri-api 里 `if (res.success && res.data) ... return []`
  │        (src/utils/tauri-api.ts:1290-1293)   ← 错误被降级成"没有消息"
  │      → 对话框里查不到任何历史
  ▼
新装机器：打开对话框 = 空白（自己的、对方的都没有）
```

三个「静默」环节让这条链路极难自证，这也是本报告把 S-1/S-2/S-3 列为独立缺陷的原因：

| 环节 | 静默点 | 用户/日志能看到什么 |
|---|---|---|
| 命令层 | `core/src/commands_lan.rs:707` 返回 `{success:false, error}` | 结构正确，但前端不看 |
| 前端 API 层 | `src/utils/tauri-api.ts:1290` `if (res.success && res.data)` 否则 `return []` | **完全看不到**，与"确实没有消息"不可区分 |
| UI 层 | `ChatPanel.vue:184` `const newMsgs = (history as any[]) || []` | 无 toast、无日志（catch 只包住异常路径，`return []` 根本不抛） |

---

## 3. 其他独立缺陷（都不能单独造成空白，但都真实存在）

### S-1 落库错误被 `let _ =` 吞掉（发送侧）

```rust
// core/src/lan.rs:1663-1665（基线 e899bc67）
if let Ok(conn) = self.db_conn.lock() {
    let _ = lan::insert_chat_message(&conn, &chat_msg);
}
```

写失败时既无日志也无返回值，`send_message` 继续走 UDP 并 `return Ok(msg_id)`。
后果：**"对方收到了、我这边库里没这条"** 这种最需要排查的状态，静默成立。

同一模式在基线里共 5 处：`core/src/lan.rs:822, 1069, 1147, 1258, 1664, 2033`。
注意 `1147`（任务分配消息）与 `1069`（文件起始）同样被吞。
修复后（`6111cf5a`）接收侧已改成 `if let Err(e) = ... { log::error! }`（`core/src/lan.rs:871-873`），
但**发送侧 `core/src/lan.rs:1728` 仍然是 `let _ =`**——同一类缺陷在发送路径上尚未收口。

### S-2 命令层「读取失败」与「无消息」在前端不可区分

```ts
// src/utils/tauri-api.ts:1288-1294
lanGetMessagesBetween: async (userId1, userId2, limit, offset): Promise<any[]> => {
  const res = await tauriInvoke<any>('lan_get_messages_between', { userId1, userId2, limit, offset })
  if (res.success && res.data) {
    return res.data as any[]
  }
  return []            // ← 后端 {success:false, error:"Invalid column type Real"} 在这里被抹平
},
```

调用方 `ChatPanel.vue:178` 因此永远拿不到错误，`catch (error)` 分支（`:203-205`）是死代码。
这是**主根因能潜伏数月而不被发现的直接原因**：任何 DB 读故障都表现成"这个会话没有消息"。

对比同文件里另一个方法就做了正确的透传——`lanSendMessage`（`:1310-1317`）
明确写了注释「双层信封：真正的成败在内层」，说明团队已经遇到过同类问题，只是没波及读取路径。

### S-3 序列化失败静默变成空对象

```rust
// core/src/commands_lan.rs:701-704
let data: Vec<serde_json::Value> = msgs
    .into_iter()
    .map(|m| serde_json::to_value(m).unwrap_or_default())   // ← 失败 → {}
    .collect();
```

`unwrap_or_default()` 对 `serde_json::Value` 产出 `Value::Null`（不是 `{}`），
前端收到的是 `[null, null, ...]`，渲染时 `item.message` 为 null。
同一模式共 5 处：`core/src/commands_lan.rs:703, 843, 855, 880, 890`
（分别覆盖 `lan_get_messages_between` / `lan_get_message_history` 两个分支 / 文件传输历史两个分支）。

### S-4 发送侧不写内存历史，两套「历史」来源

`LanService` 有两份历史：内存 `message_history`（`core/src/lan.rs:2337` `get_message_history`）
和 SQLite `chat_messages`。但：

- 接收侧**两处都写**：`core/src/lan.rs:841` push 内存 + `:871` 落库
- 发送侧**只写库**：`send_message`（`core/src/lan.rs:1678`）里没有任何 `msg_history` 调用

所以一旦走 `LAN 服务未启动`/`DB lock failed` 的 fallback 分支
（`core/src/commands_lan.rs:850` `lan.get_message_history(...)`），
**自己发的消息永远不会出现在结果里**——内存历史只有对方发来的。
这是"自己发的看不到"在 fallback 路径上的独立成因（主路径修好后仍存在）。

### S-5 `myUserInfo.id` 为空时被当作查询参数（已排除，附理由）

`ChatPanel.vue:133` 用 `getTauriAPI().getUserInfo()`（`src/utils/tauri-api.ts:3619`）
取用户信息，`:179` 直接把它当 `userId1` 传下去。若为 `""`：
`get_messages_between(conn, "", peer_id, ...)` 会查 `fromUserId='' AND toUserId=peer` 或反向，
**必然 0 行**，同时 `ChatMessage.vue:6` 的 `message.fromUserId === myUserId` 会把所有气泡判成对方侧。

但这条**不可达**：`tauri/src/main.rs:399-403` 在应用启动时就
`init_lan_service_with_db` + `auto_start_lan`，`lan_get_user_info`
（`core/src/commands_lan.rs:197-206`）读的是已初始化的 `LanService`，
返回 `lan_settings.my_user_id`（`core/src/commands_lan.rs:39-47`，本机实测
`user_e429048b8dcf4fabb82aa604994475ee`）。
只有 LAN 完全没初始化时才会走 `unwrap_or(defaults)` 的 `{id:""}`。
**已排除，不列为根因**；但 `MainLayout.vue:424` 的
`userInfo.id || \`user_${crypto.randomUUID().slice(0,8)}\`` 仍是隐患
（一旦走到该分支，会生成与库中 `my_user_id` 不同的 id，历史全部对不上）。

### S-6 分页方向与「没有更多」判据都反了

```rust
// core/src/commands_lan.rs:837-844
match lan::get_all_chat_messages(&conn) {      // 内部 ORDER BY createdAt DESC
    Ok(msgs) => {
        let page = msgs.into_iter().skip(offset).take(limit)   // ← 从最新开始 skip，取到的是较老的一批
```

`get_all_chat_messages` 是 `ORDER BY createdAt DESC`（`core/src/db/lan.rs:215`），
`skip(offset).take(limit)` 在 `offset=0` 时取的是**最新 50 条**（这个方向对），
但 `offset=50` 时取的是第 51-100 新的，配合前端 `ChatPanel.vue:185`
的 `if (newMsgs.length < PAGE_SIZE) noMoreMessages.value = true` 判定，
**一旦某一页不满就永久停止加载**——而真实场景是"更早的消息还有"。
更重要的是 `ChatPanel.vue:189` 把这一页 `reverse()` 后**前插**
（`:196` `messages.value = [...deduped, ...messages.value]`），
分页语义与排序假设不一致，消息多于一页时滚动加载的拼接顺序会错。

---

## 4. 修复状态核对（基线 `e899bc67` → 当前 `6111cf5a`）

审查期间仓库已提交 `6111cf5a fix(lan): 修复新装库对话框空白、中文消息杀死接收线程、离线误判`。
逐条核对：

| 项 | 状态 | 证据 |
|---|---|---|
| D-1 主根因：`progress` 改 `f64` | ✅ **已修** | `core/src/db/lan.rs:129, 154` 均为 `pub progress: f64`；`core/src/lan.rs` 内部副本 :81 仍是 `i64`（是**内存**结构体，不参与 DB 解码，无害）；DDL 统一 REAL：`core/src/db/mod.rs:345,360` + `core/src/db/lan.rs:47` |
| D-1 回归测试（整行解码） | ✅ **已加** | `core/src/db/lan.rs:615` `fresh_db_message_round_trip_uses_full_row_decode`，先断言列是 REAL，再走完整 `get_messages_between`。实测通过：`test result: ok. 1 passed` |
| S-1 接收侧吞错 | ✅ 已修 | `core/src/lan.rs:871-873` 改为 `log::error!` |
| S-1 发送侧吞错 | ❌ **仍存在** | `core/src/lan.rs:1728` `let _ = lan::insert_chat_message(&conn, &chat_msg);` |
| S-2 前端抹平错误 | ❌ **仍存在** | `src/utils/tauri-api.ts:1288-1294` |
| S-3 `unwrap_or_default()` | ❌ **仍存在** | `core/src/commands_lan.rs:703, 843, 855, 880, 890` |
| S-4 发送侧不写内存历史 | ❌ **仍存在** | `core/src/lan.rs:1678` 起的 `send_message` 无 `msg_history` 写入 |
| S-5 `myUserInfo.id` 为空 | 已排除（不可达） | `tauri/src/main.rs:399-403` 启动即初始化 |
| S-6 分页方向/停止判据 | ❌ **仍存在** | `core/src/commands_lan.rs:839-844` + `src/views/lan/ChatPanel.vue:185, 196` |
| 工具盲区：漂移脚本只看列名 | ❌ **仍存在** | `scripts/schema_drift_check.py:50`、`scripts/sql_schema_check.py:60` 都只取 `PRAGMA table_info` 的字段 **[1]（列名）**，不比对 `[2]（声明类型）` |

---

## 5. 验证方法（无需第二台机器，全部可复现）

### V1 静态：两条 DDL 的 `progress` 类型必须一致（10 秒自查）

```bash
cd /path/to/supertool
grep -n "progress REAL\|progress INTEGER" core/src/db/mod.rs core/src/db/lan.rs
grep -n "pub progress" core/src/db/lan.rs
```

判据：所有读路径用的结构体字段类型，必须能装下 DDL 声明的亲和性。
`REAL` 列可以用 `f64` 读，也可以用 `i64` 读吗？**不行**——见 V2。

### V2 动态：在隔离 HOME 里建新库，直接看列类型与实际存储类

```bash
rm -rf /tmp/lanaudit && mkdir -p /tmp/lanaudit
HOME=/tmp/lanaudit ./target/debug/stool todo list >/dev/null   # 触发应用真实建库

# 列声明的类型（亲和性）
sqlite3 "file:/tmp/lanaudit/.supertool/supertool.db?immutable=1&mode=ro" \
  "SELECT name, type FROM pragma_table_info('chat_messages') WHERE name='progress';"
# 修复前：progress|REAL   修复后应保持一致且读取侧匹配

# 实际落库的存储类（关键：亲和性会把整数转成 real）
sqlite3 "file:/tmp/lanaudit/.supertool/supertool.db?immutable=1&mode=ro" \
  "SELECT typeof(progress), count(*) FROM chat_messages GROUP BY 1;"
```

`REAL` 亲和性在**写入时**就把 `0i64` 转成 `real`（实测 `typeof=real`），
所以「写的时候是整数」不构成任何保护。

### V3 最小复现：两行 SQL 就能证明 rusqlite 不做隐式转换

```bash
sqlite3 /tmp/aff.db "CREATE TABLE t(p REAL); INSERT INTO t VALUES (CAST(0 AS INTEGER));
                     SELECT typeof(p), p FROM t;"
# 输出：real|0.0      ← 写入的整数被亲和性转成 real
```

配套 Rust（`/tmp/lanproof/src/bin/f64_ok.rs`，已实跑）：

```
INTEGER 列读 f64 => 0 / 55                        (OK)   ← 老库用 f64 读也安全
REAL   列 typeof=real 读 f64 => 0                 (OK)
REAL   列读 i64 => Err("Invalid column type Real at index: 0, name: p")
```

**这张表同时给出了修复方向的关键判据**：`f64` 对两种亲和性都成立，
`i64` 只在 `INTEGER` 亲和性下成立 ⇒ 统一用 `f64` 是**向后兼容**的。

### V4 端到端：真实建库 + 真实 INSERT + 真实整行解码

`/tmp/lanproof/src/bin/head_read_path.rs`（已实跑，输出见 1.3）。
要点：**必须用应用自己的 `Database::new` 建库**，在测试里另写 `CREATE TABLE`
会与真表脱节（CLAUDE.md 第 21 条）。修复后用同一脚本验证（`/tmp/lanproof2`）：

```
真实建库后 chat_messages.progress 列类型 = REAL
insert_chat_message => OK（写入成功，数据确实进库了）
表里实际行数 = 1
get_messages_between => OK, 1 条        ← 修复后：同一个库、同一条数据，能读出来了
```

### V5 回归测试（已落地）

```bash
cargo test -p supertool-core --lib fresh_db_message_round_trip -- --nocapture
# running 1 test
# test db::lan::file_transfer_schema_tests::fresh_db_message_round_trip_uses_full_row_decode ... ok
```

该测试的两个关键设计（值得作为同类缺陷的范式）：
1. **先断言前提**：`assert_eq!(affinity.to_uppercase(), "REAL", ...)`——
   若将来有人把 DDL 改成 `INTEGER`，测试会明确提示「需同步调整结构体类型」，而不是静默失效；
2. **必须走完整 `get_messages_between`**：历史测试只做 `SELECT localUserId`（单列），
   绕过了整行解码，这正是本缺陷能潜伏的原因（CLAUDE.md 第 18 条的变体：
   测试没覆盖真实故障面就等于没测）。

### V6 工具盲区验证：为什么现有脚本抓不到

```bash
python3 scripts/schema_drift_check.py
# 输出只列「列名缺失/多余」的表（本次报了 8 张），
# chat_messages / file_transfers **完全不在输出里** —— 因为列名一个不缺，只是类型不同。
```

`scripts/sql_schema_check.py:60` 与 `scripts/schema_drift_check.py:50` 都是
`{r[1] for r in conn.execute(f"PRAGMA table_info({t})")}`——**只取列名**。
`PRAGMA table_info` 的字段 `[2]` 才是声明类型。
这是本缺陷能在 6 个月前埋下、跨多个版本发布而无人发现的**结构性原因**。

---

## 6. 已排除的假设（附排除理由）

| 假设 | 结论 | 理由（证据） |
|---|---|---|
| 会话 id（conversationId）在发送/读取两侧构造不一致 | **已排除** | LAN 侧没有会话表，`get_messages_between` 直接按用户对查询且**双向对称**：`WHERE (fromUserId=?1 AND toUserId=?2) OR (fromUserId=?2 AND toUserId=?1)`（`core/src/db/lan.rs:301-306`）。发送时 `from=self.user_id, to=peer_id`（`core/src/lan.rs:1647-1662`），读取时 `(myUserInfo.id, peer.id)`（`ChatPanel.vue:178-183`），两侧同源 |
| 发送侧没有本地回显 / 没有本地落库 | **已排除** | 落库在 `core/src/lan.rs:1663-1665`（发送前先写库，注释即「Persist to chat_messages DB first regardless of send method」）；UI 乐观气泡在 `ChatPanel.vue:469-483`，且 `6111cf5a` 之前就已用后端回传的 `messageId` 作 id（`tauri-api.ts:1307-1315` 注释明确了这条历史修复） |
| 前端 key / 去重 / 合并把己方消息过滤掉了 | **已排除** | `ChatPanel.vue:310` key = `msg-${msg.id \|\| ...}`，不区分方向；`chatMerge.ts:41-43` 的弱键是 `fromUserId\|type\|content`，同样不含「必须是对方」的条件；`ChatMessage.vue:6` 只决定左右对齐，不决定是否渲染 |
| `ChatInput.vue` 未触发发送 | **已排除** | `ChatInput.vue` 是纯展示组件（`emit('send')`，144 行），发送逻辑全在 `ChatPanel.sendMessage()`（`:429`），且发送链路实测返回 `success:true` 且对端能收到 |
| 系统权限不足 | **已排除** | 用户已确认权限全给；且「对端能收到」本身就证明 UDP 收发正常（权限不足会连发现/心跳都失败） |
| 老库也有问题，只是没触发 | **已排除** | 本机真实库 `progress INTEGER` 亲和性 + 247 行全部 `typeof=integer`，`i64` 读得动，实测正常 |
| `progress` 只是"文件进度"、不影响文本消息 | **已排除** | `ChatMessage`（文本）与 `FileTransfer`（文件）**各自**都有 `progress` 列，文本消息同样读这一列（`core/src/db/lan.rs:325` 在 `get_messages_between` 内），所以**纯文本消息也读不出来** |

---

## 7. 严重性与修复方向（仅方向，不改代码）

### 严重性

**P0（致命，功能不可用）** —— D-1。受影响用户：**所有新装机器**，表现为局域网聊天与文件传输的历史**永久空白**，
且不报错、不崩溃、无日志，用户只会认为"这功能坏了"。老用户不受影响 ⇒ **灰度式的"部分人坏"，最容易误判成环境问题**。

**P1（高，故障不可观测）** —— S-1（发送侧）/ S-2 / S-3。
这三条不制造故障，但**把故障变成静默**：P0 之所以能潜伏数月，直接原因是它们。
其中 S-2 最应优先修——它是唯一能让用户/开发者当场看见"读失败了"的窗口。

**P2（中，功能降级）** —— S-4 / S-6。fallback 路径丢己方消息、分页方向错。

**P3（低，工程基建）** —— 漂移脚本类型盲区。不直接影响用户，但**决定了下一个同类缺陷会不会又是六个月**。

### 修复方向

**D-1（主根因）**
1. **结构体类型对齐 DDL 亲和性**：`ChatMessage.progress` / `FileTransfer.progress` 用 `f64`。
   已验证 `f64` 对 `INTEGER` 与 `REAL` 两种亲和性**都能读**（V3），因此这是**向后兼容**的改法；
   反过来把 DDL 改成 `INTEGER` 只能治新库，老库仍是 `INTEGER`（能读），但无法覆盖"用户库已是 REAL"的情况。
2. **让两处 DDL 只有一个真相源**：`init_lan_tables` 里的 `chat_messages`/`file_transfers`/`users`/`messages`
   与 `mod.rs` 完全重复，删掉其中一份（保留 `mod.rs`，因为它是先执行的），
   或在 `init_lan_tables` 头部加注释说明"这些表已由 mod.rs 建，此处仅为兼容旧库"。
   **重复 DDL 是这类缺陷的温床**——两份声明不一致时，没有任何机制会报警。
3. **已经升级过、库里是 `REAL` 的用户**：不需要数据迁移（`f64` 读得动），
   但建议加一次启动自检：`SELECT typeof(progress) FROM chat_messages LIMIT 1`，异常值打 `log::warn!`。
4. **验证必须覆盖整行解码**：回归测试已落地（`core/src/db/lan.rs:615`），保持"先断言列亲和性"的设计。

**S-1（吞错）**：发送侧 `core/src/lan.rs:1728` 与接收侧对齐，改成 `if let Err(e) = ... { log::error!(...) }`。
更进一步：落库失败时**不要**静默返回 `Ok(msg_id)`——至少让返回值带一个 `persisted: false` 标记，
让前端能提示"对方收到了，但本地历史可能缺失"。

**S-2（错误抹平）**：`lanGetMessagesBetween` 应区分三种结果：
`{ok:true, data:[...]}` / `{ok:true, data:[]}` / `{ok:false, error}`，
读失败时**抛异常**（或回 `{success:false}`），让 `ChatPanel.vue:203` 的 `catch` 分支真正生效并弹 toast。
参考同文件 `lanSendMessage`（`:1310-1317`）已经做对的透传模式。

**S-3（序列化）**：`serde_json::to_value(m).unwrap_or_default()` 改为
`serde_json::to_value(m).map_err(|e| e.to_string())?`——序列化失败说明结构体定义本身有问题，
必须暴露而不是变成 `null`。

**S-4（双历史源）**：`send_message` 落库成功后同步 push 一次 `message_history`；
或干脆让 `lan_get_message_history` 的 fallback 分支也读库（现在读内存，语义不一致）。

**S-6（分页）**：查询侧改为 `ORDER BY createdAt DESC LIMIT ?1 OFFSET ?2` 在 SQL 里分页
（当前是先全量取出再 `skip/take`，大表下也是性能问题）；
"没有更多"的判据改为「本页返回 0 条」而不是「不满一页」。

**P3（工具）**：把两个脚本的 `{r[1] for r in ...}` 改成 `{(r[1], r[2]) for r in ...}`
（列名 + 声明类型），比对时对类型做归一化（`INTEGER`/`INT`/`BIGINT` 同族，`REAL`/`FLOAT`/`DOUBLE` 同族）。
再加一条：**跨两份 DDL 的一致性检查**——同一个表名在 `mod.rs` 与 `db/*.rs` 里都出现时，
两份的 `(列名, 类型)` 集合必须完全相同，否则报警。本缺陷会被这条检查当场拦下。

### 建议补的回归测试

1. `fresh_db_message_round_trip_uses_full_row_decode`（已加）——整行解码 + 前提断言。
2. **DB 读失败必须能被前端感知**：`lan_get_messages_between` 在表被破坏/列类型错时
   返回 `success:false`，且 `lanGetMessagesBetween` 抛出而非 `return []`。
   （否则 S-2 修了但没人证明它修了——CLAUDE.md 第 18 条：断言必须能区分"被正确拦下"和"碰巧没数据"。）
3. **两份 DDL 一致**：断言 `mod.rs` 与 `db/lan.rs` 声明的 `(列名, 类型)` 集合相同。
4. **发送侧落库失败必须留痕**：mock 一个写失败（如只读库），断言 `log::error!` 被调用且返回值体现未落库。

---

## 8. 审查动作边界声明（如实披露）

- 对 `~/.supertool/supertool.db`（真实库，247 行）**只做过** `?immutable=1&mode=ro` 的
  `PRAGMA table_info` / `SELECT count(*) GROUP BY typeof(...)` 只读查询，**未写入任何数据**。
- 所有写入型验证都在副本上：`/tmp/lanaudit/`（隔离 `HOME` 新建库）、
  `/tmp/lanaudit/head_proof.db`、`/tmp/lanaudit/postfix.db`（真实库副本）。
- 审查期间仓库出现 `6111cf5a` 提交（**非本会话所做**，本会话全程只读）。
  本报告第 4 节已按该提交实测核对修复状态；第 1-3 节的缺陷定位以用户报障时的
  `e899bc67` 为基线，行号已分别标注。
- 唯一写入的文件是本报告 `docs/lan-audit/01-self-message.md`。
