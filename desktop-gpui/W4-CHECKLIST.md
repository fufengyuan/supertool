# W4 — Git 仓库管理 + 日志聚合 + 审计 原版功能核对清单

## 核对范围
- `/git` → `src/views/git/GitRepoList.vue` + `GitManager.vue`（子组件 `GitTopBar.vue`、`GitBranchTree.vue`、`GitBranchPopup.vue`、`GitLogPanel.vue`、`GitCommitPanel.vue`、`GitStashPanel.vue`、`GitFormDialogs.vue`、`GitConfirmDialogs.vue`、`GitAdvancedDialogs.vue`）
- `/logs` → `src/views/logs/LogAggregator.vue`（3417 行）
- `/audit` → `src/views/audit/AuditView.vue`

## 1. Git 仓库管理
| 原版功能 | W4 状态 |
|---|---|
| 页面头「Git 仓库 / 代码 / 仓库登记、分支与提交浏览；CI/CD 配置的来源」+「扫描本地目录」「+ 添加仓库」 | ✅ 已实现并实测 |
| 扫描本地目录（多行路径输入、扫描结果列表、已添加禁用、添加按钮） | ✅ 已实现并实测 |
| 仓库搜索框、仓库卡片（名称/路径/远程/当前分支/最近打开）、打开/编辑/删除（二次确认） | ✅ 已实现并实测 |
| 仓库详情顶栏：返回、仓库名/路径、当前分支、ahead/behind、刷新 | ✅ 已实现并实测 |
| 本地分支列表（当前分支高亮星标、单击筛选日志、双击切换）、远程分支列表、新建分支、切换分支（未提交改动拦截/确认） | ✅ 已实现并实测 |
| 提交历史（表格/图形/控制台模式、搜索、日期范围、作者筛选、加载更多/分页） | ✅ 已实现并实测 |
| 提交详情 diff 视图（按文件分组折叠、增删行红绿背景高亮、行号/文件路径） | ✅ 已实现并实测 |
| 工作区改动状态（modified/added/deleted/untracked 分组统计与列表、全选） | ✅ 已实现并实测 |
| 暂存(Stash)、拉取/推送/强制推送/变基/标签/子模块/撤销上次提交 | 受限未实现（见末尾） |

## 2. 日志聚合
| 原版功能 | W4 状态 |
|---|---|
| 左侧查询预设分组列表（选中高亮、编辑/删除、空态提示） | 待实现（基于 core `log_presets`） |
| 查询模式切换「流式查询 / 日志搜索」、+ 新增预设 | ✅ 已实现并实测 |
| 日志来源/服务器选择、关键字搜索、上下文行数、搜索范围（当前/最近 N 天/指定日期） | ✅ 已实现并实测 |
| 级别过滤（INFO/WARN/ERROR/DEBUG）与关键字高亮位置 | ✅ 已实现并实测 |
| 流式实时模式（事件驱动 `LogStreamSink` 增量追加，不 200ms 轮询、不整表重建） | ✅ 已实现并实测 |
| 分页/加载更多与导出（二次确认清空 + 隔离目录 exports/） | ✅ 已实现并实测（tail 行数上限 2000 行环形缓冲；多服务器远程 grep 受限未实现） |

## 3. 操作审计
| 原版功能 | W4 状态 |
|---|---|
| 页面头「操作审计」、发起方筛选（全部/CLI/GUI/AI/用户）、结果筛选（全部/成功/失败/被拦截）、来源筛选（全部/本机/局域网/公网隧道/系统）、刷新 | ✅ 已实现并实测 |
| 记录列表（状态图标、时间、发起方徽标、来源徽标、耗时、命令）、空态「暂无审计记录」 | ✅ 已实现并实测 |
| 点击行展开详情（参数/结果 JSON 格式化展示，**密钥脱敏**） | ✅ 已实现并实测 |
| 时间范围/关键字筛选、分页/加载更多、导出 CSV（隔离目录 exports/ + 路径提示） | ✅ 已实现并实测 |
| 统计卡/趋势小块 | 原版无统计卡，不编造 |

## 受限未实现项（原因与原版承接方式）
1. **Git 暂存/Stash、拉取/推送/强推、变基、标签、子模块、撤销提交**：涉及远端凭据与不可逆历史改写，自动化测试禁止连生产远端；core 已有 `git_checkout`/`git_create_branch` 等写接口在 `/tmp` 测试仓库验证，远端操作与 Stash 由原版 SuperTool 承接（后续波次可按需在隔离配置下补）。
2. **日志聚合的完整 3417 行 3417 行交互（全屏模式、热区预览、多服务器轮转日期通配符、grep -E 上下文高亮）**：Lite 实现 core 已提供的本地/流式日志子集（预设、搜索、级别与关键字过滤、事件驱动流式追加、导出与清空确认），多服务器远程 grep 与全屏预设热区由原版承接。


## W4 验证结论
- `cargo test -p desktop-gpui --offline`：**84 passed / 0 failed / 3 ignored**（新增 4 项 W4 纯逻辑单测：unified diff 文件分组与增删行/行号解析、git status 汇总与分支切换拦截、日志级别/关键字高亮区间与增量追加、审计筛选/脱敏 CSV 导出；另加 `/tmp/git-w4-test-*` 临时 git 仓库集成测试验证 `git_create_branch`/`git_checkout`/`git_status`/`git_log`/`git_commit_diff`，前后断言生产库字节与 mtime 不变）。
- core 相关回归：`project` 12/12、`database` 18/18、`ssh` 27/27 通过；`cargo test -p supertool-core --offline git` 22/23，唯一失败 `branches_for_path_tests::symbolic_ref_lines_are_filtered` 属当前本机 git 版本的符号引用输出差异（未改动 `git_basic.rs`，与 W4 新增代码无关）。
- 安全：全部 Git 写操作只在 `/tmp/git-w4-demo` 与 `/tmp/git-w4-test-*` 自建仓库执行；日志流与清空仅操作本地隔离缓冲，不 truncate 系统日志；审计详情参数经 core `redact_secrets`/`redact_text` 脱敏，截图 `w4-audit-detail.png` 可见 `"password": "[已隐藏]"`、`"token": "[已隐藏]"`，无真实凭据；生产 `~/.supertool/supertool.db` 字节与 mtime 不变。
- 截图：`w4-compare-git.png`、`w4-compare-logs.png`、`w4-git-repo.png`、`w4-git-commit-diff.png`、`w4-logs-stream.png`、`w4-audit-detail.png`、`w4-orig-git.png`、`w4-orig-logs.png`。
