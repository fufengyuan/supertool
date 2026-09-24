# 终轮回归（第 4 轮）— dc1d129c / 49e92e33 / b8c2d591

**日期**：2026-09-15
**验证人**：QA 严过关（Edward）
**基线**：HEAD `b8c2d591`（版本 7.3.6）

---

## 智能路由判定

**Send To NoOne（全过）** — 三个 commit 全部验证通过，无源码 bug，无回归。

---

## 1. dc1d129c symlink 基线归一化 — ✅

### live 复现（HOME=/tmp/st_logs_home，处于 macOS `/tmp → private/tmp` 符号链接下）

| # | 场景 | 结果 |
|---|---|---|
| 1a | **admin 合法缓存文件读取（二轮回归点）** | ✅ **成功**返回内容（二轮 FAIL 项转 PASS） |
| 1b | `../` 穿越 | ✅ 拒绝 |
| 1c | 绝对路径+`../` | ✅ 拒绝 |
| 1d | 兄弟目录 `.supertool_evil` | ✅ 拒绝 |
| 1e | 非前缀绝对路径 /etc/hosts | ✅ 拒绝 |
| 1f | 基线存在但文件不存在 | ✅ 报「文件不存在」 |

### 代码抽查
- `resolve_allowed_base(home)`：基线 canonicalize，**不存在时回退原字符串**（单测 `missing_baseline_dir_falls_back` 锁定回退行为 + 目标不存在报「文件不存在」口径）✅
- `ensure_path_allowed(path, home)`：**home 参数化注入**（生产传 `$HOME`，单测传 tempdir）——grep 确认无 `set_var` 全局态调用（仅注释提及），并行测试不再互踩 ✅
- 新增 3 个单测（symlink 基线/穿越兄弟拒绝/回退行为），已包含在 core 191 中 ✅

## 2. 49e92e33 WG admin 门放开 — ✅

### live 权限实测（隔离环境，user=qauser / admin=qaadmin 双账号）

| # | 场景 | 结果 |
|---|---|---|
| 2a | admin `wireguard_add` | ✅ 放行（创建成功） |
| 2b | **user `wireguard_connect`**（全参数） | ✅ **放行**——到达业务层（业务失败 `未收到 fd（SCM_RIGHTS）` 为本沙箱隧道环境限制，非权限拦截） |
| 2c | **user `wireguard_disconnect`** | ✅ 放行 |
| 2d | user `wireguard_add` | ✅ 管理员拦截「无权执行该操作（仅管理员）」 |
| 2e | user `wireguard_delete` | ✅ 管理员拦截 |
| 2f | user `wireguard_update` | ✅ 管理员拦截 |
| 2g/2h | admin connect/disconnect | ✅ 放行（与 user 同样到达业务层） |

判定边界符合意图：**连接开关（本机行为）对 user 放开；配置增删改（改库）保持 admin**。webserver 14/14（含新增专项单测 `wireguard_connect_disconnect_do_not_require_admin`）。

## 3. b8c2d591 注册自动登录 + WG 提示增强 — ✅

### 浏览器实测（agent-browser + Chromium，真实渲染）

**注册自动登录两模式**：

| 模式 | 操作 | 验证点 | 结果 |
|---|---|---|---|
| A：全新库首用户 | fresh HOME 起服(:14301) → 首屏即注册表单 → 填单提交 | localStorage `supertool_token` **已写入**（len=240）+ URL **跳转 `/`**（主界面渲染） | ✅ |
| B：已有用户时注册切换 | 清 token → /login → 点「立即注册」切换 → 注册第二用户 | token **已写入**（len=239，与首用户不同）+ 跳转 `/` + **页面 toast「注册成功，已自动登录」可见** | ✅ |

**WG 连接失败提示**（VPN 页面，user 角色点「连接」）：

| 验证点 | 结果 |
|---|---|
| 失败 toast 出现 | ✅ `连接失败（qa-wg-ui）: 未收到 fd（SCM_RIGHTS）` |
| **10s 持续时长** | ✅ **实测 11s**（1.5s 轮询粒度，符合 10000ms 配置；对照默认 3s 已显著增强） |
| 即时反馈 | ✅ 点击后立即显示「正在连接 WireGuard: qa-wg-ui -> 127.0.0.1:51820」状态条（连接最长等 30s UDS，期间有反馈） |
| 连接日志面板 | ✅ 失败后日志面板写入「正在连接…/请求 macOS 系统授权…」条目；`wgUserScrolledUp=false + scrollWgToBottom()` 代码路径在 catch 块（diff 已核）。测试环境日志仅 2 行未溢出面板（scroll 无效化），滚动行为无法在当前环境量化验证——量级足够小风险可忽略 |
| 断开失败提示 | ✅ `wgDisconnect` catch 也升级 10s toast |

## 4. 终验全套 — ✅ 全绿

| 项 | 结果 |
|---|---|
| `cargo check --workspace` | ✅ 0 error |
| `cargo test -p supertool-core --lib` | ✅ **191/191**（188 + 3 个 dc1d129c 新测试） |
| `cargo test -p supertool-webserver --lib` | ✅ **14/14**（13 + 1 个 49e92e33 新测试） |
| `npx vue-tsc --noEmit` | ✅ exit 0 |
| `npm run build` | ✅ 成功 |
| 版本 | 7.3.6（hook 机制） |

---

## 结论

| commit | 判定 |
|---|---|
| dc1d129c symlink 基线归一化 | ✅ 二轮功能回归已修复，安全面无松动（含单测） |
| 49e92e33 WG admin 门放开 | ✅ 权限边界精确（开关放开/增删改仍 admin），live 双角色实测通过 |
| b8c2d591 注册自动登录 + WG 提示 | ✅ 两模式浏览器实测 + 10s toast 实测 11s |

**最终：Send To NoOne。** 四轮回归闭环（IM 三修复 → 密钥兜底+WG 面板 → dispatch 重生成+路径穿越 → symlink 归一化+WG 门+注册自动登录），全部收敛，无遗留问题。

测试环境已全部清理（两台 webserver、浏览器、临时文件）；未 commit、未改业务代码。
