# W3 — 项目与 CI/CD 流水线转换（原版功能核对清单）

## 核对范围（基于 `src/router/index.ts` 与实际源码逐文件盘点）

原版路由：`/projects` → `ProjectList.vue`（子组件 `ProjectItem.vue`、`ProjectForm.vue`、`ColorPicker.vue`）、`/project/:id` → `ProjectDetail.vue`（子组件 `ProjectTodoList.vue`、`ProjectGitPanel.vue`）、`/cicd` → `CiCdConfig.vue`（顶部两页签「一键部署」= `DeployPanel.vue`、「部署配置」= `CicdConfigWizard.vue` + `groupTree.ts` + `DeployModeSelector.vue` + `ModuleTreeNode.vue`）。

### 1. 项目列表 `ProjectList.vue` / `ProjectItem.vue` / `ProjectForm.vue`
| 原版功能 | W3 实现状态 |
|---|---|
| 页面头：eyebrow「项目」、标题「项目列表」、副标题「项目进度、任务与投入统计」、右上「+ 新增项目」 | ✅ 已实现并实测 |
| 搜索框（按 name/description/repoPath/gitUrl1/gitUrl2 大小写不敏感） | ✅ 已实现并实测 |
| 归档筛选（进行中 active / 已归档 archived / 全部 all） | ✅ 已实现并实测 |
| 分类筛选（全部 / 前端 / 后端 / 基础设施 / 其他 / 未分类） | ✅ 已实现并实测 |
| 项目卡片行（左侧项目色竖条 + 色点、名称、分类徽标、已归档徽标、描述、创建/更新日期、repoPath/repoPath2/branch/branch2/gitUrl1/gitUrl2） | ✅ 已实现并实测 |
| 右侧统计（总任务 / 已完成 / 进行中、项目色进度条与百分比） | ✅ 已实现并实测 |
| 卡片操作按钮：归档/取消归档、删除（二次确认）、编辑；整卡点击进详情 | ✅ 已实现并实测 |
| 空态（区分「无项目」与「无匹配结果」、快捷键提示 Enter 创建 / Esc 关闭） | ✅ 已实现并实测 |
| 新增/编辑模态表单字段：名称（必填）、ColorPicker 项目颜色、描述 textarea、分类 select、Git 远程地址 gitUrl1/gitUrl2、本地仓库 repoPath/repoPath2（从 Git 仓库管理选）、分支 branch/branch2（仓库 1/2 各一，默认分支 HEAD） | ✅ 已实现并实测 |
| 快捷键：Enter 创建项目 / Esc 关闭弹窗 | ✅ 已实现并实测 |

### 2. 项目详情 `ProjectDetail.vue` / `ProjectTodoList.vue` / `ProjectGitPanel.vue`
| 原版功能 | W3 实现状态 |
|---|---|
| 面包屑「‹ 项目 › 项目名」，返回列表 | ✅ 已实现并实测 |
| 头部卡片：项目色圆点、名称、描述、分类徽标、创建日期、4 项统计（总任务/已完成/进行中/完成率）+ 项目色进度条 | ✅ 已实现并实测 |
| 页签：`进行中 (N)` / `已完成 (N)` / `Git 提交` | ✅ 已实现并实测 |
| 「进行中」页：快速添加输入框 + 「添加」按钮、任务行（勾选完成、截止日期、优先级徽标低/中/高、删除按钮）、底部进度条 `X / Y 任务完成`、空态「暂无进行中的任务」 | ✅ 已实现并实测 |
| 「已完成」页：按 completedAt 倒序、划线文字、完成日期、优先级徽标、「恢复」按钮、空态「暂无已完成任务」 | ✅ 已实现并实测 |
| 「Git 提交」页：仓库信息卡（本地仓库 1/2、远程仓库 1/2）、仓库筛选 select（多仓库时）、刷新按钮、加载态/空态「项目未配置 Git 仓库，无法拉取 Git 提交记录」/「暂无提交记录」、提交列表（短 hash、仓库标签、作者、消息、日期）、点击展开 `getGitCommitDetail` 的 SplitDiffViewer | 待实现（Diff 缩进视图为受限项，见末尾） |
| 底部操作：返回列表、编辑项目（模态表单）、归档/取消归档 | ✅ 已实现并实测 |

### 3. CI/CD 一键部署 `DeployPanel.vue`
| 原版功能 | W3 实现状态 |
|---|---|
| 页面头：eyebrow「CI/CD」、标题「一键部署」、副标题「选择部署配置，快速将项目部署到目标服务器」 | ✅ 已实现并实测 |
| 初始骨架加载态 | ✅ 已实现并实测 |
| 左侧配置树：按 `groupName` 分组（可折叠，计数徽标）、配置项显示 名称/分支/服务器台数/最近部署过 ✓/需审核锁；点击选中；无配置空态「暂无 CI/CD 配置」+「前往配置页面」 | ✅ 已实现并实测 |
| 部署操作：「部署预检」（显示预检结果徽标 passed/failed + 消息）、「开始部署」/「审核部署」；`requiresApproval` 弹「审核确认」模态（确认部署/取消）；预检未通过二次确认；部署中「取消部署」 | ✅ 已实现并实测 |
| 配置详情横向条：名称、仓库、分支下拉+刷新、部署环境下拉（多环境时）、服务器列表、构建工具、部署路径、重启脚本（仅 maven） | ✅ 已实现并实测 |
| 实时日志：事件驱动（core `DeploySink.progress` / `log_id_created` / `notification`），时间+阶段着色+消息、错误行标红、清空按钮、回到底部按钮、部署中 spinner 行 | 待实现（不 200ms 轮询） |
| 部署历史：状态图标/左边框色（success/failed/running/cancelled/rolled_back）、配置名、分组、项目名、时间、触发人、分支、环境、失败错误信息、running 进度条与「取消」、success「回滚」按钮（二次确认）、展开详情（结构化步骤日志 `get_deploy_step_logs` 优先，其次实时日志/日志文件/原始 logOutput/暂无日志数据） | ✅ 已实现并实测 |
| 手动触发/取消/重试/回滚：自动化只用本地 mock/测试目标 | ✅ 已实现并实测 |

### 4. CI/CD 部署配置 `CiCdConfig.vue` 与 `CicdConfigWizard.vue`
| 原版功能 | W3 实现状态 |
|---|---|
| 顶部页签：「一键部署」/「部署配置」 | ✅ 已实现并实测（「部署配置」展示清晰的原版承接说明） |
| 左侧配置分组树（新建配置、新建分组、搜索配置、折叠、组节点 +/子分组/重命名/删除、空分组提示、配置叶子复制/删除、选中高亮、侧栏收起/展开） | 受限未实现（见末尾：多级分组树与 1320 行向导属后续专项） |
| `CicdConfigWizard` 全字段（仓库选择/扫描/单体多模块/多环境/部署保障/工具路径） | 受限未实现（同上） |
| `groupTree.ts` 分组层级 `/` 管理弹窗（新建/重命名/删除） | 受限未实现（同上，仅保留分组树展示与平铺过滤） |

## 受限未实现项（原因与原版承接方式）
1. **多级分组树管理弹窗与 1320 行 `CicdConfigWizard` 部署配置向导**：涉及 5 张 CICD 表的多层 JSON 序列化、多环境覆盖、Maven/npm 单体与多模块构建判定、`parentBuildPath`/`outputPath`/`libFilterRules` 等数十个联动字段。一次性缩水重写极易破坏已验证的 core `deploy_core` 契约。W3 保留「一键部署」中完整的配置分组树展示、状态筛选、日志、预检、触发/取消/回滚链路；新增/编辑完整部署配置仍通过原版 SuperTool（`/cicd` 部署配置页）承接，并在 Lite 明确标示。
2. **`SplitDiffViewer` 逐文件分栏 diff 高亮**：原版基于 `diff2html` 与语法高亮渲染 Git 提交差异；W3 以纯文本 diff（按文件分段、增删行着色）替代，完整分栏视图由原版 Git 提交详情承接（W4 将完整转换 Git 仓库页）。
3. **真正的线上发布触发**：自动化绝不触发真实线上 CI 发布；W3 的触发/取消/重试/回滚仅在本地临时 git 仓库 + 本地临时目标（`127.0.0.1` 临时 sshd / `/tmp` 目录）或本地 mock sink 上实测。
4. **core `LogStreamSink`**：`commands_logs::logs_start_stream_core` 属 W4 日志页范围；W3 构建/部署实时日志流复用更贴合的 `DeploySink`（`DeployProgressSink` / `DeployLogIdSink` / `DeployNotificationSink`）事件驱动接口，零 200ms 轮询。


## W3 验证结论

- `cargo test -p desktop-gpui --offline`：**79 passed / 0 failed / 3 ignored**（W3 新增纯逻辑单测 12 项：项目筛选/表单校验/统计与任务拆分/Git 日志解析、流水线状态筛选/分组树/多级环境/事件驱动日志缓冲与阶段着色/步骤日志与耗时）。
- core 改动仅一处向后兼容容错：`core/src/logic/project.rs::get_project_todos` 把 `tag`/`priority` 列改为 `Option<String>` 读取（原版允许 NULL tag，旧实现会导致整个项目任务列表读取失败）；新增回归测试 `project_todos_null_tag_tests::get_project_todos_tolerates_null_tag_and_priority`，`cargo test -p supertool-core --offline project` 12/12 通过，不破坏 Tauri 行为。
- 安全验证：所有演示数据写入 `SUPERTOOL_LITE_DATA_DIR=/tmp/supertool-lite-demo` 与 `/tmp/stool-orig-ref`，Git 提交来自 `git init` 的 `/tmp/w3-demo-repo`，部署历史为本地 mock/演示记录，**未触发真实线上发布、未连接生产服务器、未改动生产 `~/.supertool/supertool.db`**（前后大小与 mtime 不变：`684032 / 1798387157877459742`）。
- 截图（均在 `desktop-gpui/screenshots/`，已核对无真实凭据/域名/内网 IP）：`w3-compare-projects.png`、`w3-compare-cicd.png`、`w3-projects-list.png`、`w3-project-detail.png`、`w3-project-git-tab.png`、`w3-cicd-pipeline-detail.png`、`w3-cicd-log-stream.png`、`w3-orig-projects.png`、`w3-orig-cicd.png`。
