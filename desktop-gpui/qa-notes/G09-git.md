# G09-git 研发补测与实现记录

隔离环境：`/tmp/lite-G09-git`（`data/`、`home/`、`xdg-config/`、`xdg-data/`、`xdg-cache/`），`theme=aurora`（浅色），独立 Xephyr `:1024`（1440×900）。
临时 Git 仓库：`/tmp/lite-G09-git/repo`（4 个提交、`main` / `feature/demo` 两分支、modified/staged/untracked 工作区变更），临时 bare remote：`/tmp/lite-G09-git/remote.git`（`origin`）。未触碰主工作区/生产库/正式版/其他并行功能进程。
测试二进制：`/home/fufy/workspace/supertool/.parallel-wt/G09-git/target/debug/desktop-gpui`（最终构建于 10:31，晚于源码）。
截图证据目录（临时环境，不纳仓库）：`/tmp/lite-G09-git/shots/`。

## A 隔离浅色实机补测

### 1. 仓库列表 / 添加仓库 Modal / 实时路径校验状态条
- 侧栏「Git 仓库」进入列表：浅色主题下页头、搜索框、空态/仓库卡片、主按钮对比正常（`02-git-list.png`、`08-list-added.png`、`64-back-list.png`）。
- 添加 Modal（`03-add-modal.png`，白色居中卡片 + 遮罩）：输入路径后 450ms 防抖调用 `supertool_core::logic::git::validate_repo_path`：
  - `/tmp/lite-G09-git/nope-xyz` → 红色状态条「✗ 路径不存在」（`05-validation-nonexistent.png`）
  - `/tmp/lite-G09-git/notgit`（存在非仓库）→「✗ 不是 Git 仓库」（`06-validation-notgit.png`）
  - `/tmp/lite-G09-git/repo` → 绿色状态条「✓ 有效的 Git 仓库」（`07-validation-valid.png`），并在校验成功后从完整路径自动补仓库名
- 缺陷修复：初版在输入每个字符时就自动填名称，逐字键入路径时名称会被冻结成首段残片（`/t` → `t`）；已改为仅在校验成功/目录选择后按完整路径自动填充名称。
- core `validate_repo_path` 的英文错误通过 `localize_repo_path_error` 如实映射为中文提示（路径不存在 / 路径不是文件夹 / 不是 Git 仓库）。
- 取消/关闭不落库；保存后隔离库 `git_repos` 新增 `g09-demo@/tmp/lite-G09-git/repo`。

### 2. Graph / 命令控制台
- Graph 视图（`12b-graph-view.png`）：浅色卡片背景（`surface_alt_c`，非硬编码深色块）、提交圆点/连线、hash/ref 徽标、消息/作者/日期对比正常。
- 命令控制台（`13-console-view.png`、`14b-console-cmd2.png`）：输入 `status --short`、`branch -vv` 回车后真实返回 `git_raw_command` 输出，报错/正常文本高对比，无黑底白字/低对比。

### 3. 右键菜单（文件 / 分支 / 日志）与取消
- 文件右键菜单（`15-file-ctx.png`）：查看差异/查看历史/查看作者/与分支比较.../撤销更改/从版本控制移除/添加到 .gitignore；点击空白处可取消（`15b-file-ctx-cancelled.png`）。
- 分支右键菜单（`21-branch-ctx.png`）：签出/新建分支（基于此）/合并到当前分支/与当前分支比较/推送/拉取/重命名/删除；点击空白可取消。
- 日志右键菜单（`24-log-ctx.png`、`33-get-file-modal.png`）：查看详情/复制 hash/拣选提交/回退提交/重置到该提交.../创建标签.../与其他提交比较.../获取该版本文件.../批量拣选提交.../与指定提交比较...。
- 动作接线与确认：
  - 查看详情 → 选中提交打开右侧详情 + 双栏 diff（`25-log-view-detail.png`）。
  - 复制 hash → 写系统剪贴板并提示「已复制提交哈希 0bb6f83」（`26-copy-hash-toast.png`）；用 python/tk 读取剪贴板真值为 `0bb6f8339aac26367e14fc82373207f589e8a5fc`，与 `git rev-parse 0bb6f83` 完全一致。
  - 重置到该提交... → 居中重置弹窗（`27-reset-dialog.png`），目标预填提交 hash，重置模式为真实下拉（`27a-reset-mode-dropdown.png`：Soft/Mixed/Hard），切换 Mixed 后 hard 警告消失（`27b-reset-mixed.png`），取消不执行。
  - 拣选提交 / 回退提交 → 居中确认弹窗（`30b-cherry-confirm.png`、`31-revert-confirm.png`），取消不执行。
  - 创建标签 → 居中表单弹窗预填提交（`32-create-tag-modal.png`）。
  - 获取该版本文件 → 居中表单弹窗（`34-get-file-modal.png`）。
  - 批量拣选 → 居中弹窗（`35-cherry-multi-modal.png`）。
  - 文件写操作（撤销更改/从版本控制移除/添加/添加到 .gitignore）均先弹确认框；分支签出（本地/远程）均先弹确认框（`22b-branch-checkout-confirm.png`）。
  - 实际写链路实测：分支右键签出 feature/demo 确认后真实切换（`22d-checkout-done.png`，顶栏分支/分支树星标/日志 refs 全部更新，隔离仓库 `git branch --show-current` = `feature/demo`），再签出回 main 成功（`23c-main-back.png`）。Stash 保存实测写入 `stash@{0}: On main: wip g09 stash`，Stash 列表/预览/删除确认见下。
- 缺陷修复：
  1. 右键菜单此前没有空白处关闭逻辑；加了全屏 backdrop 后初版菜单点击被 backdrop 抢先关闭（菜单点击无效），给菜单容器补 `.occlude()` 后点击动作正常。
  2. Stash 列表内的「删除/弹出」确认弹窗原先渲染在 Stash 列表弹窗之下被遮挡；已移到 `render_ops_modals` 尾部，确认框正确显示在列表上方（`55-stash-confirm-on-top.png`）。

### 4. 提交详情高级弹窗（历史 / 比较 / Blame）
- 文件历史：`18-file-history-modal.png`（2 条真实提交记录，浅色白卡可读）。
- 作者信息 Blame：`19b-blame-modal.png`（真实 blame 文本，浅色代码底深色字，无深色块）。
- 比较两个提交：`28-compare-commits-modal.png` 打开（预填源提交/目标 HEAD），点击「比较」后结果区改为双栏分文件 diff（`29-compare-commits-split.png`，README.md 真实 +1 绿行）。
- 关闭/取消均正常。

### 5. 分支 / 合并 / Rebase / Stash / 标签 / 子模块 / 推送 / 拉取 / 修改 / 对比 弹窗与下拉
- 分支管理弹窗（顶栏「分支」）：`36-branch-popup.png`，搜索、+新建分支、合并分支...、本地方支（feature/demo 行内操作）、当前徽标、远程分支空态；浅色对比正常。
- 新建分支（含基于下拉）：`37-create-branch-modal.png`，下拉真实展开（`37a-create-branch-dropdown.png`：当前分支 (main)/feature/demo/main），选择回显（`37b-create-branch-selected.png`），取消关闭。
- 合并分支：`38-merge-modal.png`（搜索框 + 候选列表单选 + 取消/合并）。
- 变基：`41-rebase-modal.png`，变基到下拉展开（`41a-rebase-dropdown.png`，已过滤当前分支与原件 disabled 语义一致），选择 feature/demo 后回显（`41b-rebase-selected.png`），取消关闭。
- Stash：保存暂存弹窗（`43-stash-save-modal.png`）；保存后列表真实出现记录（`52-stash-list.png`），点击行加载 diff 预览（`53-stash-preview.png`），删除确认框在列表上层（`55-stash-confirm-on-top.png`）。
- 标签管理：`56-tags-modal.png`（空态、+新建标签）；创建标签表单已在右键入口验证（`32-create-tag-modal.png`）。
- 子模块：`57-submodules-modal.png`（全部初始化/全部更新/刷新、空态、关闭）。另修复「刷新」误调用 `git_submodule_update_all` 写操作的问题，现在仅重新 `load_submodules`。
- 修改上次提交：`58-amend-modal.png`（textarea + `--no-edit` 复选 + 取消/修改）。
- 推送：`59-push-modal.png`（远程下拉真实回显 origin、目标分支、force/upstream 复选、取消/推送）。
- 拉取：`60-pull-modal.png`，拉取方式下拉真实展开合并/变基（`60a-pull-mode-dropdown.png`），选择变基回显（`60b-pull-rebase-selected.png`），取消关闭。
- 对比分支：`20-compare-branches-modal.png`，对比分支下拉展开真实选项（`20a-compare-dropdown.png`），选择 feature/demo 后显示真实统计（变更文件 1 / 新增 1 / 删除 0，`20b-compare-result.png`）。

### 6. 返回链 / 仓库卡片进入管理台
- 管理台顶栏返回按钮（精确坐标 `326,114`）→ 仓库列表，仓库卡片正常展示、lastOpened 更新为「10 分钟前」（`64-back-list.png`）。
- 侧栏「Git 仓库」：列表态保持列表（`65-sidebar-git.png`）；管理台态保持管理台状态（`67-sidebar-git-from-manager.png`），不丢当前仓库/分支/日志。
- 仓库卡片双击 → 进入管理台（`66-card-enter.png`），分支树（main/feature/demo）、变更树、日志 3 条提交与工作区状态均重新加载正确；「打开」按钮进入同样正常（`09-manager.png`）。
- 注：顶栏返回按钮命中区较小（xsmall ghost `‹`），需点在符号上；功能本身正常。

### 7. 浅色对比度 / 硬编码深色块修复
- 新增语义色助手 `tone_hex()` / `tone()` / `hover_bg()`（仅浅色模式映射为高对比深色：primary `#0369a1`、green `#047857`、amber `#b45309`、red `#dc2626`、purple `#6d28d9`、muted `#475569`；hover 浅色改黑色 5% 叠加），替换该页所有 `color(PRIMARY/GREEN/RED/YELLOW/PURPLE/MUTED)`、`tinted(PRIMARY/...)`、ref 颜色、分组徽标色与 hover 白叠白。
- 「当前」「变更数」等主色药丸改为 `bg(tone(PRIMARY)) + primary_content_c()`；扫描结果路径文字改为 `muted_c()`；`color(0x60a5fa)` 等亮色改走 `tone()`。
- 已复核：无硬编码深色块；does not white-on-white（见全部截图）。
- 缺陷修复：顶栏「暂存 / Git」下拉菜单原先渲染在 topbar 内部，被后绘制的 body 面板遮挡不可见；已移到根级 overlay + backdrop，并给菜单 `.occlude()`（`40-git-menu-visible.png`、`42-stash-menu.png`）。
- 比较分支 / 变基下拉过滤掉当前分支，避免选中自身（对齐原版 disabled 语义）。

## B 实现清单（均在本功能唯一改动的 `desktop-gpui/src/git_view.rs` 内）
1. **双栏分文件树 Diff**：新增 `SplitKind` / `SplitCell` / `SplitRow`、`split_rows()`（删除行左旧、新增行右新对齐；仅缩进变化标 `Whitespace`；缺失侧 `Placeholder`）、`split_cell_style()`；重写 `render_diff_sections()`：
   - 顶部「变更文件 N 个文件」汇总条 + 全部折叠 / 全部展开按钮；
   - 每文件独立可折叠 section（A/M/D 状态徽标、路径、`+新增/-删除` 计数）；
   - section 内双栏表头「旧版本 / 新版本」+ 行号 + `+/-` 符号 + 左红右绿配色（`diff_del_c`/`diff_add_c`/`diff_hunk_c` 等主题 token，浅色深色均适配）；
   - 已用于：提交详情 diff、文件预览 diff（左栏与右侧详情）、比较两个提交结果（替换原统一 diff `<pre>` 文本）。
2. **右键菜单动作与确认**：
   - 日志菜单新增 查看详情 / 复制 hash / 重置到该提交...；文件/分支/日志菜单动作均接入 core git 逻辑；新增写操作确认弹窗（文件 discard/reset/add/gitignore、分支本地/远程签出、Stash pop/drop；cherry-pick/revert/删除分支/删除标签沿用确认框；重置到提交改为居中弹窗含 Soft/Mixed/Hard 下拉与 hard 警告；顶部 Git 菜单新增重置入口）。
3. **添加仓库路径校验状态条**：输入防抖 450ms 校验 + checking/success/error 三态状态条（`git-form-path-status`）+ 真相如实提示 + 校验成功自动填充名称；保存前仍做一次校验。
4. 单测新增：`split_diff_rows_pair_old_new_with_colors_and_placeholders`、`repo_path_validation_errors_are_localized`。

## 自测结果
- `cargo test -p desktop-gpui --offline`：**207 passed / 0 failed / 3 ignored**（全绿，含新增 2 个单测）。
- `cargo build -p desktop-gpui --offline`：成功，二进制 `target/debug/desktop-gpui`（10:31 构建，晚于最后源码修改）。
- 未改 core / 未改共享文档 / 未改 `main.rs`、`shell.rs`、`Cargo.*`、共享 state。除 `git_view.rs` 外仅新增本证据文件 `desktop-gpui/qa-notes/G09-git.md`。
- 未 commit / 未 push / 未合并；未打包 deb。
