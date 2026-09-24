# SuperTool 多用户 IM + 文件传输设计

> 架构师：高见远 · 范围：用户级即时通信（服务器中转、跨网），替代微信。只出设计，不改代码。
> 目标读者：手写 dispatch 工程师 + 生成器维护者 + Tauri/Web 前端工程师。

## 0. 现状核实与本方案定位

已确认事实（对应代码位置）：

- **事件桥是全局广播**：`webserver/src/events.rs` `EventBus.emit_json()` 广播到所有 WS 客户端；`ws.rs:37` 握手后 `state.events.subscribe()` 全量收，**无按用户定向**。
- **认证**：JWT，`auth.rs` 在 webserver 层建 `web_users` 表（非 core）。`Claims.sub = user_id`。WebSocket 走 `?token=` query 校验（`ws.rs:33`）。
- **core 已有 LAN 设备级协作 IM**：`core/src/lan.rs` + `core/src/db/lan.rs` 已在使用 `chat_messages` / `file_transfers` / `users`(设备) 三张表的同名表。这是**设备级、局域网 P2P、依托 LanService 实例**的协作，与「用户级、服务器中转、JWT 跨网」语义不同。

**结论：IM 是用户级新通道，与 LAN 功能并存，互不替代。** 为避免表名冲突，新表全部加 `im_` 前缀。

---

## 1. 数据模型

### 1.1 表放 core 还是 webserver？

权衡：
- `web_users` 由 webserver/auth.rs 建（认证专属），core 不感知。
- IM 属于**业务逻辑**，且 core 是唯一逻辑层、tauri 与 webserver 平级薄包装。
- 未来 CLI/桌面端 Tauri 也可能收发消息，逻辑应进 core。

**决策：IM 表与逻辑全部落在 core**（新增 `core/src/db/im.rs` + `core/src/commands_im.rs`）。core 建表，webserver 只做两件事：① 在 dispatch 里接线；② 在 ws.rs 里按 JWT user_id 定向推送。core 读 `web_users` 需经 `SELECT`（不建外键，避免跨层耦合；以 `im_conversations` 冗余用户名即可）。

### 1.2 新表（core/src/db/im.rs，`init_im_tables(conn)`）

```sql
-- 会话表：与会话+对方是谁（冗余用户名，避免依赖 web_users 表）
CREATE TABLE IF NOT EXISTS im_conversations (
    id         TEXT PRIMARY KEY,            -- im_conv_<uuid>
    user_a     TEXT NOT NULL,               -- 较小 user_id 固定放 a，保证 (a,b) 唯一
    user_b     TEXT NOT NULL,
    user_a_name TEXT NOT NULL DEFAULT '',
    user_b_name TEXT NOT NULL DEFAULT '',
    last_msg_at TEXT,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    UNIQUE (user_a, user_b)
);

-- 消息表：单一方向即可（双向会话靠 conversation 归约）
CREATE TABLE IF NOT EXISTS im_messages (
    id             TEXT PRIMARY KEY,        -- im_msg_<uuid>
    conversation_id TEXT NOT NULL,
    sender_id      TEXT NOT NULL,
    sender_name    TEXT NOT NULL,
    type           TEXT NOT NULL DEFAULT 'text',  -- text | file | system
    content        TEXT NOT NULL DEFAULT '',      -- 文本内容 或 文件说明
    file_id        TEXT,                          -- type=file 时引用 im_files.id
    status         TEXT NOT NULL DEFAULT 'sent',  -- sent|delivered|failed|read
    created_at     TEXT NOT NULL
);

-- 文件表：一个 payload 在服务器只落一份，sender/receiver 各一条侧记录可省，由 message 引用归属
CREATE TABLE IF NOT EXISTS im_files (
    id          TEXT PRIMARY KEY,           -- im_file_<uuid>
    uploader_id TEXT NOT NULL,              -- 谁传上来的
    file_name   TEXT NOT NULL,
    file_size   INTEGER NOT NULL,
    mime        TEXT NOT NULL DEFAULT '',
    storage_path TEXT NOT NULL,             -- 磁盘路径（data_dir/im/<uuid>.<ext>）
    sha256      TEXT NOT NULL DEFAULT '',
    status      TEXT NOT NULL DEFAULT 'uploading', -- uploading|completed|cancelled
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL,
    FOREIGN KEY (uploader_id) REFERENCES web_users(id)
);

CREATE INDEX IF NOT EXISTS idx_im_messages_conv      ON im_messages(conversation_id, created_at);
CREATE INDEX IF NOT EXISTS idx_im_messages_sender    ON im_messages(sender_id);
CREATE INDEX IF NOT EXISTS idx_im_messages_file      ON im_messages(file_id);
CREATE INDEX IF NOT EXISTS idx_im_conversations_user ON im_conversations(user_a);
CREATE INDEX IF NOT EXISTS idx_im_conversations_user_b ON im_conversations(user_b);
```

说明：
- `im_messages` 不再存 to_user 方向列——用 `conversation_id` 表达"两人之间"，翻页、归约都简单，避免 LAN 表 `from/to` 双 username 的冗余反范式。
- **外键只建 `im_files.uploader_id → web_users.id`**（弱引用，仅约束），不建 messages↔conversation 强外键，便于分页删历史、减少锁竞争。SQLite 需 `PRAGMA foreign_keys=ON`（core `Database::new` 已开启）。
- 在线状态**不落表**，见 §2。

---

## 2. 在线状态 + 定向推送设计

### 2.1 在线状态存哪？→ 内存（EventBus 层面维护）

在线状态本质是"当前有没有活跃 WS 连接"，变化频繁、随断连瞬变，落库毫无意义（SQLite 单写锁反而成为并发瓶颈）。**决策：内存维护**，随 WS 连接生命周期增删。服务器重启即全员离线，可接受。

### 2.2 定向推送方案对比

| 方案 | 说明 | 优点 | 缺点 |
|---|---|---|---|
| (a) per-user 通道 | `EventBus` 扩展 `HashMap<user_id, broadcast::Sender>` | 流量精确到人、语义清晰、天然隔离 | 需维护注册/注销，多一个 Map |
| (b) 全局广播 + 前端过滤 | 沿用现状，payload 带 `to`，前端自行忽略 | 零改动 | 全员收到全部消息，流量随用户数线性放大、泄露存在性 |
| (c) 混合 | 全局广播保留给存量 ta 事件；`im:*` 走 per-user | 两全 | 两套机制并存 |

**推荐 (c)：新增定向通道专门服务 `im:*` 事件，存量全局广播不动。** 理由：存量 `todos-changed`/`data-changed` 是"多端刷新同一库"语义，本就该广播；IM 是点对点语义，广播会放大流量且 `(b)` 无法表达文件分片进度的定向性。

### 2.3 实现要点（events.rs / ws.rs）

**events.rs 扩展（兼容现有 Emit 签名）**：

```rust
pub struct EventBus {
    tx: broadcast::Sender<String>,                  // 存量全局广播，不动
    users: Arc<RwLock<HashMap<String, broadcast::Sender<String>>>>, // 新增 per-user
}
impl EventBus {
    pub fn emit_to_user(&self, user_id: &str, event: &str, payload_json: &str) { ... }
    pub fn online_users(&self) -> HashSet<String> { ... }   // 供 im_get_online_users
}
```

**ws.rs 握手后按 JWT user_id 注册**：

```rust
// verify_token 已返回 claims（含 sub=user_id）
let user_id = claims.sub.clone();
let (user_tx, user_rx) = tokio::sync::broadcast::channel(512);
bus.register_user(user_id.clone(), user_tx);          // 覆写：同 id 多端共用一个 sender
// handle_socket 同时 poll 全局 rx 与 user_rx（select!），写回同一 socket
bus.unregister_user_if_same(&user_id, &user_tx);       // 断开时仅在还持有该 sender 时才移除
```

要点：
- **从 `?token=` 解析 user_id**：现在 `ws_handler` 只 `verify_token().is_err()` 判断是否通过，需改为拿到 `claims.sub`。在 `ws.rs:33` 处取 `verify_token(...)` 的 Ok 值。
- **多端会话**：同一账号手机+电脑同时在线，broadcast 的 Sender 天然多接收端，无需额外处理——两条 WS 都 `user_rx.recv()` 到同一消息。
- **弱引用注销**：断开时用 `compare_and_swap` 仅在 Map 里仍是自己这个 Sender 时才移除，防止"新连接刚注册就被旧连接断开误删"。
- **离线判定**：`online_users()` 即 Map 的 key 集合。发消息时 `emit_to_user(receiver)` 前查 `map.contains_key(receiver)`；不在线则只落库，靠上线拉历史 + 离线补推。

---

## 3. API / 命令清单

沿用 dispatch 命令模式（`arg_str/arg_value` 取参，POST `/api/invoke`），Tauri 同命令名。命令全部收归 `core/src/commands_im.rs`，webserver/src/dispatch.rs 接线。事件经新定向通道 `emit_to_user`。

| 命令 | 参数 | 返回 | 事件 |
|---|---|---|---|
| `im_get_users` | — | 全量用户（id/username/role/online），admin 全量、普通可见所有注册用户 | — |
| `im_get_conversations` | — | 当前用户参与会话列表（含对方 id/name、last_msg 摘要、未读数） | — |
| `im_get_messages` | `conversationId`(必), `beforeId?`(分页游标), `limit`(默认50) | 消息数组（倒序翻页）、是否还有更多 | — |
| `im_send_message` | `toUserId`(必), `content`(非空) | 落库后的消息对象 + 是否送达(在线) | `im:message` |
| `im_send_file_start` | `toUserId`, `fileName`, `fileSize`, `mime?` | `fileId`, `chunkSize`(建议1MB/2MB), 服务器 token | `im:file`(预先通知) |
| `im_send_file_chunk` | `fileId`, `index`, `chunkBase64`(或 hex) | 已收 chunk 序号集合 | —(进度可稍后) |
| `im_send_file_complete` | `fileId`, `sha256` | 最终文件记录 + 触发消息落库 | `im:file`(完成) + `im:message` |
| `im_send_file_cancel` | `fileId` | 取消确认；服务器删半成品 | `im:file`(cancelled) |
| `im_get_file` | `fileId` | 文件元信息 + 下载方式（base64 或 GET 链接）见 §4.4 | — |
| `im_get_online_users` | — | 在线 user_id 集合 | — |
| `im_mark_read` | `conversationId`, `upToMessageId` | 已读确认 | `im:read`(通知对方) |

事件名（均走 per-user 定向通道）：
- `im:message`：新消息（type/text/file 通用），payload 含完整 message 对象。
- `im:file`：文件事件，`action: preparing|progress|completed|failed|cancelled` + fileId/fileName/progress。
- `im:online`：在线状态变更，`{ userId, online: bool, username }`，发给对方/同会话成员。
- `im:read`：对方已读，`{ conversationId, messageId }`。

前端 `listen('im:message', ...)` 等直接复用现有 `listen()` 通道，无需改桥。

---

## 4. 文件传输协议（≤100MB，服务器中转）

### 4.1 分片策略
- **分片大小：1MB**（4096 chunk 内=100MB 上限，base64 编码后 ~1.37MB/帧，WS 帧安全；WebSocket 单帧上限 16MB OK）。
- **命令序列**：`start → chunk(N×) → complete`。服务器收到完整后再推给对方。
- **chunk 用 base64**：与现有 `upload_accounting_receipt`（base64 存盘）先例一致，且避免二进制 WS 帧与文本桥不兼容。Web 端 fetch 更稳。
- **幂等**：`im_send_file_chunk` 按 `(fileId, index)` 去重——重发同一 index 直接跳过写盘返回已收集合。断点续传：`im_send_file_chunk` 返回 `receivedIndexes`，前端据此续传。
- **取消**：`im_send_file_cancel` 删除磁盘半成品 + 更新 `im_files.status='cancelled'` + 通知对方。

### 4.2 存储路径与命名
- 根目录：`data_dir/im/`（与记账小票同 dir 体系）。
- 命名：`<fileId>.<ext>`，如 `im_file_ab12cd.pdf`。**禁止用用户原始文件名**，防路径穿越（原始名只存 `file_name` 列）。
- 落盘在 `im_send_file_chunk` 首次调用时打开（追加写 `OpenOptions::append`），`complete` 时校验 size 与 sha256。
- 校验路径在 `data_dir/im/` 下（沿用记账小票的 `path canonicalize` + `starts_with` 防御）。

### 4.3 完成通知
`im_send_file_complete` 校验通过后：更新 `im_files.status='completed'`，写一条 `type='file'` 的 `im_messages`（content=文件说明，file_id 关联），再 `emit_to_user(receiver)` 发 `im:message` + `im:file(action=completed)`。发送方在同事件里收到自己上传成功的回调。

### 4.4 下载方式
- **首选 GET 静态文件**：`static_files.rs` 已有静态服务，新增一条受保护路由 `GET /api/im/file/:fileId`，鉴权后 302 到磁盘文件或直接流式吐字节——**接收方是本人或会话成员才能下**（权限校验见 §6）。
- **兜底 invoke base64**：移动端不便建下载链接时，`im_get_file` 可返回 base64 让前端 `a[download]` 保存，与上传口径对称。
- **推荐优先 GET**，大文件避免 base64 4/3 膨胀 + 内存峰值。

---

## 5. 前端 UI（daisyUI）

新增两块，复用现有组件与移动端布局（参考 lan-web-plan.md / mobile-audit.md）。

### 5.1 会话列表 + 聊天窗（新页面/分组）
- 侧边栏新增「消息」分组（Web 桌面）或「消息/聊天」入口（移动端底部或抽屉）。**不放底部 Tab**，保持现状。
- **ConversationList**：
  - 显示会话、对方用户名、最后一条消息摘要、未读红点。
  - 顶部「全部用户」按钮打开 `im_get_users` 弹窗，点用户即发起新会话（`im_get_messages` 空则新建）。
  - 在线用户显示绿点。
- **ChatWindow**：
  - 气泡列表（自己右绿、对方左灰），顶部对方名 + 在线态。
  - 输入框 + 发送；文件按钮走 `im_send_file_*` 分片，显示进度条，支持取消。
  - 滚动到底自动 `im_mark_read`；顶部下拉 `im_get_messages(beforeId)` 翻页。
  - 文件消息卡片：文件名/大小/状态，点击下载（GET 或 base64）。
- **复用点**：`umarkdown/renderMarkdown`、现有 modal/menu/avatar 组件、`src/utils/tauri-api.ts` 的 `isTauri()/invoke()/listen()`——IM 命令与事件完全走同一套，零改桥。

### 5.2 状态管理
- 新建 `src/stores/im.ts`（若用现有 store 模式）：会话列表、当前会话消息流、上传进度 Map、未读计数。
- `listen('im:message')` 更新当前会话或累加未读数；`listen('im:file')` 更新上传/下载进度。

---

## 6. 权限与安全

- 所有 `im_get_messages` / `im_get_file` / `im_get_conversations` 校验：**当前用户必须是该会话的 user_a 或 user_b**，否则 403。
- `im_send_message / start / chunk / complete` 校验 `toUserId` 存在（查 `web_users`），且不等于自己。
- 上传分片大小限制：单 chunk base64 解码后 ≤ 2MB，累计 `file_size` ≤100MB（在 `start` 时拒绝超限）。
- 文件权限：`im_get_file` 只允许 uploader 或 conversation 对端下载（OCR 无；接收通过会话校验）。

---

## 7. 任务分解（有序，每步可验证）

| # | 任务 | 涉及文件 | 验证 |
|---|---|---|---|
| 1 | 建 IM 表 + `init_im_tables` 挂入 `init_db` | `core/src/db/mod.rs`, `core/src/db/im.rs`(新) | 启动建表、`sqlite3` 查表/索引存在 |
| 2 | EventBus 加 per-user 通道 + `online_users/emit_to_user` | `webserver/src/events.rs`, `webserver/src/state.rs` | 单元测试：emit_to_user 只见目标与多端 |
| 3 | ws.rs 解析 claims.sub 注册入用户通道、断连注销 | `webserver/src/ws.rs` | 两条 WS：定向只收到自己的 im:xx |
| 4 | core 命令 `commands_im.rs`：会话/消息/发送/在线 | `core/src/commands_im.rs`(新), dispatch.rs | 命令调用收放正确、历史翻页正确 |
| 5 | 文件分片命令（start/chunk/complete/cancel/get_file） | 同 4 + 存储目录 | 分片断点续传、sha256 校验、超限拒绝 |
| 6 | 前端会话列表 + 聊天窗 + 文件收发 UI | `src/...`(新组件/store), im 事件 listen | 手机登录发给电脑用户文本/文件实时出 |
| 7 | 联调：离线补推 + 多端 + 权限 + 断线重连 | 全栈 | 离线发→上线拉到 + 收到补推；他人不能读 |

依赖：1→2→3 顺序（推送依赖建表与注册），4/5 可并行（依赖 1），6 依赖 4/5，7 收尾。

---

## 8. 风险与对策

| 风险 | 影响 | 对策 |
|---|---|---|
| 多用户并发写 SQLite | 单写锁，IM 高频写可能卡顿 | 消息是顺序少量插入，量大时批量 `INSERT` 事务；index 精确；必要时分库。100MB 分片写盘不受 DB 锁影响（文件系统） |
| 文件磁盘占用 | 多人传文件撑爆磁盘 | `im_send_file_start` 限 100MB；`cancel/failed` 即删；提供 `im_list_files` 清理旧文件（可后续） |
| WS 重连丢事件 | 离线/半途断线消息丢 | 以库为准：事件只是"实时提醒"，离线靠 `im_get_messages` 拉历史；`im_send_file_chunk` 幂等续传 |
| 与现有 LAN 功能的关系 | 表名/语义冲突 | **并存**：LAN 是设备级局域网协作（lan.rs），IM 是用户级服务器中转；新表加 `im_` 前缀隔离，二者无交互 |
| 多端同时在线同账号 | 推送/已读语义模糊 | broadcast Sender 天然多端；seen 以 "至少一端在线" 判定送达，已读以 messageId 游标覆盖 |
| base64 膨胀 + 高并发内存 | 大文件内存峰值 | 优先 GET 流式下载；chunk 1MB 批次；`im_send_file_chunk` 用 streaming write 不全量驻内存 |

---

## 9. 附：关键文件路径索引

- 表构建：`core/src/db/mod.rs:21 init_db` 挂 `im::init_im_tables`；仿 `core/src/db/lan.rs`
- 命令：`core/src/commands_im.rs`（新）；接线 `webserver/src/dispatch.rs`（仿 `commands_lan` 导入）
- 定向推送：`webserver/src/events.rs`（扩展 EventBus）、`webserver/src/ws.rs`（注册/注销）
- 存储目录：`data_dir/im/<fileId>.<ext>`（与记账 receipt、data_backup 的 zip 同类）
- 前端分发：`src/utils/tauri-api.ts` 的 `invoke()`/`listen()` 直接复用；组件仿现有 daisyUI 列表/弹窗