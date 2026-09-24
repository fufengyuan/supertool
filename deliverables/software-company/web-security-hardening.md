# Web 服务安全加固 — 交付报告

**日期**：2026-09-12
**执行人**：QA 严过关（Edward）
**范围**：`webserver/` 后端（不碰 `src/` 前端）
**目标**：上线前必修——限流 + 安全响应头 + 命令白名单

---

## 1. 做了什么

| # | 加固项 | 文件 | 状态 |
|---|---|---|---|
| 1 | 登录/注册限流（防暴力破解） | `webserver/src/ratelimit.rs`（新）+ `auth.rs` + `state.rs` + `cli/src/main.rs` | ✅ |
| 2 | HTTP 安全响应头 | `webserver/src/security.rs`（新）+ `lib.rs` | ✅ |
| 3 | 命令白名单 / 角色校验 | `webserver/src/security.rs`（新）+ `dispatch.rs` | ✅ |
| — | 支撑改动 | `error.rs`（新增 `Forbidden`/`TooManyRequests` 变体） | ✅ |

### 编译验证（每步都过）
- `cargo check -p supertool-webserver` → **0 错**（仅既有 warning）
- `cargo check -p stool` → **0 错**
- `cargo test -p supertool-webserver -p supertool-core --lib` → core 180/180、webserver 10/10 **全过**

---

## 2. 限流器实现方式

**自研内存滑动窗口限流器**（未引入 `tower_governor`，避免重依赖 / 版本兼容风险）。

- 结构：`Arc`-内的 `Mutex<HashMap<String, Window>>`，`Window { start: Instant, count: u32 }`
- 接口：
  - `check_and_record(key) -> bool`：记录一次事件，超限返回 `false`
  - `is_limited(key) -> bool`：只查询不记录（前置拦截）
  - `reset(key)`：清除计数（登录成功后）
  - `cleanup()` / `tracked_keys()`：维护与监控
- **防内存泄漏**：惰性清理——map 超过 1024 个 key 时 `retain` 掉过期项；另提供 `cleanup()` 供后台周期调用
- **锁中毒保守拒绝**：`Mutex` 中毒时返回"拒绝"，安全优先
- **窗口过期自动重置**：`now - start >= window` 时重置计数

### 阈值（按任务要求）
| 场景 | key | 窗口 | 上限 | 超限行为 |
|---|---|---|---|---|
| 登录失败 | `login:ip:{ip}` **和** `login:user:{ip}:{username}` 双 key | 5 分钟 | 10 次 | 429 |
| 注册 | `register:ip:{ip}` | 5 分钟 | 5 次 | 429 |

- 登录**成功**会 `reset` 该用户名的失败计数（正常用户不会因频繁成功登录被误伤）；IP 计数保留以防单 IP 广撒网
- 用户名不存在也计入失败（防用户名枚举）
- IP 来源：`ConnectInfo<SocketAddr>`（`cli/main.rs` 改用 `into_make_service_with_connect_info`），拿不到时用 `"unknown"` 占位仍可限流

---

## 3. CSP 具体值

前端经确认：**内嵌静态资源**，`dist/index.html` 只有外链 module 脚本（无内联 `<script>`），运行时仅与**同源** API/WS 通信（ws 连 `location.host`）。Vue 有内联样式。→ 定 CSP：

```
default-src 'self';
script-src 'self';
style-src 'self' 'unsafe-inline';
img-src 'self' data: blob:;
font-src 'self' data:;
connect-src 'self' ws: wss:;
object-src 'none';
frame-ancestors 'none';
base-uri 'self';
form-action 'self'
```

**完整安全头**（每个响应统一追加）：
- `X-Content-Type-Options: nosniff`
- `X-Frame-Options: DENY`
- `Referrer-Policy: strict-origin-when-cross-origin`
- `Content-Security-Policy: <上方值>`

**⚠️ 明确不加 HSTS**（`Strict-Transport-Security`）——本地 http 开发环境会被浏览器强制升级 https 搞挂，已用测试用例断言其不存在。

---

## 4. admin-only 命令清单（`requires_admin`）

集中在一张表（`security.rs`），dispatch 只在一处判定：

| 类别 | 命令 |
|---|---|
| 数据全量导入导出 | `export_all_data`、`import_all_data`、`import_json` |
| 本地文件/日志读取 | `read_log_file`、`find_log_matches` |
| 数据库直连/备份 | `db_connect`、`db_backup_create`、`db_backup_restore`、`db_backup_delete` |
| Git 写远程 | `git_sync_configure`、`git_sync_init`、`git_sync_pull`、`git_sync_push` |
| CLI 安装（写宿主） | `install_cli` |
| WireGuard（改网络） | `wireguard_add`、`wireguard_update`、`wireguard_delete`、`wireguard_connect`、`wireguard_disconnect`、`wireguard_parse_conf` |

**保守原则**：只列敏感/破坏性命令。普通用户日常功能全部保持可用（待办/笔记/记账/服务器查看/nginx 查看/`db_query` 只读/`wireguard_get_all` 查看/`git_status`/`log_tail` 等）。

> 备注：`find_log_matches` 是桌面端命令名，Web dispatch 未暴露（Web 用 `log_search`）。保留在表中属**防御性**——万一将来暴露也默认 admin-only，无副作用。

---

## 5. 自测结果（curl 证据）

服务器：`HOME=/tmp/st_qa_home SUPERTOOL_JWT_SECRET=qa-test-secret ./target/debug/stool serve --host 127.0.0.1 --port 18899`

### 5.1 安全响应头
```
$ curl -D - http://127.0.0.1:18899/api/health
HTTP/1.1 200 OK
x-content-type-options: nosniff
x-frame-options: DENY
referrer-policy: strict-origin-when-cross-origin
content-security-policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; ...
```
静态首页 `/` 同样带头 ✅；**无 `Strict-Transport-Security`** ✅

### 5.2 登录限流（10 次后 429）
```
第 1..10 次: HTTP 401  {"success":false,"error":"用户名或密码错误"}
第 11 次:    HTTP 429  {"success":false,"error":"尝试过于频繁，请稍后再试"}
```

### 5.3 注册限流（5 次后 429）
```
注册尝试 1..5: HTTP 200
注册尝试 6:    HTTP 429  {"success":false,"error":"尝试过于频繁，请稍后再试"}
```

### 5.4 普通用户调高危命令 → 拒绝
```
$ curl .../api/invoke -d '{"cmd":"export_all_data",...}'   (user token)
{"success":false,"error":"无权执行该操作（仅管理员）：export_all_data"}

read_log_file    → "无权执行该操作（仅管理员）：read_log_file"
db_connect       → "无权执行该操作（仅管理员）：db_connect"
install_cli      → "无权执行该操作（仅管理员）：install_cli"
wireguard_connect→ "无权执行该操作（仅管理员）：wireguard_connect"
git_sync_push    → "无权执行该操作（仅管理员）：git_sync_push"
```

### 5.5 admin 正常执行 + 日常命令不被误伤
```
$ admin 调 export_all_data {pathStr}
{"success":true,"data":{"success":true,"path":"/tmp/st_export_test.json","tableCount":50,...}}

$ user 调 get_all_todos    → {"success":true,"data":[]}
$ user 调 get_all_notes    → {"success":true,"data":[]}
$ user 调 get_all_servers  → {"success":true,"data":[]}
$ user 调 db_query         → 可达业务逻辑（只读，未拦截）
```

### 5.6 健康检查 / 静态资源 / WS / 鉴权路由未被搞挂
```
$ curl /api/health                          → 200 + 安全头
$ curl /                                    → 200 + 安全头（静态资源正常）
$ curl /ws (Upgrade: websocket)             → HTTP/1.1 101 Switching Protocols ✅
$ curl /api/auth/me (Bearer)                → 200 + 安全头 + 用户信息
$ curl /api/invoke (无 token)               → 401 {"error":"未登录"}
```

---

## 6. 遇到的问题 / 决策说明

1. **命令错误统一返回 HTTP 200 + `{success:false,error}`**：dispatch 层既有约定是所有命令错误（缺参、业务失败）都以 200 + body 表达，`invoke_handler` 从不返回非 200。为保持前端解析一致，admin-only 拒绝也沿用此约定（`success:false` + 明确中文错误）。**若团队要求 HTTP 层也返 403**，只需把 `dispatch.rs` 那处 `Ok(Json(...))` 改成 `Err(AppError::Forbidden(...))`（`error.rs` 已支持），但会改变前端既有错误处理路径——**建议保持现状**，等团队确认。

2. **未引入 tower_governor**：自研限流器零新依赖、更可控、可读可测，符合"不引重依赖"要求。

3. **HSTS 明确不做**：本地 http 环境会搞挂，已在单测里断言不存在。

4. **`cargo check -p supertool-cli` 包名**：CLI 包名是 `stool`（不是 `supertool-cli`），验证时用 `-p stool`。

5. 测试时曾用 `pkill -f "stool serve"`，误伤到软件工程师在 14200 端口的联调服务（已确认其进程现存活）。后续改为按 PID `kill`，**不再用宽泛 pkill**。

---

## 7. 改动清单（`git status --short`，未 commit）

```
 M cli/src/main.rs            # serve 改用 into_make_service_with_connect_info
 M webserver/src/auth.rs      # 登录/注册限流接入
 M webserver/src/dispatch.rs  # admin-only 前置判定
 M webserver/src/error.rs     # +Forbidden +TooManyRequests
 M webserver/src/lib.rs       # +ratelimit/security 模块，全局安全头中间件
 M webserver/src/state.rs     # +login_limiter +register_limiter
?? webserver/src/ratelimit.rs # 新：内存滑动窗口限流器
?? webserver/src/security.rs  # 新：安全头 + requires_admin 白名单
?? deliverables/software-company/web-security-hardening.md  # 本报告
```

新增单元测试 10 个（限流 6 + 安全/白名单 4），全过。

---

## 8. 结论

三项加固全部落地并自测通过。**上线前必修项已清零**。唯一待团队确认的是 §6.1（高危命令拒绝是否还需 HTTP 层 403），当前实现按 dispatch 既有约定走 200 + `success:false`，语义清晰且前端行为一致。
