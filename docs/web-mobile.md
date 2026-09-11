# SuperTool Web 端：架构与移动端适配

> 2026-09-11。Web 端改造第一阶段（脚手架/认证/命令分发/双模式/移动端导航/数据隔离）。

## 1. 整体架构

```
浏览器（桌面/手机）
  │ HTTP(POST /api/invoke) + WS(占位)
  ▼
webserver/（Axum 0.7，独立 crate，仅依赖 supertool-core）
  ├─ lib.rs          路由总装：/api/*（鉴权）、/api/auth/*（公开）、/ws、静态资源
  ├─ auth.rs         JWT + scrypt 密码哈希 + web_users 表 + 首用户自动 admin + 鉴权中间件
  ├─ ownership.rs    数据隔离（web_ownership 表，非侵入式）
  ├─ dispatch.rs     通用命令分发（cmd→CoreService 方法映射，~60 核心命令）
  ├─ static_files.rs rust_embed 嵌入 dist/ + SPA fallback
  ├─ ws.rs           WebSocket 占位（echo）
  └─ state.rs/config.rs/error.rs
  ▼
core/（CoreService，唯一业务逻辑层，三端共用：Tauri/CLI/Web）
```

**启动**：`stool serve --host 0.0.0.0 --port 1420`。JWT 密钥走环境变量 `SUPERTOOL_JWT_SECRET`（生产必设）。
**单二进制**：前端 `npm run build` 产 dist/ → rust_embed 编译期嵌入。

## 2. 关键坑（勿回退）

| 坑 | 说明 |
|---|---|
| `web_users` 表名 | LAN 模块已有 `users` 表（name/ip/port/lastSeen/isOnline），Web 用户表必须用 `web_users` |
| 表名批量替换误吞 FROM | `FROM users`→`FROM web_users` 替换若漏写 FROM，`SELECT COUNT(*) web_users` 是恒返回 1 的聚合 → 首用户永远成不了 admin |
| Axum 0.7 catch-all | 写法 `*path`（不是 `{*path}`），且只能在路由末尾 |
| `Router<AppState>` merge | 静态路由必须返回 `Router<Arc<AppState>>` 才能与 API 路由 merge |
| `CoreService.db()` / `Database.conn()` | 均为私有字段 + pub 方法访问器，调用写 `conn()` 不是 `conn` |

## 3. 数据隔离设计

独立映射表 `web_ownership(table_name, row_id) → owner_id, is_public`，不动 core。

- admin：可见/可改全部；无 ownership 记录 = 默认仅 admin（保护桌面端存量数据）
- 普通用户：只见 owner=self 或 is_public=1；public 由 owner 自行设置（测试环境配置共享场景）
- **登记范围 = 个人数据**：todos / notes / accounting_records / mfa_secrets / weekly_reports / projects
- **不登记 = 运维配置全员共享**：servers、server_groups、cicd、db_connections、nginx、git、logs 预设、alert、wireguard、settings
- 新增隔离命令三处同步登记：`personal_list_table`（读过滤）/ `personal_create_spec`（新建认领）/ `personal_write_id_table`（改删校验）
- 管理命令：`web_set_public`（owner/admin 标记公开）、`web_transfer_owner`（仅 admin 划转无主数据）
- 列表过滤是**后处理**：core 全量读回后按可见 id 集合裁剪。SQLite 单机场景性能可接受；数据量大的表后续可下推 SQL

## 4. 命令映射现状与演进路线

- 全量 **368** 个 Tauri 命令（29 模块，`scripts/gen_dispatch.py` 解析统计）。
- Web 端已实现 **~60** 核心命令（覆盖左侧菜单页面的列表/新建/编辑/删除）；其余返回 `NOT_IMPLEMENTED`。
- **不能用脚本暴力生成**：command 调用模式五花八门（`core.method` 直调 / `core.db_read|db_write` 通用 CRUD / db_pool / es_client / 多 core 调用组合 / 带 AppHandle emit）。只有 ~120 个是纯 1:1 转发。
- **终态方案**：把 `tauri/src/commands/` 的业务处理逻辑下沉为共享 `commands` 层（参数去 `State<'_, CoreService>` 化），Tauri 与 webserver 各自包一层薄适配。分模块迁移，一次一类。

## 5. 前端双模式

- `src/utils/tauri-api.ts`：`isTauri()`（判 `window.__TAURI_INTERNALS__`）分流；Web 走 `fetch('/api/invoke')`；`listen` Web 端降级 no-op（后续 WS/SSE 接管）；token 存 localStorage（`supertool_token`）。
- 路由守卫（`src/router/index.ts`）：Web 模式无 token → `/login`。Tauri 模式直接放行。
- 登录页 `src/views/auth/LoginPage.vue`：无用户时自动切注册（首用户=admin）。
- main.ts 的 Tauri 日志桥接在 Web 模式短路。

## 6. 移动端适配

- 断点 `md`(768px)。桌面=侧边栏不变；移动=隐藏侧栏，**底部 5 Tab**（首页/任务/服务器/笔记/记账）+「更多」抽屉（全部 13 菜单项 + 更多功能/设置 + 用户信息/退出）。
- 全局样式（styles.css）：移动触控目标 ≥44px、iOS 输入 16px 防聚焦缩放、`100dvh`、安全区域 `env(safe-area-inset-bottom)`、双击禁选仅桌面生效。
- main 区移动端 `pb-20` 给底部 Tab 让位。
- **页面级适配待做**：Dashboard/服务器/CI/CD/日志/数据库/笔记/记账等表格与多列布局需逐页加响应式（`max-md:` 降单列、表格转卡片或横滚）。

## 7. 安全审查结论（第一阶段）

- ✅ 参数化 SQL、鉴权全覆盖、scrypt、Bearer header（天然免疫 CSRF）
- ⚠️ 待加固：登录/注册限流（brute-force）、HTTP 安全头、dispatch 白名单（命令越权——尤其本地文件/shell 类命令上线前必须按角色过滤）
- ⚠️ Web 端命令执行的是**服务端**的 SSH/文件/部署，用户输入的服务器地址等属高危——多用户实例部署前需评估命令白名单与审批策略

## 8. 遗留 TODO 清单

1. 命令映射：共享 commands 层迁移（按模块：projects→todos→servers→notes→accounting→weekly→audit→settings 已完成核心；待 database/es/git/logs/cicd/nginx/wireguard/terminal/lan/assistant/alert/fetch/backup）
2. WebSocket：终端（xterm.js）、日志流、部署进度事件流；事件总线（data-changed 等 Tauri emit 的镜像推送）
3. 页面移动端精调（13 页）
4. 文件类：备份导出下载、记账小票上传、导入上传
5. 安全：限流 / 安全头 / 命令白名单
6. `listen` 事件在 Web 端接 WS/SSE（目前 no-op，跨页刷新依赖轮询的页面不受影响）
