# 04 · LAN IM 数据层审查报告

> 审查范围：`core/src/db/mod.rs`、`core/src/db/lan.rs`、`core/src/db/im.rs`、`core/src/lan.rs`、`core/src/commands_lan.rs`、`src/utils/tauri-api.ts`、`src/views/lan/`
> 审查方式：**只读**。所有可执行验证都在临时目录的隔离库上完成，**未向 `~/.supertool/supertool.db` 写入任何数据**（真实库行数、`schema_version`、`quick_check` 前后一致；无新增 auto-bak 快照）。
> 对该真实库仅做过 `?immutable=1&mode=ro` 的只读 `PRAGMA`/`COUNT` 查询；另按任务要求运行过 `scripts/schema_drift_check.py`，该脚本**以 rw 方式打开**真实库（只跑纯读 SQL，但连接模式是 rw）—— 详见 [第 7 节](#7-审查动作边界声明) 的如实披露与建议修复。
> 基线：`HEAD`（工作区干净，仅 `docs/lan-audit/` 未跟踪）

---

## 0. 结论速览

用户报告的「同事发了消息我能收到，但他的对话框完全空白（看不到自己也看不到收到的）」**已定位到唯一根因，可 100% 复现**：

**`chat_messages.progress` 列的 SQLite 亲和性是 `REAL`，而读取侧的 `ChatMessage.progress` 是 `i64`。**
`rusqlite` 的 `row.get::<_, i64>()` 在遇到 `Real` 存储类时**直接报错**（不做截断/转换）：

```
Invalid column type Real at index: 11, name: progress
```

后果链条：

| 环节 | 实际行为 | 证据 |
|---|---|---|
| 写入 | **成功**，行确实落库 | 探针：插入后 `COUNT(*) = 2` |
| 未读徽标 | **正常**（`get_unread_count` 不读 `progress`） | 探针：`get_unread_count OK -> 1` |
| 读历史 `get_messages_between` | **报错** → 前端 `return []` | 探针：`Invalid column type Real at index: 11` |
| 对话框 | **完全空白**（自己发的、收到的都不显示） | `src/utils/tauri-api.ts:1293` `return []` |

这与用户描述**逐条吻合**：能收到（UDP/TCP 事件推送不经过 DB 读取）、有未读提示（`read` 列 PATH 正常），但一打开对话框就空。

**为什么只有同事那台坏**：新装用户的库由 `mod.rs` 的 DDL 建成（`progress REAL`）；
老用户的库是历史版本建的（`progress INTEGER`）。`CREATE TABLE IF NOT EXISTS` 不会改已存在表的列类型，
所以**老库照常工作、新装必坏** —— 正是"新装 vs 已有用户"的对比场景。

---

## 1. 确定的缺陷

### D-1（致命）`chat_messages.progress` 类型不一致，导致整个 LAN 对话框读不出来

**证据（DDL 双份定义，互相矛盾）**

| 位置 | 声明 | 实际生效场景 |
|---|---|---|
| `core/src/db/mod.rs:345` | `progress REAL DEFAULT 0` | **新装**（`init_db` 先执行，此表已存在 → `lan.rs` 的 `CREATE TABLE IF NOT EXISTS` 被跳过） |
| `core/src/db/lan.rs:47` | `progress INTEGER DEFAULT 0` | 永不生效（同进程内 `mod.rs` 已先建表） |

`core/src/db/mod.rs:1136` 的 `lan::init_lan_tables(conn)?` 在 `init_db` 的主 `execute_batch`（含 `:345` 的 `chat_messages`）**之后**才执行 —— 实测确认新库拿到的就是 `REAL`。

**证据（读取侧期望 i64）**

```
core/src/db/lan.rs:125        pub progress: i64,     // ChatMessage
core/src/db/lan.rs:149        pub progress: i64,     // FileTransfer
core/src/lan.rs:81            pub progress: i64,     // LanService 内部副本
```

**证据（6 处读取点全部命中）**

`core/src/db/lan.rs` 的 `229 / 259 / 320 / 357 / 440 / 473` 行统一是 `progress: row.get("progress")?`，
按结构体类型推导为 `i64`。

**端到端复现（隔离库，走真实 `Database::new`）**

```
--- chat_messages 真实列 ---
  progress REAL
>>> progress 列亲和性 = REAL

--- 模拟一次真实收发（写入 chat_messages） ---
  INSERT m-sent OK
  INSERT m-recv OK
  库中实际行数 = 2
  落库后 progress = 0.0 (typeof=real)

--- 模拟前端 loadMessageHistory 的读取 ---
  get_messages_between **FAILED** -> Invalid column type Real at index: 11, name: progress

--- 前端兜底路径 get_chat_messages_for_user ---
  **FAILED** -> Invalid column type Real at index: 11, name: progress

--- 未读计数（不读 progress，应正常） ---
  get_unread_count OK -> 1
```

**rusqlite 上游语义（排除"会自动转 i64"的可能）**

`~/.cargo/registry/.../rusqlite-0.32.1/src/types/value_ref.rs:41`：

```rust
pub fn as_i64(&self) -> FromSqlResult<i64> {
    match *self {
        ValueRef::Integer(i) => Ok(i),
        _ => Err(FromSqlError::InvalidType),   // Real 不转换，直接 Err
    }
}
```

上游单测 `as_i64()` 明确断言 `ValueRef::Real(1.0).as_i64().is_err()`。

**独立最小复现（不依赖本仓库）**

```
stored progress text="0.0" typeof="real"
read i64 FAILED -> Invalid column type Real at index: 0, name: progress
INTEGER-affinity typeof="integer" read i64=Ok(0)
```

**影响面**（三个前端可见入口）：

| 命令 | db 函数 | 结果 |
|---|---|---|
| `lan_get_messages_between`（对话框历史 + 4s 兜底刷新） | `get_messages_between` (`lan.rs:294`) | 报错 → `[]` |
| `lan_get_message_history` | `get_all_chat_messages` (`lan.rs:214`) | 报错 |
| `lan_get_file_transfers` | `get_all_file_transfers` (`lan.rs:246`) | 报错 |

`get_file_transfers_for_user`（`lan.rs:450`）、`get_messages_with_file_transfers`（`lan.rs:330`）同样命中，但当前标了 `#[allow(dead_code)]`、无调用者。

---

### D-2（中）`file_transfers.progress` 同一类型缺陷

同一份双定义在 `file_transfers` 上完全重复：

- `core/src/db/mod.rs:360` → `progress REAL DEFAULT 0`（新装生效）
- `core/src/db/lan.rs:62` → `progress INTEGER DEFAULT 0`

实测：

```
=== file_transfers ===
  insert OK
  **get_all_file_transfers FAILED** -> Invalid column type Real at index: 9, name: progress
  **get_file_transfers_for_user FAILED** -> Invalid column type Real at index: 9, name: progress
```

即 D-1 修好后若只改 `chat_messages`，**文件传输列表仍会继续报错**。两者必须一起修。

---

### D-3（中）写入失败被静默吞掉，掩盖了长期存在的落库问题

`core/src/lan.rs` 有 **6 处**写入用 `let _ =` 丢弃错误：

```
core/src/lan.rs:822, 1069, 1147, 1258, 1664, 2033
    let _ = lan::insert_chat_message(&conn, &chat_msg);
```

- 发送路径（`:1664`）：**先落库、后发网络**。落库失败时消息照常发出去，本地永远查不到这条 —— 与"自己发的不显示"现象同构，是**独立于 D-1 的第二类成因**。
- 接收路径（`:822/1069/1147/1258`）：落库失败则消息只在内存 `msg_history`，重启即丢。

注：本仓库历史已有同类实锤 —— `e877eef0`（`file_transfers` 的 INSERT 引用不存在的 `localUserId`，"文件传输记录**从来没能保存过**"）。`let _ =` 正是它长期没被发现的原因。

**当前未触发**：写侧的 `progress` 是 `i64`，SQLite 对 `REAL` 亲和性列写入整数会自动转 `real`，**写入不会报错**（已实测 `写入 i64 0 → 存储 0.0`）。所以这条目前是"潜伏缺陷"，但因 D-1 存在，任何写入失败都会无提示。

---

### D-4（中）`mod.rs` 与 `lan.rs` 重复定义同一批表，已产生语义分歧

除 `progress` 外，同一批表的 DDL 在 `mod.rs` / `lan.rs` 两处**还有 8 处不一致**（脚本比对输出）：

| 列 | `mod.rs` | `lan.rs` | 风险 |
|---|---|---|---|
| `chat_messages.content` | `TEXT NOT NULL DEFAULT ''` | `TEXT` | 新库拒 NULL，老库允许 |
| `chat_messages.status` | `NOT NULL DEFAULT 'pending'` | `DEFAULT 'sent'` | **默认值语义相反** |
| `chat_messages.read` | `NOT NULL DEFAULT 0` | `DEFAULT 0` | 弱 |
| `chat_messages.type` | `NOT NULL DEFAULT 'text'` | `DEFAULT 'text'` | 弱 |
| `file_transfers.fileSize` | `INTEGER`（可空） | `INTEGER NOT NULL` | 新库允许空 fileSize |
| `file_transfers.fileName` | `NOT NULL DEFAULT ''` | `NOT NULL`（无默认） | 新库可省该列 |
| `messages.content` | `NOT NULL DEFAULT ''` | `NOT NULL` | 新库可省该列 |
| `messages.read` / `type` | `NOT NULL` | 可空 / 无 NOT NULL | 弱 |

`status` 默认值 `'pending'` vs `'sent'` 最危险：新库漏写 `status` 的文件消息会被记成 `pending`，前端按 pending 渲染成"未发送/等待中"。

**根因**：`mod.rs` 与 `lan.rs` 各写了一份 `CREATE TABLE IF NOT EXISTS`，谁先执行谁生效，另一份形同注释却仍被维护。

---

### D-5（低）迁移区没有任何 LAN/IM 的 `ALTER TABLE`，一处也没有

`core/src/db/mod.rs` 整个迁移段里，LAN/IM 相关只有 **1 条**：

```
core/src/db/mod.rs:834   ALTER TABLE file_transfers ADD COLUMN localUserId TEXT
```

`im_*` 三表、`chat_messages`、`messages`、`lan_settings` **零迁移**。

目前未炸是因为：这三张表的列自 `46536a0a`(2026-05-08) 起未再新增。但 `im_*` 是 `bd19c08f` 才引入的新表（`CREATE TABLE IF NOT EXISTS` 对老库是"建新表"，天然安全）—— 一旦今后给 `im_messages` 加列（分页游标、撤回状态、已读回执等），会**原样重演** `note_groups.updatedAt` / `subtasks.description` 的事故（CLAUDE.md 第 5/21 条）。

**这是结构性隐患**，不是当前故障。

---

## 2. schema 差异表

### 2.1 代码 SQL 引用 vs 真实 schema（`scripts/sql_schema_check.py` 实际运行）

```
 库中 61 张表

  ⚠️ INSERT 列 引用了表中不存在的列: 1
     tauri/src/tests/database.rs:175  表 users  缺 ['age']
  ✅ UPDATE SET 列：无问题

  ⚠️ SELECT 列 引用了表中不存在的列: 1
     tauri/src/tests/database.rs:193  表 users  缺 ['age']

 共 2 处可疑
```

**判读**：两条都来自 `tauri/src/tests/database.rs`（测试里自建的 `users` 表带 `age` 列，与业务 `users` 表无关）。
**LAN/IM 相关的 INSERT/UPDATE/SELECT 列名——零问题**。

> 这正好说明 D-1 **不是脚本能抓的类型**：脚本只比对"列名是否存在"，不比对"列类型 / Rust 侧解码类型"。
> 所有 SQL 的列名都是对的，`cargo check` 也是对的，只有运行时 `row.get::<_, i64>` 才炸。

### 2.2 两个库的 schema 漂移（`scripts/schema_drift_check.py` 实际运行，只读）

```
新建库表数 61   真库表数 65
  真库多出（历史遗留表，通常无需处理）: ['accounting_budgets', 'accounting_templates', 'schema_version', 'web_ownership']

=== 列集合不一致的表（顺序差异已忽略）===
  alert_email_config / api_requests / log_presets / note_groups / notes
  / projects / subtasks / weekly_reports     合计 8 张
```

**`chat_messages` / `file_transfers` / `messages` / `im_*` 均不在列表里** —— 列**集合**完全一致。
再次印证：D-1 是**类型漂移**，两个库"列名一样、类型不同"，任何按集合比对的工具都看不见。

### 2.3 `mod.rs` ↔ `lan.rs` 重复 DDL 差异明细

| 表 | 列 | `mod.rs` | `lan.rs` |
|---|---|---|---|
| `chat_messages` | `progress` | **REAL** | INTEGER |
| `chat_messages` | `content` | `NOT NULL DEFAULT ''` | `TEXT` |
| `chat_messages` | `status` | `NOT NULL DEFAULT 'pending'` | `DEFAULT 'sent'` |
| `chat_messages` | `read` | `NOT NULL DEFAULT 0` | `DEFAULT 0` |
| `chat_messages` | `type` | `NOT NULL DEFAULT 'text'` | `DEFAULT 'text'` |
| `file_transfers` | `progress` | **REAL** | INTEGER |
| `file_transfers` | `fileName` | `NOT NULL DEFAULT ''` | `NOT NULL` |
| `file_transfers` | `fileSize` | `INTEGER` | `INTEGER NOT NULL` |
| `file_transfers` | `status` | `NOT NULL DEFAULT 'pending'` | `DEFAULT 'pending'` |
| `messages` | `content` | `NOT NULL DEFAULT ''` | `NOT NULL` |
| `messages` | `read` | `NOT NULL DEFAULT 0` | `DEFAULT 0` |
| `messages` | `type` | `NOT NULL DEFAULT 'text'` | `DEFAULT 'text'` |

### 2.4 缺失的迁移

| 表 | 缺失迁移 | 影响 |
|---|---|---|
| `chat_messages` | 无（列自 2026-05-08 起未变，但 `progress` **类型**在新老库间不同） | 当前故障的直接载体 |
| `file_transfers` | `localUserId` 已有（`:834`）；`progress` 类型差异无迁移 | 同 D-2 |
| `im_conversations` / `im_messages` / `im_files` | 全无 | 结构性隐患（D-5） |
| `messages` / `lan_settings` | 全无 | 结构性隐患（D-5） |

---

## 3. 已排除的假设

用户给的四个候选方向中，三个**已排除**，并给出原因。

### 3.1 ❌「消息没落库」——**已排除**

实测：写好两条（自己发的 + 收到的）后 `SELECT COUNT(*) = 2`，两行都在。

```
库里实际有 2 行:
  ("r1", "user_peer", "user_me", "received")
  ("s1", "user_me", "user_peer", "sent")
```

写入路径的列覆盖也完整：`core/src/db/lan.rs:239` 的 INSERT 写了 14 列，与 `mod.rs` 的 14 列一致；
`NOT NULL` 且无 `DEFAULT` 的列（`id`/`fromUserId`/`fromUserName`/`toUserId`/`toUserName`/`createdAt`）**全部提供**。
6 处 `ChatMessage` 字面量的 `content` 一律是 `Some(...)`，无 NULL 风险（已 grep 确认）。

> 也就是说：**同步失败发生在"读"这一步，不在"写"**。这条排除很重要，它把排查面从"写库链路"整体收敛到"读取解码"。

### 3.2 ❌「查询带 `WHERE senderId != ?` 之类过滤，自己发的读不出来」——**已排除**

`core/src/db/lan.rs:302` 的 WHERE 是**标准双向**：

```sql
WHERE (fromUserId = ?1 AND toUserId = ?2) OR (fromUserId = ?2 AND toUserId = ?1)
```

裸 SQL 验证命中 2 行（含自己发的 `s1`），过滤条件本身完全正确。
「看不到自己发的」的**真正原因**是整条查询在 `progress` 解码阶段就整体失败了，**任何一行都返回不了**，与方向无关。

至于 `mark_messages_read`（`lan.rs:366`，SQL 在 `:372`）只把"收到方向"置 `read=1`、自己发的那条保持 `read=0` —— 这是**正确设计**（已读标记只作用于别人发给我的），不是缺陷。实测：

```
mark_messages_read(my=me, peer=peer) 影响行数 = 1
之后 read 位: [("r1", 1), ("s1", 0)]
```

### 3.3 ❌「conversationId 拼法不一致」——**已排除（对 IM）**

IM 的会话 id 由后端单点生成，前后端不各自拼：

- `core/src/db/im.rs:128` `conversation_id(a,b)` → `im_conv_<min>_<max>`
- `core/src/commands_im.rs:180, 468` 发送/查询都用 `im::conversation_id(me_id, to_user_id)`
- 前端只**透传**后端给的 id（`src/utils/tauri-api.ts:1470` `imGetMessages(conversationId, …)`），不自己拼
- `normalize_pair`（`im.rs:109`）保证 `(a,b)` 与 `(b,a)` 派生同一个 id，且有回归测试 `conversation_upsert_is_unique_per_pair`（`im.rs:587`）

IM 端到端实测全部正常：

```
upsert_conversation OK -> im_conv_ua_ub
insert_message(ua) OK / insert_message(ub) OK
get_messages OK -> 2
get_conversations_for OK -> 1
unread_count OK -> 1
last_message OK -> Some("im_msg_1")
mark_read OK -> 2
```

> **注意**：LAN 侧根本没有 conversationId 概念（按 `(fromUserId, toUserId)` 配对），所以用户报障如果是 IM 而非 LAN，本报告 D-1 不适用 —— 但 IM 实测无此问题，故**用户报障应判定为 LAN 通道**。

### 3.4 ⚠️「用户 id 前后端不一致」——**存在隐患，但未构成本次故障**

排查过 `ChatPanel.vue:133` 用 `getTauriAPI().getUserInfo()`（实为 `lan_get_user_info` → `self.user_id`），
与后端 `send_message` 写入时的 `self.user_id` **同源**，本次一致。

但存在两条启动路径产生的**潜在 id 分叉**：

- `core/src/commands_lan.rs:39`：`init_lan_node_from_db` 从 `lan_settings.my_user_id` 读，**没有就生成并持久化**；
- `core/src/commands_lan.rs:208` `lan_start(user_id, …)`：直接用**前端传的值**，**不写回** `my_user_id`。

桌面端 `tauri/src/main.rs:403` 先跑 `auto_start_lan`（走 `my_user_id`），
若它成功，前端 `lan_start` 在 `commands_lan.rs:216` 直接返回"已在运行"、不会覆盖 —— 安全。
但若自动启动失败，`lan_get_user_info()`（`commands_lan.rs:197`，其 `defaults` 见 `:199`）返回 `id: ""`，
前端 `src/layouts/MainLayout.vue:424` 就现场造一个新 id：

```js
const userId = userInfo.id || `user_${crypto.randomUUID().slice(0, 8)}`
```

这个 id **不持久化** → 每次启动换一个 → 旧消息的 `fromUserId/toUserId` 全部对不上 → 对话框空白。

**判定：独立缺陷，但当前未触发**（本机 `my_user_id` 已持久化，两库都能读到 LAN 表）。
列为**待确认项**，不列入"确定的缺陷"，因为无法证明同事机器上自动启动曾经失败。

### 3.5 ✅「备份清单漏登记」——**已排除**

`im_conversations` / `im_files` / `im_messages` 都在 `EXPORT_TABLES`（`core/src/logic/backup.rs:51-53`）
与 `GENERIC_TABLES`（`:120-122`）；`messages` / `chat_messages` / `file_transfers` 在 `GENERIC_TABLES`（`:83-85`）；
`lan_settings` 在 `EXPORT_TABLES`（`:41`）。

实际运行指定测试：

```
running 1 test
test test_all_business_tables_are_covered_by_backup ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 6 filtered out
```

备份引擎的导出走 `row.get::<_, rusqlite::types::Value>`（`core/src/logic/backup.rs:173-190`），**按存储类分发**，
`Real` 会被正确序列化成 JSON number —— **备份不受 D-1 影响**。

---

## 4. 为何本仓库既有测试全绿

这是本次审查最值得记录的一点：**现有测试恰好绕开了故障点**。

`core/src/db/lan.rs:571` 的 `insert_file_transfer_succeeds_and_round_trips` 是唯一的 LAN 端到端测试，它的读回是：

```rust
let got: Option<String> = conn.query_row(
    "SELECT localUserId FROM file_transfers WHERE id = ?1",   // 只读单列
    ..., |r| r.get(0)).ok();
```

实测这说明问题：

```
现有测试的断言（只读 localUserId）= Some("u1")  → 通过
但完整读取（前端真正走的路径）:
  ❌ FAILED -> Invalid column type Real at index: 9, name: progress
```

**它验证了"列存在 + 写入成功"，但从未走过"整行解码"这条真正会炸的路径。**
加上 `sql_schema_check.py` 只查列名、`schema_drift_check.py` 只查列集合，
**三层防护全部漏掉"类型"这一维**，于是缺陷从 `46536a0a`(2026-05-08) 潜伏至今。

`get_all_chat_messages` / `get_messages_between` / `get_all_file_transfers` **零测试覆盖**。

---

## 5. 验证方法（隔离库，可重复执行）

> ⚠️ 铁律：**绝不要指向 `~/.supertool/supertool.db`**。下面每一步都用临时目录。

### 5.1 准备隔离库

```bash
TMPD=$(mktemp -d /tmp/supertool-audit-XXXXXX)
HOME="$TMPD" ./target/release/stool todo list      # 触发 init_db 建库
DB="$TMPD/.supertool/supertool.db"
```

### 5.2 一条命令看穿（推荐）

```bash
sqlite3 "$DB" "SELECT name, type FROM pragma_table_info('chat_messages') WHERE name='progress';"
# 新装必为 REAL ← 缺陷
```

### 5.3 类型语义实证

```bash
sqlite3 "$DB" "INSERT INTO chat_messages (id,fromUserId,fromUserName,toUserId,toUserName,content,type,status,progress,createdAt,read)
               VALUES ('t1','u1','U1','u2','U2','hi','text','sent',0,'2026-01-01T00:00:00Z',0);"
sqlite3 "$DB" "SELECT progress, typeof(progress) FROM chat_messages;"
# 期望: 0.0|real   ← 整数被 REAL 亲和性强制转成 real
```

### 5.4 走真实读路径（Rust，必须用 `Database::new` 建库）

把下面放进一个临时 crate（依赖 `supertool-core = { path = ".../core" }`），**不要**在测试里另写 CREATE：

```rust
use supertool_core::db::{Database, lan};

let dir = std::env::temp_dir().join("lan_probe_fixed");   // 隔离目录
std::fs::create_dir_all(&dir).unwrap();
let db = Database::new(&dir.join("p.db")).unwrap();       // ← 应用真实建库
let conn = db.conn();

let msg = lan::ChatMessage { /* 与 send_message 完全一致的字段 */
    id: "m1".into(), from_user_id: "me".into(), from_user_name: "Me".into(),
    to_user_id: "peer".into(), to_user_name: "Peer".into(),
    content: Some("hi".into()), msg_type: "text".into(),
    file_name: None, file_size: None, file_path: None,
    status: "sent".into(), progress: 0,
    created_at: "2026-11-26T10:00:00Z".into(), read: false,
};
lan::insert_chat_message(conn, &msg).unwrap();            // 写入成功
println!("{:?}", lan::get_messages_between(conn, "me", "peer", 50, 0));
// 当前: Err("Invalid column type Real at index: 11, name: progress")
```

### 5.5 验证"老库正常、新库坏"（解释方向性差异）

```rust
// 手工造一个 INTEGER 亲和性的老库，再让 Database::new 去"升级"它
let c = rusqlite::Connection::open(&legacy_path)?;
c.execute_batch("CREATE TABLE chat_messages (... progress INTEGER DEFAULT 0 ...);")?;
drop(c);
let db = Database::new(&legacy_path)?;   // CREATE TABLE IF NOT EXISTS 不改已有列
// 实测：progress 亲和性仍为 INTEGER，get_messages_between 正常返回
```

实测输出：

```
老库升级后 progress 亲和性 = INTEGER（CREATE TABLE IF NOT EXISTS 不改已有列）
✅ 老库 get_messages_between OK -> 1 条（这正是老用户端不空白的证据）
```

### 5.6 固定跑的两个脚本（本报告已跑）

```bash
# 列名 × schema（LAN/IM 零问题，只报测试文件的 users.age）
python3 scripts/sql_schema_check.py --db "$DB" --roots core/src tauri/src webserver/src cli/src

# 两库之间列集合漂移（chat_messages/file_transfers/im_* 均不在差异列表）
python3 scripts/schema_drift_check.py
```

### 5.7 确认测试全绿的真实含义

```bash
cargo test -p supertool-core --test test_backup_new_tables \
  test_all_business_tables_are_covered_by_backup -- --nocapture
# ok —— 证明"备份覆盖"没问题（对应 3.5），不代表 LAN 读取没问题
```

---

## 6. 修复方向（只给方向，未改任何代码）

### 6.1 D-1/D-2：类型对齐（**必须两处一起修**）

三选一，**任一方案都必须同时处理 `chat_messages` 与 `file_transfers`**：

- **方案 A（最小改动、优先）**：把 `ChatMessage.progress` / `FileTransfer.progress` 从 `i64` 改成 `f64`，
  与 `mod.rs` 的 `REAL` 对齐（`mod.rs` 里 `DeployLog.progress` 已是 `f64`，仓库内有先例）。
  读取处 `progress: row.get("progress")?` 自动跟随类型，不用逐行改。
  ⚠️ 前端若按整数渲染进度，需要在 TS 侧做一次 `Math.round`，避免出现 `37.0` 之类。
- **方案 B**：保持 `i64`，读取时显式 `CAST(progress AS INTEGER)`，
  但 6 个读取点（`lan.rs:229/259/320/357/440/473`）都要改，且**后续新增读取点会再漏**。
- **方案 C**：改 `mod.rs:345/360` 为 `INTEGER`。**但这对已存在的库无效**
  （`CREATE TABLE IF NOT EXISTS` 不改列），只能救"全新安装"，老库不动 —— 治不了本。

> **推荐 A**。它让"代码期望"与"两种库的实际存储"同时兼容：
> `REAL` 列读 `f64` ✅；老库 `INTEGER` 列读 `f64` 时 SQLite 会做数提升 ✅（需补一条测试锁定）。

**无论选哪个**，都要配一条**走完整解码**的回归测试（不能用 `SELECT 单列` 绕过，见第 4 节）：
插入 → `get_messages_between` 读回 → 断言条数与 `progress` 值。
并且这条测试**必须在 `REAL` 库上跑**（默认新建库就是 `REAL`，天然满足）。

### 6.2 D-4：消除重复 DDL（治本）

`chat_messages` / `messages` / `file_transfers` / `users` 在 `mod.rs` 与 `lan.rs` **各定义一次**。
建议**只保留一处**（倾向留在 `lan.rs` 的 `init_lan_tables`，与模块职责一致），
`mod.rs` 里删掉这四张表的 DDL，避免"谁先执行谁生效"的隐式行为。

若因改动面太大暂不合并，**至少让两份完全一致**，并加一条测试断言两处 DDL 文本等价 —— 否则下次还会漂。

### 6.3 D-3：停止吞写入错误

- 至少改成 `if let Err(e) = … { log::error!(...) }`，让落库失败在日志里可见；
- 发送路径（`:1664`）建议把落库失败**如实回传给前端**（当前是先落库后发送，落库失败仍返回成功 messageId，
  正是"发出后回看没有"的成因之一）；
- 接收路径落库失败可降级为警告，但必须记录，否则"重启后消息消失"无从追查。

### 6.4 D-5：迁移兜底

今后给 `im_*` / `chat_messages` 加列时，按 CLAUDE.md 第 5 条**同时**加 `ALTER TABLE ... ADD COLUMN`。
当前可先补一条"schema 类型断言"测试：对每张关键表 `PRAGMA table_info`，断言 `progress` 是预期类型 —— 类型一旦再漂立即失败。

### 6.5 工具盲区（建议顺手补）

本次两个脚本都"通过"，但缺陷真实存在，说明防护有盲区：

- `scripts/sql_schema_check.py`：只比对**列名**，建议增加"Rust 结构体字段类型 vs 列亲和性"一维；
- `scripts/schema_drift_check.py`：只比对**列集合**，建议在 `PRAGMA table_info` 里连 `type` 一起比
  （其 docstring 已警示"顺序差异不是缺陷"，只需再补"类型差异是缺陷"）。

### 6.6 待确认项：启动路径的 user_id 分叉

`lan_start`（`commands_lan.rs:208`）不写回 `my_user_id`；前端 `MainLayout.vue:424` 在 `id` 为空时现场造 id 且不持久化。
建议统一由后端单点生成并持久化（`init_lan_node_from_db` 已有这套逻辑），`lan_start` 改为复用而非接收。
**需要先确认同事机器上 `lan_settings.my_user_id` 是否存在**才能定性 —— 本次无法在对方机器上验证，故只列待确认。

---

## 7. 审查动作边界声明

- **未修改任何源码**（`git status` 仅新增 `docs/lan-audit/`，源码零改动）。
- **未对 `~/.supertool/supertool.db` 写入任何业务数据**：实测真实库中查不到本报告使用的任何探针 id
  （`t1`/`s1`/`r1`/`m1`/`ft-1`… 全部 0 行）；`chat_messages` 247 行、`file_transfers` 78 行在审查前后一致；
  `PRAGMA quick_check = ok`；`schema_version` 仍为 `5/7/8`，**未触发任何迁移**。
  未对真实库跑过 `Database::new`（若跑过必会生成新的 `.auto-bak-*` 快照，实测 11:00 之后**没有任何新快照**）。

- **但有两条动作需要如实披露**：

  ① 对真实库做过若干次 `sqlite3 "file:...?immutable=1&mode=ro"` **只读**查询
     （`PRAGMA table_info` / `sqlite_master.sql` / `COUNT(*)`），用于确认"老库 `chat_messages.progress` 是 INTEGER"
     这一关键对照。`immutable=1` 表示不读 WAL、不加锁、不写任何文件。

  ② **`scripts/schema_drift_check.py` 会以读写方式打开真实库** ——
     其 `scripts/schema_drift_check.py:83` 用的是 `sqlite3.connect(real_path)`，**没有** `mode=ro`。
     我按任务要求运行了该脚本。它只执行 `SELECT name FROM sqlite_master` 与 `PRAGMA table_info(...)`（纯读），
     不应产生业务写入；但**连接本身是 rw 模式**，理论上可能触发 `-shm`/`-wal` 的创建或 `sqlite_master` 的读写锁。
     事后核查：真实库无新增快照、无新增行、schema_version 未变、quick_check 通过 —— **本次未造成数据改动**。

     ⚠️ **这本身是脚本的一个隐患，建议后续修**：该脚本的定位是"比对真实库"，却用 rw 方式打开生产库；
     应改为 `sqlite3.connect(f"file:{real_path}?mode=ro", uri=True)`，与 `sqlite_schema_check.py`
     （其 `load_schema` 已正确使用 `mode=ro`）保持一致。否则任何一次误操作（或未来给脚本加一句 UPDATE）
     都可能直接改动用户唯一的生产库。

- **`-wal` 文件 mtime 变化不是本次审查造成的**：审查期间 SuperTool 应用本身一直在运行
  （PID 96976，已运行 17 小时），它每秒都在写 WAL。实测间隔 8 秒两次采样 mtime 连续变化，
  而同期 `immutable=1` 只读查询的行数恒定（247 / 78）—— 写入者是应用，不是审查动作。

- 所有**可执行验证**（Rust 探针、库创建、插入/读取）均在 `mktemp -d` 的临时 HOME / 临时目录内完成，用后删除。

---

## 附录 A：关键代码位置索引

| 项 | 位置 |
|---|---|
| `chat_messages.progress REAL`（新装生效） | `core/src/db/mod.rs:345` |
| `chat_messages.progress INTEGER`（永不生效） | `core/src/db/lan.rs:47` |
| `file_transfers.progress REAL` | `core/src/db/mod.rs:360` |
| `file_transfers.progress INTEGER` | `core/src/db/lan.rs:62` |
| `ChatMessage.progress: i64` | `core/src/db/lan.rs:125` |
| `FileTransfer.progress: i64` | `core/src/db/lan.rs:149` |
| 读取点（6 处） | `core/src/db/lan.rs:229, 259, 320, 357, 440, 473` |
| `get_messages_between`（对话框主路径） | `core/src/db/lan.rs:294` |
| WHERE 双向条件 | `core/src/db/lan.rs:302` |
| 前端 `return []` 吞错 | `src/utils/tauri-api.ts:1293` |
| 对话框加载 | `src/views/lan/ChatPanel.vue:167` |
| 静默吞写错（6 处） | `core/src/lan.rs:822, 1069, 1147, 1258, 1664, 2033` |
| 唯一 LAN 端到端测试（绕开故障点） | `core/src/db/lan.rs:571` |
| LAN/IM 唯一迁移 | `core/src/db/mod.rs:834` |
| 备份清单（LAN/IM 已全覆盖） | `core/src/logic/backup.rs:41, 51-53, 83-85, 120-122` |
| IM 会话 id 单点生成 | `core/src/db/im.rs:128` |
| rusqlite `as_i64` 拒绝 Real | `rusqlite-0.32.1/src/types/value_ref.rs:41` |

## 附录 B：复现脚本清单

| 探针 | 验证内容 | 结论 |
|---|---|---|
| `sqlite3 typeof()` | `REAL` 亲和性把整数转 `real` | `0.0\|real` |
| 最小 rusqlite 复现 | `row.get::<_, i64>` 遇 Real 报错 | `InvalidType` |
| `Database::new` + `insert_chat_message` + `get_messages_between` | **用户报障端到端** | `Invalid column type Real at index: 11` |
| `Database::new` + `get_all_file_transfers` | 文件传输列表 | `Invalid column type Real at index: 9` |
| 裸 SQL WHERE 计数 | 过滤条件是否漏掉自己发的 | 命中 2 行（正确） |
| 手工 INTEGER 老库 + `Database::new` | 老库为何正常 | 亲和性仍 INTEGER，读取 OK |
| 模拟现有测试断言 | 为何测试全绿 | 只读单列，绕开解码 |
| `sql_schema_check.py` | 列名 × schema | LAN/IM 零问题 |
| `schema_drift_check.py` | 两库列集合 | LAN/IM 不在差异列表 |
| `test_all_business_tables_are_covered_by_backup` | 备份覆盖 | ok |
