# S01-servers SFTP 返工 · 增量复验报告（第 2 轮）

**结论：PASS（增量复验通过，无阻断问题）**
上一轮 2 个阻断项（重命名预填/内联表单残留；目录符号链接递归删除目标内容）均已修复并实测通过；一并修的中高项（符号链接下载禁用、原生上传选择器、目录删除递归项目数、F5/Ctrl+L、无效路径/加载状态）也已验证。未发现新的阻断/安全问题。

## 被测版本与隔离环境

- worktree：`/home/fufy/workspace/supertool/.parallel-wt/S01-servers`，分支 `lite-align/S01-servers`；基线 `a8619535`，未 commit/push（验收未改仓库文件，`git status` 与入场一致）
- 二进制：`target/debug/desktop-gpui`，mtime `2027-01-01 20:28:03 +0800`（晚于源码 20:25:29），sha256 `a3beb4d6210604c5d9161e5980de94944e52619f638e41a3ecaf16596c7ade0b`
- 隔离：自建 Xephyr `:1046`（1440x900），全程 `unset WAYLAND_DISPLAY`、`DISPLAY=:1046`、xdotool 仅作用在 `:1046`；独立 `HOME=/tmp/qa2-S01/home`、`XDG_RUNTIME_DIR=/tmp/qa2-S01/run`、`SUPERTOOL_LITE_DATA_DIR=/tmp/qa2-S01/data`（SQLite backup 复制自 `/tmp/lite-S01/data`，server `s-local`）；自建私有 D-Bus + `xdg-desktop-portal`(2211485)+`xdg-desktop-portal-gtk`(2211539)，**未启动/未触碰真实桌面、niri、系统 portal**
- 远端：本地隔离 sshd `127.0.0.1:22222`（`/tmp/term-sshd/client_key`）；夹具 `/tmp/qa2-sftp`、`/tmp/qa2-safety`、`/tmp/qa2-src`；本地下载/数据 `/tmp/qa2-S01/data`
- 启动入口：正常点击「服务器页 → 本地测试 sshd → 连接 → 终端工具栏 SFTP」打开（非 demo 钩子直接开 SFTP）；导航到 `/tmp/qa2-sftp` 后开始验收。

## 修复项逐项核对

1. **重命名预填 & 内联表单残留（上轮阻断项）— 通过**
   - 全新进程选中 `updir` 点重命名：标签「重命名 updir」，输入框预填 `updir`（`/tmp/qa2-S01/1-rename-updir.png`）。
   - 改名为 `updir2` 回车：远端真改，`/tmp/qa2-sftp/updir2` 存在、`updir` 不存在，内容仍在（`2-renamed.png` + shell `ls -ld`）。
   - 紧接着选中 `alpha.txt` 点重命名：输入框预填 `alpha.txt`，无上次 `updir2` 残留（`3-rename-alpha.png`）。
   - 点重命名取消后再点新建文件夹：输入框为空占位「文件夹名称」，无残留（`4-newfolder.png`）。
   - 路径编辑写入垃圾 `XYZ` 后点取消，重新打开路径编辑显示当前有效路径 `/tmp/qa2-sftp`（`5b-path-restored.png`）。

2. **无效路径 / 加载状态 / 底部残留红错（上轮中项）— 通过**
   - 输入 `/tmp/qa2-sftp/NOPE` 回车：面包屑保持上一有效目录 `/ > tmp > qa2-sftp`，旧目录 6 行仍显示，红色错误条「读取目录失败: [SFTP(2)] no such file」+ 底部状态说明（`6-invalid.png`），不在无效路径下显示旧行/面包屑。
   - 点铅笔（进入路径编辑清错）后点取消：错误条消失、底部红错清空（`7-error-cleared.png`）。
   - 加载开始即 `self.sftp_files.clear()`（`terminal_panels.rs:sftp_load_dir`），加载期间不再残留旧行；失败才恢复上一有效目录的旧行与选中（代码核对 + 上条实机）。

3. **符号链接安全（上轮阻断项 + 下载口径）— 通过**
   - 右键 `dirlink`（指向目录的符号链接）：菜单只有「复制路径 / 重命名… / 删除…」，**无「打开」「下载文件夹」**（`10-symlink-ctx.png`）；工具栏下载按钮呈禁用态（同上截图），底部「已选 1 个符号链接」。
   - 双击符号链接：不进入/不下载，底部提示「符号链接仅支持复制路径、重命名、删除（不跟随打开或下载）」（`10b-symlink-dbl.png`）。
   - 删除卡片：文案「将删除符号链接『dirlink』（仅删除链接本身，不会触碰链接目标）」，按钮为「删除链接」，无递归范围项（`11-symlink-modal.png`）。
   - 确认后：`dirlink` 被删除，`/tmp/qa2-sftp/subdir/inner.txt`（`INNER`）、`subdir/nested/deep.txt`、`subdir/link-inner.txt` 全部保留完好（`11b-symlink-deleted.png` + shell 核对）。
   - 代码：`sftp_helper.rs::is_real_dir()`、UI 删除仅 `is_dir && !is_symlink`、`sftp_download` 遇 symlink 早退；core `delete_remote_path` 与 `delete_sftp_tree` 都先 `lstat` 根，根为 symlink 直接 `unlink`；`download_dir_recursive` 根 `lstat` 发现 symlink 直接报错且不落盘（未走到建目录）。
   - core 目标单测：`cargo test -p supertool-core --offline deleting_directory_symlink_never_touches_target` → 1 passed（`test-core.log`）。
   - 说明：符号链接根下载被拒的 core 分支本轮以代码核对确认（UI 已禁用且双击早退），未单独直接调用 core `sftp_download_dir` 触发。

4. **目录删除确认递归范围 — 通过**
   - 选择真实目录 `updir2`（含 `sub/up.txt` 共 2 项）点删除：卡片显示「递归范围：共 2 项（含全部子目录与文件）」（`12b-dir-delete-modal.png`），计数为真实递归统计（core `count_remote_tree` lstat 根、不跟随链接）。

5. **上传原生选择器 — 通过（含文件上传/冲突取消与确认覆盖）**
   - 点上传文件图标：X11 出现独立 GTK 文件对话框窗口 `Open File`（890x550，`13b-picker.png`），底部按钮文案「选择要上传的文件」；说明 `cx.prompt_for_paths` 已接通本机 portal，不再是手敲路径文本框。
   - 从对话框选中 `/tmp/qa2-src/alpha.txt` 点「选择要上传的文件」：弹居中冲突卡（主机/远端路径/本地来源/远端已有 6B 时间，`16-upload-conflict.png`）；点取消后远端 `/tmp/qa2-sftp/alpha.txt` 仍为 `ALPHA`（shell 核对，取消不覆盖）。
   - 再次走原生选择器选同一文件并点「覆盖上传」：远端 `alpha.txt` 变为 `ALPHA-NEW`（`19c-overwritten.png` + shell 核对，确认写入成功）。
   - 点上传文件夹图标：X11 出现窗口 `Open Folder`（890x550，xwininfo 核对；`18b-folder-picker.png` 截图为文件夹选择器），与文件选择分离按钮。
   - 受限项：本轮增量复验未重新完成「Ctrl 多选两文件队列」以及「文件夹选择器选定后实际上传」两条完整链路（仅验证对话框打开 + 代码走同一 `upload_items_from_paths`/`start_upload_queue`，研发证据 `/tmp/rd-S01/` 记录多选两文件上传成功）；按 20 分钟增量口径不构成阻断，但如实记为未独立复跑项。

6. **F5 / Ctrl+L 快捷键与刷新 — 通过**
   - 外部新建 `/tmp/qa2-sftp/f5-added.txt` 后按 F5：列表从 6 项变 7 项并出现 `f5-added.txt`（`8-f5.png`）。
   - 按 Ctrl+L：打开路径编辑行并预填 `/tmp/qa2-sftp`（`9-ctrl-l.png`），不再发到终端。

## 自动测试

- `cargo test -p desktop-gpui --offline`：**192 passed; 0 failed; 3 ignored**（`/tmp/qa2-S01/test-desktop.log`）
- `cargo test -p supertool-core --offline deleting_directory_symlink_never_touches_target`：**1 passed; 0 failed**（`/tmp/qa2-S01/test-core.log`）
- 上轮已验过且本轮未触碰项（浅色主题、隐藏文件、列排序、递归下载子符号链接跳过、右键复制路径等）未逐项重跑；本轮抽查面板布局、10 个工具栏图标、列表/上下文菜单正常，无可见回归。

## 残留/观察（非阻断）

- 冲突卡片等待用户确认期间，底部状态显示「上传中…」（`sftp_uploading=true`），实际在上传队列暂停等确认；纯文案/状态细节，不影响安全与结果。
- 本机 GTK 选择器在位置输入框直接键入完整文件路径曾提示「无法找到」（文件确实存在），切到目录列表点选文件即正常；判断为 GTK/portal 环境交互表现，非 Lite 代码路径，未复现为功能缺陷。
- 多文件队列同名冲突逐项取消/覆盖的策略（取消跳过当前继续后续、确认覆盖当前继续）本轮仅代码核对，未实机跑多文件冲突。

## 证据目录

`/tmp/qa2-S01/`：
`1-rename-updir.png`、`2-renamed.png`、`3-rename-alpha.png`、`4-newfolder.png`、`5b-path-restored.png`、`6-invalid.png`、`7-error-cleared.png`、`8-f5.png`、`9-ctrl-l.png`、`10-symlink-ctx.png`、`10b-symlink-dbl.png`、`11-symlink-modal.png`、`11b-symlink-deleted.png`、`12b-dir-delete-modal.png`、`13b-picker.png`、`16-upload-conflict.png`、`18b-folder-picker.png`、`19c-overwritten.png`、`test-desktop.log`、`test-core.log`、`app.log`、`portal.log`、`portal-gtk.log`。
