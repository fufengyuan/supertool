# SuperTool Lite — 全量点击级验收对照表（FULL-CLICK-AUDIT）

> 版本基线：`feat/gpui-lite`（HEAD `a8619535` + 当前未提交 G01–G15 并行收口改动；dev debug 自测，未改 `Cargo.toml` version、未打包/安装 deb、未 commit/push，待守卫统一派验与串行集成）
> 最近更新：2027-01-01 G16-docs-final 收口（仅共享文档/验收证据；G01–G15 落地与独立验收记录见 §10.1）
> 用途：逐页 / 逐 tab / 逐按钮 / 逐下拉 / 逐弹窗 / 文件选择 / 返回路径 ↔ 原版 SuperTool Vue 的现状映射；
> 交给独立验收员在 **隔离 Xephyr + 隔离数据目录** 中逐控件实机点击复核，禁止仅凭源码或只验主路径下结论。
> 本表状态列：`原生`=已有真实实现；`部分`=已有主流程但原版部分功能/字段未迁；`承接/边界`=原版依赖外部能力或与 Lite 单机定位冲突，明确不做假按钮；`待QA`=需本轮截图点击确认。

## 0. 验收口径与安全约束

- 原版：`/home/fufy/workspace/supertool` Vue 路由（`src/router/index.ts`，25 条路由 + 12 个 Nginx 子页）。
- Lite：`desktop-gpui/src/*_view.rs`、`shell.rs`、`devtools_view.rs`、`file_picker.rs`、`dropdown.rs`。
- 禁止修改生产库 `~/.supertool/supertool.db`（684032 字节、mtime 2026-12-27 23:59:17.877459742 +0800）；禁止操作正式版 `super-tool 7.111.11`。
- 隔离要求：`HOME=/tmp/<qa>/home`、`XDG_*=/tmp/<qa>/xdg-*`、`SUPERTOOL_LITE_DATA_DIR=/tmp/<qa>/data`、`env -u WAYLAND_DISPLAY DISPLAY=:<xephyr>`；单进程单库。
- 点验要求：每页至少覆盖“进入 → 主要按钮/下拉/弹窗/文件选择 → 返回主页面/切 tab”；截图存 `/tmp/<qa>/shots/`，报告含 verdict。

## 1. 全局骨架、导航与返回路径

| 原版控件/路由路径 | Lite 实现 | 实测要点 | 状态 |
|---|---|---|---|
| 侧栏 20 项导航（综合看板/任务/消息/服务器/CI/CD/日志聚合/Nginx/数据库/开发工具/笔记/Git 仓库/MFA/VPN/…） | `shell.rs` 侧栏，`NavId` 路由；每项可点击打开对应页 | 逐项点击；当前项高亮（蓝灰底+左蓝竖条+右蓝点）；切页后 TabBar 同步 | 原生 |
| TabBar 首页按钮「← 主页」 | `tab-home` | 任意页点击回到综合看板；不丢当前 tab 列表 | 原生 |
| 标签页切换 / 关闭 | `tab_state.rs` + `shell.rs` | 点击每页 tab 切换；点 × 关闭；未选中 tab 不误切页 | 原生 |
| 「更多功能」入口 | 侧栏底部 `/more` + `more_hub_view.rs` | 宫格卡片跳转；`hub-back-home` 返回综合看板 | 原生 |
| 原版 SVG 图标 / 主题色 | `icons.rs` / `theme.rs` | 暗色主色对齐；无自绘替代图标占位 | 原生 |
| 页面根 padding 规范 | `MainLayout` 等价：页面根不自带额外 padding，内容区统一 | 视觉对照原版页面边距 | 原生 |

### 1.1 返回路径矩阵（必须逐路线点）

| 当前页面 | 返回动作 | 目标 |
|---|---|---|
| 任意一级页面 | 侧栏点击「综合看板」 | 综合看板 |
| 任意一级页面 | TabBar「← 主页」 | 综合看板 |
| 开发工具 portal | `dt-portal-back-hub`「← 返回更多功能」 | 更多功能 |
| 开发工具工作台 | `dt-back-portal`「← 返回宫格」 | 开发工具 portal |
| 开发工具工作台/portal | `dt-back-hub`「← 返回更多功能」 | 更多功能 |
| 更多功能 | `hub-back-home`、TabBar「← 主页」、侧栏 | 综合看板 |
| 项目详情 | 面包屑/返回项目列表按钮 | 项目列表 |
| Git 仓库管理 | 返回仓库列表按钮 / 侧栏 Git | 仓库列表 |
| 数据库连接表单弹窗 | 取消 / × | 关闭弹窗留在 DB |
| CI/CD 向导 | 取消 / 上一步 / 步骤条 | 配置列表 / 上一步 |
| Nginx 预设编辑 | 关闭按钮 `nginx-editor-close` | 关闭编辑器留在 Nginx |
| 所有 Modal（删除/清空/重载/确认/文件选择） | × / 取消 / 遮罩关闭规则 | 关闭弹窗留在当前页 |
| 消息承接页 | 侧栏/主页/更多功能 | 回到 Lite 页面 |

## 2. 路由逐页总表

| # | 原版路由 | 原版组件 | Lite 页面 | 状态 | 关键差异/边界 |
|---|---|---|---|---|---|
| 1 | `/` | `dashboard/Dashboard.vue` | `overview_view.rs` | 原生 | 万年历已对齐黄历弹窗；数据来自隔离库 |
| 2 | `/todo` | `todo/TodoList.vue` | `todo_view.rs` | 原生 | 快捷输入、编辑/删除/清空已完成弹窗；G12 补批量多选/展开详情/导出菜单/键盘导航（评论协作无 core 表未做） |
| 3 | `/projects` | `projects/ProjectList.vue` | `project_view.rs` | 原生 | 项目列表 + 新建表单 |
| 4 | `/project/:id` | `projects/ProjectDetail.vue` | `project_view.rs` 详情 | 原生 | 任务/Git 两个详情页签；G10 补任意色 ColorPicker 与双栏分文件 Diff、返回链复位详情保留筛选 |
| 5 | `/servers` | `server/ServerManager.vue` | `server_view.rs` | 原生 | 卡片/列表/分组/环境筛选/测试连接 |
| 6 | `/database` | `db/DBManager.vue` + 子组件 | `db_view.rs` | 部分 | SQLite/MySQL/PG/Redis/ES 主工作台；G14 补表结构独立 Tab、结构同步/数据同步/DB `.nb3` 备份；Redis/ES 管理器仍边界承接（见 3.5） |
| 7 | `/alert` | `alert/AlertView.vue` | `alert_view.rs` | 部分 | 资源/服务/历史/邮件配置；G03 本地模拟检查仅校验配置不改状态/不探测，SMTP 测试仅本地校验；真实探测与外发边界见表 |
| 8 | `/cicd` | `cicd/CiCdConfig.vue`、`DeployPanel.vue`、`CicdConfigWizard.vue` | `cicd_view.rs` / `cicd_wizard.rs` | 部分 | 配置/部署双页签 + 4 步向导 + 部署进度 |
| 9 | `/git` | `git/GitRepoList.vue`、`GitManager.vue` | `git_view.rs` | 部分 | 仓库列表 + 管理台（日志/分支/提交/暂存/标签/子模块/对比）；G09 补路径校验状态条、Graph/Console、右键菜单、提交详情高级弹窗与双栏分文件 Diff |
| 10 | `/notes` | `notes/NoteManager.vue` | `notes_view.rs` | 原生 | 分组/搜索/编辑/链接/删除确认；G04 补多分组换行与浅色对比度修复 |
| 11 | `/logs` | `logs/LogAggregator.vue` | `logs_view.rs` | 部分 | 搜索/实时流切换；G07 补离线查看（隔离 SSH 下载/多节点查看器/搜索跳行复制）、虚拟滚动、grep 解析修复；仍需真实服务器 SSH，全屏仅隐侧栏 |
| 12 | `/audit` | `audit/AuditView.vue` | `audit_view.rs` | 原生 | 筛选/分页/导出/详情；G06 修日期区间筛选与底部状态栏裁切、导出毫秒文件名/脱敏/筛选计数 |
| 13 | `/nginx` | `nginx/NginxManager.vue` + 12 子页 | `nginx_view.rs` | 原生（12 子 tab） | G15 已补齐原版 12 子 tab 与通用表单 CRUD（真实落库）；静态站点仅隔离目录选择、日志仅本地隔离 tail、ACME/SSH/上传下载仅边界提示；重载仅 mock/dry-run，绝不真实 reload（见 3.11） |
| 14 | `/vpn` | `vpn/VPNManager.vue` | `vpn_view.rs` | 部分 | 列表/详情/确认弹窗；依赖本机/远程 WireGuard 边界 |
| 15 | `/backup` | `backup/DataBackup.vue`、`DbAutoSnapshot.vue` | `backup_view_aligned.rs` | 部分 | 全量导出/导入/任务/确认弹窗；导入文件选择器；G02 浅色弹窗补测通过；自动快照开关重启持久化（0.11.11） |
| 16 | `/disk-cleaner` | `components/DiskCleaner.vue` | `disk_cleaner_view.rs` | 部分 | 扫描/确认弹窗/删除列表；自定义目录输入；G08 补父目录+子项去重与浅色对比度修复（真实删除仅隔离目录实测） |
| 17 | `/mfa` | `mfa/MfaManager.vue` | `mfa_view.rs` | 原生 | TOTP 码/添加/删除/URI 解析/发行商筛选 |
| 18 | `/accounting` | `accounting/AccountingBook.vue` | `accounting_view.rs` | 部分 | 明细/分类/模板/预算/统计；附件选择器；G01 修浅色语义对比度与统计周期下拉容器布局 |
| 19 | `/weekly`、`/report` | `weekly/WeeklyReport.vue`、`reports/TodoReport.vue` | `weekly_view.rs` | 原生 | G05 按原版重写周报与任务报告：模式/时间范围下拉/上一期下一期/自定义日期/历史周报恢复/自动保存/复制（真实剪贴板校验）/Markdown+Word 导出 |
| 20 | `/devtools`、`/tools` | `devtools/DevTools.vue` | `devtools_view.rs` | 原生（40 工具） | 见第 4 节逐工具表；二维码图片解析不做假 |
| 21 | `/image` | `image/ImageProcessor.vue` | 承接页 + DevTools 图像处理 | 承接/部分 | 原版独立图像页未迁；DevTools 提供压缩/转格式/尺寸 |
| 22 | `/login`、`/pair` | `auth/LoginPage.vue`、`RemotePair.vue` | 承接页 | 边界 | Lite 单机隔离免登录；配对属原版账号/设备体系 |
| 23 | `/messages` | `lanchat/LanChatApp.vue` | 承接页（消息 handoff） | 边界 | LAN Chat 225 处 Tauri 宿主耦合；不做假聊天窗 |
| 24 | `/assistant` | `assistant/AssistantPage.vue` | `ai_view.rs` | 部分 | 参数/会话/输入/发送；模型配置见 Settings |
| 25 | `/more` | `misc/MoreToolsHub.vue` | `more_hub_view.rs` | 原生 | 财务/系统/业务/运维/数据入口；含承接项 |
| 26 | `/settings` | `settings/SettingsView.vue` | `settings_view.rs` | 部分 | 页内 tabs：通用/数据/通知/远程/AI/关于/快捷键；G13 在 AI 模型页补「助手技能」管理（列表/新增/编辑/删除/恢复默认/独立启停命令） |
| 27 | `/:pathMatch(.*)*` | `misc/NotFound.vue` | — | 不适用 | Lite 无 URL 路由；无死链 |

## 3. 逐页控件点击清单

### 3.1 综合看板（overview_view.rs）
- 页头、4 KPI（待办/服务器/项目/告警）、状态胶囊条、5 个快速操作按钮（`ov-go-todos`、quick-add `ov-quick-buttons`/`ov-quick-todo-input` 等）。
- 万年历：上/下一年、12 月网格、点击任意日期 → 黄历居中 640px Modal（`ov-almanac-overlay`/`ov-almanac-modal`：宜/忌/彭祖/冲煞/吉神/二十八宿/13 时辰；× 与「关闭」收起）。
- 最近待办 / 最近部署双栏列表可点击跳转。
- 数据加载错误态 `overview-error` 可见。

### 3.2 任务（todo_view.rs）
- 快捷输入 `todo-quick-add`；工具栏筛选/项目分组/今日进度；完成勾选与折叠已完成 `todo-completed-section`。
- 编辑弹窗：标题/描述/详细描述 Markdown/截止日/自定义标签/错误提示（`todo-modal-*`）。
- 删除确认、清空已完成确认（`todo-clear-completed-row`/`todo-clear-*`、`todo-delete-*`）。
- G12 批量多选（`todo-select-{id}`）+ 底部批量条 `todo-batch-bar`「完成 (N)/删除 (N)/取消选择」+ 居中批量删除确认 `todo-batch-delete-overlay`；行展开详情（描述/详细描述 Markdown/标签/截止/优先级/项目/重复/子任务/编辑详情）；工具栏导出菜单 `todo-export-btn`/`todo-export-json|markdown|word` 真实写隔离 `exports/`；键盘导航（↑↓/Enter/Space/Del/1-3 + `todo-kbd-hint` 提示条）。
- 空态 `todo-empty`、无匹配 `todo-no-match`、加载态 `todo-loading`。
- 边界：core 无评论/协作表未伪造评论模块；拖拽排序仅 `todo_state::reorder_todos` 纯函数/单测，未接 UI。

### 3.3 项目（project_view.rs）
- 列表：搜索 `project-search`、状态筛选、添加按钮 `project-add`、卡片/列表项进入详情；导航/返回列表复位详情且保留搜索筛选。
- 新建/编辑表单：名称/描述/分类/颜色（当前色块 + 任意 `#RRGGBB` 输入 + 实时预览/非法校验 + 预设色板 `proj-color-*`，G10）/Git 仓库两个 URL 与分支加载/错误提示/保存/取消。
- 详情：面包屑返回、状态/分类/创建时间/进度、编辑/删除确认、任务页签（输入、添加、完成、恢复、删除、空态）、Git 页签（两个 remote、分支、commits 列表/空态/重新配置、`SplitDiffViewer` 风格文件分组双栏 diff `proj-split-diff-*`）。
- 删除确认弹窗 `proj-del-*`（全窗口遮罩 + 居中）。

### 3.4 服务器（server_view.rs）
- 页头：添加 `server-add`、刷新 `server-refresh`、卡片/列表切换 `server-toggle-view`、分组管理 `manage-groups-btn`（弹窗 `group-*`）。
- 筛选：环境分段 `server-env-seg`、搜索/分组筛选、空态及添加。
- 表单弹窗：名称/主机/端口/用户/密码/SSH 密钥路径/描述/标签、测试连接按钮与结果、保存/取消；密钥/密码互斥规则由 core 统一。
- 卡片操作：进入终端/详情、编辑、删除等；列表视图同步。
- 边界：真实连接依赖可达服务器；本机隔离无网络时测试连接应报错而非假成功。

### 3.5 数据库（db_view.rs）
- 左树：连接/表搜索、展开、收藏、历史、schema 面板、连接弹窗（`db-conn-form-*`：数据库类型下拉、名称、主机/端口/用户/密码、SQLite 文件「选择」`db-browse-sqlite` → 应用内文件选择器回填、测试连接、保存/取消）。G14 更完整树：连接→库/schema→表/视图→表→列(类型/PK/NOT NULL)/索引；表结构独立 Tab（字段/索引/建表 SQL/刷新）。
- 工具栏：新建查询/表等（`db-ng-toolbar`）、只读状态、解锁/写入确认（`db-unlock-*` / `db-write-confirm-*`）；G14 结构同步（`db-tool-structure-sync` 5 步向导）、数据同步（`db-tool-data-sync` 字段映射/清空目标 5 步）、备份（`db-tool-backup` 双栏 Modal，真实 `.nb3` 落盘/校验/可回放）。
- SQL 编辑器：输入、执行、结果表格/分页/耗时、错误提示、结果为空态；CSV 路径输入 `db-csv-path`。
- 右工作区：schema 列/索引、历史、收藏、拆分拖动条。
- 子功能边界：G14 已原生实现 SQLite 结构同步/数据同步/DB 备份；`Redis` 管理器/控制台/消息队列、`ES` 管理器的树内/工具栏入口仅明确提示「由原版 SuperTool 承接」（不做 mock）；非 SQLite 备份明确提示仅支持 SQLite；列头排序/筛选/行内编辑/批量删改/导入导出与 SQL 历史/收藏完整版仍未做。

### 3.6 告警（alert_view.rs）
- 页内 tabs：资源/服务/历史（`alert-resources-tab`/`alert-services-tab`/`alert-history-tab`）、邮件通知 tab（`alert-email-tab`）。
- 资源：搜索、分组、新增（类别下拉为 Dropdown `alert-form-category-custom`）、服务：搜索/表格/新增/编辑。
- 表单弹窗：名称/主机/端口/频率/超时/重试/过期/备注/高级/错误校验/保存/取消（`alert-form-*`）；删除确认 `alert-del-*`；表单/删除为全窗口遮罩居中 Modal。
- 历史：搜索/级别 Dropdown/仅未确认/刷新/确认/空态；手动检查按钮 `alert-manual-check`（文案「立即检查（本地模拟）」+ 常驻「不发起真实网络探测」，仅本地校验启用服务配置字段，不写 `last_status/last_check_at`、不探测）；状态栏。
- 邮件：SMTP 主机/端口/用户/密码/发件人/收件人/安全说明/保存；测试按钮「测试连接（仅本地校验）」明确不连接 SMTP/不发送真实邮件；移除原「本地 mock 通知」假开关卡片，改静态边界说明。
- 边界（G03）：真实 TCP/Nginx upstream 探测、写 `alert_history` 与真实 SMTP 外发仍由原版承接；Lite 测试环境不真实外发、不伪造成功。

### 3.7 CI/CD（cicd_view.rs / cicd_wizard.rs）
- 顶部页签 `cicd-tab-config` / `cicd-tab-deploy`；配置侧栏分组/折叠/新建组/新建配置 `cicd-new-config`、新建向导 inline。
- 向导 4 步（`cicd-wiz-step-0..3`）：选仓库、本地代码目录（选择目录 → 文件选择器目录模式）、扫描项目/模块（`cicd-wiz-scan`）、构建/高级设置（多环境行、工具路径等）；上一步/下一步/保存/取消/错误提示。
- 配置操作：切换仓库确认弹窗 `cicd-switch-repo-*`、删除分组确认 `cicd-delgroup-*`、删除确认 `cicd-confirm-*`、首次创建引导 `cicd-create-first`。
- 部署页：左右面板、刷新分支 `cicd-dp-refresh-branches`、触发部署 `cicd-trigger`、预检 `cicd-preflight`、停止 `cicd-cancel-active`、部署进度/日志流。
- 已修复缺陷：向导「选择目录」此前只能手输；现已接入文件选择器。

### 3.8 Git（git_view.rs）
- 仓库列表页：添加 `git-add` → 表单（路径「选择」`git-form-pick-dir` → 文件选择器目录模式、名称/描述、保存/取消、校验 `git-form-cancel`/`git-form-save`）；G09 实时路径校验状态条 `git-form-path-status`（450ms 防抖调用 `validate_repo_path`：checking/✓有效/✗不存在/✗不是 Git 仓库，成功后才自动填名称，错误本地化中文）；扫描面板 `git-scan-*`；卡片列表进入管理台；删除确认 `git-repo-delete-*`。
- 管理台：TopBar 分支菜单/创建分支/检出/删除分支/重命名/合并/Rebase/拉取/推送/强制推送确认（`git-*-cancel/ok`）、搜索、刷新；TopBar「暂存 / Git」根级浮层菜单（`.occlude()` 防遮挡）。
- 日志面板：提交表/图形视图（真实提交节点连线）/命令控制台（真实 `git_raw_command` 输出）/加载更多；提交详情 + 双栏分文件树 diff（按文件折叠、旧/新表头、行号、红删绿增、全部折叠/展开）；提交/文件/分支右键菜单与居中确认弹窗（查看详情/复制 hash/重置 Soft|Mixed|Hard/拣选/回退/创建标签/获取该版本文件/批量拣选/比较两提交/文件历史/Blame/签出/合并/推送/拉取/Stash 等）。
- 变更/提交面板：文件勾选、diff、提交信息、提交/提交并推送、Amend、暂存/恢复。
- Stash/标签/子模块/对比/文件历史/Blame：列表/保存/预览/删除层级修复，标签创建/删除确认，子模块初始化/更新/刷新（修刷新误写），提交对比与分支对比下拉真实选项。
- 边界：底层只调用 core git 逻辑；无密钥/无权限访问远端时如实报错；首次进入功能引导弹窗未复刻，远端 push/pull 未做真实网络验证（不伪造成功）。

### 3.9 笔记（notes_view.rs）
- 列表/搜索/新建 `notes-new`、分组栏（创建/重命名/删除；G04 多分组自动换行确保创建/重命名按钮可见可点）、编辑器（标题/正文/富文本/源码编辑/放置占位）、插入链接栏、删除确认弹窗、空态、错误提示、保存状态；浅色主按钮/页签/语义色对比度修复。

### 3.10 日志聚合（logs_view.rs）
- 侧栏预设列表：搜索/新建预设（表单名称/类型/路径/关键字/服务器/最大行数/上下文行数/描述/保存/取消）、编辑/删除预设确认弹窗（G07 浅色/布局修复）。
- 模式切换：搜索模式 / 实时流模式（`logs-mode-search` / `logs-mode-stream`）；服务器树勾选、关键字、搜索执行 `logs-do-search`、停止 `logs-stop`、继续 `logs-resume`、清空 `logs-clear`、全屏 `logs-fullscreen`、输出列表/空态/无匹配；主结果列表接入 `VirtualList` 视口渲染（仅渲染可见行，G07）。
- G07 离线查看：`离线查看` 入口居中弹窗（实时日志下载/历史日志选择）→ 经 SSH/SFTP 真实下载到隔离 HOME `.supertool/logs`（不写生产目录）→ 多节点查看器（会话 tab 切换、`VirtualList` 虚拟滚动、搜索高亮匹配计数、跳行、复制全部与源文件逐字节一致）；`parse_grep_output` 修复 `HH:MM:SS` 上下文/时间戳前缀误判与 journalctl 无行号解析（core 33 项测试）。
- 边界：需真实 SSH 服务器；失败必须显式报错，不能把连接失败显示为空结果；全屏仅隐侧栏铺满内容区（未接 OS 窗口全屏）；失败预设显式报错/历史文件选择器/预设编辑删除为 QA 限时未独立复测项（研发 `qa-notes/G07-logs.md` 有证据）。

### 3.11 Nginx（nginx_view.rs）— G15 已补齐 12 子 tab
- 已实现：预设列表/查看生成配置、站点搜索/状态筛选、配置编辑器（行号/保存到隔离路径）、预检 `nginx-test`、重载二次确认弹窗 `nginx-reload-*`（仅 mock/dry-run 记录，明确绝不执行真实 `nginx -s reload`/`systemctl reload nginx`）、部署审批勾选、刷新预设；空库有 `nginx-empty-add-preset`「＋ 新增预设」入口。
- **G15 已迁入原版 12 个页内子 tab（顺序对齐）**：`Server`、`Upstream`、`HTTP`、`Stream`、`Cert`、`模板`、`基本设置`、`额外参数`、`黑白名单`、`密码文件`、`静态站点 (WwwPage)`、`日志 (NginxLogPage)`；各 tab 顶部「＋ 新增 …」与行编辑/删除走通用居中 Modal 表单（标准 Input/Textarea/Select Dropdown/Checkbox，真实调用 core Nginx CRUD 落隔离库）；Upstream 节点子表、Server Location 子表；Preset 级额外参数/模板生成配置联动已接入 core `nginx_generator`。
- 静态站点 (WwwPage)：表单落库 + 应用内隔离目录选择器（仅能浏览/新建 `app_dir()` 下子目录，防逃逸；确认仅显示「最近选择的隔离目录…未上传服务器」，不伪造上传）；日志页：登记日志路径落库，「查看」仅读取隔离目录内本地文件最后 200 行并明确不建立 SSH/不执行远端 tail/下载；ACME 签发/续签、Www 上传替代动作、日志下载仅弹边界说明，不连接真实 ACME/SSH/SFTP。
- 返回/关闭路径：`nginx-editor-close`、重载弹窗取消/×/确认、12 子 tab 表单取消/×/保存均留在 Nginx 页。
- 边界：重载仍 mock/dry-run 绝不真实 reload；ACME/SSH/SFTP 与上传下载外部副作用不做假成功；真实在生产服务器发布由原版承接。

### 3.12 VPN（vpn_view.rs）
- 列表 `vpn-list`、刷新 `vpn-refresh`、空态 `vpn-empty`、详情 `vpn-detail`、无配置态 `vpn-no-conf`、确认弹窗 `vpn-confirm-*`（取消/确认）。
- 边界：真实 VPN 启停依赖依赖系统服务/WireGuard；Lite 只操作自身隔离配置，不要求本机有 WireGuard 时假成功。

### 3.13 数据备份（backup_view_aligned.rs）
- 导出备份、导入（模式 merge/replace 下拉/选项、导入文件选择 → 文件选择器、确认弹窗 `backup-import-ask`/`backup-confirm-*`）。
- 快照/任务卡片、添加任务表单（频率 daily/weekly、保存/取消）、历史列表/空态；G02 浅色弹窗补测通过；数据库自动快照开关持久化（0.11.11）。
- 边界：全量 zip 导入导出走 core `backup.rs`，只作用于 Lite 隔离数据目录；自动备份后台定时守护/14 份轮转仍由原版承接（不伪造守护成功）；跨版本/生产库不在隔离测试范围。

### 3.14 磁盘清理（disk_cleaner_view.rs）
- 扫描 `disk-scan`、结果列表/空态、勾选、分类删除、清理二次确认 `disk-confirm-*`、自定义目录输入/添加 `disk-add-custom-dir`、清理后列表 `disk-delete-list`、空态；G08 父目录与子项同时勾选去重（已选合计/确认清单/真实删除一致）、浅色语义色与筛选按钮 hover 修复。
- 边界：仅扫描/删除用户指定目录，真实删除只在隔离 `/tmp` 自建目录实测；非 `/tmp` 白名单仅持久化与二次确认；不触碰系统/生产路径。

### 3.15 MFA（mfa_view.rs）
- 添加 `mfa-add`（名称/发行商/密钥/URI 粘贴解析）、列表 TOTP 码与倒计时、发行商筛选 `mfa-issuer-all`、删除弹窗 `mfa-delete-*`/`mfa-del-*`、空态/状态。
- 边界：本地 TOTP 计算；无安全密钥/设备同步。

### 3.16 记账（accounting_view.rs）
- 明细：搜索/筛选（日期/状态/实体/项目）、新增 `acc-add`、导出 `acc-export`、分页、表格行、空态。
- 表单：日期/类型/分类（Dropdown）/金额/描述/状态/实体/项目/供应商/发票/税/付款方式（Dropdown）/审批人/凭证号/附件（拖拽或点击 `acc-form-dropzone` → **文件选择器**多轮追加，支持 jpg/jpeg/png/gif/webp/pdf）/更多展开/保存/保存为模板/取消；G01 浅色语义色高对比修复与统计周期下拉固定宽度防挤压。
- 分类/模板/预算/趋势图：新增分类、编辑分类、新增模板、模板编辑器、预算设置、趋势加载/空态（`acc-*`）。
- 确认框 `acc-confirm-*`。

### 3.17 周报/报告（weekly_view.rs）
- G05 按原版重写：模式切换 `weekly-mode-weekly`/`weekly-mode-report`；工具栏时间范围标准 Dropdown（本周/上周/自定义）与上一期/下一期按钮、自定义起止日期 Input（校验 YYYY-MM-DD 真实日期）；周报视图（周一~周日、摘要/项目统计/本周工作表/下周计划、当前周报/历史周报 tab、历史查看/恢复、自动保存 `weekly_reports`）与任务报告视图（周日~周六、上下周、KPI/本周完成/标签分布/与上周对比）；复制 Markdown `weekly-copy`（真实写入 X11 剪贴板，与导出文件逐字节一致）、导出 Markdown/Word `weekly-export`/`weekly-export-word` 真实落盘；非法日期清空旧报告并禁导出、不伪造成功；空态/加载态真实。

### 3.18 设备/会话管理（MoreHub 与承接页）
- MoreHub 卡片：记账、磁盘清理、设置、任务、周报、项目、消息（承接）、告警、数据备份等；点击进入对应页；`hub-back-home`/侧栏/主页均可回。
- 承接页（消息/LocalSend 等）显示明确说明与返回入口，不伪造可点击的聊天/发送假按钮。

### 3.19 设置（settings_view.rs）
- 页内 tabs（`settings-tabs`：通用/数据/通知/远程/AI/关于/快捷键及 `settings-*` 面板）。
- 通用：主题色板/语言/模式/终端字体/TOTP 徽标/加密密钥展示/轮换、快捷键重置确认弹窗。
- 数据：备份导出 `settings-backup-export`、导入路径选择 `settings-backup-import-pick`（`.stbackup` 文件选择器）/模式/确认/警告、自动备份路径选择 `settings-auto-backup-pick`（目录选择器）、磁盘清理扫描/勾选/确认/空态、数据目录展示、隔离说明。
- 通知：静音/安静时段/摘要时间/自定义/测试；边界：系统通知权限与平台集成。
- 远程：探测在线状态、连接信息、Lite 说明。
- AI：提供方列表/新增表单（名称/协议/Base URL/模型/API Key 掩码/启用/清除确认/测试连接/保存/取消）、当前模型详情、无提供方空态；G13 在 AI 模型页末尾新增「助手技能」卡：真实读取 core 技能列表（名称/ID/描述/关键词/内置或自定义/启用状态/Switch/编辑/删除）、新增/编辑居中 Modal（ID 留空自动生成、内置禁用、提示词 Textarea、工具/知识条目、校验）、删除确认、恢复默认确认（仅内置）、启停只调 `assistant_set_skill_enabled`（不清 `builtinVersion`）；弹窗改为相对视口居中。
- 关于：版本/技术徽标/生产版路径/隔离路径/描述。
- 已修复：设置页所有路径选择按钮已接入文件选择器，不再依赖手敲路径。

### 3.20 开发工具（devtools_view.rs）
- 门户（`devtools-portal`）：9 个分类 + 40 工具卡片；搜索框过滤；`dt-portal-back-hub` 返回更多功能。
- 工作台（`devtools-main`）：返回宫格 `dt-back-portal`、返回更多功能 `dt-back-hub`、执行 `dt-run`、填充示例 `dt-example`、复制输出 `dt-copy`、输入/输出交换 `dt-swap`、清空 `dt-clear`。
- 输入区：文本/批量文本 textarea、第二输入 textarea、选项输入、算法/模式 Dropdown（`Dropdown`，非 chips）、两个 flag 开关按钮 `dt-flag-a`/`dt-flag-b`。
- 工具专属：`dt-b64-save`（Base64 解码结果保存文件到 Downloads）、`dt-sm2-gen`（生成 SM2 密钥）、`dt-rsa-gen`（生成 RSA 2048 密钥）、`dt-qr-preview` / `dt-barcode-preview`（真实矩阵/条码 PNG 预览）、`dt-save-png`（保存 PNG 到 Downloads）；文件选择按钮（哈希文件/Base64 文件/图片文件）。
- G11 逐工具真值补测与修复：哈希 9 算法/HMAC/文件哈希、AES/SM4/RC4/DES/3DES/Rabbit/SM2/RSA（openssl/crypto-js/sm-crypto 互通）、OpenAPI/国密报文、Base64 文件、时间/Cron、序列化/格式化（PHP serialize 字节长度修复）、单位/补码/IP/ARM、计算/贷款、条码/二维码/图像等；二维码图片解析/Bcrypt/`wss://`/外网查询维持诚实边界（见第 4 节）。
- 详情见第 4 节 40 工具与文件选择表。

## 4. DevTools 40 工具对照（原版 38 项清单 + HMAC/颜色补齐）

| # | Lite id | 分类 | 工具名 | 原版/功能关键点 | 选项/下拉（Dropdown） | Lite 状态 |
|---|---|---|---|---|---|---|
| 1 | crypto | 加密哈希 | 哈希计算 | MD5/SHA1/224/256/384/512/SM3/Keccak512/RIPEMD160/全部/批量 | 哈希算法 | 原生；文件哈希选择器 |
| 2 | hmac | 加密哈希 | HMAC 签名 | MD5/SHA1/SHA256/SHA512 + HEX/Base64 | 算法 | 原生 |
| 3 | encrypt | 加密哈希 | 加密/解密 | AES-ECB/CBC、SM4-ECB/CBC、SM3、RC4、DES/3DES、Rabbit、SM2、RSA；生成 SM2/RSA 密钥 | 算法 / 操作 | 原生；依赖缓存 crate + 自实现 |
| 4 | openapi | 加密哈希 | OpenAPI签名 | 签名/验签/MD5/AES-ECB 加解密分支 | 模式 | 原生 |
| 5 | smpacket | 加密哈希 | 国密报文 | 加密/解密/验签/Web SM4 PKCS7 | 模式 | 原生 |
| 6 | navicat | 加密哈希 | Navicat 密码 | 12+ AES-128-CBC 加解密 | 操作 | 原生 |
| 7 | base64 | 编码转换 | BASE64 编码 | 编码/解码/URL-safe；文件→Base64；Base64→文件保存 | 操作 | 原生；文件选择器 |
| 8 | url | 编码转换 | URL 编码 | 编码/解码、URL-safe | 操作 | 原生 |
| 9 | unicode | 编码转换 | Unicode 转换 | 转义/反转义、\u/&#x 等 | 操作 | 原生 |
| 10 | hex | 编码转换 | Hex 转换 | 字符串↔Hex | 操作 | 原生 |
| 11 | html | 编码转换 | HTML 编码 | 转义/反转义 | 操作 | 原生 |
| 12 | jwt | 编码转换 | JWT 解码 | header/payload 解析 | — | 原生 |
| 13 | time | 时间日期 | 时间戳 | 时间戳↔日期、毫秒/秒 | 方向 | 原生 |
| 14 | timecalc | 时间日期 | 时间计算器 | 加减/间隔/工作日 | 模式 / 方向 | 原生 |
| 15 | crontab | 时间日期 | Crontab | 解析字段/下次执行 | — | 原生 |
| 16 | codeformat | 代码/JSON | 代码格式化 | JSON/SQL/YAML/Markdown/JS 等 + 压缩 | 语言/动作 | 原生（自实现格式化，非 prettier 全量） |
| 17 | json | 代码/JSON | JSON 工具 | 格式化/压缩/转义/排序等 | 动作 | 原生 |
| 18 | serial | 代码/JSON | 序列化转换 | JSON↔XML/YAML/PHP array/PHP serialize/Properties | 模式 | 原生 |
| 19 | regex | 文本处理 | 正则表达式 | 匹配/替换/忽略大小写 | 操作 | 原生 |
| 20 | text | 文本处理 | 文本处理 | 24 种大小写/命名/行处理/统计 | 操作 | 原生 |
| 21 | diff | 文本处理 | 文本对比 | 行级 diff | — | 原生 |
| 22 | variable | 文本处理 | 变量名转换 | camel/snake/kebab 等 | 操作 | 原生 |
| 23 | pinyin | 文本处理 | 汉字转拼音 | 带声调/不带/首字母/分隔符（pinyin-pro 数据） | 模式 | 原生；22,844 行数据 |
| 24 | ascii | 文本处理 | ASCII 编码 | 文本↔ASCII 码 | 操作 | 原生 |
| 25 | ip | 网络工具 | IP 地址查询 | ip-api.com HTTP 查询 | — | 原生（需网络） |
| 26 | ipcalc | 网络工具 | IP 网络计算器 | 网段/掩码/广播/主机数 | — | 原生 |
| 27 | armhex | 网络工具 | ARM/HEX | 汇编↔HEX | 方向 | 原生 |
| 28 | ws | 网络工具 | WebSocket 调试 | ws:// 握手/帧收发；wss:// 明确不支持 | — | 原生（wss 边界） |
| 29 | baseconv | 进制/单位 | 进制转换 | 2/8/10/16 等 | 目标进制 | 原生 |
| 30 | color | 进制/单位 | 颜色转换 | HEX/RGB/HSL | — | 原生 |
| 31 | unit | 进制/单位 | 单位换算 | 长度/重量/温度/存储等 | 类别 | 原生 |
| 32 | complement | 进制/单位 | 原码/反码/补码 | 8/16/32 位 | 位宽 | 原生 |
| 33 | qrcode | 图像图形 | 二维码 | 生成 QR（L/M/Q/H）、尺寸、预览、保存 PNG | 容错/参数 | 原生；图片解码解析标记边界 |
| 34 | barcode | 图像图形 | 条形码 | CODE128/CODE39/EAN13/EAN8/UPC-A/ITF14/MSI/Pharmacode/Codabar | 格式 | 原生；条码表来自 jsbarcode 常量 |
| 35 | image | 图像图形 | 图像处理 | 尺寸/格式/质量，输出 `*_lite.<ext>`；`/image` 路由承接 | — | 原生（DevTools 内）；替代原版 `/image` 主能力 |
| 36 | calculator | 计算/其他 | 计算器 | +−*/^%、阶乘、三角函数/开方等 | — | 原生 |
| 37 | random | 计算/其他 | 随机生成器 | 字符池 U/L/D/S、排除混淆、不重复 | — | 原生 |
| 38 | uuid | 计算/其他 | UUID 生成 | v4、批量、大写/无连字符 | 版本 | 原生 |
| 39 | html2md | 计算/其他 | HTML 转 Markdown | HTML/URL → Markdown | — | 原生（URL 抓取需网络） |
| 40 | loan | 计算/其他 | 房贷提前还款 | 等额本息/本金、已还期数、提前还款 shorten/reduce | — | 原生 |

**DevTools 边界（不得做假按钮）**：
- 二维码**图片解析/识别**：原版用 `jsqr` 浏览器库；Rust 侧无离线二维码解码器，Lite 明确不提供假解析按钮，仅支持二维码生成与预览。
- Bcrypt：原版 EncryptTool 描述中出现，但当前 Rust 依赖缓存无 bcrypt crate，未提供该算法分支（不伪造结果）；AES/DES/3DES/RC4/Rabbit/SM4/SM2/RSA/SM3/SHA3/RIPEMD160 均为真实实现并有向量单测。
- WebSocket `wss://`：需要 TLS WebSocket 栈；`ws://` 已支持，`wss://` 明确报错说明边界。
- 代码格式化非 prettier 全特性；JSON/XML/YAML/PHP 等常见格式已实现并单测。
- **G11 真值补测**：新增/修复工具真值单测 17 项（哈希 9 算法/HMAC/文件哈希、AES/SM4/RC4/DES/3DES/Rabbit/SM2/RSA、OpenAPI/国密报文、Base64 文件、时间/Cron、序列化/格式化、条码/二维码/图像、计算/房贷/IP/ARM 等）；隔离浅色实机直测哈希 9 算法与 Python hashlib/标准向量一致、`https://example.com` 二维码生成/保存 PNG/独立解码一致；未在其界面逐项点开的工具依赖真值单测与研发 `qa-notes/G11-devtools.md`，不冒充已独立实机覆盖。边界保持：二维码图片解析不做假按钮、无 Bcrypt 分支、`wss://` 明确报错、外网 IP/URL 真实调用失败如实报错。

## 5. 文件选择器入口总表（原版 ↔ Lite）

Lite 统一实现 `file_picker.rs`（GPUI 应用内居中 Modal，GPUI `FilePickerState`/`FilePickerHost`），非依赖 XDG portal 的不稳定原生调用；支持目录/文件模式、按扩展名过滤、上级目录/主目录按钮、点击文件选中、取消/×/选择文件确认，确认后按调用方回填真实路径。

| # | 原版入口 | Lite 触发控件 | 模式/过滤 | 确认后行为 | 状态 |
|---|---|---|---|---|---|
| 1 | DataBackup 导入备份 | `backup-import-ask` 流程内的路径选择按钮 | 文件 `.stbackup` | 回填导入路径，可继续确认模式 | 已实现（待QA点击） |
| 2 | Settings 备份导入文件 | `settings-backup-import-pick` | 文件 `.stbackup` | `settings-backup-import-path` 回填 | 已实现（待QA） |
| 3 | Settings 自动备份目录 | `settings-auto-backup-pick` | 目录 | 自动备份路径回填 | 已实现（待QA） |
| 4 | DB ConnectionForm SQLite 文件 | `db-browse-sqlite` | 文件 `.db/.sqlite/.sqlite3` | `db-conn-path` 回填 | 已实现（待QA） |
| 5 | CICD 向导本地代码目录 | `cicd-wiz-pick-dir` | 目录 | `local_path`/输入框回填并重新扫描 | 已实现并修复（本轮） |
| 6 | Git 仓库本地路径 | `git-form-pick-dir` | 目录 | 路径回填，名称自动建议（如空） | 已实现（待QA） |
| 7 | Accounting 凭证附件 | `acc-form-dropzone` 点击/拖拽 | 多轮文件 jpg/jpeg/png/gif/webp/pdf | 追加到 `form_attachments`（支持多次选择多个） | 已实现（待QA） |
| 8 | Terminal/SFTP 上传文件 | Terminal SFTP 面板上传按钮 | 文件 | 选择本地文件上传到远端 | 已实现（待QA） |
| 9 | SFTP 上传目录 | Terminal SFTP 面板「选择目录…」 | 目录 | 目录 zip 后上传（`sftp_upload_dir_as_zip`） | 本轮补齐（待QA） |
| 10 | DevTools Base64→文件 / 文件→Base64 | Base64 工具文件选择按钮 | 文件 | 文件→Base64 立即输出；Base64→文件由「保存」按钮保存 | 已实现（待QA） |
| 11 | DevTools 哈希文件 | 哈希工具「选择文件计算哈希…」 | 文件 | 读取并计算 MD5/SHA1/SHA256/SHA512/SM3 输出 | 已实现（待QA） |
| 12 | DevTools 图像处理 | 图像工具选文件按钮 | 图片文件（png/jpg/webp/gif/bmp） | 回填图片路径，填写参数执行 `*_lite.ext` | 已实现（待QA） |
| 13 | Nginx WwwPage 静态站点目录 | `nginx-www-pick-{i}`「选择目录」（应用内隔离目录选择器，G15；弹窗 `nginx-www-picker-*`） | 仅浏览/新建 `app_dir()` 下目录（canonicalize 防逃逸） | 仅页面显示「最近选择的隔离目录…未上传服务器」（`nginx-www-picked`），不修改服务器 webroot、不伪造上传 | 已实现（边界：非系统文件选择器、不真实上传） |
| 14 | LocalSend 文件/目录 | — | — | 原版 LAN 互传页未迁 | 边界/承接 |
| 15 | LanChat 图片/文件 | — | — | 原版消息页未迁 | 边界/承接 |
| 16 | Git patch/文件导入 | — | — | Lite Git 当前无对应页面入口 | 部分差异 |

## 6. 下拉/选择控件

- Lite 统一使用 `desktop-gpui/src/dropdown.rs`（Fluent 2 Select 样式：点击展开列表、键盘/点击选中、关闭、当前值回显、`on_select_confirm` 驱动状态刷新）。
- 覆盖页面：数据库类型、服务器环境/分组、CI/CD 向导/多环境、Git 分支/菜单、日志预设类型/服务器、告警类别下拉、记账分类/付款方式、DevTools 所有算法/模式/格式（`render_options` 双下拉）；G01–G15 新增：任务优先级/项目/重复/标签、项目分类/归档/仓库/分支、Nginx 12 子 tab 表单（策略/协议/模板/证书/日志类型等）、周报时间范围、设置 AI 技能/提供商协议。
- 原版 segmented 控件（服务器环境、日志模式、设置 tabs、记账状态筛选等）保留分段按钮而非假下拉；筛选 chip 为原版既有筛选行为。
- 不使用「chips 假替下拉」「内联横条假替弹窗」「mock 按钮」。

## 7. 弹窗/确认框清单

| 弹窗 | 入口 | 关闭/返回 | 状态 |
|---|---|---|---|
| 黄历详情 640px Modal | 综合看板点日期 | ×/关闭/点遮罩 | 原生 |
| 任务编辑/删除/清空已完成/批量删除/导出菜单 | 任务页按钮/勾选/键盘 | ×/取消/确认 | 原生（G12） |
| 项目新建/编辑/删除确认（ColorPicker 任意色） | 项目页 | ×/取消 | 原生（G10） |
| 服务器表单/分组管理/测试连接结果 | 服务器页 | ×/取消/保存 | 原生 |
| DB 连接表单/写入解锁/确认/结构同步/数据同步/DB 备份/表结构 Tab | 数据库页 | ×/取消/确认 | 原生（G14；非 SQLite 备份/Redis/ES 仅边界提示） |
| 告警新增/编辑/删除确认 | 告警页 | ×/取消/确认 | 原生 |
| CI/CD 新建组/切仓库/删除/部署确认 | CICD 页 | ×/取消/确认 | 原生 |
| Git 路径校验/分支/提交/合并/Rebase/Stash/标签/重置/比较/Blame 等确认 | Git 各面板 | ×/取消/确认 | 原生（G09） |
| 笔记删除确认 | 笔记页 | ×/取消/确认 | 原生 |
| 日志预设新建/删除确认/离线查看入口/多节点查看器 | 日志页 | ×/关闭/取消 | 原生（G07） |
| Nginx 重载二次确认 | Nginx 页头 | ×/取消/确认（仅 mock/dry-run 记录） | 原生（边界） |
| Nginx 12 子 tab 表单（Server/Upstream/HTTP/Stream/Cert/模板/基本设置/额外参数/黑白名单/密码文件/静态站点/日志） | Nginx 各 tab「＋ 新增…」/行编辑 | ×/取消/保存 | 原生（G15；ACME/上传/下载仅边界说明） |
| VPN 确认弹窗 | VPN 页 | ×/取消/确认 | 原生 |
| 备份导入确认/删除确认 | 备份页 | ×/取消/确认 | 原生 |
| 磁盘清理确认 | 磁盘页 | ×/取消/确认 | 原生 |
| MFA 删除确认 | MFA 页 | ×/取消/确认 | 原生 |
| 记账确认/模板编辑 | 记账页 | ×/取消/保存 | 原生 |
| 设置快捷键重置确认 | 设置页 | ×/取消/确认 | 原生 |
| 设置 AI 助手技能 新增/编辑/删除确认/恢复默认确认 | 设置 → AI 模型页 | ×/取消/确认 | 原生（G13） |
| 文件选择器 Modal | 全部文件选择入口 | ×/取消/选择文件 | 原生 |
| 开发工具输出/预览（非弹窗） | DevTools 工作台 | 返回宫格/清空 | 原生 |

## 8. 外部边界 / 承接页（如实写明，不做假）

| 项 | 原版实现 | Lite 处理 |
|---|---|---|
| 登录/设备配对/多用户 | JWT + scrypt，`/login`、`/pair` | 单机隔离；承接说明，不伪造登录 |
| 消息 LanChat / LocalSend | Tauri 宿主 + WebRTC/mDNS/TCP/UDP | 承接/更多功能入口说明，不做假聊天/发送窗 |
| 图像独立路由 `/image` | ImageProcessor 页面 | 承接页标记 + DevTools 图像工具真实实现压缩/格式/尺寸 |
| Nginx 真实 reload / 生产部署 | 通过原版/服务器命令 | G15 已补齐 12 子 tab 表单 CRUD（真实隔离库落库）与配置生成/预检；重载二次确认仅 mock/dry-run 记录，绝不执行真实 `nginx -s reload`/`systemctl reload nginx`；ACME 签发/续签、SSH/SFTP 上传下载仅边界提示，静态站点目录/日志查看仅限隔离目录，不伪造上传/下载成功 |
| 告警真实探测 / 通知外发 | 原版 TCP/Nginx upstream 探测 + SMTP | G03 仅本地校验配置字段（不改 `last_status/last_check_at`、不探测），测试连接仅本地校验不连 SMTP/不发邮件；真实探测/写 `alert_history`/SMTP 外发由原版承接，不伪造成功 |
| 依赖外部网络（IP 查询、HTML URL、WebSocket） | 浏览器/HTTP | 真实调用，失败如实显示错误；离线回退明确错误；G11 `wss://` 明确不支持，IP/URL 查询需真实网络 |
| SSH/DB/Git 远端操作 | 依赖真实服务器/仓库 | 真实 core 调用，失败不伪装成功；隔离测试用本地测试数据；G09 远端 push/pull 未做真实网络验证 |
| SMTP/真实邮件告警 | 原版 SMTP | G03 Lite 仅本地保存配置与必填/端口校验、测试连接仅本地校验并明确不连接 SMTP/不发真实邮件；真实 SMTP 由原版承接，不伪造成功 |
| VPN / WireGuard 真实隧道 | 系统 WireGuard + `wg-quick` | Lite 仅隔离配置/空态与本地状态展示；仓库缺 `lite_vpn_configs` 建表/迁移，真实隧道/对端握手由原版承接，不伪造在线/握手成功 |
| 磁盘清理真实生产/系统路径 | 本地/远程清理 | G08 真实删除仅在隔离 `/tmp` 自建目录实测；非 `/tmp` 白名单仅持久化与二次确认，不触碰系统/生产路径 |
| 备份后台定时守护 / 跨端恢复 | tokio 定时 + 14 份轮转（tauri 壳） | Lite 仅保存 `auto_backup_*` 设置并展示最近状态，不启动后台任务；导出/导入/恢复只作用于 Lite 隔离数据目录，不碰 `~/.supertool/supertool.db` |
| 二维码图片解析 | `jsqr` | 明确边界，不做假解析按钮；二维码生成/保存 PNG 真实 |
| Bcrypt / wss | 原版/需额外栈 | 明确边界，不伪造算法结果；`wss://` 明确报错 |

## 9. 独立点击验收清单（交由 QA 执行）

- [ ] 启动隔离 Xephyr + 隔离 HOME/XDG/SUPERTOOL_LITE_DATA_DIR，干净进程（不用 demo 钩子）进入综合看板。
- [ ] 侧栏逐项点击：看板/任务/消息承接/服务器/CI/CD/日志/Nginx/数据库/开发工具/笔记/Git/MFA/VPN/更多/设置/备份/磁盘/告警/记账/周报/项目/AI，核对页面渲染、无 panic、TabBar 高亮同步。
- [ ] 全局返回：任意页 → 主页 → 侧栏；MoreHub → 主页；DevTools portal/工作台 → 更多功能/宫格/主页；项目详情的返回；Git 管理台返回；所有弹窗 ×/取消。
- [ ] 逐页主要按钮与弹窗（按第 3 节每页控件逐项；下拉必须用 Dropdown 实际展开选择；模态必须居中遮罩；不得只看首屏）。
- [ ] 文件选择器逐个入口（第 5 节 #1–#12）：点击 → 弹窗显示当前目录/过滤/上级/主目录；选择真实临时文件/目录并确认回填；取消/× 不改变原值；DevTools 文件哈希输出与 Base64 文件读取真实结果；SFTP 目录选择。
- [ ] DevTools：门户 9 分类筛选 + 搜索；40 个工具逐个进入/返回宫格/返回更多；每个分类至少抽测执行、选项切换、清空/复制/示例/交换；重点实测本轮修复：AES/SM4/RC4/DES/3DES/Rabbit/SM2/RSA 加解密与生成、SM3/SHA3/RIPEMD160、二维码/条形码生成预览+保存 PNG、图像处理、序列化/代码格式化/文本/计算器/房贷/随机/条码格式。
- [ ] Nginx：12 子 tab 逐页进入与新增/编辑/取消/查询持久化（Server/Upstream/HTTP/Stream/Cert/模板/基本设置/额外参数/黑白名单/密码文件/静态站点/日志）；静态站点目录选择器仅隔离目录并明确未上传；日志查看仅隔离本地 tail；重载确认仅 mock/dry-run、绝不真实 reload。
- [ ] 本轮 G 补测重点：任务批量/详情/导出/键盘（G12）；日志离线查看/虚拟滚动/复制（G07）；数据库表树/表结构 Tab/结构同步/数据同步/`.nb3` 备份（G14）；项目任意色/双栏分文件 diff（G10）；Git 路径校验/Graph/Console/右键/高级弹窗/双栏 diff（G09）；Nginx 12 子 tab（G15）；设置 AI 技能（G13）；周报/任务报告（G05）；告警本地校验与外部边界（G03）；其余 G01/G02/G04/G06/G08/G11 见 `qa-notes` 与 `/tmp/qa-G*/REPORT.md`。
- [ ] 健康检查：`lite.log` panicked 计数 0；生产库指纹未变；无残留进程/端口；报告 verdict。

## 10. 独立验收记录

- 独立验收员：`ai-pi-5kwrwx`（隔离会话 `pi:dd37e802-9ff3-4398-a392-7fc4ef0b753e`），全程隔离 Xephyr + 隔离库，禁止凭源码推断。

| 轮次 | 隔离目录 / Xephyr | 被测二进制 sha256 | 结论 | 查出 / 修复 |
|---|---|---|---|---|
| R1 | `/tmp/qa-click-audit-0112` / `:1103` | `d2b80fd7…` | REJECT | BUG-1：CI/CD 新建向导看不到运行中新增 Git 仓库；已修 `cicd_view.rs::refresh_refs()` + `shell.rs::open_nav` 导航刷新 |
| R2 | `/tmp/qa-click-audit-0114` / `:1104` | `4ab6d515…` | REJECT | BUG-1 已 PASS；新查出 BUG-2（CICD 向导 step1→step2 `Duplicate a11y node id` panic）、BUG-3（DevTools 填充示例/清空/切工具输入串值假成功）；已补齐向导/模式/摘要/服务器行/模块/环境行唯一 a11y id，`devtools_view.rs` 改 `pending_inputs` + `cx.defer_in` 设值 |
| R3 | `/tmp/qa-click-audit-0115` / `:1107` | `f5d305aa…` | 进行中 | 按 #807 全程浅色主题验收；复验 BUG-2/BUG-3，并补齐 R2 未覆盖的 DevTools 算法执行、文件选择器 #1–#12 与全返回路径 |

- 浅色主题专项自查（`/tmp/light-smoke`，Xephyr `:1106`，`lite_settings.json` `{"theme":"aurora"}`）：修掉 `git_view.rs` 图形/命令控制台、`nginx_view.rs` 行号栏硬编码深色块，统一改用 `ui_style::surface_alt_c/code_fg_c/code_muted_c/border_c`；`cargo test -p desktop-gpui --offline` → 190 passed / 0 failed / 3 ignored。
- 范围调整（#823）：服务器管理 SSH 终端（含 MyXterm 参考）已从本任务拆出到独立会话/工作区，本会话不修改终端实现。
- 修复闭环待办：R3 报告出来后逐条返工至 PASS，再更新本节与 `MIGRATION-MATRIX.md`，最后打 deb / commit / push。

### 10.1 G01–G15 并行槽位独立验收记录（2027-01-01，G16 文档收口）

> 验收员：`ai-pi-5kwrwx`（全程隔离 Xephyr/隔离 HOME/XDG/`SUPERTOOL_LITE_DATA_DIR`，不自验）；G01–G15 在独立 worktree 开发并分别验收，未改 `Cargo.toml` version、未打包/安装 deb、未 commit/push。下表为 G16 汇总；报告路径为绝对值，G06 缺报告如实标注、不编造 verdict。

| G 项 | 报告路径 | 独立 verdict | 备注 / 未覆盖与外部边界 |
|---|---|---|---|
| G01 记账 | `/tmp/qa-G01-accounting/REPORT.md` | **PASS**（`QA_VERDICT: PASS`） | 浅色/下拉 A1 阻断复验通过；192 passed；分类/预算弹窗与部分筛选 Dropdown 限时未逐一点开（研发 `qa-notes/G01-accounting.md`） |
| G02 备份 | `/tmp/qa-G02-backup/REPORT.md` | **PASS**（`QA_VERDICT: PASS`） | 浅色弹窗补测 + 集成回归（196 passed）；后台定时守护/14 份轮转仍由原版承接 |
| G03 告警 | `/tmp/qa-G03-alert/REPORT.md` | **PASS**（第 2 轮 PASS；第 3 轮增量合并冲突无阻断，QA 日志 `qa-G03-alert-r3-a7.log` 含 `QA_VERDICT: PASS`） | `manual_check_local` 仅本地配置校验不改状态/不探测；测试连接仅本地校验；真实探测/SMTP 外发边界不伪造 |
| G04 笔记 | `/tmp/qa-G04-notes/REPORT.md` | **PASS**（`QA_VERDICT: PASS`） | 197 passed；分组重命名/删除、移动分组下拉、链接栏、并排截图 QA 如实未独立复测（研发覆盖） |
| G05 周报/报告 | `/tmp/qa-G05-weekly/REPORT.md` | **PASS**（报告结论无阻断；QA 日志 `qa-G05-weekly-r1-a3.log` 含 `QA_VERDICT: PASS`） | 202 passed；周报/任务报告周期、历史、复制（X11 剪贴板校验）与导出逐字节一致 |
| G06 操作审计 | `/tmp/qa-G06-audit/REPORT.md`（**不存在**）；研发 `desktop-gpui/qa-notes/G06-audit.md` | **未取得独立 verdict**（`qa-G06-audit-r1-a2.log` 内容串为 G04 报告文本；不得记 PASS） | 研发自测 198 passed（日期区间/脱敏详情/CSV 导出实机）；**待守卫补派/补录独立验收** |
| G07 日志聚合 | `/tmp/qa-G07-logs/REPORT.md` | **PASS**（`QA_VERDICT: PASS`） | desktop 201、core `log_presets` 33 全绿；离线查看隔离 SSH 下载/多节点/搜索跳行复制逐字节一致；失败预设/历史选择器/预设编辑删除为 QA 限时未复测（研发覆盖）；全屏仅隐侧栏 |
| G08 磁盘清理 | `/tmp/qa-G08-disk-cleaner/REPORT.md` | **PASS**（`QA_VERDICT: PASS`） | 206 passed；仅隔离 `/tmp` 自建目录真实删除；系统路径/非 `/tmp` 真实清理未执行（边界） |
| G09 Git | `/tmp/qa-G09-git/REPORT.md` | **PASS**（`QA_VERDICT: PASS`） | 207 passed；路径校验三态/图形视图/分支右键/提交双栏 diff 实机通过；控制台/右键写链路/高级弹窗/返回链 QA 限时未复测（研发覆盖）；首次引导未做、远端网络未真实验证 |
| G10 项目 | `/tmp/qa-G10-project/REPORT.md` | **PASS**（报告结论无阻断；QA 日志 `qa-G10-project-r1-a3.log` 含 `QA_VERDICT: PASS`） | 211 passed；任意色 `#12AB34` 落库回显、`/tmp` 真实仓库双栏分文件 diff 与 git 真值一致、返回链已补测 |
| G11 DevTools | `/tmp/qa-G11-devtools/REPORT.md` | **PASS**（`QA_VERDICT: PASS`） | 218 passed（devtools 17 项全过）；实机覆盖门户/哈希 9 算法真值/二维码生成保存 PNG+独立解码/边界文案；其余工具依赖真值单测与研发逐工具记录（QA 如实声明未逐界面点开） |
| G12 任务 | `/tmp/qa-G12-todo/REPORT.md` | **PASS**（第 1 轮 PASS + 第 2 轮增量复验；QA 日志 `qa-G12-todo-r2-a7.log` 含 `QA_VERDICT: PASS`） | desktop 217、core todo 15 全绿；批量多选/完成/删除/详情展开/导出菜单/键盘导航证据有效；评论协作无 core 表未伪造；拖拽排序未接 UI（如实） |
| G13 设置 · AI 技能 | `/tmp/qa-G13-settings-ai-skills/REPORT.md` | **PASS**（`QA_VERDICT: PASS`） | 219 passed；列表/新增/编辑 prefill/删除/恢复默认/启停独立命令/重启回显/空态恢复均实机+查库通过 |
| G14 数据库 | `/tmp/qa-G14-db-sync-tree/REPORT.md` | **PASS**（`QA_VERDICT: PASS`） | desktop 227、core DB 22 全绿；第 2 轮补测数据同步/`.nb3` 备份/非 SQLite 边界；结构同步改/删类型组合未全排列、Redis/ES 管理器仍承接边界 |
| G15 Nginx | `/tmp/qa-G15-nginx-tabs/REPORT.md` | **PASS**（报告结论无阻断；QA 日志 `qa-G15-nginx-tabs-r1-a5.log` 含 `QA_VERDICT: PASS`） | desktop 233、core nginx 121 全绿；12 子 tab 全部加载、预设/Server/Upstream（下拉策略）/模板/额外参数真实落库、生成配置含模板内容；7 个未逐页填表的子 tab QA 如实列为限时局限；重载 mock/ACME 边界 |

- **G16 收口自测（仅文档改动、不改业务代码）**：`cargo test -p desktop-gpui --offline` = **237 passed / 0 failed / 3 ignored**（默认 CST，日志 `/tmp/lite-G16-docs-final/cargo-test.log`）；`cargo build -p desktop-gpui --offline` 成功（debug 二进制 `target/debug/desktop-gpui`，size `1552635240`，mtime `2027-01-01 21:20:03 +0800`，sha256 `76ef149b869c5af230d465d65cc853595a0b762304301d0f4d12e11402feec59`，日志 `/tmp/lite-G16-docs-final/cargo-build.log`）。
- **安全指纹（G16 收口复核）**：生产库 `~/.supertool/supertool.db` 仍 `684032` 字节 / mtime `2026-12-27 23:59:17.877459742 +0800`；正式版 `dpkg -l super-tool` = `ii super-tool 7.111.11 amd64` 未动；`Cargo.toml` workspace version 与 `desktop-gpui/Cargo.toml` version 均 `7.111.11` 未改；HEAD 仍 `a8619535`，无 commit/push；未打包/安装 deb。
