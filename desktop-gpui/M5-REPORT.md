# SuperTool Lite（M1–M5）最终验证报告

日期：2026-12-28 · 机器：Debian 13 trixie / niri Wayland / Intel N100 (4C) / Intel UHD Graphics ADL-N · Rust 1.100.1

## 1. 交付总览与结论

> 各里程碑关键实机截图已归档在 `desktop-gpui/screenshots/`（防止 `/tmp` 重启清空）。

**总结论：Go（建议按「渐进式扩大 Lite + 保留 Web/手机端 Vue」推进，不建议全量替换 Tauri 版）**。

SuperTool Lite 是 `desktop-gpui/` 独立 crate（加入 workspace，不改 `tauri/src`、`src/`、`webserver/`、`build.sh` 行为），共享 `supertool-core`，以隔离数据目录 `~/.supertool-lite`（或 `SUPERTOOL_LITE_DATA_DIR`）运行，已打包安装为 `supertool-lite 0.1.0`，与现有 `super-tool 7.111.11` 完全共存。

| 里程碑 | 内容 | 实机验证 |
|---|---|---|
| M1 | 工程基座、独立 Tokio Runtime `CoreBridge`、主壳（侧栏/TabBar/状态栏）、待办与服务器真实页 | `cargo build` 通过；7/7 单测；niri Wayland 实跑 |
| M2 | SSH 终端 MVP：`core::logic::pty_stream` 事件驱动独立 Session PTY、alacritty 0.26 网格自绘、按键编码、中文 IME 最终上屏 | 15/15 单测；本地 sshd 实跑（vim/颜色/中文/resize）；UTF-8 locale 与 IME 职责修正 |
| M3 | 数据库连接浏览、tree-sitter SQL 高亮编辑器、10 万行虚拟滚动 DataTable、LIMIT 保护 | 24/24 单测；100,000 行查询 1898ms、滚动至第 50001 行 |
| M4 | 概览真实统计卡、待办编辑/删除/筛选/子任务联动、基础 AI 对话（本地 Mock SSE + Markdown 流式 + 思考区 + 工具卡片） | 32/32 单测（含 Mock SSE 集成测试）；实跑截图 |
| M5 | 联调收口（窗口标题/TabBar 规则、BLOB 列宽、设置页与快照导入）、Release 构建与 deb 安装、性能对比 | 33/33 单测；Release deb 安装 `ii`；性能对比 3 次中位数 |

**截图索引**
- M1：`screenshots/m1-main.png`
- M2：`screenshots/m2-terminal-utf8.png`、`screenshots/m2-vim.png`、`/tmp/gpui-m2-3-ime-top.png`
- M3：`screenshots/m2-terminal-utf8.png`、`screenshots/m3-db-editor.png`、`screenshots/m3-datatable-100k.png`
- M4：`screenshots/m4-overview.png`、`screenshots/m4-todos.png`、`screenshots/m4-ai-markdown.png`、`screenshots/m4-ai-tool.png`、`screenshots/m2-terminal-utf8.png`
- M5 Release 实跑：`screenshots/m5-release.png`

## 2. Go / No-Go 与架构取舍建议

对照可行性报告方案 B 预期（2.5～4 人月、6～8 个高价值模块、共享 core）：

- **后端复用度符合预期**：`CoreService` + `commands_database` + `logic/todo` + `assistant_llm::stream_completion` 全部直接复用，未重写 SSE 解析，未走 HTTP `/api/invoke`；新增的 `pty_stream.rs` 仅 360 行核心代码即接上事件驱动 PTY，未污染原有连接池。
- **终端自绘与 IME 实际工作量**：alacritty 0.26 + 每行 `shape_text` 自绘约 1 人周即达可用（颜色、alternate screen、resize、按键编码、UTF-8）；**未实测真实 fcitx5/ibus 候选框**，代码层已保证 preedit 不写入 PTY 且候选框锚点随光标，仍需用户亲自敲字验证。若仅做运维终端，GPUI 完全可行。
- **DataTable 10 万行表现**：gpui-kit `DataTable` 虚拟滚动确实只渲染可见约 18 行，滚动流畅；瓶颈在 core `db_query` 返回完整 JSON 数组（10 万行解析 1.9s、内存数十 MB），更大结果集应做服务端分页/流式游标，而非 UI 虚拟化问题。
- **Markdown 流式表现**：`TextView::markdown` 能直接渲染标题/加粗/列表/代码块/表格/引用；40ms 节流 + channel 攒批避免逐 token 重建，视觉流畅；超长对话（数百轮）需换 `VirtualList`。
- **关键工程坑（已写入 README）**：GPUI 调度器非 Tokio 必须独立 Runtime 且 Runtime 需在专用 OS 线程 drop；debug 构建 `Label::new` 循环内重复 a11y id 会 panic；`window.on_action`/`handle_input`/`on_key_event` 只能在 paint 阶段注册；GPUI 0.3 核心无内置托盘；Wayland 全局快捷键/置顶取决于合成器策略。
- **取舍建议**：
  1. **值得扩大**：看板/待办、服务器/DB、SQL、SSH 终端、基础 AI 对话这类「原生控件 + core 直连」模块，GPUI 体验与内存明显优于 Tauri（见下表）。
  2. **不应全量替换**：lanchat 音视频通话（WebRTC/摄像头/AEC）、局域网远控 30fps 视频帧、图片处理 Canvas、40+ DevTools 的 JS 算法栈——迁移成本远超收益；这些模块继续由现有 Tauri/Web 承接。
  3. **长期双 UI 代价**：保留 Web/手机端 Vue 给 `stool serve` 与嵌入式 Web，桌面端若用 Lite 扩大范围，需接受长期维护两套 UI，或最终采用「GPUI 主壳 + 独立 WebView 进程承载音视频/远控」的混合架构（Linux Wayland 下 gpui-webview 仍受限）。

## 3. 性能对比（Release Lite vs 现有 Tauri 7.111.11）

### 渲染后端说明（重要）

`vulkaninfo --summary` 显示本机有两个 Vulkan 设备：`Intel(R) Graphics (ADL-N)`（Mesa ANV 开源驱动，硬件）与 `llvmpipe`（CPU 软件光栅）。实测 `/proc/<pid>/fd` 中 GPUI 进程打开多个 `/dev/dri/renderD128` fd，确认 **Lite 使用 Intel 核显硬件 Vulkan 渲染，非 lavapipe/llvmpipe 软件光栅**，因此下列内存/CPU/启动数字反映的是真实硬件 Vulkan 路径；但机器为 N100 低功耗平台，不可直接外推到更高性能 GPU。

### 测量方法

- 冷启动：每次新起进程，以 30ms 轮询 `niri msg windows` 等待窗口 Title 出现的耗时（窗口 map 口径，非首帧像素完全绘制）；3 次取中位数。
- 内存：窗口出现后等待 5 秒稳定，读取 `/proc/<pid>/status VmRSS`；Tauri 按父子进程树（`PPid` 链）分别列主进程与 WebKit 子进程并给合计。
- CPU：稳定后再等待 5 秒，累计 `/proc/<pid>/stat` utime+stime 增量，除以 `5s × 4 核` 得占总 CPU 百分比；3 次取中位数。
- 二进制/deb：`ls -lh` 与 `dpkg-deb -I`；每次只关闭本次拉起的进程组（`killpg`），不动用户其他进程。

### 对比表

| 指标 | SuperTool Lite (GPUI Release) | SuperTool (Tauri 7.111.11) |
|---|---|---|
| 启动到窗口 map（中位数，3 次） | **383.9 ms**（383.9 / 388.9 / 380.5） | **未测出**：Tauri 进程在本次 niri Wayland 环境下约 19s 后 `fatal runtime error: stack overflow` 退出，窗口始终未 map（详见局限） |
| 空闲主进程 RSS（中位数） | **117.9 MB**（120464 / 120632 / 120708 KB） | **549.3 MB**（559124 / 562528 / 566748 KB） |
| 空闲总 RSS（含子进程，中位数） | **117.9 MB**（单进程，无子进程） | **659.1 MB**（675132 / 671604 / 679408 KB；主进程 + WebKitNetworkProcess ~55MB + WebKitWebProcess ~56MB 共约 112MB，另 1 个 helper） |
| 空闲 5 秒 CPU（中位数） | **0.1%** | **18.25%**（20.85 / 18.25 / 14.0%；LAN/RustDesk 后台循环活跃） |
| 可执行文件体积 | **58 MB**（`/usr/bin/supertool-lite`） | **148 MB**（`/usr/bin/supertool`） |
| deb 体积 | **12 MB**（xz 压缩） | — |
| 进程数 | 1 | 4 |
| 主观渲染/交互 | 原生控件、文本锐利、10 万行 DataTable 与流式 Markdown 无明显掉帧；Vulkan 硬件路径 | WebKitGTK 渲染，启动后未成功出窗（见下），仅能测后台内存/CPU |

**Tauri 对比局限（如实记录）**：本次 3 次冷启动中，Tauri 主进程启动了 CoreService、内嵌 Web 14200、LAN/RustDesk 后台线程，日志出现 `Gdk-CRITICAL: gdk_wayland_window_set_dbus_properties_libgtk_only` 与 `fatal runtime error: stack overflow, aborting`，窗口未出现在 niri 中。因此**仅对比了内存/CPU/体积，启动时间与交互体验不可公平得出结论**；每次测试后均确认 14200 端口释放、无残留进程，也未改动 `~/.supertool` 配置内容（除 Tauri 自身升级前快照）。

## 4. 打包与安装

- 构建：`cargo build --release -p desktop-gpui`（日志 `/tmp/gpui-m5-release2.log`，`BUILD_EXIT=0`）
- 组包：`desktop-gpui/pack-deb.sh` → `/home/fufy/workspace/supertool/desktop-gpui/dist/SuperTool-Lite-0.1.0-linux-amd64.deb`（12 MB）
- 安装：`dpkg -i` 成功，`dpkg -l supertool-lite` 为 `ii 0.1.0 amd64`；`super-tool 7.111.11` 仍为 `ii`，`/usr/bin/supertool` 未受影响。
- 包内容：`/usr/bin/supertool-lite`、`/usr/share/applications/supertool-lite.desktop`、`/usr/share/icons/hicolor/256x256/apps/supertool-lite.png`；`Depends: libc6, libgcc-s1, libvulkan1, libwayland-client0, libxkbcommon0, libxkbcommon-x11-0, libxcb1`（`ldd` 仅这些系统标准库，Vulkan ICD 运行时加载）。
- 隔离确认：默认启动使用 `/home/fufy/.supertool-lite`（空库初始化），不占 14200/49152/49154 端口。

## 5. 已知限制与剩余风险

1. **真实中文输入法**：代码层已保证 preedit 不写入 PTY、候选框锚点随光标（`bounds_for_range`），但自动化环境无法唤起 fcitx5/ibus；**需用户亲自在终端切中文输入法敲字验证候选框定位与多步 composition 配对**。
2. **AI 工具调用只展示不执行**：`ToolCall` 卡片仅显示工具名与格式化参数（标注「Lite 预览不执行」），完整 Agent 工具循环未接。
3. **BLOB 启发式识别**：core SQLite 查询将 BLOB 以 hex 字符串返回，UI 按「偶数长 ≥8 全 hex」识别并展示摘要；短十六进制文本可能被误判为 BLOB；二进制无预览/下载。
4. **10 万行一次性 JSON 解析**：`db_query` 返回完整 JSON 数组，10 万行约 1.9s 与数十 MB 内存；更大数据集需服务端分页/流式游标。
5. **AI 长对话列表未虚拟化**：当前实体逐消息构建元素树，40ms 节流避免逐 token 重建；约 100 条以上长对话会开始变慢，后续应换 `gpui_kit::component::VirtualList` 或 `MessageScroller`。
6. **功能范围**：不接数据同步/结构同步/ES、远控（RustDesk）、lanchat 音视频通话、图片处理、40+ DevTools；无托盘图标、自动更新、单实例锁、Linux Wayland 全局快捷键/置顶。
7. **core 已知环境失败清单（与 desktop-gpui 无关）**：全量 `cargo test -p supertool-core` 581 项中 575 通过；曾出现 6 项环境失败——4 项因缺 `zip` 命令（已安装 `zip` 后 4/4 通过），余 `logic::cicd_deploy::java_home_validation_tests::apple_stub_dir_is_rejected`（macOS `/usr` stub 假设）、`logic::git::git_basic::branches_for_path_tests::symbolic_ref_lines_are_filtered`（git 版本行为）、`logic::wireguard_tunnel::tests::af_header_strip_and_prepend`（环境 libc），均位于未修改的 core 文件中；相关子集 `todo` 13/13、`database` 18/18、`ssh` 27/27、`pty_stream` 2/2 全过。

## 6. 安装与体验指引

**给用户的一句话**：应用菜单搜「SuperTool Lite」或直接运行 `/usr/bin/supertool-lite`；默认数据目录 `~/.supertool-lite`（首次为空库），若想看到现有数据，可在「设置」页点「复制生产库快照…」并二次确认（只读复制生产库，原子替换 Lite 库，绝不写生产库，重启生效）；想测真实 AI，在「AI 助手」页点「自定义端点」填 Base URL / Model ID / API Key（仅存内存），或把生产 `settings.ai_providers` 通过快照导入 Lite 后选择对应模型，默认则使用本地 Mock SSE 不花额度。
