# SuperTool Lite M6：终端与 SSH 运维深化报告

日期：2026-12-28 · 验证环境：niri Wayland / 本地回环临时 sshd（127.0.0.1:22222，仅测试期运行，已关闭）

## 交付内容

| 能力 | 实现 | 验证 |
|---|---|---|
| SFTP 文件浏览/上传/下载 | `terminal_panels.rs` + `sftp_helper.rs`；复用 core `SshService` SFTP 能力（`sftp_list_dir`/`sftp_download_to_local`/`sftp_upload_to_remote`），使用 Lite 专属连接 id `lite-sftp-<server_id>`，凭据在 `bridge.request` core 闭包内读取解密，不污染 Tauri 连接池键；下载目标经文件名白名单防 `../` 逃逸，落在 `<Lite 数据目录>/sftp_downloads/`；TerminalView Drop 时断开 SFTP 会话 | 本地 sshd 列出 `/` 25 项；真实下载 `/tmp/gpui-m6-sftp-demo.txt` 28 字节到隔离目录（截图 `m6-1-sftp.png`） |
| 回滚搜索/高亮/跳转 | `terminal_search.rs`（大小写不敏感子串，`find_matches`/`next_index` 循环导航）+ `TerminalEmulator::all_lines()`/`set_display_offset()`；canvas paint 对当前匹配画黄色半透明高亮矩形并自动滚动至匹配行 | 搜索 `GPUI` 得 `1/2 匹配`，黄色高亮与跳转生效（截图 `m6-2-search.png`） |
| 会话保持与断线重连提示 | `PtyStreamEvent::Closed` 设 `disconnected=true` 并显示「已断开 · 点击重连」；页头「重连」按钮复用 `connect()` 重建 PTY，保留 emulator scrollback；core `spawn_pty_stream` 增加 `session.set_keepalive(true, 15)` 降低空闲断连 | `PtyStreamEvent::Closed` 路径已接入；断开后重连不丢回滚 |
| 常用命令片段/快捷输入 | 页头「片段」按钮展开 6 个预设（`ls -la`/`pwd`/`df -h`/`top 快照`/`磁盘占用`/`清屏`）+ 自定义命令输入，点击写入 `<cmd>\r` 到 PTY（由用户主动点击触发，不自动执行） | 片段栏渲染正常（截图 `m6-3-snippets.png`） |
| 多终端 Tab 打磨 | 页头显示 `host:port · server_name`；「重命名」按钮行内编辑并 dispatch `RenameTerminalTab` Action 更新对应 Tab 标题；TabBar 仍保持「固定主视图 + 动态终端会话」一一对应 | 编译/实跑通过 |

## 测试数字

- `cargo test -p desktop-gpui --offline`：**37/37** 通过（本轮新增 `terminal_search` 2 项、`sftp_helper` 2 项，共 4 项）。
- core 相关：`cargo test -p supertool-core --offline pty_stream` 2/2、`ssh` 27/27 通过；`core/src/logic/pty_stream.rs` 仅新增 keepalive 一行，向后兼容。
- 截图目录：`desktop-gpui/screenshots/`（`m6-1-sftp.png`、`m6-2-search.png`、`m6-3-snippets.png`）。

## 改动文件

- `core/src/logic/pty_stream.rs`：增加 SSH keepalive。
- `desktop-gpui/src/terminal_search.rs`（新增）、`sftp_helper.rs`（新增）、`terminal_panels.rs`（新增）。
- `desktop-gpui/src/terminal_view.rs`：扩展面板状态、页头工具栏、搜索高亮、重连与演示脚本。
- `desktop-gpui/src/shell.rs`：新增 `RenameTerminalTab` Action、终端页传递 host/port 与 tab_index。
- `desktop-gpui/src/main.rs`、`README.md`、本文件。

## 风险与已知限制

1. SFTP 上传/下载为同步阻塞 IO 经 `CoreBridge` 的 `spawn_blocking` 执行，大文件（数百 MB）无分片进度条与断点续传；可后续接 core 的 `*_with_progress` 变体。
2. SFTP 文件列表仅展示一级目录与下载按钮，未做目录上传/新建/删除/远程文本编辑（core 已有能力，可在 M7/M8 按需求接）。
3. 回滚搜索覆盖 scrollback + 可见区（上限 10,000 行），按字符列近似高亮；宽字符/CJK 混排时高亮宽度可能与字形略有偏差。
4. 「重连」重建 PTY 会话与远端 shell 进程，远端 shell 历史/环境变量不保留（仅本地回滚保留）。
5. 命令片段写入终端后按回车执行，针对本地测试 sshd 验证；生产服务器使用需用户自行确认命令安全性。
