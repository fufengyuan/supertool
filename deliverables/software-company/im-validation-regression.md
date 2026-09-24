# 多用户 IM 修复 — 回归验证报告

**日期**：2026-09-12
**验证人**：QA 严过关（Edward）
**对象**：工程师对 IM 的三个修复
**判定**：**Send To NoOne — 全部通过，无新回归**

---

## 智能路由判定

**Send To NoOne（全过）** — 三个修复均验证有效，且原有功能未被破坏。

## 回归结果总览

| 修复项 | 结果 | 证据 |
|---|---|---|
| Bug#1 conversation_id 归一化 | ✅ | 10 对会话（含 A>B 4 对 + A<B 6 对）读历史/会话列表/convId 一致性全过 |
| Bug#2 发送方 WS 回显 | ✅ | A 连 WS 后发文本收到自己 `im:message` 1 帧；发文件完成也收到 `im:message(file)` 1 帧 |
| Bug#3 翻页 rowid 游标 | ✅ | 60 条同秒插入，limit 50 → 第一页 50 + 第二页 12，去重 62 条（不重不漏） |
| 回归：原有功能未破坏 | ✅ | 定向隔离、文件分片/断点/sha256/100MB、下载权限、离线补推、在线状态全过 |

---

## 逐项证据

### 1. Bug#1 conversation_id 归一化 — ✅

源码确认（`core/src/db/im.rs:117-123`）：
```rust
pub fn conversation_id(a: &str, b: &str) -> String {
    // 必须归一化（较小 id 固定在前），与 upsert/get_conversation 一致
    let (min, max) = normalize_pair(a, b);
    format!("im_conv_{}_{}", min, max)
}
```

**确定性复现（10 对用户，含 A>B 与 A<B）**：
```
ids: r1=69cda76f r2=a49293e1 r3=b2c5b3af r4=e28c5e1b r5=147588ab
共 10 对（A<B:6, A>B:4），全过: True
```
每对验证：B 用 send 返回的 convId 读历史 OK、会话列表 lastMessage 摘要正确、send 返回 convId == B 侧会话 id。**之前 50% 崩坏的 A>B 场景现在全过。**

### 2. Bug#2 发送方 WS 回显 — ✅

源码确认（`webserver/src/dispatch.rs:1170-1177`）：`im_send_message` 同时 `emit_to_user(to_user_id)` 和 `emit_to_user(me)`。

实测：
```
Bug2 文本: A回显帧=1 (应≥1), B收到帧=1   ✅
Bug2 文件: A收到 im:message(file)=1 (应≥1)   ✅
```

### 3. Bug#3 翻页 rowid 游标 — ✅

源码确认（`core/src/db/im.rs:295-349`）：改为 `WHERE rowid < ?2 ORDER BY rowid DESC` 单调游标，不再用 UUID id 比较。

实测（60 条**同秒**插入，正是之前崩坏的场景）：
```
Bug3 翻页: 第一页=50, 第二页=12, 去重=62 (应50+≥11去重≥61)   ✅
```
不重不漏。单测 `pagination_stable_with_same_timestamp` 也通过（11 个 im 单测全过）。

### 4. 回归原有功能（完整 e2e 32/32）

用 `/tmp/test_im_verify.py` 全量重跑：

```
验收1 发文本+定向推送  1a/1a'/1b(发送方回显)/1c/1d(C隔离)  PASS
验收2 会话与消息       2a/2b(lastMsg)/2c(未读)/2d(读消息)   PASS
验收3 在线状态         3a/3b                                  PASS
验收4 文件分片         4a-4h(1MB/幂等/断点/sha256/complete)   PASS
验收5 下载权限         5a(成员200)/5b(第三方403)/5c(匿名401)  PASS
验收6 读权限           6a(C被拒)/6b/6c                        PASS
边界  翻页60条         B1/B2/B3/B4                            PASS
边界  200MB超限        B5                                     PASS
边界  离线补推         B6/B7                                  PASS
===== 汇总: 通过 32/32；失败 0 =====
```

**附加确定性验证（文件下载含 A>B 会话）**：10 对全部 `接收方下载200+内容对=True, 第三方403=True`。

---

## 编译/单测
- `cargo test -p supertool-core --lib im` → 11 个 IM 相关单测全过（含新增 `pagination_stable_with_same_timestamp`）
- `cargo build --release -p stool` → 0 错

## 环境清理
- 测试服务器已停（:14299）；teammate 的 :14200 服务未受影响。
- **未 commit、未改业务代码**，仅验证。

---

## 结论

三个修复全部有效，无新回归。IM 后端可进入前端 UI 联调阶段。
