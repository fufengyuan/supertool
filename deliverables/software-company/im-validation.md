# 多用户 IM（消息+文件）后端 — 验证报告

**日期**：2026-09-12
**验证人**：QA 严过关（Edward）
**对象**：`core/src/db/im.rs` + `core/src/commands_im.rs` + `webserver/{dispatch.rs, events.rs, ws.rs, im_download.rs}`
**构建**：`cargo build --release -p stool`；`HOME=/tmp/st_im_home` 隔离数据目录起服（`:14299`）
**脚本**：`/tmp/test_im_verify.py`（含 `websocket-client` + `requests`）

---

## 智能路由判定

**Send To: software-engineer（发现 2 个源码 bug，其中 1 个是阻断性）**

IM 后端存在 **1 个阻断性 bug（约 50% 会话命中）+ 1 个功能缺口（发送方无 WS 回显）**。核心功能（消息落库、定向推送、文件分片上传/下载、权限隔离、在线状态）在**未命中 bug 的会话**上验证通过。

---

## 汇总

| 核心验收 | 结果 |
|---|---|
| 1. A→B 发文本 + 定向推送（B 收到、C 隔离） | ⚠️ B 收到✅ / **A 无发送方回显❌** / C 隔离✅ |
| 2. 会话与消息查询 | ❌ **conversation_id bug**（A>B 时崩溃） |
| 3. 在线状态 | ✅ |
| 4. 文件分片（1MB、幂等、断点续传、sha256、≤100MB） | ✅ |
| 5. 文件下载权限（成员可下、第三方 403） | ⚠️ 未命中 bug 时✅ / 命中 bug 时 B 也被 403 |
| 6. 读消息权限（C 读 A-B 会话被拒） | ✅ |
| 边界：离线补推 / 翻页 / 超限 | ⚠️ 离线✅ / 翻页命中 bug 失败 / 超限✅ |

---

## 核心验收 1-6（证据）

### 1. 发文本 + 定向推送
```
A 调 im_send_message{toUserId:B, content:"你好B"} → success:true
B 的 WS: 收到 im:message 1 帧，payload.message.content="你好B", senderId=me[A]  ✅
C 的 WS: 收到 im:message 0 帧（定向隔离）  ✅
A 的 WS: 收到 im:message 0 帧（【缺口】发送方无回显）  ❌
```
**证据**（B 收到的一帧 payload）：
```json
{"event":"im:message","payload":{"success":true,
  "message":{"senderName":"pA","type":"text","content":"HELLO-定向","senderId":"a075..."},
  "conversationId":"im_conv_...","receiverId":"c43d...","receiverName":"pB"}}
```

### 2. 会话与消息查询 — 【bug，见下】
未命中 bug 时（A<B）：lastMessage 摘要="你好B"✅、unread=1✅、消息可读✅
命中 bug 时（A>B）：**B 用 send 返回的 conversationId 读消息 → "会话不存在"**

### 3. 在线状态
```
im_get_users → userA/B/C 均 online=true（连了 WS） ✅
```

### 4. 文件分片
```
im_send_file_start{fileName:"test.txt",fileSize:28800,mime:"text/plain"}
  → {fileId:..., chunkSize:1048576(1MiB)}  ✅
im_send_file_chunk{index:0, chunkBase64} → receivedIndexes:[0]  ✅
重发 index0 → receivedIndexes:[0]（幂等，不重复计数）  ✅
多块上传序正确  ✅
im_send_file_complete{sha256} → 校验通过，status=completed  ✅
B 的 WS: 收到 im:file(action=completed) 1 帧  ✅
B 的 WS: 收到文件类 im:message 1 帧  ✅
```

### 5. 文件下载权限
未命中 bug 时：
```
B(成员) GET /api/im/file/:fileId → 200 且字节与上传完全一致  ✅
C(第三方) GET 同 URL → 403  ✅
匿名 GET → 401  ✅
```
命中 bug 时：B 也 403（因会话成员校验依赖 conversation_id 找到会话，而会话 id 断裂）。

### 6. 读消息权限
```
C 调 im_get_messages(A-B 会话) → {error:"无权访问该会话"}  ✅
C 调 im_get_file → {error:"无权下载该文件"}  ✅
B 调 im_get_file → success  (命中 bug 时失败)
```

---

## 阻断性 Bug #1：conversation_id 未归一化（约 50% 会话崩溃）

**位置**：`core/src/db/im.rs:117-120` `conversation_id(a,b)`
```rust
pub fn conversation_id(a: &str, b: &str) -> String {
    format!("im_conv_{}_{}", a, b)   // ❌ 未 normalize_pair
}
```
而 `upsert_conversation`（line 230）和 `get_conversation`（line 129）使用 `normalize_pair`（较小 id 放 user_a）。于是**会话 store 的 id 是归一化的 (min,max)**，但 `im_send_message_core`（commands_im.rs:179）和 `im_send_file_complete_core`（commands_im.rs:467）用**未归一化的** `conversation_id(me_id, to_user_id)` 计算并把消息插到**错误的会话 id** 下。

**触发条件**：`sender UUID > receiver UUID`（随机 UUID 约 50% 概率）。

**确定性复现**（6 对用户）：
```
x1->x2: A<B正常, send_conv=607522c0..., B侧conv=607522c0..., B读消息=OK
x1->x3: A<B正常, ... B读消息=OK
x1->x4: A<B正常, ... B读消息=OK
x2->x3: A>B(BUG), send_conv=cf16048d..., B侧conv=a35d24b7..., B读消息=FAIL:会话不存在
x2->x4: A>B(BUG), ... B读消息=FAIL:会话不存在
x3->x4: A>B(BUG), ... B读消息=FAIL:会话不存在
```

**影响链**：消息落库在错误会话下 → 收方用 send 返回的 conversationId 读消息报"会话不存在"、会话列表 last_msg/unread 读不到、文件下载的会话成员校验失败（B 也 403）、翻页对断开的会话全空。

**修复建议**（工程师做）：
```rust
pub fn conversation_id(a: &str, b: &str) -> String {
    let (min, max) = normalize_pair(a, b);
    format!("im_conv_{}_{}", min, max)
}
```
改这**一处**即可同时修 `im_send_message_core` 与 `im_send_file_complete_core`（两者都调它）。`conversation_id` 有 `#[cfg(test)]` 单测但未覆盖乱序对，建议加 `conversation_id("b","a") == conversation_id("a","b")` 断言。

---

## 功能缺口 #2：发送方无 WS 回显

**位置**：`webserver/src/dispatch.rs:1164-1176` `im_send_message`
```rust
// 只推给接收方
if state.events.is_online(&to_user_id) {
    state.events.emit_to_user(&to_user_id, "im:message", &msg_json);
}
Ok(result)
```
**未向发送方 `me` 推送**。任务验收第 1 条明确要求 "A 的 WS 收到 im:message（自己发的回显）"，用于多端同步（A 手机发 → A 电脑应实时出现同一条）。文件流程 `im_send_file_complete`（dispatch.rs:1237）也**无条件向 receiver 推 im:message**（无 is_online 判断），但同样不推 sender。

**修复建议**：`im_send_message` 同时 `emit_to_user(me, "im:message", &msg_json)`（或由前端用 send 返回值本地回显——但那样多端不同步，故推荐后端补推 sender）。

---

## 边界测试

| 项 | 结果 | 说明 |
|---|---|---|
| 离线补推 | ✅ 未命中 bug 时 | B 离线时 A 发→ B 上线 `im_get_messages` 拉到（库为准）；命中 bug 时拉不到 |
| 翻页（60 条 limit 50） | ⚠️ | 未命中 bug 时第一页 50 条✅、beforeId 第二页✅；命中 bug 时会话断开全空 |
| 文件 200MB 超限 | ✅ | `{error:"文件超过 100MB 上限"}` |

**翻页次级问题**（独立于 conversation bug，未命中 bug 时也观测到）：`get_messages`（im.rs:291-333）`ORDER BY created_at DESC, id DESC LIMIT limit` 然后 Rust 里 `if msg.id >= before_id { continue }`。因 UUID id 不按插入时间排序，且 created_at 秒级粒度可并列，当总量>limit 时游标跳过逻辑会错——同一批秒内插入的消息会因 id 乱序被错误 skip（曾观测到第二页返回一条无关旧消息 `m06`）。建议翻页改用 created_at/递增序号列做游标，或 id 采用可按时间排序的不变量。

---

## 测试环境清理
- 测试脚本：`/tmp/test_im_verify.py`（已修复解析 bug，可复跑）
- 测试服务器已停（`:14299`）；teammate 的 `:14200` 服务未受影响。
- **未 commit 任何业务改动**，仅验证，未改业务代码。

---

## 结论
- **未命中 bug 的会话**：文本互发、定向推送、在线状态、文件分片全链路、下载权限、读权限隔离、超限拒绝——**全部通过**，说明分片/推送/权限骨架正确。
- **阻断性 bug（conversation_id 未归一化）**：约 50% 会话（发送方 UUID 大于接收方）崩坏，必须修。
- **功能缺口（发送方 WS 回显缺失）**：违反验收第 1 条，建议补推 sender。
- 两处都有明确修复位置与建议，交给工程师寇豆码修复后我再做回归。