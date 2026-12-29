> **通宵迁移终版报告（W9 / 0.8.0）**：[OVERNIGHT-FINAL-REPORT.md](OVERNIGHT-FINAL-REPORT.md) · 路由矩阵：[MIGRATION-MATRIX.md](MIGRATION-MATRIX.md)

# SuperTool Lite（`desktop-gpui`）

基于 GPUI 0.3 + GPUI Kit 1.1 的独立验证版桌面壳，与现有 Tauri 壳（`tauri/`）、Vue 前端（`src/`）、Web 服务（`webserver/`）**完全并行**，共享 `supertool-core` 的业务逻辑与 SQLite 数据模型。

SuperTool Lite 是独立验证版，最终交付与 Go/No-Go 结论、性能对比、安装指引详见 **[M5-REPORT.md](M5-REPORT.md)**；二期（M6–M8 / 0.2.0）交付详见 **[PHASE2-REPORT.md](PHASE2-REPORT.md)**；对齐原版专项（菜单/样式/功能差距矩阵）详见 **[ALIGNMENT-REPORT.md](ALIGNMENT-REPORT.md)**。

本目录对应 M1 + M2 + M3 + M4 + M5 + M6 + M7：
- **M1**：工程基座 + Tokio 桥接 + 主壳骨架（侧栏 / TabBar / 状态栏）+ 真实待办/服务器页。
- **M2**：SSH 终端 MVP（事件驱动 PTY、alacritty 网格自绘、按键编码、中文 IME 上屏）；已修正 UTF-8 locale 与 IME 职责划分。
- **M3**：数据库连接浏览 + tree-sitter SQL 高亮编辑器 + 10 万行虚拟滚动 DataTable。
- **M4**：概览看板 + 待办增强（编辑/删除/筛选/子任务）+ 基础 AI 对话（Markdown 流式 + 思考区 + 工具调用卡片）。

## 依赖与版本

| 项 | 版本 |
|---|---|
| `gpui-kit` | `=1.1.0`（其 `gpui-pre` feature 锁定 `gpui =0.3.0`、`gpui_platform =0.3.0`） |
| `gpui` | `0.3.0`（由 `gpui-kit` 传递，不单独声明） |
| `alacritty_terminal` | `=0.26.0`（edition 2024 / MSRV 1.85，vte `0.15.0`） |
| `gpui-kit` feature | `tree-sitter-sql`（SQL 语法高亮，底层 `tree-sitter-sequel`） |
| `sqlformat` | `0.5.1`（SQL 格式化按钮） |
| Rust | 1.100.1（GPUI Kit 1.1 使用 edition 2024） |
| 默认 feature | `gpui-pre`, `component`, `assets`, `x11`, `web-threads`；Linux 平台另启用 `wayland`, `font-kit`, `runtime_shaders` |

本机（Debian 13 trixie / niri Wayland）已具备编译与运行所需系统库：`libwayland-dev`、`libxkbcommon-dev`、`libxkbcommon-x11-dev`、`libfontconfig-dev`、`libfreetype-dev`、`libvulkan1`（含 lavapipe 软件渲染驱动）、`libgtk+-3.0-dev`。首次链接实测缺少 `-lxkbcommon-x11`，已补装 `libxkbcommon-x11-dev`、`libxcb-xkb-dev`；`cargo test -p supertool-core` 的 CICD 用例需要 `zip`，已补装。`pkg-config --modversion vulkan` 为空是因为只装了运行库 `libvulkan1` 而非 `libvulkan-dev`；`ash`/`wgpu` 通过 `libvulkan.so.1` 动态加载，不需要 `-dev` 包即可编译运行。

## 运行

```bash
cargo build -p desktop-gpui
./target/debug/desktop-gpui
```

可选环境变量：

```bash
SUPERTOOL_LITE_DATA_DIR=/tmp/supertool-lite-demo cargo run -p desktop-gpui
# M2 / M3 本机验收脚本：自动打开指定 server_id 的终端并依次执行无害演示命令
SUPERTOOL_LITE_DATA_DIR=/tmp/supertool-lite-demo SUPERTOOL_LITE_M2_DEMO=lite-local-sshd ./target/debug/desktop-gpui
# M3 数据库演示：自动连接本地 10 万行 SQLite 测试库、执行查询与虚拟滚动
SUPERTOOL_LITE_DATA_DIR=/tmp/supertool-lite-demo SUPERTOOL_LITE_M3_DEMO=1 ./target/debug/desktop-gpui
# M4 演示（env 值区分页面，均使用隔离库与本地 Mock SSE）
SUPERTOOL_LITE_DATA_DIR=/tmp/supertool-lite-demo SUPERTOOL_LITE_M4_DEMO=overview ./target/debug/desktop-gpui
SUPERTOOL_LITE_DATA_DIR=/tmp/supertool-lite-demo SUPERTOOL_LITE_M4_DEMO=todos ./target/debug/desktop-gpui
SUPERTOOL_LITE_DATA_DIR=/tmp/supertool-lite-demo SUPERTOOL_LITE_M4_DEMO=ai ./target/debug/desktop-gpui
```

`SUPERTOOL_LITE_M2_DEMO` 仅供本机验收，脚本只发 `ls --color`、`printf` SGR 色、vim 打开/关闭、`simulate_ime_commit` 中文上屏、`echo 中文上屏验证`、`top -b -n 1 | head -18` 与 resize 演示；**绝不连接服务器列表中的真实生产服务器**。
`SUPERTOOL_LITE_M3_DEMO` 连接的是隔离库中登记的 `/tmp/gpui-m3-testdata.sqlite` 测试库，只读查询，不触碰生产库。

测试：

```bash
cargo test -p desktop-gpui
```

## CoreBridge 用法

GPUI 0.3 的调度器不是 Tokio runtime，`supertool-core` 的 `async fn` 内部依赖 `tokio::spawn` / `spawn_blocking` / Tokio 网络栈，直接在 `cx.spawn` 里调用会 panic（*there is no reactor running*）。`src/bridge.rs` 在启动时创建**独立多线程 Tokio Runtime**（`supertool-lite-tokio` 工作线程，由专用 OS 线程 `supertool-lite-runtime-owner` 持有生命周期，避免最后一个桥接器在 async 上下文 drop 时触发 Tokio panic），`CoreBridge` 可直接 `Clone` 放进 Entity：

```rust
// GPUI Entity 内发起 core 调用
self.bridge.request(
    cx,
    |core| async move { core.get_all_todos().await },
    move |result, app| {
        handle.update(app, |this, cx| {
            // 这里回到 GPUI 主线程，可安全更新 Entity / 触发 cx.notify()
            // result: Result<serde_json::Value, String>
        });
    },
);
```

要点：

- `Fut` 必须 `Send + 'static`（Tokio 多线程边界）；GPUI 的 `Entity` / `&mut App` 是 `!Send`，所以**回调留在 GPUI 侧**，通过 `tokio::sync::oneshot` 接收结果后由 `cx.spawn` + `AsyncApp::update` 投递回主线程。
- 直接持有 `CoreService` 调用，**不经过 HTTP `/api/invoke`**，也不做额外的 JSON 分发映射；初期保留 `Value` 返回类型，与现有 core 契约一致。
- 无头测试可用 `bridge.run(|core| async move { ... }).await`（`src/bridge.rs` 单测即此路径）。

## CoreService 副作用隔离

已核实 `CoreService::new` 与 `Database::new` 的副作用：

1. `Database::new(path)` 打开/初始化**指定路径**的 SQLite（WAL + `init_db`）；若库 >100KB 且目录无 `.no-auto-bak`，会在**同目录**写自动快照。
2. `CoreService::new(db, app_dir)` 调用 `load_custom_key_once()`：从 `core::logic::data_dir::encryption_key_path()`（默认 `~/.supertool/.encryption_key`）**只读**加载一次自定义加密密钥到进程内全局缓存；不写生产目录。
3. 内嵌 Web 服务（`0.0.0.0:14200`）、`auto_backup` 定时循环、`tauri_plugin_single_instance` 全部位于 `tauri/src/main.rs`，**不属于 `CoreService`**，Lite 版不会启动，也不会与正在运行的 Tauri 版抢端口或配置。

因此 Lite 版默认使用 `~/.supertool-lite/supertool.db`（`SUPERTOOL_LITE_DATA_DIR` 可覆盖），并自动写入 `.no-auto-bak` 标记关闭同目录自动快照。**首次运行是空库**，如需在 Lite 里查看现有待办/服务器，可手动把 `~/.supertool/supertool.db` 复制为 `~/.supertool-lite/supertool.db`（这是整库拷贝，不是共享文件；两边后续修改互不影响）。

> 注意：`CoreService::new` 只读加载 `~/.supertool/.encryption_key` 属于进程内全局状态，若生产端刚轮换过密钥，需重启 Lite 进程才能拿到新密钥；只读行为不影响生产端数据。

## M2：SSH 终端架构

### 1. core 侧新增事件驱动 PTY（`core/src/logic/pty_stream.rs`）

现有 `SshService::create_terminal` + `read_terminal` 是 200ms 轮询接口，且 `read_terminal` 会翻转共享 `Session` 的 blocking 标志，影响同连接其他通道。为不破坏 Tauri 命令与 `stool` 行为，在 core 新增**完全独立、向后兼容**的 `spawn_pty_stream(config, on_event)`：

- 每条终端建立**独立 SSH 连接 / 独立 Session**，不进入 `SshService::connections` 与 `terminals` 连接池。
- 复用 `ssh.rs::authenticate_session`（密钥优先、空 `sshKeyPath` 过滤、失败回退密码），凭据由 `CoreService::ssh_stream_config(server_id)` 在 core 内部读取并解密，不经过 UI/JSON 暴露。
- 专用 OS 线程在非阻塞模式下 `channel.read()`，用 `libc::poll(tcp_fd, 20ms)` 等待 socket 可读（事件到达即醒，无 200ms 轮询）；输出攒批（≤64KB）经 `PtyStreamEvent::Data(Vec<u8>)` 回调推送，命令/尺寸/关闭通过 `std::sync::mpsc` 同线程处理。
- `PtyStreamHandle`：`write(&[u8])` / `write_str` / `resize(rows, cols)` / `close()` 仅向 actor 投递消息，不阻塞 GPUI 线程；`Drop` 自动关闭。

### 2. GPUI 侧数据流（无轮询）

```text
PTY actor 线程 --(unbounded mpsc)--> App::spawn 攒批(≤128 事件) --> TerminalView::on_pty_batch
    --> TerminalEmulator::feed(bytes) [vte::ansi::Processor + alacritty_terminal::Term]
    --> cx.notify() --> Render::render 生成每行 StyledRow --> canvas paint
```

- `TerminalEmulator`（`terminal_emulator.rs`）：封装 `alacritty_terminal 0.26.0`（vte 0.15.0），提供字节流喂入、行列网格、SGR 16/256/RGB 颜色、反显/粗体/下划线、光标、scrollback（10,000 行）、resize、alternate screen、`TermEvent::PtyWrite` 回写。
- **自绘高效渲染**：`canvas` 的 paint 回调里对**每个可见行**调用一次 `window.text_system().shape_text(...)` + `WrappedLine::paint`（含 CJK 字体回退 `DejaVu Sans Mono` → `Noto Sans CJK SC`），非默认背景按连续同色 run 画 `fill` quad，光标画半透明块；**绝不为单元格建 widget 树**。循环内所有带 id 的元素均显式 `.id(...)`（M1 的 a11y panic 坑）。
- 窗口尺寸变化由 canvas prepaint 的 bounds 计算 cols/rows，经 channel 在下一帧调用 `emulator.resize` + `PtyStreamHandle::resize`（SIGWINCH）。滚轮通过 `on_scroll` 浏览 scrollback。

### 3. 按键与中文 IME 支持矩阵

| 类别 | 实现 | 编码 |
|---|---|---|
| 可打印 ASCII | `KeyDownEvent` capture 阶段编码并 `cx.stop_propagation()` | 原字符 |
| Enter / Tab / Shift+Tab / Backspace / Esc / Delete | `terminal_keys::encode_keystroke` | `\r` / `\t` / `\x1b[Z` / `\x7f` / `\x1b` / `\x1b[3~` |
| Ctrl+A–Z / Ctrl+[\\]^_@ / Alt+* | `ctrl_byte` + ESC 前缀 | 0x01–0x1a / 0x1b–0x1f / `\x1b`+base |
| 方向键（含 DECCKM application cursor） | `TermMode::APP_CURSOR` 切换 | `\x1bOA`..`\x1bOD` 或 `\x1b[A`..`\x1b[D` |
| Home / End / PgUp / PgDn / Insert / F1–F12 | `encode_special` | `\x1b[H`/`\x1b[F`/`\x1b[5~`/`\x1b[6~`/`\x1bOP`..`\x1b[24~` |
| 粘贴（bracketed paste） | `InputHandler::paste` + `encode_paste` | `\x1b[200~...\x1b[201~`（换行归一化为 `\r`） |
| 中文 IME 上屏 | `InputHandler::replace_text_in_range` | 仅最终 UTF-8 文本写入 PTY；`replace_and_mark_text_in_range`（preedit）**完全忽略**，不发送候选/组合串 |
| IME 候选框定位 | `InputHandler::bounds_for_range` | 光标像素位置（`origin + col*cell_width, row*line_height`） |
| 平台/系统修饰键 | `platform` / `function` | 不送入 PTY，留给窗口管理器 |

### 4. UI 集成

`ServerView` 每行提供「连接」按钮，dispatch `ConnectServer` Action → `LiteShell::open_terminal` 新建终端 Tab（标题含递增序号）；终端页头有「关闭会话」按钮，dispatch `CloseActiveTerminal` → `PtyStreamHandle::close()` 并移除 Tab。连接中/已连接/断开/错误均有明确状态文案。

### 5. 已实现文件

- `core/src/logic/pty_stream.rs`（新增，向后兼容）：事件驱动 PTY actor + `CoreService::ssh_stream_config`。
- `desktop-gpui/src/terminal_emulator.rs`：alacritty 封装与颜色/网格工具 + 5 个单测。
- `desktop-gpui/src/terminal_keys.rs`：按键/粘贴编码 + 3 个单测。
- `desktop-gpui/src/terminal_view.rs`：`TerminalView` Entity、自绘 canvas、`TerminalInputHandler`（IME）、demo 验收序列。
- `desktop-gpui/src/server_view.rs`、`shell.rs`：连接按钮、多终端 Tab、关闭会话 Action。

## M2 复核修正（2026-12-28）

1. **UTF-8 locale**：ssh2 0.9.7 的 `Channel` 没有 `set_env`，无法从客户端下发 `LANG`；因此测试用临时 sshd 在 `/tmp/gpui-m2-sshd_config` 增加 `SetEnv LANG=C.UTF-8 LC_ALL=C.UTF-8 LC_CTYPE=C.UTF-8`，并保留 `AcceptEnv` 能力配置说明。修正后 `ls --color` 中文目录名不再出现 `$'\344...'` 八进制转义，`echo 中文上屏验证` 与 IME 上屏行均无丢字/错位/`HC` 叠影（截图 `/tmp/gpui-m3-1-terminal-utf8.png`）。真实服务器若默认 C locale，需服务端配置 UTF-8 locale 或 `AcceptEnv LANG LC_*`。
2. **InputHandler 职责对齐 gpui-kit `Input`**（新增 `terminal_ime.rs`，5 个单测）：
   - `KeyDownEvent` capture 阶段只处理**物理按键/组合键**（`KeyRoute::PtySequence` 才编码并 `stop_propagation`）；可打印字符 `KeyRoute::TextInput` 放行给平台，由 `InputHandler::replace_text_in_range` 统一插入，消除「单 ASCII 字符被丢」与「keydown + IME 双写」两难。
   - `ImeState` 本地维护 `preedit` + UTF-16 `marked_range`：`marked_text_range()` 返回该区间、`bounds_for_range()` 用 `candidate_column_offset()` 定位候选框锚点；`replace_and_mark_text_in_range`/`unmark_text` 只更新本地状态、**绝不写入 PTY**；`replace_text_in_range` 先清 marked 状态再写最终文本。

## M3：数据库浏览、SQL 编辑器与 DataTable

### 支持的驱动范围（经 `core::commands_database`）

`CoreBridge` 直连 `db_connect` / `db_get_tables` / `db_query`（**不走 HTTP `/api/invoke`**），core 支持 `sqlite`、`mysql`、`postgres`（含 `postgresql` 归一化）、`redis`、`elasticsearch`；本页 SQL 查询与 DataTable 面向 `sqlite` / `mysql` / `postgres`，Redis 命令与 ES 查询不在 M3 范围。连接配置从隔离库的 `db_connections` 表读取，密码由 core 内部解密，不进入 UI 字符串。验收使用 `/tmp/gpui-m3-testdata.sqlite`（100,000 行 + 3 行小表），在隔离库登记为 `lite-sqlite-testdata`，只读查询。

### 架构

- `db_state.rs`（纯逻辑，4 个单测）：连接项解析、查询结果行/列归一化（`NULL` / 整数 / 浮点 / 文本 / BLOB hex 摘要）、`enforce_select_limit`（无 LIMIT 的 SELECT/WITH 自动追加 `LIMIT 1000`，跳过字符串/注释中的 LIMIT 字面量，PRAGMA/SHOW 不变，UI 显示提示与耗时/行数）。
- `db_view.rs`：`DatabaseView` Entity 常驻于 `LiteShell`，切换 Tab 后编辑器文本、查询状态与 DataTable 保留；`EditorState::new(window, cx).language("sql")` 启用 tree-sitter SQL 高亮与行号；「执行查询」按钮 + `Ctrl+Enter`（paint 阶段注册 key 监听）；`sqlformat` 格式化按钮；错误 SQL 显示 `SQL 错误: ...`。
- `QueryTableDelegate` + `DataTable`：虚拟滚动只渲染可见行（单行 `div().id(("cell", row, col))` + `Label::id(...)`，无 10 万行组件）；列宽可拖动、横向滚动；`NULL` 灰显，BLOB 显示 `BLOB(N bytes) 0x...` 摘要（core 无独立类型位，按偶数长 ≥8 的十六进制字符串启发式识别）。

### 10 万行压测结果

本地 `/tmp/gpui-m3-testdata.sqlite` 的 `big_rows` 表造 100,000 行（5 列含 BLOB，4.1MB）：
- `SELECT * FROM big_rows`（无 LIMIT）→ 自动追加 `LIMIT 1000`，查询 23ms，返回 1000 行，UI 显示保护提示。
- `SELECT * FROM big_rows LIMIT 100000` → 查询 1898ms，返回 100,000 行 × 5 列；DataTable 仅渲染可见约 18 行，调用 `scroll_to_row(50000)` 后跳转至第 50001 行（截图 `/tmp/gpui-m3-3-datatable-100k.png`），滚动条正常、无卡顿、无明显内存峰值。

## M2 已知限制与 Go / No-Go 结论

- **Go（建议进入 M3）**：事件驱动 PTY、alacritty 网格自绘、SGR 颜色、alternate screen（vim）、中文 UTF-8 上屏、resize 与多终端 Tab 在本机 niri Wayland + 本地回环 sshd 实跑均通过；无 200ms 轮询，CPU/延迟表现良好，GPUI 作为运维终端主壳可行。
- 仍待人工复测项：真实系统中文输入法（fcitx5/ibus）在 Wayland 下的**候选框定位与多步 preedit 不误发**。自动化环境无法唤起系统输入法，本次用 `simulate_ime_commit("中文输入法上屏测试 GPUI")` 走与 `replace_text_in_range` 相同的写入路径模拟最终上屏（截图已验证），preedit 通过 `replace_and_mark_text_in_range` 空实现从代码层杜绝下发。人工复测一句话：在本窗口终端里切到中文输入法，敲拼音并在候选未确认时观察远端无拼音串，选词上屏后远端出现最终汉字且候选框跟随光标。
- 未实现：鼠标选择复制/选区高亮、OSC8 超链接、Ctrl+Shift+V 快捷键读剪贴板（已实现 `InputHandler::paste` 系统粘贴入口）、zmodem、known_hosts 指纹校验（当前复用 SSH 密钥/密码认证）。
- 性能边界：每行一次 `shape_text` 对 40～60 行可见区足够流畅；超大列宽（>300 列）需压测；scrollback 上限 10,000 行。

## M3 已知限制与 M4 建议

- 数据库页仅提供只读 SQL（`db_query` 白名单）；写操作/表结构同步/数据同步/ES 不接（符合 Lite 方案 B）。
- BLOB 识别基于十六进制字符串启发式（偶数长 ≥8 全 hex），短十六进制文本可能被误判为 BLOB；二进制只展示摘要，不提供下载/预览。
- 无 LIMIT 保护仅作用于 SELECT/WITH；复杂 CTE 内含多段 SELECT 仍按顶层 SQL 判断；用户可显式写大 LIMIT（如 100000）覆盖。
- 100,000 行结果一次性从 core JSON 解析进内存（约 1898ms / 数十 MB），更大数据集需要服务端分页或流式游标。
- M4 建议：看板/待办完善与基础 AI 对话；复用 `CoreBridge::request` + `core::commands_alert`/`todo`，流式助手输出按 M2 的 channel 攒批模式接入 `MessageScroller`。

## M4：概览看板、待办增强与基础 AI 对话

### 概览看板（`overview_view.rs`）

通过 `CoreBridge` 聚合真实数据：待办总数/未完成/已完成/今日或已到期、服务器数量、`db_connections` 登记数（不存在的维度不硬编）；卡片「查看」按钮 dispatch `GotoNav` Action 跳转对应导航页。`parse_overview_stats` 有单测覆盖。

### 待办增强（`todo_view.rs` / `todo_state.rs`）

- 编辑：行内表单修改标题、优先级（high/medium/low）、截止日期 `dueDate`，调用 `update_todo`。
- 删除：行内「确认删除 / 取消」二次确认，调用 `delete_todo`，防误删。
- 筛选：状态（全部/未完成/已完成）× 优先级 × 标签（`get_all_tags`），纯函数 `filter_todos`。
- 子任务：展开/收起、查看（`get_subtasks_for_todo`）、新增（`add_subtask`）、勾选（`update_subtask`），联动 `update_todo_completion_based_on_subtasks`（空集不改父任务，全部完成→父任务完成）。
- 循环内所有元素显式 `.id(...)`；解析兼容 JSON 布尔与 0/1 整数。

### 基础 AI 对话（`mock_sse.rs` / `ai_state.rs` / `ai_view.rs`）

- **Mock SSE（默认、开箱即用）**：`MockSseServer` 绑定 `127.0.0.1:0` 随机端口，按 OpenAI 兼容 `data: {...}\n\n` + `data: [DONE]` 每 30ms 分片吐出，构造真实 `AiRoute` 喂给 core `stream_completion`，覆盖真实 HTTP SSE + core 解析器 + UI 流式刷新全链路。输入前缀（或顶部场景按钮）选择：`/markdown` 长 Markdown、`/thinking` 思考增量+正文、`/tool` `tool_calls` 分片、`/error` HTTP 500 错误兜底。集成测试 `mock_sse_streams_markdown_thinking_tool_and_error` 断言收全 TextDelta/ThinkingDelta/ToolCall/Usage 与错误分支。
- **真实模型切换**：`AiView` 启动时从隔离库 `settings.ai_providers`（`ai_providers_decrypted`）读取已配置模型并解密凭据，构造 `AiRoute`（仅内存持有，不渲染/不记录密钥）；未配置时默认仍走 Mock。也可选「自定义端点」手填 Base URL / Model ID / API Key（仅存内存，不落盘、不打印日志），协议为 OpenAI 兼容。自动化测试只跑本地 Mock，不主动打外网。
- **渲染与性能**：助手消息用 `TextView::markdown` 渲染标题/加粗/列表/代码块/表格/引用；`ThinkingDelta` 放可折叠「思考过程」区，`ToolCall` 渲染工具调用卡片（工具名 + 格式化 JSON 参数 +「工具调用请求（Lite 预览不执行）」）。`on_event` 同步回调只往 `tokio::sync::mpsc` 投递事件，GPUI 侧 `StreamThrottle` 按 40ms 窗口攒批更新最后一条消息，不逐 token 重建历史控件；用户上翻时 `follow_bottom=false` 不强制拉回底部。
- **取消与输入**：Enter 发送 / Shift+Enter 换行；流式期间按钮变「停止」，置取消标志并 `JoinHandle::abort()` 中断请求，明确显示「已停止生成」；「新对话」清空上下文；多轮对话把历史 user/assistant 文本放进 `ChatRequest.messages`。切换 Tab 后 `AiView` Entity 常驻，消息与进行中的流不丢失。

### 终端残影排查结论（M4 第 0 项）

M3 截图中 `printf` 行下方的 `HC` / `RED GREENC` 残字**不是 canvas 重绘或列宽裁剪 bug**：演示脚本 `printf` 原先只发 `\n`（LF）不发 `\r`，在原始 PTY 下光标只下移不回第 0 列，随后 shell prompt 从第 12 列开始覆盖已打印的 `REDGREENCYAN`，留下后半段残字——这是真实终端覆盖语义（与 xterm 一致）。已将演示脚本改为 `\r\n` 并把默认背景色对齐到画布底色 `0x141418`，重截图 `/tmp/gpui-m4-5-terminal-clean.png` 无残影。

## M4 已知限制与后续建议

- AI 对话仅展示工具调用卡片，**不执行**任何本地工具；完整 Agent 工具执行循环留待后续。
- 真实模型切换依赖服务端支持 OpenAI 兼容协议与网络可达；Lite 自定义端点密钥仅存内存，重启即失效。
- 消息列表目前全量保留在内存并逐消息构建元素树（40ms 节流已避免逐 token 重建），超长对话（数百轮）需换 `VirtualList`；无 Markdown 图片/链接点击交互。
- 真实系统中文输入法（fcitx5/ibus）候选框定位仍需人工复测（见 M2 限制）。
- M5 建议：打包雏形 + Tauri 对比报告（启动时间、内存、首个绘制、长列表滚动帧率）。

## M5：联调收口与安装

- 窗口标题统一为 `SuperTool Lite (GPUI)`；TabBar 规则：第 0 项固定「主视图」（标题随当前模块变化），其余每项对应一条打开的 SSH 终端会话，主模块 Entity 常驻不丢状态、不重复堆 Tab；侧栏切模块始终聚焦主视图 Tab。
- 数据库 DataTable 按首行数据推断列宽：BLOB 摘要列 260px、首列 110px、其余 190px，列宽可拖动，避免 hex 摘要被截断。
- 「设置」页显示隔离目录与运行模式，提供「复制生产库快照…」二次确认按钮（明确提示覆盖 Lite 库、绝不写生产库，临时文件 + `std::fs::rename` 原子替换并清理旧 WAL/SHM），附真实 AI 模型配置说明；`copy_production_snapshot` 单测验证生产库字节不变。
- 演示脚本全部由 `SUPERTOOL_LITE_M2_DEMO` / `M3_DEMO` / `M4_DEMO` 显式环境变量触发，正常启动不连 sshd、不发请求；无硬编码真实密码，API Key 仅存内存不打印。
- Release 构建与 deb 安装、性能对比、Go/No-Go 总结论见 [M5-REPORT.md](M5-REPORT.md)。

## M6：终端与 SSH 运维深化

- SFTP 面板：浏览远端目录/进入/上一级/刷新/下载/上传，复用 core `SshService` SFTP（Lite 专属连接 id `lite-sftp-<server_id>`，凭据 core 内解密，下载落 `<Lite 数据目录>/sftp_downloads/` 并做文件名白名单防逃逸）；`terminal_panels.rs` + `sftp_helper.rs`。
- 回滚搜索：`terminal_search.rs` 大小写不敏感子串、上/下一个循环导航、黄色高亮与自动跳转；`TerminalEmulator::all_lines()`/`set_display_offset()`。
- 会话保持：断线状态提示 + 「重连」按钮重建 PTY 保留回滚；core `spawn_pty_stream` 启用 `set_keepalive(true, 15)`。
- 命令片段：6 个高频预设 + 自定义片段，用户点击写入 PTY（不自动执行）；多终端 Tab 显示 `host:port · server_name` 并支持行内重命名（`RenameTerminalTab` Action）。
- 详细数字与截图见 [M6-REPORT.md](M6-REPORT.md)。

## M7：数据库深化与大数据分页

- 服务端分页：`SELECT * FROM (<user_sql>) AS _st_lite_page LIMIT <size> OFFSET <offset>`，页大小 100/500/1000（默认 500），首页/上一页/下一页、按需「统计总行数」；只读保护升级为保守词法检查（单条 SELECT/WITH、禁分号多语句与写关键字）。
- 表结构浏览：`PRAGMA table_info`（SQLite 实跑）、MySQL `SHOW COLUMNS` / PG `information_schema.columns` 方言路径；表名旁「查询」直接生成 `SELECT * FROM "<table>"` 并分页执行。
- 历史/收藏：独立 `<Lite 数据目录>/lite_db_tools.db`（不污染 core 表），最近 100 条历史、命名收藏，可回填/清空/删除。
- CSV 导出：当前页结果，UTF-8 BOM、逗号/双引号/换行转义、NULL→`\N`，界面显示完整路径。
- 10 万行压测：整表拉取 2539ms / +199MB RSS vs 分页每页 500 行均值 14ms / +5MB RSS（独立进程），COUNT(*) 4ms；详见 [M7-REPORT.md](M7-REPORT.md)。

## M1 已知限制（历史）

- 待办页仅覆盖新增与勾选完成，不含编辑/删除/优先级筛选/标签/重复待办等完整功能。
- 仅使用 `gpui-kit` 的默认官方 GPUI 0.3 后端；`gpui-fast` / WebView 后端未启用。
- 无自动更新、托盘、单实例锁；多次启动 Lite 会打开多个窗口（库为 WAL 模式，SQLite 层可并发但不建议同时写）。
- Linux Wayland 下 GPUI 使用 Vulkan（lavapipe 或硬件驱动）渲染；若合成器/驱动不可用会导致窗口无法创建，此时以 `cargo test -p desktop-gpui` 验证核心逻辑。
- **GPUI 0.3 debug 构建踩坑**：`Label::new` 默认 id 取调用处 `Location`，循环渲染每行/每格必须显式 `.id(...)`（否则触发 `Duplicate a11y node id` panic）；`Tab::new().icon(...)` 是纯图标 tab，需文字时勿设 icon；`window.on_action` / `window.handle_input` / `window.on_key_event` 只能在 paint 阶段注册（canvas 的 paint 回调里）。
- **Runtime 生命周期**：`CoreBridge` 的 Tokio Runtime 由专用 OS 线程持有，最后一个 clone 释放时在该同步线程 drop，避免 async 上下文 drop Runtime panic。
