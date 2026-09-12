# SuperTool Web 端：架构与移动端适配

> 2026-09-11。Web 端改造第一阶段（脚手架/认证/命令分发/双模式/移动端导航/数据隔离）。

## 1. 整体架构

```
浏览器（桌面/手机）
  │ HTTP(POST /api/invoke) + WS(事件桥)
  ▼
webserver/（Axum 0.7，独立 crate，仅依赖 supertool-core）
  ├─ lib.rs          路由总装：/api/*（鉴权）、/api/auth/*（公开）、/ws、静态资源
  ├─ auth.rs         JWT + scrypt 密码哈希 + web_users 表 + 首用户自动 admin + 鉴权中间件
  ├─ ownership.rs    数据隔离（web_ownership 表，非侵入式）
  ├─ dispatch.rs     通用命令分发（cmd→CoreService 方法映射，~60 核心命令）
  ├─ static_files.rs rust_embed 嵌入 dist/ + SPA fallback
  ├─ ws.rs            WS 事件通道（token 鉴权 + EventBus 广播）
  ├─ events.rs       EventBus + 写命令→Tauri 同名事件映射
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

- 全量 **368** 个 Tauri 命令（29 模块）。
- Web 端已实现 **~357/368**（97%）。三级调度链：`dispatch_generated.rs`（gen_dispatch_v2.py，纯 `core.method()` 直通）→ `dispatch_verbatim.rs`（gen_verbatim.py，**函数体逐字移植 + core 模块直调**）→ `dispatch.rs`（手写复杂命令/带 sink 命令）。剩余 11 个均属合理边界（GUI 悬浮窗/安全/提权）。
- **SSH 终端（2026-09-12 收口）**：`create/read/write/resize/close/is_active` 6 命令直调 core PTY 会话（`logic/ssh.rs` 终端池单例，Web 与桌面共享）。**前端 xterm `TerminalPanel.vue` 零改动**——桌面端本就是 200ms 轮询 `readTerminal` 拉模式（非阻塞读缓冲），Web 走 HTTP invoke 语义等价。真 SSH 端到端验证：本机 sshd(2222+密钥) 容器替代，`echo STOOL_WEB_PTY_42` 回显确认命令真实执行、resize/active/close 全过。
- **逐字移植生成器 `scripts/gen_verbatim.py`（第七轮新增，是"不缩水"的正解）**：不重新翻译逻辑——函数体原样复制，仅 `core.`→`state.core.`、业务参数按 TYPE_MAP 从 camelCase args 绑定、剥顶层 log:: 语句。三重安全闸门：① BANNED_IN_BODY 正则拦 emit/AppHandle/crate::私有池/本地helper ② 返回类型必须 `Result<Value>` ③ 参数类型必须在 TYPE_MAP。**编译器兜底**：漏判的私有符号引用直接编译失败（实测靠此揪出 get_es/stop_stream_by_id）。支持两种 core 直调模式：纯参数直达（database/es）+ 带 `&CoreService` 首参（cicd 下沉后）。
- **共享命令层下沉（7 模块已完成）**：
  - `core/src/commands_database.rs`（51命令+24helper，3452行）——tauri 薄壳，QA 回归 51/51 签名一致 + 173 测试全过
  - `core/src/commands_es.rs`（17命令）、`core/src/commands_cicd.rs`（27命令含 deploy/cancel/rollback 写侧 + DeploySink WS 流式）
  - `core/src/commands_alert.rs`（13命令）、`core/src/commands_git_sync.rs`（5命令）、`core/src/commands_data_backup.rs`（6命令，对话框逻辑留 tauri 壳、core 提供 path_str 无对话框版供 Web 用）、`core/src/commands_logs.rs`（12命令含流式 LogStreamSink）
  - 连接池两端共享：ES_POOL→core::es，REDIS 池→core::db_pool
- **剩余未收口（25 命令，分类）**：GUI 专用 12（floating_todo 悬浮窗 4 / terminal PTY 7 / install_cli / image_remove_bg，terminal 需 WS 双向 PTY 里程碑）、安全/提权 7（加密密钥读/轮换、git_raw_command、git_get_file_at_revision、wireguard_passwordless_*）、SFTP 进度 2（需 WS 或 core 回调）、fetch_page_content_js（webview JS 渲染 GUI 专用）、export_data（对话框版，Web 走 core 无对话框版）、read_log_cache_file（任意路径=安全洞）。
- **生成器 `scripts/gen_dispatch_v2.py`**：解析 tauri command 函数体，只收录「语句序列 = 可选 `let params = json!({...})` 组参 + 恰好一条 `core.xxx().await` 调用」的纯直通命令（core 与 `.method`/`.await` 之间允许任意换行缩进——rustfmt 风格），参数按类型映射提取（实参引用与 json 值白名单严格校验，任何不满足者跳过手写）。产物勿手改，重跑即覆盖；`dispatch_generated` 用哨兵错误串表示"未命中"，回落后续链。
- **参数 key 校验 `scripts/check_dispatch_args.py`**：交叉比对三张 dispatch 表取参 key 与 tauri 命令签名（camelCase），防 Web 模式静默丢参。已修复 5 处历史错误（update_todo 的 params、delete_server 的 serverId、update_note/update_note_group 的 updates、get_accounting_stats 的 params）。
- **数据隔离联动**：往生成表加个人数据命令（如 get_todos、create_repeat_instance、delete_many）必须同步登记 `dispatch.rs` 的隔离三表 + 特判后置认领，否则隔离失效。gen 脚本会跳过与手写重复的命令，避免覆盖已登记的隔离。

## 5. 前端双模式

- `src/utils/tauri-api.ts`：`isTauri()`（判 `window.__TAURI_INTERNALS__`）分流；Web 走 `fetch('/api/invoke')`；`listen` Web 端走 /ws 事件桥（见下）；token 存 localStorage（`supertool_token`）。
- 路由守卫（`src/router/index.ts`）：Web 模式无 token → `/login`。Tauri 模式直接放行。
- 登录页 `src/views/auth/LoginPage.vue`：无用户时自动切注册（首用户=admin）。
- main.ts 的 Tauri 日志桥接在 Web 模式短路。

## 5.5 WS 事件桥（2026-09-11 实现）

- 浏览器 WS 无法带 Authorization 头 → 握手走 `GET /ws?token=<jwt>`，与 REST 同一 `verify_token`；失败返回 401 拒升级。
- 后端：`events.rs` `EventBus`（tokio broadcast）+ `write_events_for(cmd)` 映射；dispatch 写命令成功后广播桌面端**同名同 payload** 事件（todos-changed / tags-changed / data-changed{type:cicd}）。未命中映射的命令不广播。
- 前端：`webListen` 单连接多路复用，收 `{event,payload}` 帧构造 `{event, payload}` 事件对象分发，回调口径与 Tauri `EventObject` 完全一致；断线 3s 自动重连（有活跃监听者时）。**跨用户广播**：任何登录用户的写操作都会推给所有连接（与桌面全局 emit 语义一致，前端 handler 通常只做 refetch）。
- 待扩展：终端/部署进度/日志流属会话级双向流，在 ws.rs 加消息路由（勿复用全局 EventBus）。

## 6. 移动端适配

- 断点 `md`(768px)。桌面=侧边栏不变；移动=隐藏侧栏，**底部横向滚动 Tab**——与桌面侧栏**同一份菜单数据源**（`navGroups` 拍平为 `flatNavItems`，13 项：12 菜单 + 更多功能），名称/顺序/图标零差异（2026-09-12 重构，删除了旧"5 固定 Tab + 更多抽屉"双轨导航）。滚动条隐藏但可滚（`.mobile-nav-scroll`）。
- 退出登录入口在 **设置页 → 通用 → 账户卡片**（仅 Web 模式渲染，`v-if="webUser"`）。
- 全局样式（styles.css）：移动触控目标 ≥44px、iOS 输入 16px 防聚焦缩放、`100dvh`、安全区域 `env(safe-area-inset-bottom)`、双击禁选仅桌面生效。
- main 区移动端 `pb-20` 给底部 Tab 让位。
- **页面级适配（2026-09-12 完成）**：13 个主页面全部加响应式。两类根因统一处理：① 固定像素侧栏 → `max-md:hidden md:w-XXX` 或同页 `max-md:flex-col` 上下堆叠（未新造未接线按钮，侧栏交互全保留）；② `overflow-hidden` 包裹超宽表格 → `overflow-x-auto md:overflow-hidden` + 表格 `min-w-[Npx] md:min-w-0`。弹窗一律 `w-[95vw] md:w-[Npx]`（**修正了 `max-sm:!w-[95vw]` 在 641-767px 失效的陷阱**）。
- **真实浏览器验收**：agent-browser 375/414/768 三档逐页测 `scrollWidth == innerWidth`，13 页全部无横向溢出（2026-09-12）。已适配范式：`DevTools.vue`（全响应式）。
- 待验证：真实窄屏触控手感（本机 Chrome 移动视口已过，未做 iOS Safari / Android 实机）。

## 7. 安全审查结论

- ✅ 参数化 SQL、鉴权全覆盖、scrypt、Bearer header（天然免疫 CSRF）
- ✅ **已加固（2026-09-12）**：登录/注册内存限流（自研零重依赖，带 `retain` 清理防泄漏；登录按 IP+用户名 10 次/5min、注册按 IP 5 次/5min，超限 429）、HTTP 安全头（`nosniff`/`X-Frame-Options: DENY`/`Referrer-Policy`/CSP；本地 http 不加 HSTS）、敏感命令 admin-only 白名单（集中在 `webserver/src/security.rs::requires_admin`，非 admin 返 403）。
- ⚠️ 待评估：Web 端命令执行的是**服务端**的 SSH/文件/部署——多用户实例部署前需评估命令白名单粒度与审批策略（当前已按 admin/user 分级，日常功能不误伤）。

## 8. 遗留 TODO 清单

1. ~~命令映射~~ ✅ **已完成 357/368（97%）**：7 模块下沉 core + 终端 6 命令，tauri 薄壳化，生成器三级链。剩余 11 个属合理边界（GUI 悬浮窗 4/安全提权 7）。
2. ~~WebSocket 会话层：终端~~ ✅ **终端已收口**（无需 WS：前端本来就是 200ms 轮询拉模式，HTTP 等价）；日志流（events 桥已完成 ✅）。
3. ~~页面移动端精调（13 页）~~ ✅ **已完成**（375/414/768 实测无溢出）。
4. 文件类：备份导出下载（桌面弹框，Web 走 core path 版）、导入上传。
5. ~~安全：限流 / 安全头 / 命令白名单~~ ✅ **已完成**（限流 + 安全头 + admin-only 白名单）。
6. ~_listen 接 WS~~（已完成：事件桥 WS，页面写操作后自动刷新恢复）
7. ~~多用户 IM~~ ✅ **已完成（2026-09-12）**：手机/电脑登录不同账号互发消息和文件（服务器中转、跨网、替代微信）→ `/messages` 页。

## 9. 多用户 IM（2026-09-12）

- **定位**：用户级（JWT 账号），与 LAN（设备级）并存。服务器中转——WebSocket 连 SuperTool 服务器，消息/文件存库再定向推给对方，手机 4G/家、电脑公司都可互发，跨网可用。
- **数据**：3 表 `im_conversations`/`im_messages`/`im_files`（core/src/db/im.rs，新表 `im_` 前缀与 LAN 隔离）。
- **定向推送**：EventBus 扩展 per-user 通道（`HashMap<user_id, broadcast::Sender>`），`im:*` 事件按用户定向，存量全局广播不动；WS 握手按 JWT `sub` 注册/注销（弱引用 conn_id）。
- **命令 11 个**：im_get_users / get_conversations / get_messages(翻页) / send_message / mark_read / get_online_users / send_file_start·chunk·complete·cancel / get_file。
- **文件**：≤100MB，1MB base64 分片、按 (fileId,index) 幂等、断点续传(receivedIndexes)、sha256 校验；存储 `data_dir/im/<fileId>.<ext>`（禁用户原始名防穿越）；下载 `GET /api/im/file/:fileId`（会话成员校验）。
- **桌面端决策**：桌面端不挂 im_*（无 WS 通道/无 web_users 身份/不连 webserver 3 条硬阻断），LAN 服务桌面内网、IM 服务 Web 跨网，功能分工清晰。前端 ImView 在桌面端提示 IM 需 Web 登录。
