# 密钥兜底 + WG 详情面板 — 回归验证报告

**日期**：2026-09-15
**验证人**：QA 严过关（Edward）
**对象**：`8122edb1`（try_decrypt_password 内置密钥兜底）+ `d3f9fe43`（WG 详情面板与免密提示）
**基线**：HEAD `373fdd75`（含其后的 IM 桌面端身份修复）

---

## 智能路由判定

**Send To QA（已自修一处测试问题）→ 其余全过。**

产品代码两个 commit 验证通过、无源码 bug；发现**新增 fallback 测试引发并行测试竞态**（`cargo test --lib encryption` 并行下 6/6 必现失败），属测试基础设施问题，按路由规则由 QA 自修（`core/src/encryption.rs` +21 行纯测试代码：全部加密测试串行取 `TEST_KEY_LOCK`）。自修后 10/10 轮并行全过。

---

## 1. cargo test encryption（清单项①）

| 运行方式 | 修复前 | 自修后 |
|---|---|---|
| 单线程 `--test-threads=1` | 15/15 ✅ | 15/15 ✅ |
| 并行（默认） | **6/6 轮必现 1~3 个 FAILED**（aead::Error） | **10/10 轮 15/15 全过** ✅ |

**竞态根因**（测试问题，非产品问题）：`test_try_decrypt_builtin_key_fallback` 调 `set_custom_key_for_test()` 切换全局密钥；并行的 `test_encrypt_decrypt_special_chars`/`unicode`/`various_lengths`/`valid_roundtrip` 等同时用 `encrypt_password`/`decrypt_password` 读写 `active_key()` → A 密钥加密、B 密钥解密 → `aead::Error`。密钥世代切换测试此前只存在于 backup/ai_provider 模块（它们已按惯例取 `lock_test_key()`，见 encryption.rs L74 文档约定），本次是第一个落在 `encryption` 过滤范围内的切换型测试，邻接测试未取锁。

**QA 自修内容**（仅测试代码，未碰业务逻辑）：`core/src/encryption.rs` tests 模块新增 `key_guard()` helper，15 个测试统一在开头取锁串行。父提交（8122edb1~1）对照验证：父提交并行 6/6 轮 14/14 全过 → 竞态确由本 commit 的测试引入，非既有问题。

**新增 fallback 测试本体验证**：`test_try_decrypt_builtin_key_fallback` 通过——内置密钥加密的密文在自定义密钥生效时仍能解出明文（兜底生效），自定义密钥世代往返不受影响。**这正是线上世代错位事故的回归锁定用例。**

**全量**：`cargo test -p supertool-core --lib` → **188 passed / 0 failed**（团队清单里的"已知既有失败 nginx_parser 3 / nginx_generator 2 / settings 1"在当前 HEAD 已不复现，其间提交已修复，比预期更好）。

---

## 2. d3f9fe43 全局一致性审查（清单项②）

### ① WireGuardStatus 字段生命周期 — ✅ 闭环（含 2 个无害的卫生 nit）
`grep` 全量状态迁移点核对（core/src/logic/wireguard.rs）：
- 结构体定义 L30/L33（serde rename tunIp/peerEndpoint）✅
- `new()` L60-61 初始 None ✅
- `connect()` L147-152 设值（Address 去掩码 + peer_endpoint）✅
- `reset_state_if_connecting()` L285-286（connecting→disconnected 失败路径）清空 ✅
- `disconnect()` L318-319 清空 ✅

nit（不影响 UI，记录备查）：L599（`run_tunnel` 收尾）与 L914（`sync_tunnel_status` 镜像子进程断开）两条**异常退出路径**未清 tun_ip/peer_endpoint。因详情面板渲染条件是 `wgStatus.connected && showWgDetails`（断开后不渲染），且重连时 connect() 会重设——用户不可见、无实际影响。建议工程师下次顺手补两行，非必改。

### ② serde camelCase 与前端类型对齐 — ✅
core `#[serde(rename = "tunIp")]`/`"peerEndpoint"` ↔ VPNManager.vue 内联 `interface WgStatus` 追加 `tunIp?: string | null; peerEndpoint?: string | null`，模板 `wgStatus.tunIp`/`wgStatus.peerEndpoint` 取值一致。`vue-tsc --noEmit` 0 错佐证。

### ③ webserver 链路 — ✅ 自动透传、未被误改
`webserver/src/dispatch.rs` L978-981：`wireguard_get_status` → `serde_json::to_value(state.wg.get_status())` 直接序列化 core 状态，新字段自动带出；commit stat 确认未触碰 webserver 文件。

### ④ main.rs 注册 — ✅
`tauri/src/main.rs` L658-660：`wireguard_passwordless_status/install/uninstall` 三条已注册；tauri/src/commands/wireguard.rs L186-203 三个实现存在，status 返回 `{ installed: bool }` 与前端 `res?.installed` 解包一致；core 侧 `is_passwordless_installed/install_passwordless/uninstall_passwordless`（L670/698/766）齐全。

### ⑤ VPNManager.vue 面板细节 — ✅
- 断开按钮 `@click.stop="wgDisconnect"`：防触发外层展开/收起 ✅
- `fmtAgo` 本次新增实现（RFC3339→相对时间，空/解析失败回退"未握手"）✅
- `formatBytes` 既有实现（commit 前已存在并被状态条使用）✅
- `isTauri()` 守卫：`onMounted` 仅桌面端调 `loadWgPasswordless()`，Web 端 `wgPasswordless` 恒为 `null` → 琥珀条（`=== false`）与绿点徽标（`=== true`）都不渲染 ✅

---

## 3. vue-tsc + build（清单项③）

- `npx vue-tsc --noEmit` → **0 错误**（无输出）
- `npm run build` → **✓ built in 7.55s**（仅既有 INEFFECTIVE_DYNAMIC_IMPORT / PLUGIN_TIMINGS 警告，与本次改动无关）
- 工作区状态：`git status` 仅 `M core/src/encryption.rs`（我的测试自修）+ 未跟踪 `deliverables/`；ImView.vue 相关改动已在 `373fdd75` 提交，无遗留未提交前端改动。

---

## 4. 版本号（清单项④）

package.json / Cargo.toml / core/Cargo.toml 均为 **7.3.1**（feat→minor bump 后又有 patch 递进），post-commit hook 既有机制，符合预期，非问题。✅

---

## 结论

| 项 | 判定 |
|---|---|
| 8122edb1 密钥兜底（产品代码） | ✅ 通过，fallback 顺序正确（active_key → builtin → 原样），新测试锁定事故场景 |
| 8122edb1 附带测试 | ⚠️ 引入并行竞态 → **QA 已自修**（串行锁），10/10 轮全过 |
| d3f9fe43 WG 详情面板（5 项审查） | ✅ 全过（2 个无害卫生 nit 记录在案） |
| vue-tsc / build / workspace check | ✅ 全过 |
| 全量 core lib 测试 | ✅ 188/188 |

**最终：Send To NoOne**（测试竞态已由 QA 自修并验证；产品代码无需改动）。我的改动仅 `core/src/encryption.rs` 测试段 +21 行，未 commit，交由团队决定是否随下个提交带上。
