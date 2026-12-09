# UPSTREAM.md — 这个 fork 改了什么

> 本目录是 **RustDesk 源码的 fork**，作为独立 workspace crate 嵌进 SuperTool，
> 提供局域网远程控制的引擎（无 GUI、无托盘、无白板）。
>
> 上游：https://github.com/rustdesk/rustdesk
> 基线 commit：`d9081d5b5`（"fix(clipboard): honor file-only mode on Windows (#17463)"）
> 导入日期：2026-12-08
> 许可证：**AGPL-3.0**，见 `LICENCE`。整包以 AGPL 分发，见仓库根 `LICENSE`。

---

## 一、为什么需要 fork

上游 RustDesk 的引擎只能通过两种前端驱动：sciter（`src/ui/`，自带 GUI 工具包）或
Flutter（`feature = "flutter"`，需要 Dart codegen + `flutter_rust_bridge`）。两者都不是
Tauri 能用的形态：

| 上游路径 | 为什么不能用 |
|---|---|
| sciter（默认） | 拖进整个 UI 工具包 + 阻塞事件循环 |
| `feature = "flutter"` | 需要 `src/bridge_generated.rs`（gitignore，由 Dart codegen 生成）；会话管理 `mod sessions` 被关在这个 feature 里 |

所以加了第三个前端：`feature = "tauri-embed"`，纯 Rust、不依赖任何 GUI 框架。

## 二、改动清单

改动的宗旨是**最小 diff**：所有新增都在 `#[cfg(feature = "tauri-embed")]` 之下，
feature 关闭时上游代码路径一行不变，方便 rebase。

### 2.1 新增文件

| 文件 | 作用 |
|---|---|
| `src/tauri_embed.rs` | 引擎的宿主 API：`EmbedEventSink`、`FrameBuffer`、`start_server`、`start_session`、键鼠注入、`get_server_info` |
| `src/sessions.rs` | 从 `src/flutter.rs:2054-2458` 提取出来的会话管理（417 行）。原先是 `flutter.rs` 的子模块，直接访问 `FlutterHandler` 私有字段，不提取就没法在无 flutter 时使用 |
| `examples/embed_smoke.rs` | 端到端自检（540 行）：连上对端、收帧、落 PNG、注入鼠标。第二阶段起作为回归基线 |
| `examples/embed_info.rs` | 打印引擎诊断信息（app name、端口、IPC 状态） |
| `examples/README.md` | 跑 embed_smoke 的前置条件与三条已知断言 |
| `scripts/build-vcpkg-shim.sh` | 生成 C 依赖 shim（libyuv/libvpx/aom/opus/libvmaf） |
| `scripts/vcpkg-shim-README.md` | 上述脚本的说明，含 SuperTool 侧用法 |

### 2.2 修改上游文件（全部 cfg 门控）

| 文件 | 改动 | 原因 |
|---|---|---|
| `src/lib.rs` | `sessions`/`tauri_embed` 模块在 `tauri-embed` 下也编译；`pub use hbb_common` | 不引入 flutter 也要有会话管理；宿主需要能命名 `SessionID`/`ConnType` |
| `src/main.rs` | 新增 tauri-embed 版 `main`（纯 smoke 入口） | Cargo 总要编 `src/main.rs`；嵌入时不需要它做任何事 |
| `src/server.rs` | **A1**：`ipc::start("")` 失败时，tauri-embed 下记录状态并 return，不再 `process::exit(-1)` | `exit` 杀的是宿主整个 App |
| `src/server/input_service.rs` | **A2**：`ctrlc::set_handler` 整段加 `cfg(not(feature = "tauri-embed"))` | 该 handler 调 `process::exit(0)`；Ctrl-C 应该属于宿主 |
| `src/ipc.rs` | **A3**：`Data::Close` 分支在 tauri-embed 下只释放卡键，不 `quit_gui` / 不 `exit` / 不 `open` .app / 不删 socket | 一行 `Close` 消息就能终止宿主 App |
| `src/keyboard.rs`、`src/keyboard/shortcuts.rs`、`src/client/file_trait.rs`、`src/flutter_ffi.rs`、`src/flutter.rs`、`src/client.rs`、`src/client/io_loop.rs`、`src/client/login_method.rs` | 7 处 cfg 门控调整 | `tauri-embed` 会让 `not(feature = "flutter")` 误判成「sciter 路径」，命中本不该编的代码 |
| `src/tauri_embed.rs` | `pub use hbb_common::{...}` | 见上 |
| `libs/clipboard/Cargo.toml` | 去掉**未使用**的 `cacao` 可选依赖 | 它把 objc2 钉在 `=0.3.0-beta.2`，与 lanchat 的 eframe 0.28 要求的 `^0.3.0-beta.3` 在同 workspace 内不可共存。macOS 剪贴板实际用 objc2/objc2-app-kit，源码里没有任何 `cacao` 引用 |

### 2.3 构建配置（workspace 化时才需要）

上游 `Cargo.toml` 里的这些段在成为 workspace member 后会被 Cargo 忽略，已搬走：

- `[workspace]`（9 个 libs）→ 删，改由 SuperTool 根 `Cargo.toml` 声明
- `[patch.crates-io]`（tungstenite / webrtc ×3 / libxdo-sys）→ 搬到 SuperTool 根
- `[profile.release]` / `[profile.dev]` / `[profile.dev.package.sciter-rs]` → 删，
  `sciter-rs` 的 `debug-assertions = false` 搬到 SuperTool 根（不搬 debug 构建会 abort）
- `libs/hbb_common/Cargo.toml` 的 `[patch.crates-io]` → 删（member 的 patch 无效）
- `[lib] crate-type` 从 `["cdylib","staticlib","rlib"]` 改成 `["rlib"]`（只要 rlib）
- `autobins = false`，删 `default-run` 与两个 `[[bin]]`（不编上游的 naming/service）

### 2.4 git 依赖锁定（重要）

上游用 `Cargo.lock` 把三十多个 rustdesk-org 的 git fork 锁在具体 commit 上，而
**workspace member 的 `Cargo.lock` 会被忽略**。首次导入时 `tray-icon` 因此失败：
它声明 `{ git = ..., version = "0.21.3" }`，取的是默认分支 HEAD，而已无 0.21.3。

处理：把每个 git 依赖的 `branch = "..."` 换成 `rev = "<commit>"`，commit 取自上游
`Cargo.lock`。共锁 18 条。这样行为与上游一致，且不随上游分支移动而漂移。

**将来 rebase 时**：重新从上游 `Cargo.lock` 提取 rev 并替换，不要用分支名。

### 2.5 hbb_common 子模块

上游是 git submodule（pin `4aa4ed2`）。导入为**普通目录**（照 `third_party/lanchat`
范式），删掉 `.git` 指针文件。子模块内容一并纳入版本控制。

## 三、三条不可违背的引擎不变量

这三条是**偶然成立**的，代码里没有任何断言保护。改引擎时务必守住，`examples/README.md`
里有同样的记录：

1. **`ImageRgb.align` 必须为 1**。`on_rgba` 直接克隆 `rgba.raw`，假定紧凑布局。
   macOS 上 `get_dst_align_rgba()` 只在 `use_texture_render()` 为真时返回 64，而后者
   要求 `cfg!(feature = "flutter")`，所以 tauri-embed 下恒为 1。一旦启纹理渲染，
   `raw.len() != w*h*4`，非 64 倍宽度（如 1366）会斜切。
2. **字节序是 BGRA**。libyuv 的 `ImageFormat::ARGB` 在内存里是 B,G,R,A
   （见 `libs/scrap/src/common/convert.rs:73-74`、`libs/scrap/src/quartz/ffi.rs:111`）。
   前端按 RGBA 渲染会红蓝互换。
3. **宿主必须有主线程 runloop**。macOS 的键鼠注入经 `Queue::main()` 投递
   （`src/server/input_service.rs:701-705`），headless 宿主只 `sleep` 会静默丢弃所有输入。

## 四、行为记录

- `RendezvousMediator::start_all` 会尝试连公网 `rs-ny.rustdesk.com` 并做 NAT 探测。
  这些是后台线程、失败重试、不阻塞局域网直连，纯 LAN 场景下只是噪声。**不能**用
  `stop-service=Y` 关掉它，那会连带关掉 direct_server（`rendezvous_mediator.rs:1417`）。
- 直连端口固定 **29116**（上游默认 21118）。原因：`listen_any` 对 unix 开了
  `SO_REUSEPORT`，同机若装了正版 RustDesk，两个进程能同时 bind 同一端口，内核按连接
  负载均衡，表现为「偶发连不上」。

## 五、rebase 步骤

1. 拉上游新版本，替换 `src/`、`libs/`、`res/`、`build.rs`
2. 重新应用 `src/lib.rs` / `src/main.rs` 的 cfg 门控
3. 重新提取 `sessions` 模块（上游 `flutter.rs` 会变，行号不再是 2054-2458）
4. 重新应用 A1/A2/A3 三处 cfg 中和（上游 `server.rs`/`ipc.rs` 可能有改动）
5. 从新 `Cargo.lock` 重新提取 git rev，替换 §2.4 的 18 条锁定
6. 重跑 `examples/embed_smoke.rs` 三条断言
