# G10-project 研发补测/实现证据（浅色主题 + 返回链 + 任意色 ColorPicker + 双栏分文件 Diff）

功能：项目页（`desktop-gpui/src/project_view.rs`、`desktop-gpui/src/project_state.rs`；原版对照 `src/views/projects/ProjectList.vue`、`ProjectDetail.vue`、`ProjectForm.vue`、`ColorPicker.vue`、`ProjectGitPanel.vue` 与 `src/components/ui/SplitDiffViewer.vue`）。
工作区：`/home/fufy/workspace/supertool/.parallel-wt/G10-project`（分支 `lite-align/G10-project`）。
改动范围：仅 `desktop-gpui/src/project_view.rs`、`desktop-gpui/src/project_state.rs` 与本证据文件；未改 `shell.rs`/`main.rs`/`Cargo.toml`/`Cargo.lock`/`bridge.rs`/共享 state/共享文档；未 commit/push/merge，未打包 deb。

## 隔离环境与交付自测

- 环境变量：`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-G10-project/data`，`HOME=/tmp/lite-G10-project/home`，`XDG_CONFIG_HOME=%BASE/xdg-config`，`XDG_DATA_HOME=%BASE/xdg-data`，`XDG_CACHE_HOME=%BASE/xdg-cache`。
- 浅色主题：隔离 `/tmp/lite-G10-project/data/lite_settings.json` 设置 `"theme":"aurora","light_theme":true`。
- 独立 Xephyr `:1025`（1440×900；自测结束后已终止并释放 `:1025`，`/tmp/.X11-unix` 仅余 `X0` 与其他槽位显示）；未碰生产库 `~/.supertool/supertool.db`、正式版、主工作区或其他槽位进程/显示号。
- 启动钩子：`SUPERTOOL_LITE_P4_DEMO=projects`（`shell.rs` 既有 demo，未修改）。
- 被测二进制：`/home/fufy/workspace/supertool/.parallel-wt/G10-project/target/debug/desktop-gpui`（mtime 10:41，晚于源码 10:39）。
- `cargo build -p desktop-gpui --offline`：成功。
- `cargo test -p desktop-gpui --offline`：**211 passed; 0 failed; 3 ignored**（新增/加强本模块单测：`split_diff_groups_files_and_aligns_old_new_rows`、`split_diff_pairs_whitespace_only_changes_and_deleted_files`、`project_git_split_diff_parses_real_temp_repo_commit`；`project_and_todo_crud_persist_on_isolated_db` 增加任意色 `#12AB34` 落库回读断言）。
- 截图目录：`/tmp/lite-G10-project/shots/`（最终二进制截图 `32`~`37`；过程截图 `01`~`27`）。

## A 补测（浅色主题实机）发现并修复的真实缺陷

1. **导航/侧栏入口返回项目列表丢失详情复位**
   - 现象：`shell.rs::open_nav(NavId::Projects)` 只调用 `project_view.reload()`，原 `reload` 不重置 `detail_id`；从详情页经模块入口（Lite 侧栏底部「更多功能」→ 项目卡片，或其它 `open_nav(Projects)` 入口）回到项目页仍停留在旧详情，返回链不完整。
   - 修复（仅 `project_view.rs`）：`reload()` 作为导航入口同步复位详情/展开提交状态后调用 `reload_data()`；页内刷新（保存、归档、任务增删改、返回列表）改走 `reload_data()` 保留当前详情。列表 `search`、`archive_filter`、`category_filter` 与下拉状态全部保留。
   - 实测：`13-back-breadcrumb.png`、`15-back-listbtn.png`、`16-more-hub.png`、`17-return-from-morehub.png`：先输入搜索 `G10` 进入详情，分别点面包屑「项目」、底部「返回列表」、侧栏综合看板→更多功能→项目卡片，均回到项目列表且搜索框仍为 `G10`（筛选状态未丢）。

2. **浅色主题多处低对比/硬编码深色前景与白底白字**
   - 原实现统计数字固定 `color(0xdce3ec)`（浅底近乎白字）、语义色 `#10b981/#f59e0b/#f87171/#5fc8f5` 在 aurora 白底对比不足；进度条轨道/任务行/提交行/字段组使用 `tinted(0xffffff, 0.04/0.06/0.08)` 在白卡上不可见；分类/分支/选中页签/提交作者采用 `primary_c()`（#0ea5e9）在浅底对比不足；主按钮默认白字在 #0ea5e9 上对比约 2.7。
   - 修复（`project_view.rs` 内部 helper）：`stat_fg_c`（`0xdce3ec` 改主题正文色）、`sem_c/sem_hex` 浅色映射 `#047857/#b45309/#b91c1c/#0369a1`、`accent_fg_c` 浅色 `#0369a1`、`muted_fg_c` 浅色 `#475569`、`soft_bg_c` 浅色 base-200、`track_bg_c` 浅色 base-300、`primary_tint`；`primary_btn` 按主色亮度/对比度动态选深色前景（像素抽样 #0B283C on #0EA5E9）；`danger_btn` 浅色深红字。
   - 实测：`32-clean-start.png`（空态/列表）、`10/12`（详情头部/页签/任务空态）、`24`（Git 提交）、`02/04/21/34`（新建/编辑 Modal）全部白底深字，无硬编码深色块。

3. **ghost 按钮/页签 hover 在浅色下出现整块主题紫**
   - 现象：gpui `Button::ghost()` 悬浮背景取 theme accent（aurora 为 `#7c3aed` 实心块），详情「已完成」页签在光标停留时曾整块紫色（见修复前 `10-detail-active.png` 的鼠标停留现象）。
   - 修复：页签改为自定义可点 div（选中浅主色底+主色描边+深蓝字，hover 浅色相/中性微底）；其余 `ghost` 统一改本地 `ghost_btn`（secondary 变体 + 透明底），hover 走主题柔和浅灰底+正文色。实测 `22-ghost-hover.png`（取消按钮 hover 浅灰圆角、无紫块）与 `12/14/20/24/34` 页签常态。

4. **删除确认按钮对比度不足**
   - 现象：`Button::danger()` 在当前浅色主题为浅粉底 `#FCDADA` + 粉红字 `#F26773`（对比约 2.2，修复前 `23-delete-modal.png` 像素抽样）。
   - 修复：新增 `danger_solid_btn`（红底 `#dc2626` + 白字高对比）用于 `proj-del-confirm`。实测最终 `33-delete-modal-final.png`：红底白字「删除」、居中弹窗、遮罩/取消/× 正常。

## B 实现

### 1. 任意色 ColorPicker（`ColorPicker.vue` 行为）
- 表单颜色区：实时预览色块 + 任意 `#RRGGBB` 手输 Input（`form_color_input`，支持省略 `#` 自动补全并保留输入大小写）+ 当前颜色文案/错误提示 + 8 套预设色块（选中态主色描边，实时更新预览与输入）。
- 校验：`project_state::normalize_hex_color` / `parse_hex_opt` / `validate_project_form`；非法值（如 `#12AB`、`#GGGGGG`、空）实时红框提示「颜色格式须为 #RRGGBB（6 位十六进制）」，点击保存被拦截不改库。
- 实测（隔离库真值）：
  - 新建项目：输入 `#12AB` → `03-color-invalid.png`（红框+错误提示）；改为 `#12AB34` → `04-color-valid.png`（绿色预览、当前颜色 #12AB34）；填名称 `G10 Demo Project` 并通过下拉（标准下拉，非 chips）关联仓库 `G10 Repo — /tmp/lite-G10-project/repo-g10`（`06-dropdown-open.png`、`07-repo-selected.png`）保存。
  - Python sqlite3 查隔离库：`projects = [('proj_d6298e0234df4a50aa8ae34db0b50c72', 'G10 Demo Project', '#12AB34', '/tmp/lite-G10-project/repo-g10')]`（`color` 字段精确 `#12AB34`）。
  - 列表回显绿色圆点/左色条与 `#12AB34` 进度色（`08-list-created.png`、`32-clean-start.png`）；详情回显（`10/12/14/19/20`）。
  - 重进详情→编辑项目：Modal 回显 `#12AB34` 绿色色块与输入值（`21-edit-modal-echo.png`）。
  - 预设点击：点第 2 个预设 → 输入/预览/当前颜色实时变 `#0ea5e9`（`34-edit-preset-click.png`）；随后输入 `#12AB` 并点「保存修改」→弹窗保持打开、错误显示、隔离库仍为 `#12AB34`（`35-edit-invalid-save-blocked.png`）。

### 2. Git 页签双栏分文件 Diff（原版 `SplitDiffViewer.vue` 样式，内部 helper）
- `project_state.rs` 新增纯解析：`parse_split_diff` 按 `diff --git` 分组为 `FileDiff`（路径/旧新名/状态 A|D|M/`+add -del`/`old_content`/`new_content`/对齐行 `SplitDiffRow`）；成对删除/新增同排对齐、仅空白变化标 `Whitespace`、单侧缺失填 `Placeholder`、解析 hunk 行号与旧/新内容；行号修正为 hunk 起始行真实行号。
- `project_view.rs` 新增 `render_split_diff` 与 `diff_cell_el`（均本页内部 helper，不新增共享模块）：
  - 提交展开后显示「变更文件 / N 个文件」按文件列表（status 徽标 A 绿 / D 红 / M 黄、文件名、变更摘要），点击切换文件不折叠提交；
  - 双栏 `旧版本 | 新版本` 分栏，各自显示文件名与「复制」按钮（写系统剪贴板并更新底部状态）；行号列 + 内容列，左删行浅红底/深红字，右增行浅绿底/深绿字，上下文两侧同排，占位/空白变化淡色；
  - 复用 `ui_style::diff_add_c/diff_del_c/diff_context_c/code_fg_c/code_muted_c`，深浅主题均可读。
- 真实仓库验证：在 `/tmp/lite-G10-project/repo-g10`（真实 git init + 两次真实提交 `4d65cba` initial、`1ac41e1` update app notes and add newfile）：
  - `24-git-tab.png`：提交记录显示 `本地仓库 1 1ac41e1 / G10 Dev / update app notes and add newfile / 01/01 10:14` 与初始提交；
  - `25-git-split-diff.png`：3 个文件 `app.txt M +2 -1`、`newfile.txt A +2 -0`、`notes.md M +1 -0`；旧版本左红 `beta line two`，新版本右绿 `beta line TWO CHANGED`、`epsilon line five`，上下文行号旧/新正确；
  - `26-git-newfile-diff.png`：`newfile.txt` 左 `/dev/null` 占位、右绿色 `brand new file`/`second line`；
  - `27-git-notes-diff.png`：`notes.md` 上下文 `notes initial` 两侧同排、右绿 `notes appended line`。
- 单测 `project_git_split_diff_parses_real_temp_repo_commit` 用 `git` 在临时目录创建真实仓库/提交并通过 `supertool_core::logic::git::git_commit_diff` 回传的真实 diff 断言文件分组/状态/行内容/增删计数。

### 3. 详情任务页签（同一轮浅色检查）
- 新增加/完成/恢复/删除路径未改行为，仅调色：输入添加 `Light task row check`（`18b-detail-task-row.png`），勾选完成（`19-task-completed-active.png`）后统计 1 总/1 完成/100% 绿色进度条，切「已完成」页签显示勾选蓝色复选框、置灰删除线文本、绿色完成时间、琥珀「中」优先级、恢复按钮（`20-completed-tab.png`）；隔离库 `todos` 落库 `('Light task row check', 1, projectId)` 真值一致。

## 备注/边界

- Lite 侧栏 `SIDEBAR_GROUPS` 无独立「项目」项（原样由 `theme.rs` 既有测试锁定，不在本功能可改范围）；项目入口为侧栏底部「更多功能」内的「项目」卡片及既有 `open_nav(NavId::Projects)` 调用，已验证其返回列表复位与状态保留。
- 历史已知外观近似（弹窗遮罩仅内容区、hover 显隐、日期文本输入等）按派单说明不作为本轮阻断项；本轮未发现其它外部硬边界伪造。
- 自测结束已停止本槽位 `desktop-gpui` 与 Xephyr `:1025`；未触碰生产库/正式版/主工作区/其他槽位。
