# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

**SuperTool** — Cross-platform desktop operations management tool. Three-crate Rust workspace (`core`, `cli`, `tauri`) with Vue 3 frontend. CLI directly links to `supertool-core` shared library (zero UDS/HTTP).

## Development Commands

### Frontend / Tauri

```bash
pnpm dev                    # Vue dev server (port 1420)
pnpm build                  # Build Vue frontend (vue-tsc + vite)
pnpm tauri dev              # Tauri dev environment (frontend + backend)
pnpm lint                   # Run oxlint
pnpm lint:fix               # oxlint with auto-fix
pnpm format                 # Prettier
vue-tsc --noEmit            # TypeScript type checking

# 打包构建（使用 build.sh）
pnpm build:app              # CLI + Tauri 构建（不打包，native arch）
pnpm build:app:arm64        # CLI + Tauri 构建（arm64）
pnpm build:app:x64          # CLI + Tauri 构建（x64）
pnpm build:app:universal    # CLI + Tauri 构建（macOS universal）
pnpm build:pkg              # CLI + Tauri + 平台打包（自动检测 OS 生成 dmg/pkg/deb/exe）
pnpm build:pkg:arm64        # 同上，arm64
pnpm build:pkg:x64          # 同上，x64
pnpm build:pkg:universal    # 同上，macOS universal
```

### Rust / CLI

```bash
cargo check --workspace     # Full workspace compilation check (zero errors required)
cargo build --release       # Build all workspace crates
cd cli && cargo build --release       # CLI standalone (~12MB)
cd tauri && cargo build --release     # Tauri binary
```

### Testing

- No test framework is currently configured.

## Architecture

### Workspace Structure

```
Cargo.toml          # [workspace] members = ["core", "cli", "tauri"]
core/               # supertool-core — shared library (single source of truth)
cli/                # stool CLI — directly links to core, standalone
tauri/              # Tauri GUI — directly links to core, Vue 3 frontend
src/                # Vue 3 frontend source (tauri window content)
```

### Data Flow

```
stool CLI ──┐
            ├──▶ supertool-core (CoreService) ──▶ SQLite / SSH / MySQL / Redis / ...
Tauri GUI ──┘
```

Both CLI and GUI directly link to `supertool-core`. **No UDS, no HTTP middleware.**

### Core Library (`core/`)

```
core/src/
├── lib.rs              # Re-exports: db, encryption, logic
├── service.rs          # CoreService — main entry point for all operations
├── db/                 # SQLite data access (database, servers, cicd, projects, openvpn, wireguard, lan)
├── encryption/         # AES-256-GCM encryption/decryption
└── logic/              # Business logic
    ├── data_dir.rs         # Data directory resolution (~/.supertool or ~/.supertool_dir)
    ├── ssh.rs              # SSH connection management
    ├── cicd_deploy.rs      # Deployment engine
    ├── git.rs              # Git operations
    ├── openvpn.rs          # OpenVPN tunnel
    ├── wireguard.rs        # WireGuard tunnel
    ├── nginx.rs            # Nginx config
    └── log_sanitizer.rs    # Log desensitization
```

### CLI (`cli/`)

```
cli/src/
├── main.rs             # clap entry point + command dispatch
├── commands/           # Subcommands: todo, server, cicd, db, log, git
├── runtime.rs          # CliRuntime — manages DB connection and CoreService
├── types.rs            # clap CLI type definitions
├── output.rs           # Output formatting (print_json, print_error, print_success)
├── utils.rs            # shell_quote, is_dangerous_command, format_size
└── guide.rs            # Usage guide output
```

### Tauri GUI (`tauri/`)

```
tauri/
├── src/
│   ├── main.rs             # Tauri app entry
│   ├── lib.rs              # Tauri command library
│   └── commands/           # IPC command handlers (all use CoreService)
├── tauri.conf.json         # Tauri configuration
└── Cargo.toml              # version = "4.0.0", edition = "2024"
```

### Frontend (`src/`)

```
src/
├── main.ts             # Vue app entry (Pinia, i18n, router)
├── App.vue
├── router/             # Vue Router config
├── views/              # Page components
├── components/         # Reusable components
├── layouts/            # Layout components
├── stores/             # Pinia state management
├── utils/              # Utilities (i18n, settings, theme)
├── locales/            # zh-CN, en-US translations
└── assets/             # Static resources (CSS)
```

## Key Configuration

- **Versions**: All crates unified to `version = "4.0.0"`, `edition = "2024"`
- **Data Directory**: `~/.supertool/` (resolved via `data_dir::resolve_data_dir()`, supports `~/.supertool_dir` override)
- **Database**: SQLite at `~/.supertool/supertool.db`
- **Package Manager**: pnpm
- **Vite**: Fixed port 1420 for Tauri dev

## Important Notes

- **开发工具模块（`src/views/devtools/`）设计约定**：2026-08 完成 UI 重构——`DevTools.vue` 为网格卡片首页（分类分区 + 大图标卡片 + 顶部搜索，无侧栏/收藏/最近/折叠菜单）；所有工具页必须套用 `components/ToolPage.vue` 统一外壳（返回按钮 + 图标 + 标题 + 描述，`emit('back')` 返回列表）；应用型工具（如 ApiDebugger）用 `no-scroll` prop 自管理滚动。工具页统一布局模式：`bg-base-100 border rounded-xl` 卡片分区、`btn-primary/btn-outline/btn-ghost` 按钮分级、输入/输出双栏 `textarea font-mono bg-base-200/60`。新增工具需在 `DevToolRegistry.ts` 注册（含 id/icon/category/offline/keywords）并在 `DevTools.vue` 的 `toolComponents` 挂载。`useDevTools.ts`（收藏/最近/折叠）已弃用但被 `ToolCommandPalette.vue` 引用，勿删。历史上部分工具使用过失效 CSS 类（`tool-input`/`result-card`/`hash-result-item` 等，无定义），重构时已全部替换为 tailwind/daisyUI 类。

- **日志聚合（LogAggregator）搜索模式必须全量渲染**：日志行 `whitespace-pre-wrap break-all` 长行会换行，固定行高（24px）虚拟滚动会导致滚动时 `scrollHeight` 波动、浏览器钳制 `scrollTop` 造成回弹（"无法滑到底部"）。历史上两次尝试动态行高测量均失败回滚（`1536e7ce`、`35a263cf`）。搜索模式用 `renderedLines` 全量渲染 + 真实 DOM 定位跳转（`data-log-idx`），流式模式保留虚拟滚动。
- **日志虚拟滚动行高策略**：行高固定的虚拟滚动（spacer = 行数 × 固定高度）在 `whitespace-pre-wrap` 长行下必然回弹。离线日志弹窗（fullLog，大文件无法全量渲染）用"逐行真实行高测量 + 前缀和二分反推"（`fullLogHeightPrefix`/`fullLogRowAtScrollTop`/`fullLogPrefixAt`），行高数组挂在 session（`rowHeights`）上，滚动渐进收敛。
- **实时/连接日志智能吸底约定**：DeployPanel 实时日志、OpenVPNManager/VPNManager 连接日志都实现了"用户上翻暂停自动跟随 + 回到底部按钮"（`xxxUserScrolledUp` + `@scroll` 判断）。注意：程序化赋值 `scrollTop` 不触发 scroll 事件，吸底/回底部后必须手动重置标志，否则按钮不消失、自动吸底被永久跳过（曾因漏重置被 review 拦截）。

- **`cargo fmt` may produce false positives** with edition 2024 — use `cargo check --workspace` zero errors as the standard
- **CLI is fully standalone** — no GUI dependency required, ~12MB binary
- **No UDS/HTTP communication** — everything goes through direct `supertool-core` function calls
- **Sensitive data** (SSH passwords, DB passwords) encrypted with AES-256-GCM, never exposed in CLI output
- **RequiresApproval** — production environment CLI operations require GUI approval; test/dev can bypass
- **Git workflow**: commit immediately after code changes, don't stack uncommitted modifications

## Iteration Plans

- [AI 工具增强迭代计划](docs/ai-tooling-iteration-plan.md) — 定位 AI Agent 运维工具箱：CLI 输出结构化 → MCP server → core 能力扩展 → 审批闭环 + 审计，GUI 只做辅助

## Git Commit 规范 (自动版本号)

**遵循 Conventional Commits 规范，版本号自动更新**：

| Commit 类型 | 版本号变化 | 说明 |
|-------------|------------|------|
| `feat:` | minor (+0.1.0) | 新功能 |
| `fix:` | patch (+0.0.1) | Bug 修复 |
| `feat!:` 或 `BREAKING CHANGE` | major (+1.0.0) | 破坏性变更 |
| `chore:`, `docs:`, `style:` | 不更新 | 维护性提交 |

**示例**：
```bash
git commit -m "feat: add user authentication"    # 4.3.0 → 4.4.0
git commit -m "fix: resolve login timeout"       # 4.4.0 → 4.4.1
git commit -m "feat!: redesign API structure"    # 4.4.1 → 5.0.0
git commit -m "chore: update dependencies"       # 版本号不变
```

**更新位置（4处统一）**：
- `package.json`
- `cli/Cargo.toml`
- `core/Cargo.toml`
- `tauri/Cargo.toml`

**机制**：
- Git hooks 位于 `scripts/hooks/`
- `pnpm install` 时自动配置 hooks（postinstall）
- 新环境首次克隆后运行 `./scripts/init-hooks.sh` 或 `pnpm install`

## Conventions（2026-08 补充）

- **core todo 更新是 PATCH 语义**：`core/src/logic/todo.rs` 的 `update_todo` 只更新请求中提供的字段（含 `orderNum`），不会误清空未传字段；前端 `updateTodo(todo)` 传部分字段即可。
- **@ts-nocheck 状态**：全项目已清零（2026-08 完成，含 tauri-api.ts 157 个历史类型错误）。改 tauri-api 时**必须同步实现与接口声明**（TauriAPI interface），否则其他文件 vue-tsc 会报错。
- **清理 @ts-nocheck 踩过的坑**（后续改这些模块注意）：① tauri-api 存在同名方法两组实现（如 dbRedisStreams 754 行组与 2609 行组），**后者覆盖前者**，签名不一致导致参数失效（pattern/group 被忽略）——改接口声明时必须对照 `getTauriAPI` 对象里最后出现的实现；② 接口声明返回 `() => void` 但实现 `return listen(...)` 返回 Promise<UnlistenFn>（onTerminalClose/onLogs*），调用方把 Promise 当函数调用会 TypeError——接口声明应与实现一致用 `Promise<UnlistenFn>`；③ 表单对象直接展开传给后端（`{...serverForm.value}`）会带 tagsInput 等多余字段——用白名单重建；④ 日志行/服务器组等类型用本地内联接口时与 types.ts 不同步（缺 html/sortKey/parentId 字段）——优先用 types.ts 类型。
- **LAN 事件约定**：发送事件用 `tauri-api` 的 `lanBroadcast*` 系列方法（走 `lan_broadcast_*` 后端命令，参数为 JSON 字符串）；`on*` 系列只用于监听（`listen` 事件）。误用 `onXxx(todoId, editor)` 发送会导致运行时 TypeError。
- **审批资源（requiresApproval）对 CLI/MCP 完全不可见**（2026-11-10）：服务器 / 数据库连接 / CICD 配置勾选「需审批」后，CLI 与 MCP 一律不展示、不可操作（GUI 不受影响）。唯一收口点是 `cli/src/approval.rs`：`server list` / `db list` / `cicd list` / MCP `*_list` 与 `stool://` 资源全部过滤（隐藏数打到 **stderr**，stdout 的 JSON 保持纯净），按 id/名称操作命中即 `[E3]`。**日志查询不受影响**（用户明确要求；`commands/log.rs` 不得引用 `approval::`，已有测试锁定）。新增带目标的 CLI 子命令**必须**在 `target_server_id` 的穷尽 match 里登记 —— 否则能编译通过但会绕过门禁。DB 的门禁放在 `get_db_config`（所有 db/redis 操作都经过它），CICD 放在 `check_cicd_approval`。
- **悬浮窗/子窗口创建不得抢主窗口焦点**（2026-11-25 实修）：`ensure_floating_todo` 在应用启动时自动创建悬浮待办窗，而 Tauri 新建窗口**默认获得焦点** → 主窗口不是 key window，macOS 下启动后第一次点击只用于聚焦、点不到按钮（`accept_first_mouse` 默认 false）。规则：① 启动时自动创建的子窗口必须 `.focused(false)`；② 创建后需要焦点时显式 `show() + set_focus()`，并把「启动自动显示」与「用户主动打开」区分成 `focus: bool` 参数；③ 启动末尾显式 `main_window.set_focus()` 兜底。同理适用于任何后台/辅助窗口（通知窗、悬浮助手），不要假设「创建后主窗口自然还是 key」。
- **局域网 IM/聊天（LAN）六条硬约束（2026-11-26 五路审查后实修）**：`core/src/lan.rs`（约 2600 行）+ `db/lan.rs` + `commands_lan.rs` + `src/utils/tauri-api.ts`。这一模块历史上缺陷能潜伏数月，根因都是「错误被静默吞掉」。
  1. **SQLite 列亲和性必须与 Rust 类型一致**：`chat_messages.progress` / `file_transfers.progress` 在 `db/mod.rs` 建为 `REAL`，而 `db/lan.rs` 的重复 DDL 写 `INTEGER`（因 `CREATE TABLE IF NOT EXISTS` 永不生效）。rusqlite 的 `row.get::<_, i64>()` 遇 Real **直接报错**（不自动转换）→ 整行解码失败 → **新装库对话框永久空白**（老库是 INTEGER 所以老用户正常，这就是"只有同事那台坏"的原因）。结构体统一用 `f64`（对 INTEGER/REAL 双向兼容，无需迁移）。回归测试 `fresh_db_message_round_trip_uses_full_row_decode` 会先断言列亲和性是 REAL，再走**完整整行解码**——不能用单列 `SELECT` 代替（原测试就是因为只查单列才漏了数月）。
  2. **禁止用字节下标截断 UTF-8 字符串**：`&c[..100]` 在中文（3 字节）处会 panic。必须 `c.chars().take(100).collect::<String>()`。历史事故：一条 34 字中文消息触发 panic，杀死**唯一的接收线程** → 能发不能收、对端全离线、且永不恢复。
  3. **线程死亡必须可被检测**：`is_running` 是独立 `AtomicBool`，线程 panic 退出时**不会复位**，`start()`/`ensure_running()` 都会以为"还在运行"。因此接收线程必须递增 `recv_tick`（原子计数），`ensure_running()` 用 `receive_thread_alive()` 判断停滞并复位后重启；同时循环体整体包 `catch_unwind` 做单包隔离。
  4. **禁止 `let _ =` 吞掉 DB 写入错误**：历史上有 9 处 `let _ = lan::insert_chat_message(...)`，导致"发送成功但没落库"完全无迹可循。必须 `if let Err(e) = ... { log::error!(...) }` 并带上消息 id。同理 `serde_json::to_value(...).unwrap_or_default()` 会把失败变成 JSON `null` 混进列表，改用 `filter_map` + 日志。
  5. **前端不得把「读取失败」伪装成「没有消息」**：`lanGetMessagesBetween` 原实现失败时 `return []`，于是"读取报错"和"确实没消息"不可区分，界面永远空白还不报错（调用方 catch 成死代码）。现在失败必须 `throw`，由调用方 `handleError` 显示。
  6. **本机文件读写命令必须有路径护栏**：`lan_load_local_file_as_base64` / `lan_read_image_file` / `lan_upload_avatar` / `lan_open_file` / `lan_open_file_folder` 都注册进 Web dispatch 且**不在 `requires_admin` 名单**——无护栏时任一登录用户可读宿主任意文件（`supertool.db`、`~/.ssh/id_rsa`）或让宿主 `open` 任意路径。统一走 `lan::validate_local_file_path`（绝对路径 / 无 `..` / 必须在主目录·数据目录·接收目录·临时目录内）。护栏测试必须能区分"护栏拦的"与"环境碰巧失败的"：`rejects_system_paths_with_guard_reason` 断言拒绝理由含「拒绝访问」，并实测禁用护栏后该用例必须失败。
  7. **在线状态不能只靠心跳**：`last_seen` 原先只在心跳分支刷新，心跳丢一个包就翻离线（"明明在聊天却显示离线"）。收到消息（UDP `message` 分支与 TCP MESSAGE 分支）也要刷新对端 `last_seen` 且置 `online`。
  8. **接收文件必须按声明大小截断 + 校验来源**（2026-11-26 第二轮修复）：TCP 49154 无 TLS 无鉴权，
     - `handle_tcp_connection` 先校验 `peer_addr()`：只接受「回环」或「已在 peers 表中、IP 匹配」的主机，否则直接断开（否则同网段任意主机可往接收目录写文件）；
     - 接收循环每轮检查 `received >= file_size` 即停，单次读取也按剩余字节截断（否则对端谎报小 size 后一直发可写满磁盘）；另加 180s 空闲超时防半开连接；
     - `set_receive_path` 走 `validate_local_dir_path`（可创建尚不存在的目录，但必须在主目录/数据目录/临时目录内）——它能被 Web dispatch 的远程请求调用，不校验等于允许把收到的文件写进 `~/.ssh`。
  9. **心跳广播用网卡真实广播地址**：原实现硬编码「/24 → x.y.z.255」，在 /16、/23 网段会发到错误地址（症状：能看到别人、别人看不到我）。`if_addrs` 已提供真实 broadcast，`detect_local_ipv4()` 返回 `(ip, broadcast)` 并缓存在 `local_broadcast`。接口黑名单补了 Windows 虚拟网卡（`vethernet`/`hyper-v`/`wsl`/`vmware`/`virtualbox`）与链路本地 169.254。
  10. **Windows 编译状态（2026-11-26 已修正两次错误声明）**：
      - `wireguard_tunnel` 按 `#[cfg(unix)]` 门控 + `wireguard_tunnel_stub.rs`；`wireguard` **本尊**同样门控 + `wireguard_stub.rs`（内嵌可用的 `parse_conf`，其余返回「当前平台不支持」）；`lan.rs` 的 `AsRawFd` 用 `#[cfg(target_os = "macos")]` 限定。
      - ⚠️ **教训**：上一轮只在 CLAUDE.md 写了「Windows 可编译」但**实际只门控了 `wireguard_tunnel`**，漏了 `wireguard.rs` 本身（它仍有 `UnixListener`/`recv_fd`/`RawFd`）→ 文档撒谎。审计（`07-regression-review.md` C13）指出后已补。**声明"某平台可编译"前必须真的验证，不能只改一处就下结论。**
      - 跨平台验证的可行方式（本机无 Windows SDK，`cargo check --target` 会卡在 `libz-sys` 的 C 工具链）：把 stub 文件用 `#[path]` 单独 include 进一个临时 `rustc` 程序做语法/类型检查。
      - 功能上 **Windows 版 WireGuard 不可用**；要真支持需改用 **WinTun（`wintun.dll`）**——Windows 无 `/dev/tun`、无 SCM_RIGHTS，TUN 由 WinTun 同进程创建，是独立工程而非加 `cfg` 能解决。
  11. **临时文件名与报文派生路径必须净化**（2026-11-26 第三轮）：`lan_save_temp_file` 原实现 `temp_dir.join(file_name)` 对 `../../../.ssh/authorized_keys` 零防护（`PathBuf::join` 遇**绝对路径还会整个替换前缀**），可任意路径写任意内容 → 覆盖 `authorized_keys` 即 RCE。统一走 `sanitize_file_name`（拒绝空/`.`/`..`/路径分隔符/盘符/控制字符/Windows 保留字符，长度 ≤200）。**不要用 `Path::file_name()` 兜底**——它会把攻击位置静默降级成"temp/passwd"，看似安全却掩盖了越权意图。同理接收端 `format!("peer_{}.{}", from_id, avatar_ext)` 两者都来自 UDP 报文，已分别做白名单净化（扩展名只留 ASCII 字母数字、user_id 非字母数字转 `_`）。
  12. **`unwrap_or_default()` 用于 `serde_json::to_value` 是危险的**：失败会变成 JSON `null`，前端把它当一条消息渲染会崩。改用 `filter_map` + `log::error!`。同理 `imGetConversations` / `imGetMessages` 等原实现在失败时 `return []` / `{messages:[]}`，把"连接失败"伪装成"没有数据"——必须 `throw`，由 UI 显示原因（ChatWindow 已有 `loadError` 状态 + 重试按钮，ImView 有 `listError` 提示条）。
  13. **IM/远程管理面的端口必须"先探测再请求"**：`imInvoke` / `imConnect` / `remoteApi` 原先直接用 `getImHttpBase()`，而它回退到**硬编码 14200**，且从不主动触发 `resolveImBase()` → 14200 被占用时连到错误服务器、冷启动时首屏必失败（只 `console.error`）。现在三者都先 `await resolveImBase()`（失败再做一次退避重试），探测失败返回可读错误而不是静默。回归测试 `src/utils/__tests__/imBaseResolution.test.ts`（3 项，含"回退实现必须让测试红"的有效性验证）。
  14. **审计脚本禁止写真实库**：`scripts/schema_drift_check.py` 原用 `sqlite3.connect(real_path)`（读写模式），只做 SELECT 也会创建 journal、异常退出可能留下锁。改为 `connect(f"file:{p}?mode=ro", uri=True)`；实测写入被拒（`attempt to write a readonly database`）。
  15. **必须有单实例保护**（2026-11-26 R1 实测）：双击多开时两个实例各自 `bind` UDP 49152（`SO_REUSEADDR` + macOS `SO_REUSEPORT`），**两个 socket 都能绑定成功，但全部包只投给其中一个，另一个收到 0 条** —— 后启动的实例看起来"离线"、消息时好时坏。修复：`tauri-plugin-single-instance`，且**必须最先注册**（否则第二实例会先把其他插件/窗口/LAN 服务初始化一遍才退出）。回调里 `get_webview_window("main") + minimize/show + set_focus`，让用户知道"程序本来就在运行"而不是双击没反应。
      验证方式（不启动 GUI，也不抢真实实例端口）：在 `/tmp/<identifier>_si.sock` 起一个假监听 → 启动真实二进制 → 应完成握手并以 0 退出且不输出任何日志。配置回归测试 `tauri/tests/single_instance_guard.rs`（3 项：依赖存在 / 注册顺序早于所有其他插件 / 回调聚焦窗口），已实测"把插件挪到 store 之后"会立即失败。
      ⚠️ 升级边界：**只有升级后的第一个实例才有保护**。老版本（无该插件）运行中时不会创建 socket，此时再启新实例会被老实例抢端口——升级后请先退出旧实例再启动。
  16. **磁盘清理必须区分「用户内容」与「程序临时文件」**（2026-11-26 实做）：`core/src/logic/lan_storage.rs`。
      - 实测用户 `lan_temp` 里有他传过的 `微信图片_*.jpg`、`received_files` 里有笔记文档与截图 —— 这些是**用户内容、可能唯一副本**。
      - 因此 `received_files` / `lan_temp` / `im_received` **永不自动删除**（只统计占用、界面标注"用户内容·不自动删"）；只有 `tmp`（按 mtime）与**未被 `avatar:` 引用**的旧头像可清。
      - 清理只删**普通文件**，跳过符号链接/目录，且删除前 `canonicalize` 后二次确认在目标目录内；`clean_old_files` **不递归**（有意保守）。
      - `avatar_*` 是自己换头像的残留（时间戳命名，每换一次新增）；`peer_*` 是按 userId 覆盖的**有界**，不清理。构造 keep 白名单必须从 `lan_settings` 的 `avatar:` 前缀**精确**读出（`get_lan_settings_with_prefix`，LIKE 已转义 `%`/`_`），不做模糊匹配。
      - 安全不变量：`lan_cleanup_storage` / `lan_get_storage_usage` **刻意不注册进 Web dispatch**（远程请求不得触发本机文件删除），由 `webserver/src/security.rs::lan_storage_commands_stay_unreachable_from_web` 反向断言锁住。盘点脚本若报成"缺口"**不要补注册**。
      - 测试红线：`user_content_dirs_marked_not_auto_cleanable` 断言"用户文件即便超龄也绝不能被自动删"；已实测注入"顺手清用户目录"后该用例立即失败。改动清理逻辑前，先在真实数据的**副本**上演练并比对文件指纹。
  17. **网络操作必须有自动重试，且重试要「换地址」而非死磕旧地址**（2026-12-03 用户反馈后实做，用户原话：「就这？都没有重试重连机制，动不动就报错给你看」）。
      - **教训**：上一轮我只把错误信息显示得更清楚（更好的故障灯），并没让错误不发生——用户直接点出这是表面功夫。**加固 = 让故障自愈，不是让故障更易读。**
      - `send_file` 现在带 3 次自动重试，退避 0.8s→1.6s→3.2s。每次重试前：① `broadcast_discovery_once` 广播心跳促使对端用自己的新 IP 回包；② 从 `peers` 表**重读对端地址**，若变了就用新地址连。原实现一直握着开头的旧地址，对方换 IP/DHCP 续租后永远连不上。
      - 只重试**连接层**错误（`is_retryable_send_error`：No route to host / Connection refused / 超时 / 网络不可达 / Connection reset）；文件读不到、Peer not found 等重试无意义的直接失败，避免白等 6 秒。该判定是纯函数，有单测覆盖（含"用户实测那条错误必须可重试"）。
      - 发送前若对端 `online=false` 或 `last_seen` 超 10 秒，**非阻塞地**广播一次唤醒（不要在命令线程 sleep——会让用户点发送就卡住）。
      - 重试期间通过 `lan-file-transfer-progress` 事件带 `retrying/attempt/message`，界面显示「连接中断，正在重试 2/3…」而不是卡死的 0%。**没有反馈的等待等于卡死。**
  18. **后台重试队列：分钟级断网要能自愈**（2026-12-03 继续优化实现，`core/src/logic/lan_retry_queue.rs`）。
      - 前台 3 次重试只覆盖约 6 秒（瞬时抖动）；对方合盖吃饭、切 Wi-Fi 往往要几十秒到几分钟。所以前台重试耗尽后**转入后台队列持续重试**。
      - 队列调度写成**纯数据结构**（`RetryQueue`），可精确构造时间轴做单测，不依赖真实网络。规则：
        - **按 id 去重**：用户狂点重试不该产生 N 条任务；重复入队是「重置退避立即再试」，不是排到队尾。
        - **有上限（200）**：满了**淘汰最旧的**并记 `dropped` 计数（用户最近的操作更重要），不静默丢新的。
        - **退避封顶 30 秒**、最多 12 次（约覆盖 5 分钟断网）：指数增长到分钟级毫无意义，且用户会以为永远发不出去。
        - **`in_flight` 标记**：`take_ready` 取出即标记，防两个线程重复发同一个文件。
        - 只有**连接层**错误才入队（复用 `is_retryable_send_error`）；「文件已被删除」这类立即失败，不占队列。
      - 队列状态经 `lan_get_status().retryQueue` 暴露，界面显示「后台重试 N」徽标 —— 用户要知道系统还在替他努力，否则会以为消息丢了重复发送。
      - **★ 线程泄漏陷阱（实测存在，已修）**：后台 worker 用 `stop_flag` 判断退出，但 `stop()` 置 true 后 worker 最长要 2 秒才轮询到；若用户在这 2 秒内重启，`start()` 把 `stop_flag` 复位 → **旧 worker 永远退不出去**，每次「停止→启动」泄漏一个线程，且新旧 worker 抢同一队列（同一文件被发两次）。修复：新增 `lan_generation: Arc<AtomicU64>`，worker 启动时快照、每轮比对，`stop()` 递增。测试 `worker_generation_tests` 三向锁定（含「仅靠 stop_flag 会误判」的反证），实测去掉 generation 判断后 3 项全红。
      - `stop()` 同时清空队列：重启后重发陈年任务是错的（用户可能已放弃）。
      - 同类 `stop_flag` 模式在项目其他后台线程（心跳、接收、accept）里也有，改这些地方时注意同样问题。
  19. **消息（非文件）的 TCP 路径也必须带超时**：`send_message_tcp` 原用无超时的 `TcpStream::connect`，对方不可达时会阻塞到系统默认（实测可达 **75 秒**），期间界面卡死。已改 `connect_timeout(8s)` + `set_write_timeout(15s)`。**改发送路径时先 grep `TcpStream::connect(` 确认没有裸调用。**
  20. **「自动备份」与「数据库自动快照」是两个机制，别再混为一谈**（2026-12-03 用户报障实修）。
      - 用户原话：「自动备份功能都已经关闭了，还在不断的自动备份，你这开关是假的吗」。**用户说得对**。
      - 真相：用户关掉的是 `auto_backup_enabled`（按时间生成 `.nb3` 备份包），而实际吃掉 4GB 的是 `core/src/db/mod.rs::snapshot_before_open` —— 它在**每次 `Database::new()`** 时复制整个 `supertool.db`，**原本没有任何设置项控制**。
      - 实测事故：主库 820MB，1 分钟内产生 5 份副本 = **4.0GB**。用户从界面完全无从关闭或清理。
      - 原实现的初衷正当（升级/迁移前留快照防丢数据），但三个缺陷叠加成事故：① **不可关闭**；② **不限频**（每次 new 都复制）；③ **不防大库**（只要求 >100KB）。
      - 结构化难点：`snapshot_before_open` 在连接打开**之前**运行，**读不了 `settings` 表** —— 这就是"为什么做不出开关"的真实原因。解法是用**文件标记** `.no-auto-bak`（同目录），这是唯一能在该阶段生效的开关。
      - 新规则：`.no-auto-bak` 关闭；同分钟内不重复复制（用已有快照文件名判断）；库 > `MAX_SNAPSHOT_BYTES`(50MB) 跳过并提示改用「数据备份」；保留 5 份。
      - 界面：`src/views/backup/DbAutoSnapshot.vue` 明确写「与上方的自动备份不是同一个功能」，并提供开关 + 一键清理。**文案必须说清两者区别**，否则用户会以为又是个假开关。
      - 回归测试（`db::snapshot_tests`）：大库不快照 / 标记能关 / 同分钟不重复 / 小库仍保护（防止限频把功能整体关死）。
      - **通用教训**：用户说"开关是假的"时，先别急着解释——去查**是不是有第二个机制在做同一件事**。两个功能同名/近名（自动备份 vs 自动快照）是这类报障的高发地。
  21. **默认值选 `/tmp` = 数据必丢**（2026-12-03 实测）。`commands_cicd.rs` 里部署日志根目录的写法是
      `.unwrap_or_else(|| "/tmp".to_string())`，而 `appDataDir` 这个设置项**在正常安装里根本不存在**
      → 所有部署日志都写进 `/tmp/deploy-logs`，被 macOS 定期清理。
      实测后果：`deploy_logs` 表里 **1676 条记录指向的文件全部不存在**，用户想查"上次部署为什么失败"时无从查起。
      规则：**任何持久化数据的回退默认值都不能是 `/tmp`/`/var/tmp`/系统临时目录**。
      回退必须用 `data_dir::resolve_data_dir()` 这类真正的持久位置；临时目录只用于"用完即弃"的中间产物。
      防护测试 `deploy_log_dir_tests::must_not_fallback_to_tmp` 用**源码扫描**（只看非注释行）锁定，
      因为这类 bug 是"默认值选错"，运行时断言测不出来，只有静态检查能防止有人再写回去。
  22. **部署日志必须有轮转**（同上实测）：`deploy-logs` 原本**零清理机制**，用户目录堆到 137MB / 771 个文件
      （最早 4 月）。已加 `cicd_deploy::rotate_deploy_logs`（保留 90 天 + 最多 400 个文件，按 mtime 旧者先删），
      在**每次部署开始时**顺带执行（这类用户只在部署时才在意它，不必占启动时间）。
      只删 `.log` 文件、**不删数据库记录**（记录很小且是部署历史）；记录指向已删文件的，前端显示为"日志已清理"。
      轮转失败只记日志，绝不影响部署。5 项测试覆盖：超期删/超量删/不动非 .log/目录缺失不 panic/限额内一个不删。
      **通用规则**：凡是"每次操作 append 一个文件"的功能（部署日志、终端日志、备份包），都必须自带轮转，
      否则一律会无界增长。本会话已因此修过 `file_transfers`、`message_history`、`deploy-logs` 三处同类问题。
  23. **无界增长问题必须系统性排查，不能只修遇到的**（2026-12-03 系统扫描结论）。
      本会话因磁盘占用问题陆续发现**四处**同类缺陷，全部是「每次操作 append 一个文件、且无任何清理」：
      | 位置 | 症状 | 修法 |
      |---|---|---|
      | `file_transfers` / `message_history` | 内存中无限堆积 | 截断到 200 / 1000 条 |
      | `deploy-logs` | 137MB / 771 文件，最早 4 月 | `rotate_deploy_logs`（90 天 + 400 文件） |
      | `logs/`（system_logger） | 299MB / 111 文件，最早 6 月 | `rotate_old_logs`（30 天 + 60 文件） |
      | `deploy-artifacts` | 每部署一个子目录，不清理 | `rotate_deploy_artifacts`（180 天） |
      **排查方法**（可复用）：① `grep -rn "OpenOptions::new()" --include=*.rs | grep -v test` 找所有 append 写入点；
      ② `grep -rhoE 'join\("[a-z_-]+(logs?|artifacts?|cache|temp)"\)'` 找所有会产生文件的目录；
      ③ 对照 `du -sh ~/.supertool/*/` 看实际增长；④ 确认每个目录**是否有轮转函数**（grep rotate/clean/prune/keep）。
      **例外（已确认有轮转，勿重复加）**：`backups/` 已有 `rotate_backups(dir, keep=14)`。
      **限额取值要有理由**：用户内容目录（`received_files`/`lan_temp`/`im_received`）**永不自动删**；
      临时/日志类按时间（30/90 天）+ 数量双上限；产物类只按时间（180 天，回滚可能要用）。
  24. **修 bug 时引入安全漏洞的实例（2026-12-03，必须记住）**。
      - 现象：用户报「发图收不到，发送端网络不可达，接收端能看到消息」。根因是 TCP 来源校验
        只认回环或 peers 里精确匹配的 IP，**局域网 IP 自连 / 对端换 IP / 心跳丢包**都会被拒。
      - 第一次修复（错）：我加了「握手身份在 peers 里就放行」。**这是安全漏洞** ——
        握手是明文 `LAN-SEND <id>`，同网段任何人可冒用已知身份往用户硬盘写文件。
        **实测复现**：抓一个真实 peer 的 userId，从自己 IP 冒充，文件被成功写入 `received_files`。
      - 第二次修复（对）：**只信 IP，不信明文身份**。放行条件 = 本机任一网卡 IP（含局域网 IP）
        / 精确 peer IP / 与已发现 peer 同 /24 子网。明文身份完全不参与授权决定。
      - **教训一**：判断"这条连接是不是我们的人"时，**任何未认证的字段都不能作为授权依据**。
        身份、昵称、头像这些来自报文的东西只能用于展示，不能用于放行。
      - **教训二（更通用）**：修"功能不可用"时容易为了让功能跑起来而放宽校验。
        必须同时问一句：**放宽的部分会不会被滥用？** 这次就是我为了修误拒，把授权来源换成了可伪造的字段。
      - **教训三**：源码扫描型守卫的匹配模式要写语义级，不能写死变量名。
        第一版守卫匹配 `peer.id == id`，注入 `peer.id == "x"` 时**检测不到**（形同虚设）；
        改成检测 `peer.id ==` 前缀后才真正生效。**守卫必须实测"注入违规代码后它会变红"**。
      - 三条回归测试锁定：`plaintext_identity_must_not_authorize`（源码扫描，排除测试模块自身）、
        `local_ips_enumerable`、`same_subnet_compares_three_octets`。
      - 遗留：真正安全的做法是共享密钥 + HMAC（协议变更、破新旧兼容），已记录在 `docs/lan-audit/`，未实施。
  25. **局域网聊天已整体换成 lanchat（2026-12-03，用户明确要求）**。
      - 用户原话：「我对你这个局域网功能完全失去信心了，给我剥离了换成这个开源项目的代码」。
        起初我建议先修现有实现，用户坚持替换，且要求「不要阉割功能，以开源版本为准」。
      - **走过的弯路（重要教训）**：我第一版把 lanchat 的 `network.rs`/`storage.rs` 手工搬进
        `core/src/logic/`，为了消除 `crate::vision` / `crate::desktop_pet` 依赖，
        **删掉了视觉识别、桌宠、人脸监控**——用户立刻指出「不要阉割这么多功能」。
        **正确做法：整个项目作为独立 workspace crate 引入，让它自己依赖 tauri**
        （两边 tauri 版本兼容），业务代码一行不改。手工拆模块必然要砍依赖，那不是移植。
      - 最终结构：
        - `third_party/lanchat/` 完整源码（483 文件，21247 行 Rust + 1.1M 前端）；
        - workspace 增加 `third_party/lanchat/src-tauri`，lib 名 `lanchat_lib`；
        - `tauri/src/commands/lanchat_bridge.rs`：112 个**纯转发**命令，前缀 `lc_` 隔离；
        - 前端整体接入 `src/lanchat/`（用户选「整套界面」而非摘聊天部分），`/messages` 路由切换。
      - **两处不可避免的改动**（都记在这里，避免后人困惑）：
        1. `rusqlite` 从 0.40 降到 0.32 —— 它的 `links = "sqlite3"` **不允许两版本共存**
           （报 "only one package may specify the same links value"）。降级只改版本号，
           它用到的 API（execute/query_row/prepare/execute_batch）两版一致，功能不受影响。
        2. `#[tauri::command]` 标注的函数**必须保持私有**。改成 `pub fn` 会让宏生成
           `pub use` 导致 `__cmd__xxx` 重复定义（实测编译失败）。所以桥接层用独立的
           `pub fn lc_xxx` 包裹，而不是直接公开原命令。
      - 数据隔离：lanchat 用独立数据库 `~/.supertool/lanchat.sqlite3`（17 张表），
        与 `supertool.db` 完全分开。出问题删掉该文件即可回到干净状态，不动主库。
      - **上游测试缺陷（不是我们的问题，但要记）**：`face_monitor::tests::
        faceless_photo_reports_missing_face_smoke` 缺 `#[cfg(target_os = "windows")]`，
        而产品代码 `status().recognizer_ready` 本身带 `cfg!(target_os = "windows")`，
        导致 macOS/Linux 上该测试必然失败。已给测试补平台门控，产品逻辑未动。
      - 两处前端守则白名单：`src/utils/__tests__/ipcChannel.test.ts` 与
        `pluginDialog.test.ts` 需放行 lanchat 文件——它是完整第三方前端，直接调 `invoke`
        与 `plugin-dialog` 是原始设计（111 处），且已用 `lc_` 前缀与 SuperTool 命令隔离。
      - **验证**：后端 1269 通过 / 前端 923 通过 / vue-tsc 0 错误 / vite build 成功。
  26. **LocalSend 协议兼容（2026-12-04，用户要求「手机能收发文件」）**。
      - 用户原话：「这个协议很多软件都支持的，手机上有一堆app支持这个协议，如果能兼容就最好了」。
        **这是正确的技术判断**——兼容成熟协议比自己造轮子强，手机端零开发。
      - 位置：`core/src/logic/localsend.rs`（协议+会话+HTTP 路由）+ `localsend_protocol.rs`（v2.2 结构）
        + `tauri/src/commands/localsend.rs`（UDP 组播 + HTTP 服务）+ `src/views/lanshare/LocalSendPanel.vue`。
        入口在侧栏「局域网互传」（独立于 lanchat 的「消息」）。
      - **协议必须严格 camelCase**：`deviceModel`/`fileType`/`sessionId`，写错一个字母手机就解析失败。
        `fileType` 在 v1 是简写（`image`）、v2 是 MIME（`image/jpeg`），两种都要容忍。
      - **文本消息 vs 文件**：手机端「发送消息」在协议层就是发一个 `message.txt` 的 text/plain 文件。
        界面上必须区别对待——文本要弹可复制的对话框，不能让用户去磁盘找 txt。
        识别规则：`text/*` 或 `.txt`/`.md` 且 ≤64KB。
      - **打开文件必须走 Rust**：Tauri opener 插件有路径作用域白名单，未配置时 `openPath` 报
        `Not allowed to open path`。改为 Rust 侧调系统 `open`，并做 `canonicalize` + 前缀校验，
        只允许操作接收目录内的文件。
      - **启动时机**：应用启动时 async 拉起 + 打开页面时再检查一次（幂等）。
        **★ 置位时机陷阱（已修）**：原实现先 `*started = true` 再绑端口，
        绑定失败（端口被占/权限不足）后标记仍为 true → 之后调用都返回「已启动」却根本没服务，
        用户点重试也不会重来。改为**只有真绑上端口才置位**，失败允许重试。
      - 安全：文件名净化拒绝路径穿越、PIN 可选、单文件上限 500MB、同名不覆盖、会话互斥(tokens)。
        25 项测试覆盖（含 `sanitize_rejects_path_traversal`、`upload_requires_valid_token`）。
      - 端口 53317 被占自动退 53318，宣告里带实际端口（协议支持 `port` 字段）。
      - **实测验证方式**：手机发一条文本 + 一个文件，检查 ①弹窗是否出现且内容正确
        ②文件是否落在 `~/.supertool/localsend_received/` ③点「打开」是否成功。
  27. 完整审查报告在 `docs/lan-audit/`（00 排查指引 / 01 消息不可见 / 02 在线状态 / 03 安全并发 / 04 数据层 / 05 网络层 / 06 DDL迁移 / 07 回归审查 / 08 资源泄漏）。
- **审批只拦一层，禁止跨功能穿透**（2026-11-25 实修，用户明确要求）：每个 `requiresApproval` 开关只约束**挂载它的那一类操作**，禁止在功能组合处再判别人的开关。用户原话：「审批拦截只拦截一层，不能穿透多层功能进行拦截，像这种情况就应该只拦截 server 命令，cicd 命令就不能拦截」。
  - `servers.requiresApproval` → **只**约束 `stool server ...` 直连写操作（exec / upload / mkdir / exec-batch / rm / java-restart）；不拦 CICD 部署，不拦 Nginx 部署/同步/证书签发。
  - `cicd_configs.requiresApproval` → **只**约束该配置的部署，唯一收口是 core `deploy_core`（CLI / GUI / MCP / Web 共用）。
  - `nginx_requires_approval` → **只**约束 Nginx 部署/同步，唯一收口是 core `ensure_nginx_write_allowed`。
  - 反例（已删除，勿再引入）：`deploy_core` 里的 `server_level_approval_gate`、`ensure_nginx_write_allowed` 的「第 2 层服务器级」分支、CLI nginx 的 4 处 `check_server_approval`。这些会让「服务器开了审批、CICD 没开」时 CLI 完全无法部署。
  - 回归测试：`test_cicd_deploy_ignores_server_level_approval`（core/tests/test_backup_new_tables.rs）、`test_nginx_deploy_gate_only_checks_module_switch`（core/tests/nginx_integration.rs）——两者都**双向**断言：别人的开关不生效，自己的开关仍生效。
  - 新增功能时：只查自己的开关；需要联动时让用户在该功能里**显式**勾选审批，不要隐式继承其他资源的审批状态。
- **GUI「测试连接」必须带 serverId**（2026-11-12 实测）：编辑既有服务器时密码框为空（提示「留空则保留原密码」），前端只发表单字段会让后端退化成「手工配置」分支 → 报「连接失败: 没有可用的认证方式」，而终端 / SFTP 正常（它们按 id 取库中凭据）。`tauri-api.testConnection` 必须传 `serverId: server.id`；core 的 DB 凭据路径用 `apply_form_conn_overrides` 只覆盖 host/port/username，**密码与密钥永远来自库**（表单空值不得覆盖；否则会拿空密码去连，甚至触发服务器封禁）。CLI 与 Web 分发层早已支持该参数，漏的只有桌面端 —— 新增/修改连接类命令时三端（Tauri/Web/CLI）要一起核对。
- **默认主题 = 科技风 `supertool`**（2026-11-12 用户明确否定原浅色薄荷绿）：自定义 daisyUI 主题声明在 `src/styles.css`（`@plugin "daisyui/theme"`，`default: true` + `color-scheme: dark`，深空底 + 电光蓝/紫罗兰霓虹）；共 **10 套可选主题**（5 深 / 5 浅）：`supertool` / `cyber`（赛博霓虹）/ `obsidian`（曜石金）/ `ocean`（深海）/ `sunset` / `aurora`（极光浅色）/ `daylight`（日光白）/ `sand`（暖砂纸）/ `mist`（雾青）/ `cupcake`；设置页是「色板卡片」选择器，快捷键按 `THEME_ORDER` 循环。浅色主题 = `aurora` / `daylight` / `sand` / `mist` / `cupcake`，其余为深色：统一由 `isDarkTheme()` 判定，并在应用主题时写入 `<html data-theme-kind="dark|light">`（scoped CSS 用它判断明暗，**禁止枚举主题名**；历史上 `[data-theme="dark"]` / `[data-theme='light']` 这类选择器永不存在，曾让启动页和 DiffTool 的深色样式完全失效）。`settings.ts` 的 `themeVersion` 做**一次性迁移**：只把旧的默认 `cupcake` 迁到 `supertool`，显式选过 `sunset` 的保留。三条约束：① 新增主题时 `styles.css` 声明 / `ThemeName` 联合 / 设置页 `themeOptions`（含色板）/ `THEME_ORDER` 四处一致（`scripts/theme_guard.py` 自动交叉校验）；② 氛围样式（背景光晕/点阵/按钮霓虹）必须限定在 `[data-theme="…"]` 下，禁止全局 `body { background }`（否则污染浅色主题）；③ CSS 侧断言走 `scripts/theme_guard.py` —— `styles.css` 经 Vite 的 CSS 管线处理后 `import.meta.glob('?raw')` 返回空串，不能在 vitest 里读它。
- **页面宽度/左边缘统一 + dark 变体绑定主题**（2026-11-12 全站对齐）：
  1. 所有路由页宽度由 `styles.css` 的 `main > :not(.fixed) { width:100% }` 统一收口（**左对齐**，页边距只来自 MainLayout；禁止再加 max-width + margin:auto —— 宽窗口下会让整页居中、凭空多出左边距）；页面根**禁止**再写 `max-w-* mx-auto`（各页各写一份必然错位，`scripts/theme_guard.py` 会扫路由页报错）。页面内边距只由 MainLayout `<main>` 提供。
  2. `dark:` 用 `@custom-variant` 绑定 `[data-theme="supertool"]` / `[data-theme="sunset"]`，**不是**系统偏好；浅色专用色（`bg-*-50/100`、`text-*-700+`）必须带 `dark:` 兜底或改用语义 token（success/info/warning/error/base-content）。
  3. 固定深色终端（DeployPanel 实时日志、GitLogPanel 控制台、VPN 日志、全屏日志查看器）保持写死的深底浅字，不要换成主题 token（浅色主题下会变成白底浅字）。
  4. 列表行对齐约定：名称 `truncate`、时间/分支 `whitespace-nowrap`、操作按钮 `ml-auto shrink-0 whitespace-nowrap`（CICD 部署历史曾因挤压把「回滚」拆成两行）。
  5. 视觉防线：`scripts/theme_guard.py`（CSS/宽度/浅色残留）+ `src/views/__tests__/themeConsistencySources.test.ts`（组件级）；改主题/布局后固定跑这两个。
- **CICD Maven 多模块与构建目录（2026-11-13 实修）**：
  1. **模块名不能取第一个 `<artifactId>`**：子模块 pom 的 `<parent><artifactId>` 在前，直接取会让所有模块变成父模块名（真实 yudao 项目全部显示 `yudao`）。统一走 `cicd_tools::extract_own_artifact_id`（先剥 XML 注释与 `<parent>` 块）；扫描 API 额外返回 `modules: [{name,path,artifactId,type}]`，前端优先用它建模块行。
  2. **modulePath 必须相对 localPath**：历史数据出现 `localPath=…/SRC/yudao` + `modulePath=SRC/yudao/yudao-server`，join 会拼出重复目录。保存/部署两侧都用 `strip_local_path_prefix`（Rust）与 `stripLocalPrefix`（前端 `views/cicd/moduleNormalize.ts`）剥前缀；`buildPath` 归一为 `.` 且模块不是 `.` 时视为旧父构建路径，清空。
  3. **maven 模块的 buildPath 必须保留**：`sanitize_deploy_module_from_snapshot` 以前会清空 maven 的 build_path（导致编辑页永远看不到/改不了构建目录），现在只清 build_command；模块卡片对 maven 也展示构建目录并给出「实际：localPath/buildPath」。
  4. **本地代码目录可编辑**：向导里 `localPath` 不再是 readonly，失焦/回车触发重新扫描；用于修正落在 `~/supertool` 等错误路径的历史配置。
  5. **模块行去重**：历史保存会重复插入同一 (name,path,buildPath)；保存、`build_deploy_config` 部署前都按 key 去重（保留勾选态），前端加载时合并并纠正父模块名。
  6. 回归测试：`cicd_tools` 的 `own_artifact_id_*` / `scan_maven_modules_uses_child_artifact_names`、`db::cicd::module_sanitize_tests::maven_module_keeps_build_path`、前端 `__tests__/moduleNormalize.test.ts`（7 项）。
- **CICD 配置列表树形展示（2026-11-25）**：配置列表从「分组 → 配置」两级改为任意层级树，**不改库结构**——`cicd_configs.groupName` 仍是字符串，用 `/` 表示层级（如 `示例项目/测试环境/后端`）。
  1. 纯函数在 `src/views/cicd/groupTree.ts`：`buildGroupTree`（从 `Map<完整路径, 配置[]>` 派生中间节点）、`flattenGroupTree`（按展开态拍平成可直接 `v-for` 的行）、`replaceGroupPrefix` / `isInGroupSubtree`（严格按 `/` 段边界，避免 `A` 误伤 `AB`）。
  2. 中间层级由子路径派生，不单独存空父分组；`initExpandedGroups` 展开所有派生节点。
  3. 重命名 / 删除作用于整棵子树；删除时子树内配置移到「未分组」，不删配置本身。
  4. 新建分组对话框支持输入完整路径；分组行 `folderPlus` 按钮可建子分组（只需输入叶子名，父路径自动拼接）。
  5. 回归测试 `src/views/cicd/__tests__/groupTree.test.ts`（9 项：规范化/多级派生/折叠/空节点/前缀边界/去重）。
- **CICD 构建方式（buildMode）开关必须可见，且「本地目录」不得静默回退克隆（2026-12-08 用户反复报障后实修）**：用户原话「有没有一个开关可以控制 CICD 不要走 cicd-workspace 目录去构建打包，配置页面的这一项配置怎么没有展示出来」。
  - **根因链**：① 提交 `0cb4a7f2`「删除旧分组表单仅保留全功能向导」把配置页上原有的两张模式卡片（本地目录 / Git 克隆）连同整块 UI 一起删掉，**向导没有接手** → 界面上从此没有任何 buildMode 入口；② 后端判据是「`build_mode == "local"` 才本地，**其余全部克隆**」，而库里还混着 `single`（助手 `useAssistantChat.cicdDefaults` 默认）/ `maven`（core `add_cicd_config` 默认）/ 空串等历史值 → **从没选过的人反而被送进 cicd-workspace**；③ `applyWizardPayload` 的对象白名单里**没有 buildMode**，即便向导传了也会在保存时被丢掉。
  - **修法与口径**：前后端统一为「**只有显式 `git_clone` 才克隆，其余一律本地**」。前端唯一入口 `src/views/cicd/buildMode.ts`（`normalizeBuildMode` / `isGitCloneMode` / `repoDirName` / `workspaceDirHint`），后端唯一入口 `cicd_deploy::is_git_clone_mode`。**两侧判据写在同一语义上**（字符串相等，绝不用「不等于 A 就是 B」）。
  - **向导第 1 步新增「构建方式」两卡片**（`data-build-mode` 便于测试断言，图标走 `SvgIcon` 不用 emoji），选中克隆时**显示运行时数据目录算出的真实克隆路径**（`getDataDir()` + `repoDirName`，与后端 `cicd_workspace_dir()/get_repo_name` 一致）；本地模式明确写「**不会**复制到 cicd-workspace」。确认页摘要同步展示「构建方式 + 工作区目录」。
  - **★ 开关不许是假的**：原来本地模式没有 `local_path` 时会**掉进克隆分支**——「我选了本地」和「实际在 cicd-workspace 构建」同时成立。现在缺 localPath 直接报错并告知去哪填，绝不换一种方式偷偷克隆。
  - **克隆模式路径折叠**（`resolve_against_clone_root` / `single_deploy_root_checked` / `resolve_module_dir_checked`）：`parentBuildPath` 与模块行 `modulePath` 允许绝对路径，而 `Path::join` 遇绝对路径会**整体替换前缀** → 实际构建在**本机源码目录**里（用户以为在用隔离工作区，实际污染本机工作副本）。真实库里有 2 条 `git_clone` 配置的 `parentBuildPath` 就是本机绝对路径。折叠规则：绝对路径先按「最长存在尾部 → 末段回退」折回工作区根，**都找不到也绝不放回绝对路径**。
  - **日志必须自证**：本地模式打「本地目录构建（不复制代码）：<路径>」，克隆模式打「独立工作区构建：<工作区路径>」——这是用户确认开关是否生效的唯一客观依据。
  - **回归测试**：后端 `single_deploy_tests::only_explicit_git_clone_takes_the_workspace` / `clone_mode_folds_absolute_paths_into_the_workspace` / `single_deploy_root_stays_inside_workspace_in_clone_mode`；前端 `__tests__/buildModeSwitch.test.ts`（10 项）。**均已实测"注入旧行为/删掉控件"立刻变红**（分别 4 项红），不是空过。
  - **通用教训**：报障说「配置页这一项没展示出来」时，先 git log -S 那个字段名，查**是哪次 UI 重构把它删掉却没接手**；再查字段**保存链路是否被白名单丢弃**；最后查**默认值/兜底分支是否让开关形同虚设**（三处任缺一处，用户看到的就是"假开关"）。
- **UI 设计系统（ui-ux-pro-max，2026-11-12）**：设计决策不再靠拍脑袋，统一走技能检索。
  - 技能位置：`~/.dsh/skills/ui-ux-pro-max`（自 WorkBuddy 的 `uidesign__skillhub` 复制而来）；调用：
    `python3 ~/.dsh/skills/ui-ux-pro-max/scripts/search.py "<query>" --design-system [-p 项目] [--variance/--motion/--density]`，
    单点问题用 `--domain <style|color|typography|ux|icons|web|chart>`，实现细节用 `--stack vue|html-tailwind`。
  - 当前方向（`--design-system` 输出）：**Glassmorphism + 深色技术底 + 密集 dashboard 密度 + Fira Sans/Code 排版**。
  - 字体本地化：`src/assets/fonts/`（Fira Sans 400/500/600/700、Fira Code 400/500/600，仅 latin）+ styles.css 的 `@font-face` 与 `@theme { --font-sans/--font-mono }`；中文回退 PingFang。新增字体必须本地打包，禁止运行时引 Google Fonts（离线环境会掉字）。
  - 玻璃质感：`aside.sidebar-scrollbar` / `.tabbar` 半透明 + `backdrop-filter`；深色主题（`html[data-theme-kind="dark"]`）下带描边的 `base-100` 面板 86% 透明 + 1px 高光边；**浅色主题保持实底**（透明会糊）。
  - 控件 token：`.btn` 高 36/30/25px（btn/sm/xs）、圆角 8px、字重 500；`.input/.select/.textarea` 统一 8-9px 圆角与焦点描边；daisyUI `.tabs-bordered` 改为 pill 分段。
  - 图标纪律（技能 checklist）：**禁止用 emoji 当结构图标**，统一 `SvgIcon`（品牌 logo/启动页曾用 ⚡ 已换 `zap`）；所有可点元素必须有 focus-visible 焦点环；`prefers-reduced-motion` 下关闭动效。
  - 页面标题统一用 `src/components/ui/PageHeader.vue`（props: title/subtitle/eyebrow/icon，`#actions` 插槽）；禁止各页再手写「h1/h2 + 一排按钮」。已接入：服务器、CICD 一键部署、日志聚合、设置、开发工具、Git、更多功能、任务、笔记、项目、周报、MFA、VPN、数据备份、告警、Nginx、记账（数据库/项目管理详情保留专用工作台头部）；新增页面优先套用。
  - 筛选器/模式切换统一用 `.seg` + `.seg-btn`（激活 `.seg-btn-active`），不要再用 `btn-primary` 当开关（会把主操作和状态混在一起）。已用于：服务器环境筛选、日志查询模式。
  - 日志渲染（2026-11-12）：npm 上没有可用的 Vue 日志查看组件（`vue-log-viewer` 不存在，PatternFly 的是 React 版），选型为 **`ansi-to-html`**（MIT）+ 自研 `src/utils/logFormatter.ts`（时间/级别/线程/Logger/键名/UUID/URL/IP 单次正则扫描；关键字 `<mark>`；4000 条 LRU 缓存）。**常见格式识别（2026-11-13）**：行内 JSON（`JSON.parse` 判定，避免把 `[tomcat-…]` 当数组）、XML（标签/属性/注释）、SQL（强关键字 + FROM/WHERE/SET 等组合，避免英文句子误判）；只着色载荷段，前缀仍走普通 token；token 类为 `.log-json-*` / `.log-xml-*` / `.log-sql-*`（同样写在 LogAggregator 非 scoped style）。日志页**不使用 PageHeader**（空间优先）：工具栏 + 状态条压到单行/细行，搜索模式输入独占整行。token 颜色写在 LogAggregator 的**非 scoped** `<style>`（v-html 内容需要全局选择器，`:deep()` 在此无效），行高用 `leading-[1.5]`。
  - 局部模式：日志状态条用 `.log-chip`（行数/匹配/节点/预设）；数据库工具条 `.ng-tool`（图标在上文字在下、8px 圆角、hover/选中用 primary 混合色）、连接树行 `py-1` + 激活 `bg-primary/10`；`.tabs-boxed` 与 `.tabs-bordered` 一样统一为 pill；项目详情统计用 `tabular-nums` + 语义色（success/warning）。
  - 侧栏/标签栏：侧栏分「品牌区 + 分组导航 + 底部工具条」，导航项为 `.nav-item`（激活 = primary 13% 底 + 左侧 3px 光线）；标签栏为 `.tab-pill`（激活 = base-100 实底 + 内描边）。改这两处时同步 `src/layouts/__tests__/sidebarI18n.test.ts`。
- **lint 配置**（.oxlintrc.json）：`eqeqeq` 允许 `!= null` 惯用法（`null: ignore`）、`no-unused-vars` 豁免 `_` 前缀与 catch 参数；全项目 lint 当前 0 错误。
  - **坑（2026-10 已修）**：oxlint 是 ESLint 兼容子集，**不支持 `extends: ["modern"]` 这类 ESLint 共享配置**——写了会导致配置文件解析失败，lint 静默完全不跑（表现为 `pnpm lint` 报 "Unsupported named config"，规则一条都没应用）。正确写法是用 `plugins`（`typescript`/`oxc`/`vue`）+ `rules`。
  - **另外 `semi`/`quotes`/`curly` 也不是 oxlint 的规则**（属 ESLint 核心 style 规则，oxlint 交由 Prettier 管）；写进 `rules` 会直接报 "Rule not found in plugin 'eslint'"。格式统一靠 `pnpm format`（Prettier，配置见 `.prettierrc`）。

- **Tauri 中原生 `confirm()`/`prompt()` 不弹窗**（静默返回 false/null）：删除/覆盖确认必须用 `@tauri-apps/plugin-dialog` 的 `confirm()` 或组件内自定义弹层（参照 KanbanBoard 的 pendingConfirm/pendingBlock）；项目已有 plugin-dialog ^2.7.0 依赖。
- **后端 Tauri 命令参数名必须与前端调用一致**（serde 反序列化不映射别名）：周报模块曾因前端传 `params`/`startDate` 而后端要 `limit`/`weekStart` 导致整条链路失效（历史为空/字段空白/详情打不开）。新增命令前核对 `tauri/src/main.rs` 注册签名与 `tauri-api.ts` 调用参数。
- **Tauri 命令失败返回 `{success:false,error}` 不抛异常**：调用方必须显式检查 `success === false`（DBManager 曾把语法错误记为成功）。批量/写操作前确认返回结构。
- **UI 状态与后端字段语义对齐**：`types.ts` 的接口是准绳（Notes 的 pinned、WeeklyReport 的 weekStart/weekEnd 曾与本地重复接口冲突导致类型错误与字段丢失），改动前端类型先查 `core/src/logic/*.rs` 实际字段。
- **DevTools 加解密/编码工具格式约定**（2026-08）：`EncryptTool.vue` 密钥/IV/明文支持 hex/base64/utf8 格式选择、密文支持 base64/hex（字节流统一走 `parseBytes`/`bytesToString`/`bytesToWordArray`/`wordArrayToBytes` 工具函数）。易错点：① gm-crypto `SM4.encrypt/decrypt` 的 key/iv 只接受 32 位 hex 字符串（`bytesToHex` 转换）；② crypto-js bundle 含 `lib-typedarrays`，`WordArray.create(Uint8Array)` 正确按字节处理，无需手工转 words；③ `CryptoJS.Rabbit` 是 passphrase 模式（随机 salt，OpenSSL 格式），密文必须带 `Salted__` 前缀（8B salt + ciphertext），解密端先 `bytesToBase64` 还原 OpenSSL 字符串再 decrypt；④ 随机字节**不可**直接 `bytesToUtf8`（几乎必然非法 UTF-8 抛异常），UTF-8 格式的随机 IV 用 16 字符可读串生成；⑤ 非对称（SM2/RSA）库内部按 UTF-8 处理，加密输入仅支持文本。`HexTool.vue` String↔Hex 走 UTF-8 字节级转换（`TextEncoder`/`TextDecoder(fatal)`），Latin-1 为可选旧行为。
- **DevTools 编码/进制工具约定**（2026-08）：`toolUtils.ts` 的 `BASE64_CHARS` 是 `'A-Za-z+/'`（i<10 用数字），**勿改回带 `0123456789` 的旧表**——base 62/63 会错位成 `0`/`1`；base>36 的字符大小写敏感（`customParseBigInt` 转小写兜底）。`UnicodeTool.vue` 逆向解析用三个正则常量（`UNICODE_RE`/`HTML_ENTITY_RE`/`CSS_ENTITY_RE`）与 `fromCodePointSafe`（超 0x10FFFF → U+FFFD），改解析逻辑时优先复用，勿用裸 `String.fromCodePoint`（超范围会抛 RangeError 中断渲染）。`CryptoTool.vue` 摘要输出 hex/base64 由 `formatDigest` 统一（sm3 只出 hex，base64 需 `hexToBase64` 手动转）。`AsciiTool.vue` 用 `codePointAt` 而非 `charCodeAt`（emoji/非 BMP 代理单元问题）。
- **DevTools 编码/时间工具约定**（2026-08）：`JwtTool.vue` 的 base64url 解码必须走 `TextDecoder('utf-8')`（`atob` 直接返回 Latin-1，中文 payload 必乱码）。`UrlTool.vue` 编码策略三选：component（`encodeURIComponent`）/ uri（`encodeURI`）/ form（空格→`+`），**解码端 form 模式会把 `+` 还原为空格**（其他模式不动）。`TimeTool.vue` 的 `Date→Timestamp` 用 `zonedTimeToUtcMs`（Intl 时区偏移两次迭代，支持 DST），`new Date('YYYY-MM-DD HH:mm:ss')` 空格格式在 Safari/WKWebView 下 Invalid Date，必须走 `parseFlexibleDateTime`（替换为 `T` 分隔）。
- **DevTools HTML→Markdown 约定**（2026-08）：`HtmlToMdTool.vue` 用前端 `turndown` + `turndown-plugin-gfm`（headingStyle atx / fenced 代码块 / GFM 表格），后端 `convert_html_to_md`（html2md）已移除。易错点：① turndown 默认**不剥离** script/style/head/form 等，必须 `addRule`（用 `nodeName.toUpperCase()` 判断，`'svg'` 不在 `HTMLElementTagNameMap` 类型里不能用标签名数组）；② **不要剥 `form` 容器**（部分站点正文在 form 内，只剥 INPUT/BUTTON/SELECT/OPTION/TEXTAREA/LABEL 控件）；③ GFM 表格要求表头行，无 `<th>` 的表格 turndown 保留 HTML 原样（规范行为，非 bug）；④ `turndown-plugin-gfm` 无类型声明，需在 `vendor.d.ts` 加 `declare module`。
- **Markdown 渲染安全约定**（2026-08）：`composables/useMarkdownRenderer.ts` 的 `renderMarkdown` 是全局唯一 Markdown 渲染入口（marked + DOMPurify + hljs，首次被 HtmlToMdTool 预览使用）。安全铁律：① DOMPurify `ADD_ATTR` **禁止加 `on*` 事件属性**（曾因 `onclick` 白名单导致 XSS，Tauri `csp: null` 无拦截）；② code renderer 的 `language` 必须经 `escapeHtml` 转义，code 一律走 hljs 转义输出，**禁止原样拼 HTML**（"已高亮"跳过分支已删除）；③ 复制按钮用 `data-copy-target` + `setupCopyCode()` 事件委托（返回 handler 绑容器 click），**禁用内联 onclick**；④ 预览容器样式用 scoped `:deep()` 自包含（`.markdown-body` 不要依赖 NoteManager 的全局样式是否加载）。
- **DevTools 网页抓取限制**（2026-08）：`HtmlToMdTool` 的 `fetch_page_content` 用 reqwest 直接 GET，**无法抓取 JS 动态渲染（SPA）页面**（如支付宝文档 opendocs.alipay.com——HTML 仅 18KB 空壳、正文 15 字符，内容靠 webpack 异步加载）。前端用 `isSpaShell`（HTML>1500 且去 script/style 后可见文本<200）检测空壳并提示用户浏览器打开复制粘贴；检测阈值勿放宽到可见文本≥200（会误伤 SSR 慢渲染页的提示路径），打开浏览器用独立 `fetchedUrl` 变量 + `https?://` 协议校验（勿读当前输入框，用户可能已改）。
- **DevTools SPA 渲染抓取**（2026-08）：`fetch_page_content_js` 命令用隐藏 WebView（`WebviewWindowBuilder.visible(false)`）执行 JS 后提取正文，前端 `HtmlToMdTool` 检测 SPA 空壳（`isSpaShell`）自动降级调用，失败则提示浏览器打开复制。关键约定：① 拿 eval 返回值用 `eval_with_callback`（Tauri≥2.11.5，回调 `Fn(String)` 收 JSON 序列化结果；oneshot Sender 需 `Mutex<Option<Sender>>` 包住——Fn 闭包不能 move）；② 窗口 label 用原子计数器（时间戳会碰撞且 close 失败后同 label 重建永久失败），close 错误打 `log::error!`；③ 渲染完成判定=正文容器存在且文本>200 或整体文本>1000（防 404/验证页提前判定），eval 超时 2s、总超时 15s；④ 安全前提：capabilities 仅 local 域，远程页面无 Tauri IPC 权限，隐藏 WebView 加载任意 URL 无本地数据面；⑤ 提取 JS 剥离 nav/header/footer/iframe/form 等，正文选择器列表 `main, article, [role="main"], .markdown-body, #content, .article-content, .doc-content, .markdown`。
- **DevTools SPA 抓取提取与 SSRF 加固**（2026-08）：① 正文提取等待策略：轮询候选容器「文本最多者」长度，**连续两次采样相同**才判定渲染完成（防 SPA 懒加载正文时提前提取只抓到目录），稳定后再等 1.2s、提取后校验 HTML>800 字符，总超时 20s——曾因「整体文本>1000 即判定」导致支付宝文档页只抓到侧边目录；② SSRF 防护铁律：`is_blocked_host` 必须用 `Url::host()` 的 `Host<&str>` 枚举匹配——**`host_str()` 对 IPv6 返回带方括号 "[::1]" 导致 parse<IpAddr> 恒失败绕过**；reqwest 禁自动重定向（`Policy::none()`）手动逐跳每跳重校验；`on_navigation` 用 `port_or_known_default()` 锁同 host:port；拦 CGNAT 100.64/10（阿里云元数据 100.100.100.200）、mapped/compatible/site-local IPv6；③ fetch.rs 的 `#[cfg(test)]` 单测（fetch:: 模块 3 个）是 SSRF 回归防线，改校验逻辑必须同步更新。
- **DevTools SPA 提取换行与代码块**（2026-08）：① **turndown 会把文本节点内的 `\n` 折叠成空格**（HTML 规范），`white-space: pre-line` 渲染的页面（支付宝文档等）换行只在文本节点里，必须提取时把正文容器文本节点的 `\n` 转成 `<br>`（递归遍历 childNodes，**跳过 pre 内节点**——代码换行必须原样，insidePre 向上查祖先）；② 代码块可能在正文容器**外**（独立 code-section），提取时需 `document.querySelectorAll('pre')` 收集容器外 pre 附加到结果（`extracted-code` 包装）；③ 验证方式：happy-dom（vitest 自带 20.9.0）模拟 DOM 跑 EXTRACT_JS + turndown 完整链路。
- **DevTools SPA 代码块提取（CodeMirror）**（2026-08）：支付宝等文档站的代码块用 **CodeMirror** 渲染（页面加载 `CodeMirror.js`），不是标准 `<pre><code>`：① 结构是 `.CodeMirror > .CodeMirror-code > pre.CodeMirror-line`（每行一个 pre），必须提取时按行拼接转成标准 `<pre><code>`（行号在 `.CodeMirror-gutter .CodeMirror-linenumber`，选择 `.CodeMirror-code .CodeMirror-line` 可排除）；② 代码块可能**默认折叠**（`ne-codeblock-collapsed-button` 按钮，CodeMirror 懒渲染折叠时 DOM 无代码）——提取前要 `click()` 展开，采样判定（SAMPLE_JS）须把 `.CodeMirror` 的 innerText 计入，否则折叠代码块文本不触发渲染完成判定；③ 判定方式：从页面 HTML 找 `CodeMirror.js`/chunk 里 `className:"ne-code"`、`collapsed` 状态确认；验证用 happy-dom 构造 `.CodeMirror` 结构跑 EXTRACT_JS。
- **DevTools SPA 代码块提取（CodeMirror）**（2026-08）：支付宝等文档站的代码块用 **CodeMirror** 渲染（页面加载 `CodeMirror.js`），不是标准 `<pre><code>`：① 结构是 `.CodeMirror > .CodeMirror-code > pre.CodeMirror-line`（每行一个 pre），必须提取时按行拼接转成标准 `<pre><code>`（行号在 `.CodeMirror-gutter .CodeMirror-linenumber`，选择 `.CodeMirror-code .CodeMirror-line` 可排除）；② 代码块可能**默认折叠**（`ne-codeblock-collapsed-button` 按钮，CodeMirror 懒渲染折叠时 DOM 无代码）——提取前要 `click()` 展开，采样判定（SAMPLE_JS）须把 `.CodeMirror` 的 innerText 计入，否则折叠代码块文本不触发渲染完成判定；③ 判定方式：从页面 HTML 找 `CodeMirror.js`/chunk 里 `className:"ne-code"`、`collapsed` 状态确认；验证用 happy-dom 构造 `.CodeMirror` 结构跑 EXTRACT_JS。
- **DevTools SPA ne-doc 标签适配**（2026-08）：支付宝等阿里系文档站正文用飞书/Lark 文档引擎（**ne-doc**）渲染，自定义标签 `ne-p`/`ne-text`/`ne-strong`/`ne-em`/`ne-uli`/`ne-table`/`ne-card`/`ne-viewer-b-filler`——turndown 不识别导致段落不换行、表格留原始 HTML、代码块变纯文本。EXTRACT_JS 必须规范化：ne-text→文本（ne-bold=true→strong）、ne-p→p、ne-uli→li（删 ne-uli-i 符号列、ne-uli-c→span、相邻 li 包 ul）、ne-table→标准 table+**首行 td→th**（GFM 表格要求表头）、ne-card→img（只留 src/alt）、ne-viewer-b-filler 删除。用 `renameTag`（移动子节点）而非 innerHTML 复制（自定义标签序列化会丢内容）。**执行顺序关键**：normalizeNeTags → convertCodeBlocks → preserveNewlines（代码内 \n 必须在转 pre 前保留，否则被 br 破坏）。验证用 happy-dom 构造 ne-* 结构跑 EXTRACT_JS + turndown 链路。
- **DevTools SPA 懒加载触发**（2026-08）：支付宝等文档页用 **IntersectionObserver 懒加载**（代码块等元素进入视口才渲染），隐藏 WebView 不滚动则代码块永不在视口 → 抓不到。SAMPLE_JS 必须**交替滚动**（`window.__spaScrollToggle` 到底/回顶，700ms 轮询间隔天然分帧）触发 IO；EXTRACT_JS 提取前再滚到底回顶补漏。滚动会使文本持续增长 → 稳定判定（连续两次采样相同）自然重置，最终全量加载后稳定。
- **DevTools ne-doc 表格单行化**（2026-08）：ne-doc 表格 `ne-td > div.ne-td-content > ne-p` 嵌套块级，turndown 对 td 内块级输出换行 → GFM 表格单元格跨行断裂渲染不出。EXTRACT_JS 的 ne-table 段必须：td/th 内 `div/p` 降级为 `span`（renameTag）、`br` 删除、文本空白折叠为单空格（foldText 递归），preserveNewlines 跳过 `TABLE`。`\_`（下划线转义）渲染正常属 turndown 默认行为，非 bug。
- **数据库管理 ES 模块**（2026-08）：连接类型新增 `elasticsearch`（复用 `db_connections` 表，Basic Auth 可选、默认端口 9200，密码复用 `try_decrypt_password` 密文/明文兼容）。后端走 `tauri/src/commands/es.rs`（reqwest REST 直连，`EsClient` 存入 CONNECTION_POOL 的 `DbConnection::Elasticsearch` variant，`db_connect`/`db_test` 已加 `elasticsearch` 分支）；前端 `EsManager.vue` 以 `esManager` tab 打开（`TabType`/`openEsManagerTab`），连接树展开时 ES 跳过 SQL 数据库加载。易错点：① ES `_stats` 响应 `indices[name]` 下**直接是 `primaries`/`total`**（无 `_all`），文档数/存储取 `stats.indices[name].total`；② 字段化过滤 DSL 由前端 `buildQuery` 生成 bool `must`/`must_not`/`filter`：keyword→`term`、text→`match`、数字/日期→`range`、布尔→`term true/false`，全文关键词走 `query_string`；③ `_cat/indices` 的 `docs.count`/`store.size` 是字符串需 `Number()` 转换；④ 文档删除用 `@tauri-apps/plugin-dialog` 的 `confirm()`（勿用原生）；⑤ 删除多索引时其中一个不存在会整体 404（ES 语义，错误信息透传即可）。
- **CICD 复制配置工具路径覆盖**（2026-08）：复制配置后 `runToolDetection()` 曾**无条件**用 `detectToolPaths` 覆盖 `config.javaHome/mavenHome` 等 → 把 sdkman java 覆盖成 `/usr`，maven 部署时 mvn 用 `/usr/bin/java`（macOS GraalVM stub）卡死在启动检查、零输出、部署停在 build 阶段。已改为**空才回填**（与 SDK 段/loadConfig 一致）。约定：`runToolDetection`/工具路径填充一律空才回填，禁止无条件覆盖用户已配置路径。易错点：maven 配置 `javaHome=/usr` 必卡（`/usr/bin/java -version` 在后台 spawn 下会弹安装框/卡死）。
- **CICD 部署命令超时**（2026-08）：`cicd_deploy.rs` 的 git/npm/mvn 命令原均 `.output()` 无超时，遇 `.git/index.lock` 死等、SSH 认证、网络阻塞会**无限挂起**（deploy_logs 永久 running progress 0）。已加 `with_timeout` 阶段超时（git 300s/deps 600s/build 900s/ssh 600s/restart 120s）+ `kill_on_drop(true)`（超时杀子进程释放锁）+ `clean_git_index_lock`（只删 mtime>60s 残留锁）。约定：部署引擎新命令必须带超时；git_clone 模式所有配置共用 `cicd_workspace_dir()/repo_name` 工作目录，多配置会共享（勿按配置隔离假设）。注意 `kill_on_drop` 只杀直接子进程，sh 包装命令的孙进程可能残留（可接受）。
- **plugin-dialog confirm 必须 await**（2026-08）：`@tauri-apps/plugin-dialog` 的 `confirm` 返回 `Promise<boolean>`，漏 `await` 时 `proceed` 恒为 truthy → 确认框永不弹出、破坏性操作直接执行（DeployPanel 回滚审核分支曾漏 await）。规则：引入 plugin-dialog 后**所有** `confirm(` 调用都要 `await`（含 if 分支），改前 grep 全文件确认无遗漏。
- **CICD 依赖更新检测**（2026-08）：git_clone 模式 `install_dependencies` 原「node_modules 非空即跳过」导致 pull 新依赖后构建用旧依赖报错。已改为 `deps_need_update`（core/cicd_deploy.rs）：比较顶层 lock（`package-lock.json`/`pnpm-lock.yaml`/`yarn.lock`）与 node_modules 内安装副本（`.package-lock.json`/`.pnpm/lock.yaml`/`.yarn-integrity`）的 **mtime**，lock 更新才重装，install 后自然跳过。易错点：① **勿用内容 hash 比较**——npm 顶层 lock 含 root `""` 条目而安装副本不含，内容必然不同会恒重装；② 安装副本不存在（yarn berry 无 `.yarn-integrity`）时退回与 `node_modules` 目录 mtime 比较；③ 仅 git_clone 模式走 `install_dependencies`，local 模式不装依赖。
- **nginx 模块约定（2026-10 补齐）**：与 nginxWebUI 对齐核查的产出，几条是本会话付出实际代价换来的。

  1. **验证目标必须覆盖全部测试层——`cargo check` / `--lib` 各自都漏一大块**。同一类盲区在本会话踩到三次：
     - `cargo check --workspace` **不编译 `#[cfg(test)]`**：给结构体加字段时 check 通过，但内联单测构造字面量漏改，无人发现。
     - `--lib` **不含 `core/tests/` 集成测试与 doc-tests**：只跑 `--lib` 会长期漏掉它们的失败。实例（2026-10-14 首次跑全量才发现）：`cicd_data_null_step_ids` 断言早已过期而一直失败；`sql_safety.rs` 里用 `///`+4 空格缩进写的说明被 rustdoc 当作 Rust doctest 编译失败（缩进块=可编译示例，要写 ​```text 围栏）。
     **收尾固定跑 `cargo test --workspace --no-fail-fast`**（含 lib / tests/ / doc），开发中再用 `cargo check --workspace` 与 `cargo test -p supertool-core --lib --no-run` 快速迭代。
     ⚠️ 另外**"我常跑的那几个命令"不等于"项目的全部测试"**：引用文档结论前先自己跑一次核实（本会话曾因照抄"备份覆盖已扫清"而差点漏掉这两处）。
  2. **新增表必须登记到备份清单（否则「备份→恢复」静默丢数据）**。备份覆盖有**两套机制**：① `backup.rs` 的 `pub const EXPORT_TABLES`（通用导出，走 snake→camel key）；② 专用导出路径 + `pub const GENERIC_TABLES`（导入引擎的权威映射，todos/servers/notes/cicd 五表等走这条）。普通新表只需加 `EXPORT_TABLES` + 导入清单里的对应条目。防护网：`test_all_business_tables_are_covered_by_backup` 对比**库中全部业务表**与「两者并集」（只有能导入回来才算被备份），新表忘记登记即失败；白名单 `INTERNAL_TABLES` 仅限真正不该备份的表且须写明理由。**教训**：2026-10 本会话先发现新增的 3 张 nginx 表漏备份，追查时发现另有 8 张表**从未被任何机制覆盖**（web_users 登录账号、assistant_skills 自定义技能、im_* 消息）——根因是「清单硬编码 + 无全表校验」。
  3. **新增 preset 子表必须手动加入级联删除清单**。`delete_nginx_preset`（`core/db/nginx.rs`）是**手动遍历表名**做级联，不依赖 FK。新加 `nginx_*` 表（如 `nginx_www_dirs`/`nginx_logs`/`nginx_preset_targets`）若忘记加进去，删除预设后会残留孤儿行。新表务必配一项「删除 preset 后子表清空」的测试。
  4. **主键不要依赖调用方填写——db 层的 `add_*` 必须兜底生成**。`core/src/db/nginx.rs` 的 `add_*` 系列原先都不生成 id：GUI 由前端 `crypto.randomUUID()` 提供，掩盖了这一点；而 CLI 的 `nginx add` 传 `id: String::new()`，记录以**空主键**落库（无法编辑/删除、无法按 id 关联子表），2026-10 浏览器实测发现。已修 `add_nginx_preset`（`np_*`）与 `add_config_version`（`nv_*`）；`set_preset_targets` 是唯一原本就做对的（可作范式）。**新增 `add_*` 时必须在 db 层兜底**，并配一项「传空 id 也能落非空主键」的测试（`test_add_functions_generate_id_when_empty`）。判据：CLI 只构造 3 个 nginx 实体（preset/update/preset_target），故其余 `add_*` 当前不可达——但 GUI 之外的任何新写入路径都会踩到，属独立缺陷面。
  5. **`CREATE TABLE IF NOT EXISTS` 不会给已存在的表补列**。改 `nginx_*` 表结构时，除了改建表语句，**必须同时加 `ALTER TABLE ... ADD COLUMN` 迁移**（`core/db/mod.rs` 迁移区），否则老库缺列、查询直接报 `no such column`。已用 `sort` 列踩过。
  6. **按 preset 查询的通用助手要求 `ORDER BY sort`**。`get_all_by_preset` 会拼 `ORDER BY sort ASC, createdAt DESC`，新表若没有 `sort` 列会直接报错。
  7. **凭据类字段落库前必须 `encrypt_password_sync` 加密、返回前端前 `try_decrypt_password` 解密**（`NginxCert` 的 15 个 DNS 凭据列即如此）。易错点有三：① 只加密非空字段，避免把「未填写」写成密文空串；② 从 DB 读回的是密文，构造外部命令（如 acme.sh）前必须先解密，否则会把密文当 API Key；③ **回写时用 `db::nginx::update_nginx_cert`（原样写入）而非 `CoreService::update_nginx_cert`（会再加密一次）**——二次加密会导致解密只得一层、外部命令拿到密文而静默失败。
  8. **凭据加密白名单与访问器必须闭合**。`CERT_SECRET_FIELDS`（`core/db/nginx.rs`）+ `secret_by_name`/`set_secret_by_name` 是三份必须一致的清单，而 `encrypt_cert_secrets` 的实现是 `secret_by_name(f).unwrap_or_default()` + `if cur.is_empty() { continue }`——**白名单有字段但访问器漏分支时，该凭据会被静默跳过、以明文落库且不报错**（凭据泄露是无声的，比崩溃危险）。防护：`every_secret_field_has_working_accessors` 对白名单每字段做 set→get 往返。同类模式（加密白名单 + `unwrap_or_default` + `continue`）出现在任何"清单驱动"的加密/脱敏代码里都适用。
  9. **拼远程 shell 命令时，来自用户/DB 的值一律经 `shell_escape_path`（单引号转义）**，并插在 `'...'` 内。**绝不把值裸拼进会被 `source` 的 env 文件**——`KEY=value` 中的 `$(...)`/反引号/分号会被执行（本会话在 ACME env 注入上实际踩到这个漏洞）。需要注入 env 时用 heredoc + 单引号包裹，只有自己写死的常量（如 `HOME`）才保持可展开。项目内已有 4 处等价转义实现（`nginx.rs`/`cicd_deploy.rs`/`log_presets.rs`/`cli/utils.rs`）。
  10. **nginx 命令（二进制路径 / prefix / reload）不要硬编码**，走 `nginx_basic_settings` 保留键：`nginx_exe`、`nginx_prefix`、`nginx_reload_cmd`（未配置时回退默认值）。`include mime.types` 这类相对路径是按 nginx **prefix**（编译时 `--prefix`）解析的，不是按 `-c` 所在目录——自编译/Docker 场景必须配 `nginx_prefix`，否则 `nginx -t` 失败。
  11. **nginx 辅助文件随二进制内嵌**（`core/src/logic/nginx_aux.rs` + `core/assets/nginx/`），部署时按「不存在才写」铺设，避免覆盖发行版自定义内容。资源文件行尾统一 LF 以保证 `include_str!` 构建可复现。
  12. **ACME 走目标机上的 `acme.sh`**（不内嵌 ACME 客户端）。**签发是幂等性无关操作，绝不走 `run_ssh_with_retry`**——网络抖动触发的自动重试会重复提交订单（可能撞 Let's Encrypt 速率限制）。用 `stream_command_independent` + 显式墙钟超时（180s）。证书路径取确定性位置（`~/.acme.sh/<domain>[_ecc]`），stdout 文案仅作兜底（acme.sh 输出文案已多次变动，依赖它会静默失效）。
  13. **ACME 签发/续签必须按证书串行**。同一张证书有两条并发路径：定时 `acme_renew_loop`（每 2h）与用户手动 `issue/renew_nginx_cert`。并发会重复提交 ACME 订单（可能撞速率限制）并损坏 `~/.acme.sh/<domain>` 状态目录。用 `nginx_acme::try_begin_issuance` 的 RAII 守卫（按证书 id 串行、跨证书可并行；参考端的全局 `isInApply` 粒度过粗）。**注意失效模式**：漏释放守卫会让该证书永久无法再签发，比并发本身更糟，因此必须保证 `?` 提前返回与 panic 路径都释放（有专门测试锁定）。
  14. **破坏性路径操作必须在「归一化之后」校验，禁止用通配符拼删除命令**。`clean_nginx_www_dir` 曾生成 `rm -rf '<dir>'/*`，而 `"/"`/`"//"`/`""` 经 `trim_end_matches('/')` **都变成空串** → 命令成了 `rm -rf ''/*`，真实 sh 会把 `''/*` 展开为 `/*`（绝对路径），**等于清空根目录**，且 `exit 0` 还报告成功。只查「原始值是否为空」不够（`"/"` 不是空串）。规则：① 归一化后再校验（非空、绝对路径、层级 ≥2、无 `..`，见 `validate_clean_dir`）；② 删除用 `find '<dir>' -mindepth 1 -maxdepth 1 -exec rm -rf -- {} +` 而非通配符；③ 目录不存在要报错，不要 `exit 0` 静默成功。
  15. **远程删除类操作必须在服务端加路径护栏，不假设调用方正确**。`delete_sftp_file`（`tauri/commands/servers.rs`）生成 `rm -rf '<path>'`，path 来自调用方。前端虽只传「已列出的目录项」（正常不会是 `/`），但 CLI/未来调用方或前端 bug 都可能传危险值，而 `rm -rf '/'` 一次即删整台服务器。规则：拼删除命令前先过 `validate_delete_path`（非空/绝对路径/非根/层级≥2/无 `..`，与 `validate_clean_dir` 同源），不通过就直接返回错误、不执行任何命令。
  16. **一键同步（`sync_nginx_preset_*`）必须复制部署审批门禁**（`nginx_requires_approval`）。同步会写入多台服务器，漏掉门禁即成为绕过通道。CLI 侧 `deploy` 与 `sync` 均返回 `EXIT_UNAUTHORIZED(3)`。
  17. **本机删除类操作同样必须过 `validate_delete_path`，且不能依赖宿主权限兜底**。`disk_cleaner::delete_items` 原先只查 `path.exists()` 就 `remove_dir_all`，而前端 `DiskCleaner.vue` 的 `currentPath` 初值就是 `/`、`goUp` 仅在 `/` 禁用、条目「删除」按钮无层级判断 → 用户可点掉 `/etc`、`/usr`。规则同第 15 条，但**本机删除比远程 SFTP 更严重**：远端尚有部署快照可回滚，本机删除不可逆。另需核对不误伤正常功能（`get_cache_paths` 的路径层级均 ≥2）。
  18. **安全护栏类测试必须断言「拒绝理由出自护栏」，否则会在无护栏时假通过**。反例（本会话实际写出过）：只断言 `success 为空 + failed 数量匹配`——在 macOS 上 `/etc` 属只读根卷，即使完全没有护栏，`remove_dir_all` 也会失败并同样进入 `failed`，测试**因系统权限而通过**；换到 Linux 以 root 运行，同一份代码会真的删掉 `/etc`。正确写法：断言失败原因文本包含护栏特有的标记（如「拒绝删除」），并**实测移除护栏后该测试必须失败**。同理适用于任何「被拦下」的断言：要区分是被测逻辑拦的，还是环境/权限/网络碰巧拦的。
  19. **护栏必须下移到「汇聚点」，不要加在调用方**。第 15 条的护栏最初只做在 tauri 命令层，而 `core::sftp_delete_file` 有 **3 个调用方**（tauri 的 `is_dir=false` 分支、web dispatch、CLI 各自的黑名单）—— 结果 web 这条**面向远程请求**的路径完全无校验，传 `filePath="/"` + `isDir=true` 即可在目标机执行 `rm -rf '/'`（且 `delete_sftp_file` 不在 `requires_admin`、也不查服务器级审批）。教训：**规则复制到调用方 = 每新增一个调用方就多一处遗漏**，而新增者不会知道要有那份校验。做法：在多条路径共同经过的最内层函数校验一次（`core::sftp_delete_file` 里调 `validate_delete_path`），调用方只在「自己额外拼命令」时补一道（如 web 层自己拼 `rm -rf`）。判别信号：同一个安全规则出现两份以上实现，即应合并到汇聚点。
  20. **一致性/等价性测试必须包含「不该被采信的输入」，否则只比对我挑的用例会空洞通过**。反例（本会话实际写出并差点提交）：为证明「审计与限流对客户端 IP 的判断不会漂移」，我写了 `audit_and_limiter_agree_on_client_identity`，只断言两侧输出相同，用例全是**双方都支持的头**。注入真实漂移（给限流单独加 `x-real-ip`）后测试**仍然全绿** —— 因为没有任何用例包含那个头，分歧只在未测输入上才显现。正确写法：额外加「仅发送**不在受信清单里**的头」，断言**两侧都必须忽略它**（而不是断言两侧相同）。推广到一切「两处实现必须一致」的测试：只测正例的对比等于没测。是 CLAUDE.md 第 18 条的变体。
  21. **SQL 是字符串，编译器不校验列名 —— 必须把「SQL 里引用的列」与「真实 schema」交叉比对**。第 5 条的补列迁移之所以反复被漏，根源在此：`INSERT INTO t (a, b, c)` 写错列名、或给结构体加了字段却忘了 DDL，`cargo check` 全部通过，**只有运行时执行到那条 SQL 才炸**，而且往往炸在低频路径上（本会话实例：`file_transfers` 的 INSERT 引用了表中不存在的 `localUserId`，导致局域网文件传输记录**从来没能保存过**；`add_note_group` 漏写 `NOT NULL` 的 `updatedAt`，导致**新建笔记分组每次必失败**）。做法：用 `PRAGMA table_info` 读出每张表的真实列，正则抽出 core/tauri/webserver 里所有 `INSERT ... (...)` 与 `UPDATE ... SET col=` 的列名取差集，一次扫清。同一套扫描还应查「INSERT 是否漏写 NOT NULL 且无 DEFAULT 的列」。**写这类测试时建库要走应用真实的 `Database::new`，不要在测试里另写 CREATE** —— 否则测试表与真表脱节，测了等于没测。
  22. **`webserver/src/dispatch_generated.rs` 是生成产物，手工改动等于没改**。文件头部即写明「请勿手动编辑本文件，重新生成即可覆盖」，由 `python3 scripts/gen_dispatch_v2.py` 从 `tauri/src/commands/` 解析生成（只收录「函数体恰好是单个 core 调用」的纯直通命令）。两条约束：
     - **需要自定义参数解析/形状适配的命令（如取内层 `data` 避免双层信封），必须写在手写的 `dispatch.rs`**，不能写进生成文件。本会话实际踩过：把 `mfa_parse_uri` 手工加进生成文件（提交 `3087ddb4`），后来重跑生成器把它**静默抹掉**，MFA 粘贴 otpauth 链接的功能当场坏掉——不是编译错、不是测试红，只有专门跑一次生成器才会发现。
     - **生成产物会随源码演进滞后**：Tauri 命令在被重构后可能变成"可自动生成的纯直通"形态，此时必须重跑生成器才会收录。本会话一次重跑就让 Web 分支数从 63 涨到 73（补上 ACME 签发/续签、WWW 目录、Nginx 日志等 10+ 命令）。
     防护：`web_commands_lock_tests` + `webserver/web_commands.lock`（**自动生成的全量注册表快照**）。
     ⚠️ 别用「手工维护的必须存在清单」当防线：本会话实际注册了 61 个命令，
     而最初那份手写清单只有 16 项 —— 另外 45 个被删掉也不报警。
     手写清单必然漂移（写下时是全的，之后每加一个都要有人记得回来补）。
     **收尾固定三步**：
     ① `python3 scripts/gen_dispatch_v2.py && python3 scripts/gen_verbatim.py` 后看 `git diff`；
     ② `python3 scripts/web_commands_lock.py`（报「命令消失」即回归）；
        新增命令确认无误后 `--write` 更新基线；
     ③ `cargo test --workspace --no-fail-fast`（含 lib / tests/ / doc）。
  25. **三条"跨层契约"必须靠脚本扫，不能靠人记得**。本会话用三个可重复的探测脚本抓到十余个"不报错、只是功能不对"的缺陷（都是 `unwrap_or`/`||` 把缺失静默兜底）。收尾或改完接口后按需跑：
     - `scripts/sql_schema_check.py` —— SQL 里引用的列 vs 真实 schema（第 21 条的自动化）。建库必须走应用真实 `Database::new`（否则表与真表脱节）。⚠️ 解析前**必须把 Rust 的续行反斜杠折成空格**，否则会得到 `'\n         deployPath'` 这类假列名（初版就这么误报过 3 处）。
     - `scripts/cli_key_mismatch.py` —— CLI 读的 JSON 键 vs 后端产出的键。⚠️ **命令返回空数组时任何键都"缺失"**，必须先造出数据再判定（初版报过 31 个假候选）。
     - `scripts/phantom_fields.py` —— 前端类型声明了但表里没有的字段（幻影字段：用户能传/UI 会读、值被静默丢弃、永远显示默认值）。⚠️ 只取**顶层**字段，否则嵌套对象（`Project.stats: {total,…}`）会误报成"缺 4 列"。
     - `scripts/guide_consistency.py` —— `stool guide`（**给 AI 看的用法文档**）里写的命令/参数是否真实存在。与其他脚本不同，它报出的**每一条都是确定的问题**：`--help` 的退出码是硬判据，没有推断成分。理由：Agent 照着错文档调用只会失败或瞎猜，而它通常不会去翻 `--help` 纠正。改 CLI 后顺手跑一次。
     另有运行时的 `scripts/probe_response_shapes.py`（双层信封）与 `scripts/probe_param_keys.py`（后端要求的键前端从不发送），都需要先起一个**隔离 HOME** 的实例并登录。
     **共同教训**：这类脚本的误报率与人肉核实成本都很高，所以每个脚本头部都要写清"我第一版怎么误报的、使用前提是什么"；报出的候选**一律要人工确认**才能定性为缺陷。
  23. **测试绝不可操作真实数据目录 —— 会删东西的函数必须先拆出「可注入目录」的版本**。本会话实际造成破坏：给 `clean_temp_dir` 写测试时，用例直接指向真实路径 `~/.supertool/tmp/image`，其中 `max_age_hours = 0` 那条（语义＝"超过 0 秒的都清掉"）**删掉了该目录里用户的 4 个真实文件，无法还原**。
     规则：
     - 凡函数体内含 `remove_file` / `remove_dir_all` / 写文件 / 改配置，**先拆成 `fn 逻辑(dir: &Path, …)` + `pub fn 生产入口()` 薄封装**，测试只测前者、且一律用 `tempfile::tempdir()`。项目里 `wireguard.rs` 的测试一直这么做，是既有范式。
     - 写完测试要**验证它没碰真实环境**：放一个哨兵文件（`touch <真实目录>/__sentinel`），跑测试后确认它还在。这比"看测试通过"可靠 —— 破坏往往发生在**失败的**那次运行里（本次就是）。
     - 阈值类参数尤其危险：`0`、`u64::MAX` 这类边界值会放大删除范围，测试里只能配隔离目录。
     - 清理测试自己造的文件时，**逐个精确删除**（`rm -rf` 通配在真实目录上等于第二次事故）。
     附带教训：这次还因为 `python3 -c` 的 f-string 里混了中文引号导致**语法错误、写入被静默跳过**，我一度以为"已改成隔离目录"，实际旧代码还在原地继续破坏真实目录 —— **改完必须 grep 确认新内容真的落盘**，不能只看脚本没报 SyntaxError 之外的东西。
  24. **批量"补齐未注册命令"之前，必须先确认每一条是否**故意**不注册**。本会话做了大量「Web 未注册 → 补注册」的工作，而盘点脚本（`scripts/web_command_gaps.py`）会把**所有**未注册命令一律报成缺口 —— 包括安全上**必须保持不可达**的那些。
     实例：`account_*`（建/删管理员账号、改密码、改角色）由桌面端经 Tauri IPC 直连 core，`tauri-api.ts` 里 `adminApi` 上方明确写着不变量「Web dispatch **不注册** `account_*` → 账号管理对公网**结构性不可达**」。若照缺口清单"顺手补上"，就等于把账号管理开放到公网入口，**而且这次改动看起来完全合理、评审容易放过**。
     规则：
     - 补任何未注册命令前，先 grep 该命令名附近有无「不注册 / 不可达 / 仅桌面 / isTauri」类说明；
     - 对确实应当永久不可达的命令，加**反向断言测试**锁住（见 `account_commands_not_web_reachable_tests`），而不是只写注释；
     - 反向测试必须自带"检测器有效性"检查（断言它能读到已知已注册项、对不存在项返回 false），否则它会**永远绿**（本会话多次栽在检测器静默失效上）；
     - 盘点工具本身也要定期**闭合盲区**：本会话发现它不认 `imInvoke`/`imCall`（IM 专用封装），对 IM 的 12 个命令是盲的 —— 恰好都已注册才没出事，属运气。改完后要**造一个假缺口验证**脚本真的能报出来。
