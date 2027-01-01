# G12-todo 研发补测与实现记录

功能：任务页批量多选 / 行内展开详情 / 导出菜单 / 键盘导航
工作区：`/home/fufy/workspace/supertool/.parallel-wt/G12-todo`（分支 `lite-align/G12-todo`）
改动文件：`desktop-gpui/src/todo_view.rs`、`desktop-gpui/src/todo_state.rs`、`core/src/logic/todo.rs`（仅 `update_todo` 补 `markdownDescription` PATCH 分支与单测）、本证据文件。未改共享文档/共享 state/shell/main/Cargo；未 commit/push/merge；未打包 deb。

## 隔离环境与构建

- 环境：`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-G12-todo/data`、`HOME=/tmp/lite-G12-todo/home`、`XDG_CONFIG_HOME`/`XDG_DATA_HOME`/`XDG_CACHE_HOME` 隔离在 `/tmp/lite-G12-todo/xdg-*`；`unset WAYLAND_DISPLAY`、`XDG_SESSION_TYPE=x11`、`LIBGL_ALWAYS_SOFTWARE=1`。
- 独立 Xephyr `:1027`（1440×900，自测后已停止并释放显示号 `:1027`）；未触碰其它槽位进程/显示号/生产库/正式版/用户 Lite 进程；未使用网络端口。
- 浅色主题：`/tmp/lite-G12-todo/data/lite_settings.json` 设置 `"theme":"aurora"`（`light_theme:true`）；启动钩子 `SUPERTOOL_LITE_ALIGN_DEMO=todos`（既有 demo，未改 shell）。
- 被测二进制：`/home/fufy/workspace/supertool/.parallel-wt/G12-todo/target/debug/desktop-gpui`
  - `cargo build -p desktop-gpui --offline` 成功；二进制 mtime 12:26:47，晚于全部源码（todo_view 12:20、todo_state 11:44、core/todo 11:37）。
  - `cargo test -p desktop-gpui --offline`：**217 passed; 0 failed; 3 ignored**（最终代码全绿，含新增 `todo_state::g12_tests` 3 个单测）。
  - `cargo test -p supertool-core --offline --lib todo`：**15 passed; 0 failed**（含 `update_todo` `markdownDescription` 写入/清空断言）。
- 隔离库种子：3 项目（运维平台 #6366f1 / 商城项目 #10b981 / 测试项目）、6 条多分组任务（含描述、`markdownDescription`、标签、到期日、1 条已完成、子任务 2 条）。截图与临时脚本在 `/tmp/lite-G12-todo/shots/`、`/tmp/lite-G12-todo/ctl.py`。

## 实现内容（B）

1. **批量多选 + 底部批量操作条**
   - 每行新增独立多选复选框（id `todo-select-{id}`，带 tooltip/无障碍标签「选择任务」；保留原完成复选框 `todo-check-{id}` 不回归）。
   - 选中后底部居中操作条（id `todo-batch-bar`）显示「完成 (N)」「删除 (N)」「取消选择」，对齐原版 `useTodoBatch` 语义：批量完成只更新选中且未完成项（含循环任务生成下一实例）；批量删除删除全部选中项。
   - 批量删除先打开居中确认弹窗（`todo-batch-delete-overlay` / `todo-batch-delete-dialog`，标题「确认删除」，文案「确定删除选中的 N 条任务吗？此操作不可撤销。」）；取消/关闭清空当前选择，不落库。
   - 真实调用 core：删除走 `delete_todos_many`；完成逐条走 `update_todo({"completed":true})`；结束后从库重载并剪除失效选择。

2. **任务行展开详情（真实字段，不伪造）**
   - 对照原版 `TodoItem.vue`：展开区显示「描述」（`description`，非空时）、「详细描述」（`markdownDescription`，来自 core 真实字段）、标签 `#tag`、截止日期、优先级、项目、重复规则，以及真实子任务列表（勾选/新增仍走 core）和「编辑详情」入口（打开既有编辑弹窗，含描述 + 详细描述 Markdown）。
   - 发现 core `todos.markdownDescription` 列在 add/read 已存在但 `update_todo` 不支持 PATCH，导致详情 Markdown 无法编辑：最小补 core `update_todo` 的 `markdownDescription` 分支（空串落 NULL），并加单测；view 侧 `TodoItem` 结构保持不变（避免触碰 overview_view 等其它模块构造点），用 `parse_markdown_descriptions` 侧表保存真实字段。
   - 无 comments 等原版协作字段表，未伪造评论模块，仅展示真实可用字段（描述/标签/子任务/元信息）。

3. **导出菜单（真实文件）**
   - 工具栏「导出 ▾」（id `todo-export-btn`）打开根级浮层菜单（`todo-export-menu`），选项「导出 JSON」「导出 Markdown」「导出 Word」；点击空白处或 Esc 关闭。
   - 真实写入 `app_dir()/exports/todos_YYYY-MM-DD.{json,md,doc}`（隔离目录 `/tmp/lite-G12-todo/data/exports/`）；状态栏显示条数、字节数、真实文件路径；写失败提示失败，不提示无产物成功。
   - JSON 含全部真实字段（含 `markdownDescription`/`projectId` 等）；Markdown 对齐原版 `- [x] 文本  \`priority\``；Word 为可打开 HTML 表格（任务/状态/优先级，含 HTML 转义）。

4. **键盘导航（GPUI 已实现并实测）**
   - 根视图 `track_focus` + `handle_key_down`，进入页面自动聚焦（点击任务行也会聚焦）；显示原版提示条 `todo-kbd-hint`（↑↓ 浏览 / Enter 展开 / Space 完成 / Del 删除 / 1/2/3 优先级）。
   - 实测：`Down` 高亮首行并出现提示条；`Down` 移动高亮；`Enter` 展开当前行详情；`Space` 切换完成并真实落库；`1/2/3` 仅在键盘焦点行生效并真实更新优先级；Del/Backspace 打开既有居中删除确认；Esc 取消焦点/关闭导出菜单。焦点在输入框时不拦截（仅 `focus_handle.is_focused` 时处理）。

5. **自测发现并修复的问题**
   - 展开详情后列表内容高于可用高度时，页面底部批量条/清空已完成/状态被顶出窗口；复现并修复：根/页面加 flex 约束（`flex/flex_col/min_h(0)/overflow_hidden`、页面 `flex_1`），批量条内清空按钮改为单按钮布局，列表正常内部滚动、底部状态可见（`42-kbd-enter-expand.png`、`47-two-selected.png`、`52-deleted.png`）。
   - core `update_todo` 缺 `markdownDescription` 支持（上文）已补并实测落库。

## 浅色实机功能补测结果

- **批量多选**：点击任务行多选框选中 2 条（t1/t3 或 t1/其它）→ 底部显示「完成 (2)」「删除 (2)」「取消选择」（`03-selected-two.png`、`47-two-selected.png`）。
- **批量完成**：点击「完成 (2)」→ 隔离库 `select id,completed from todos`：t1/t3 `completed=1`、`completedAt` 写入，其余未选中任务不变，底部状态「已批量完成 2 条任务」，选择清空（`04-batch-completed.png` 及 DB 查询）。
- **批量删除确认/取消/确认**：
  - 选中 2 条 → 点击「删除 (2)」→ 居中白卡确认弹窗（`48-batch-delete-modal.png`）。
  - 点「取消」→ 弹窗关闭、两个多选框清空、底部操作条只剩「清空已完成」，隔离库仍 6 条（`49b-batch-delete-cancelled.png`）。
  - 再次选中并确认删除 → 隔离库从 6 条变为 `t2,t4,t5,t6` 4 条（`select id,completed` 实测 t1/t3 已不存在）；状态「已批量删除 2 条任务」，被删任务的展开详情同步清空（`52-deleted.png`）。
- **展开详情**：点击任务行/Enter 展开：`t1` 显示描述「灰度发布到两台边缘节点」、详细描述 Markdown 真实文本、`标签 #ops 截止 2026-01-02 优先级 高 项目 运维平台 编辑详情`、子任务「备份现有配置（未完成）/重载并验证（已完成）」与新增子任务输入（`12-detail-t1.png`、`13-detail-t1-scrolled.png`、`42-kbd-enter-expand.png`）；`t2` 仅显示真实存在的描述（`05-detail-t2.png`）。
- **详情编辑落库**：打开「编辑详情」弹窗预填真实字段与 Markdown（`14b-edit-modal.png`、`59b-edit-modal-single.png`）；修改标题/描述/详细描述后保存，隔离库 `todos` 同步更新 `text/description/markdownDescription`（实测 `# 发布清单...` 更新为含 `ZZZ` 的新值，截图 `25-after-save.png`、`29-markdown-saved.png`）；编辑取消不落库。
- **导出菜单**：打开菜单显示三项（`30-export-menu.png`）；依次导出得到 `/tmp/lite-G12-todo/data/exports/todos_2027-01-01.json`（4 条，字段与库一致含 `markdownDescription`）、`todos_2027-01-01.md`（`- [x] 编写周报` 等 4 行）、`todos_2027-01-01.doc`（HTML 表格，4 行）；状态栏显示真实路径与字节数（`53-export-final.png`）；文件实际存在且内容对应。
- **键盘导航**：`41-kbd-down.png`（首行高亮+提示条）、`42-kbd-enter-expand.png`（Enter 展开）、`43-kbd-down2.png`（高亮下移）、`44-kbd-space-complete.png` 且 DB 验证 `t2 completed=1`、`65-kbd-priority.png` 且 DB 验证 `t5 priority=high` + 状态「优先级已设为 高」。
- **回归**：既有分组（运维平台/商城项目/无项目）、完成/进行中分组、单条完成复选框切换（点击 t4 完成复选框 DB `completed` 0→1，`54-single-toggle.png`）、单条编辑弹窗可打开/取消不落库（`59b-edit-modal-single.png`、`62-closed-check.png`）、单条删除确认弹窗可打开/取消不落库（`56-single-edit-modal.png` 实为删除确认截图、DB 仍 4 条）、清空已完成按钮仍在（`62-closed-check.png`）、搜索输入（`63-search-filter.png`）。既有单条 CRUD/分组/筛选/清空已完成/弹窗代码保持不回归。
- **浅色观感**：所有新增/改动控件使用主题语义色（`page_bg/card_bg/border_c/text_c/muted_c/primary_c/surface_alt_c/tinted(primary_hex)`），浅色无硬编码深色块；确认弹窗居中白卡、导出菜单白卡、详情浅暖底（`surface_alt_c`）。

## 已知边界/未改共享项

- 导出菜单沿用根级浮层定位在工具栏右侧下方（`top:176 right:24`），菜单随页面内容区定位，未改 shell。
- 历史 P2 近似（弹窗遮罩仅内容区、hover 显隐、日期文本输入）未作为本轮新增/阻断项处理。
- 未实现/未伪造评论协作字段（core 无对应表）。

## 证据索引（/tmp/lite-G12-todo/shots/）

- 浅色页面/种子：`02-seeded.png`、`40-fresh-start.png`
- 多选/批量条：`03-selected-two.png`、`45-selected-for-delete.png`、`47-two-selected.png`
- 批量完成/落库：`04-batch-completed.png`
- 批量删除确认/取消/确认：`48-batch-delete-modal.png`、`49b-batch-delete-cancelled.png`、`51-confirm-modal.png`、`52-deleted.png`
- 展开详情：`05-detail-t2.png`、`12-detail-t1.png`、`13-detail-t1-scrolled.png`、`42-kbd-enter-expand.png`
- 编辑详情/Markdown 落库：`14b-edit-modal.png`、`25-after-save.png`、`29-markdown-saved.png`、`59b-edit-modal-single.png`
- 导出菜单与产物：`30-export-menu.png`、`31-export-json-done.png`、`32-export-all-done.png`、`53-export-final.png`；真实文件 `/tmp/lite-G12-todo/data/exports/todos_2027-01-01.{json,md,doc}`
- 键盘导航：`41-kbd-down.png`、`42-kbd-enter-expand.png`、`43-kbd-down2.png`、`44-kbd-space-complete.png`、`65-kbd-priority.png`
- 单条回归/搜索：`54-single-toggle.png`、`56-single-edit-modal.png`、`62-closed-check.png`、`63-search-filter.png`

## 清理

已停止本槽位 `desktop-gpui` 与 Xephyr `:1027`；未触碰其它显示号/进程/生产库/正式版。

## 第 2 轮：主工作区串行集成回归失败（集成日志 EXIT=-15）核查

- 集成日志：`/home/fufy/.mirasim/assistants/overnight-lite-align-20261229/logs/integrate-G12-todo.log`
  - `sync` 显示本次改动 `core/src/logic/todo.rs`、`desktop-gpui/src/todo_state.rs`、`desktop-gpui/src/todo_view.rs` 已与主工作区一致（主工作区三文件与 worktree `cmp` 完全相同，`todo_state.rs` 38999 B、`todo_view.rs` 91184 B、`todo.rs` 48161 B），仅 `desktop-gpui/qa-notes/G12-todo.md` 新同步。
  - 主工作区 `cargo test -p desktop-gpui --offline`：**EXIT=0**（`test result: ok. 226 passed; 0 failed; 3 ignored`，含其它已集成功能用例，证明合并后的主工作区源码可编译且单测全绿）。
  - 主工作区 `cargo build -p desktop-gpui --offline`：**EXIT=-15**（SIGTERM），日志尾部只有 `desktop-gpui` 155 条既有 dead_code/unused warnings，无 `error[...]`、无 `[TIMEOUT]`、无列错误；未出现 `Finished` 即被外部信号终止，属于进程被外部 SIGTERM 中断而非编译报错。当前系统内存/swap 压力高（15.7G 内存 + 16G swap 几乎耗尽）且其它槽位同时运行构建/桌面进程，推测为非本功能代码的并发环境终止信号。
  - 本功能未改动任何已通过验收的界面/交互代码（本轮 0 行新增/修改源码）。
- 与集成脚本相同的失败用例在专属 worktree 复测（`CARGO_BUILD_JOBS=1`、均用隔离 target）：
  - `cargo test -p desktop-gpui --offline` → **EXIT=0**（217 passed / 0 failed / 3 ignored；日志 `/tmp/lite-G12-todo/round2-test.log`）
  - `cargo build -p desktop-gpui --offline` → **EXIT=0**（`Finished dev profile ... in 5.60s`；日志 `/tmp/lite-G12-todo/round2-build.log`）
  - `cargo test -p supertool-core --offline --lib todo` → **EXIT=0**（15 passed / 0 failed；日志 `/tmp/lite-G12-todo/round2-core.log`）
  - 集成冒烟：`SUPERTOOL_LITE_DATA_DIR=/tmp/integrate-smoke-G12-todo SUPERTOOL_LITE_P4_DEMO="" ./target/debug/desktop-gpui` → **EXIT=0**，输出 `CoreService 就绪` + `集成冒烟自检通过，干净退出`（日志 `/tmp/lite-G12-todo/round2-smoke.log`；临时目录已清理）
  - 二进制 mtime `2027-01-01 12:26:47` 仍晚于源码 mtime（todo_view 12:20、todo_state 11:44、core/todo 11:37），size `1522558960`。
- 结论：合并后源码在主工作区单测已通过，本功能源码/单测/构建/冒烟在隔离环境全部 EXIT=0；集成 `cargo build` 的 -15 为外部 SIGTERM 中断，无代码级阻断项需改，未触碰共享文件与主工作区源码。

