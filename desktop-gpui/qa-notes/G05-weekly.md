# G05-weekly 研发补测与修复证据

功能：周报 / 任务报告页（`desktop-gpui/src/weekly_view.rs`，对照原版 `src/views/weekly/WeeklyReport.vue`、`ReportConfig.vue`、`ReportActions.vue`、`ReportContent.vue` 与 `src/views/reports/TodoReport.vue`、`StatsSummary.vue`、`TagAnalysis.vue`、`ProjectAnalysis.vue`）。

## 隔离环境

- worktree：`/home/fufy/workspace/supertool/.parallel-wt/G05-weekly`（分支 `lite-align/G05-weekly`）
- 隔离目录：`/tmp/lite-G05-weekly/{data,home,xdg-config,xdg-data,xdg-cache}`；`theme=aurora`（浅色）
- 显示：独立 Xephyr `:1020`（1440×900），`env -u WAYLAND_DISPLAY DISPLAY=:1020 XDG_SESSION_TYPE=x11`；未碰生产库、正式版、其它功能进程/显示号
- 二进制：`/home/fufy/workspace/supertool/.parallel-wt/G05-weekly/target/debug/desktop-gpui`（`cargo build -p desktop-gpui --offline` debug 产物，最终构建于修复后）
- 证据截图（临时隔离目录）：`/tmp/lite-G05-weekly/shots/`
- 数据源（隔离库 `supertool.db` 实造）：13 条待办（跨本周/上周/下周、高/中/低优先级、项目 p1/p2/p3/未分配、不同标签）、3 个项目（p1 Alpha 项目、p2 Beta 项目、p3 Archived 项目 archived=1）、2 条笔记。原版周报/任务报告数据源为待办 + 活跃项目，笔记不会误计入周报（按原版数据源）。

## 【A】浅色实机逐项操作与修复

### 1. 周报模式（WeeklyReport 骨架：时间范围下拉 + 当前/历史周报 + ReportContent 表格 + 自动保存 + Markdown/Word 导出 + 复制）

- **空态 / 加载态**：干净隔离库首次进入先显示 `weekly-loading`「加载中...」与按钮「生成中...」（`13-copy2.png` 恰为加载态证据）；加载完成显示摘要 0 / 空表格提示（`02-weekly-empty.png`）。无伪造数字。
- **时间范围 Dropdown（标准 `Dropdown`，非 chips）**：`04-dropdown-open.png` 展开显示「本周 / 上周 / 自定义」；按 Escape 可取消且选中保持「本周」（`05-dropdown-cancel.png`）；选择「上周」后内容真实刷新为 `2026/12/21 ~ 2026/12/27`（`06-week-last.png`）。
- **上一期 / 下一期（`weekly-prev`/`weekly-next`）**：
  - 本站 2026-12-30（周三）→ 本周 2026/12/28~2027/1/3；点「下一期」进入 `2027/1/4 ~ 2027/1/10`，自动切换为「自定义」并回填起止输入框，内容刷新为完成任务 1 项（下周完成任务）、项目统计 Beta 1（`08b-next-future.png`）；
  - 点「上一期」回到本周（`09-prev-thisweek.png`）。
- **自定义日期输入**：选择「自定义」显示起止输入框（默认回填当前周 2026-12-28 / 2027-01-03，`20-custom-open.png`）；实际键入 `2026-12-20` / `2026-12-26` 后自动刷新：摘要完成 2 项、项目统计 Alpha 1 / Beta 2、工作表包含完成与进行中任务、下周计划为空（`21-custom-edited.png`），与隔离库真值逐项相符。
- **数值真值对照（本周）**：摘要完成 4 项、涉及项目 2 个；项目统计 Alpha 4 / Beta 2 + 两条 `未分类任务`（p3 归档项目与未分配任务，原版 `getProjectName` 均回退 `未分类任务`，与 Vue 同逻辑）；本周工作表按项目分组包含 t1/t2/t12/t13、t11、t9/t3、t4；下周计划 Beta 含 t3/t5、Alpha 含 t12（对应 `dueDate ∈ (10/…, end+7]`）。界面（`03-weekly-data.png`）、剪贴板与导出文件三者一致。
- **复制内容（真实剪贴板校验）**：点击 `weekly-copy` 后状态显示「已复制 Markdown 到剪贴板（356 字符）」；在 X11 上用 ctypes `XGetSelectionOwner` 确认 `CLIPBOARD owner=0x400000`，再用 `XConvertSelection(UTF8_STRING)` 读取 618 字节；与导出文件 `weekly_report_2026-12-28_2027-1-3.md`（618 字节）内容逐字节一致（`clip-weekly-read.txt`、`11-scrolled-status.png`）。
- **导出真实落盘**：点击 `weekly-export` 生成 `/tmp/lite-G05-weekly/data/exports/weekly_report_2026-12-28_2027-1-3.md`（618 B）；点击 `weekly-export-word` 生成同名 `.doc`（1096 B，UTF-8 BOM + Word HTML，转义 `&<>\"`）；文件名由界面显示日期派生并把 `/` 换 `-`，无路径分隔符；状态栏回显真实路径与字节数（`14-exported.png`）。
- **历史周报**：点击「历史周报」真实读取 core `get_weekly_reports`（`26-history-tab.png` 显示 5 条，创建时间/区间/查看按钮）；点击行加载 `get_weekly_report` 详情与表格（`27-history-detail.png`）；「恢复到当前视图」恢复详情并把工具栏时间范围同步到恢复区间（`30-restore-synced.png`）。旧版纯文本 content 解析失败时降级展示原始正文及其状态提示，不 panic。
- **自动保存**：每次生成均调用 core `save_weekly_report` upsert 到 `weekly_reports`（查库 `id/weekStart/weekEnd/content` 真实存在，content 为原版 reportData JSON 形状：startDate/endDate/completedTasks/projects/projectStats/weeklyWork/nextWeekPlan/gitCommits）。
- **自定义无效日期修复验证**：输入 `2026-02-30`（按字符输入时中间前缀 `2026-02-3` 曾是合法日期）修复后不再保留错误周期的旧内容：取消在途请求、清空旧报告、显示空态 + 红字「自定义日期格式应为 YYYY-MM-DD（如 2026-12-28）」，导出按钮禁用不伪造成功（`25-invalid-fixed.png`；修复前对照 `22-invalid-date.png`）。

### 2. 任务报告模式（TodoReport 骨架：工作报表 + 上一周/下一周 + 本周工作内容/标签分布/与上周对比/上周完成任务）

- **模式切换**：点击 `weekly-mode-report` 切到「工作报表」（`15-todo-report.png`），标题/副标题/按钮随模式切换；点击 `weekly-mode-weekly` 回到周报并重新聚合。
- **默认本周（周日 ~ 周六，2026/12/27 ~ 2027/1/2）**：任务数 4 / 高 2 / 中 1 / 低 1；本周完成任务列表 t1(12/29)、t2(12/31)、t11(12/30)、t9(12/28)；标签分布「研发 4（100%）」；与上周对比 本周 4 / 上周 2 / 变化 +2；上周完成任务 t7(12/24)、t8(12/26)。与隔离库真值一致。
- **上一周（`weekly-prev`）**：`上周 (12/20 - 12/26)`，任务数 2 / 高 2 / 中 0 / 低 0，标签分布 研发 1、运维 1，对比 2 vs 0 / +2，上周完成任务空态「上周暂无完成任务」（`16-report-last.png`）。
- **下一周（`weekly-next`）**：回到本周（`17-report-next.png`），再点进入 `1/3 - 1/9`：完成任务 1（t10 1/4）、低优先级 1、标签 发布 1、对比 1 vs 4 / -3（红字可读），下一周按钮在 offset>=1 时禁用（`18-report-next-disabled.png`）。
- **复制/导出（任务报告模式）**：`weekly-copy` 复制工作报表 Markdown 524 B（`clip-todo.txt`）；`weekly-export` 真实导出 `todo_report_2026-12-27_2027-1-2.md`（524 B）；`weekly-export-word` 导出 `.doc`（807 B），均落盘到隔离 `data/exports/`。
- **空态**：无数据周任务列表显示「本周暂无完成任务」/「上周暂无完成任务」，标签为空显示「暂无标签数据」（`16-report-last.png` 等）。

### 3. 浅色对比度 / 硬编码深色块检查与修复

- 所有页面底色/卡片/边框/文字/表头分别使用 `page_bg/card_bg/border_c/text_c/muted_c/primary_c` 等主题 token；移除旧实现中的硬编码亮色字 `0x5fc8f5` / `0xdce3ec` / `0x86efac`。
- 语义色新增 `tone()`：浅色主题把 success/danger/warning/primary 映射为高对比深色（`#047857/#dc2626/#b45309/#0369a1`），深色主题保留原亮色；状态/标签日期/对比变化/错误提示在 aurora 白底上均清晰可读（`15-todo-report.png`、`25-invalid-fixed.png`）。
- 逐屏检查（周报空态/有数据/历史列表/详情/自定义/无效日期/任务报告本周/上周/下周/恢复后）均为浅色卡片/白底深字，无白底白字、无硬编码深色块；表格使用淡灰表头、浅色进度条轨道，弹窗型遮罩无（本页原版无 Modal）。

### 4. 本轮实机发现并修复的真实缺陷（均在 `weekly_view.rs`）

1. **a11y 重复节点 id panic**：GPUI `Label::new` 默认以调用点作为 id；表格表头循环、任务/标签/统计循环及闭包同源调用导致同父路径重复 id，启动渲染即 panic（`Duplicate a11y node id`）。修复：为表格列、任务条目、标签、统计卡、对比卡、空态等循环/闭包 Label 显式分配唯一 `ElementId`。修复后逐页无 panic。
2. **自定义日期编辑时的“假刷新/串周期”**：文本输入按字符触发 Change，`2026-02-30` 的中间前缀 `2026-02-3` 会先被解析成合法日期 `2026-02-03` 并异步生成，随后最终非法值只改状态栏、不清旧数据，出现工具栏无效日期但内容仍显示旧/中间周期的错位（修复前截图 `22-invalid-date.png`）。修复：无效或倒序自定义区间时递增 `seq` 取消在途请求、清空 `report_data`、`loading=false` 并给出明确错误提示；有效区间才生成。修复后 `25-invalid-fixed.png`。
3. **历史周报恢复后工具栏周期不匹配**：恢复 `2027/1/4 ~ 2027/1/10` 后摘要正确但工具栏仍显示「本周 2026/12/28 ~ 2027/1/3」。修复：`restore_history` 按恢复区间同步 `weekly_range`/自定义日期输入并重建下拉选中；修复后 `30-restore-synced.png`。
4. **复制路径真实性与入口**：改为 `cx.write_to_clipboard` 直接写入（避免窗口更新路径下忽略失败），并以真实 X11 selection 内容校验（owner 0x400000、618 B 与导出文件一致）；无内容时（加载中/无效区间）如实提示「暂无可复制的内容」，不伪造成功。
5. **原实现历史对齐缺口**：旧版只做全库计数摘要 Markdown，未按周期过滤、周报/任务报告数据相同、`w6_state::week_range` 负偏移方向反了且下一期被钳制无法切换。本次按原版 Vue 重写周报（周一~周日 + 本周/上周/自定义 + 完成任务按 completedAt、进行中按 updatedAt、项目统计按不同日期数、下周计划 dueDate 窗口、历史周报自动保存 + Markdown/Word 导出）与任务报告（周日~周六 + 上下周切换 + 难度/标签分布 + 周对比 + 上周任务列表）；`w6_state.rs` 未改（其旧测试仍通过）。

## 自测结果

- `cargo test -p desktop-gpui --offline`：**202 passed / 0 failed / 3 ignored**（全绿；含 `weekly_view::tests` 6 个单测：周一/周日周期边界、周报项目/日期/下周计划聚合、Markdown/HTML/文件名防 `/`、reportData JSON 往返与旧文本降级、任务报告统计/标签/周偏移/对比、日期格式化与非法日期）。
- `cargo build -p desktop-gpui --offline`：成功，debug 二进制 `/home/fufy/workspace/supertool/.parallel-wt/G05-weekly/target/debug/desktop-gpui`。
- 只改了 `desktop-gpui/src/weekly_view.rs`（相对 `.parallel-baseline` 仅此 1 个源码文件变化）并新增本证据文件 `desktop-gpui/qa-notes/G05-weekly.md`；未改 `shell.rs`/`main.rs`/`Cargo.toml`/`Cargo.lock`/`bridge.rs`/`w6_state.rs`/共享文档，未碰生产库/正式版/主工作区。
- 自测结束已停止本功能启动的 `desktop-gpui` 与 Xephyr `:1020`。
