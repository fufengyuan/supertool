# SuperTool Lite 功能布局差距矩阵（第五阶段对齐基准）

> 依据：逐页读取 `src/views/**`、`src/components/ui/PageHeader.vue`、`src/components/ui/Modal.vue` 等原版 Vue 源码后提炼的「布局骨架」，对照当前 `desktop-gpui/src/*.rs`。
> 截图路径均相对 `desktop-gpui/`；`screenshots/` 与 `dist/` 为本机产物，不入库。
> 标注约定：**同构**＝区块位置/控件形态一致；**近似**＝功能有但骨架不同（写明差在哪）；**缺口**＝原版有而 Lite 无或简化为内联控件。

## 1. 全局壳层与通用组件

| 区块 | 原版文件/组件 | 原版骨架 | Lite 现状 | 差距 / 近似点 | 原版截图 | Lite 截图 |
|---|---|---|---|---|---|---|
| 侧栏 | `src/layouts/MainLayout.vue` | 232px/68px 折叠；h-14 品牌区（zap 图标 + SuperTool / 运维工具箱 + « 折叠）；4 分组 13 项；28px 彩色 chip + 17px Tabler SVG + 13px 标签 + 激活小圆点；底部「更多 / 设置」「AI 助手」 | 232/68；品牌 + 4 组 13 项 + 内嵌 Tabler SVG + 底部按钮 | **近似**：底部是文字按钮而非原版双图标按钮；品牌图标内嵌 `IconBolt` 与原版 `zap` 形状略异 | `screenshots/align-orig-dashboard.png` | `screenshots/p4-todo-dark.png` |
| TabBar | `src/components/TabBar.vue` + `MainLayout.vue` | 顶部 40px 可关闭标签，图标+标题 | 40px `TabBar` + `×` | **近似**：缺标签图标 | `screenshots/align2a-tabbar-tabs.png` | `screenshots/p4-todo-dark.png` |
| 页头 | `src/components/ui/PageHeader.vue` | `flex justify-between`：左上 eyebrow(10px 大写) + title(22px bold) + subtitle(13px 50%)；右上 `#actions` 槽按钮组（主按钮在右） | 各页自行拼装 | **近似**：部分页缺 eyebrow/subtitle 或主按钮位置不统一 | `screenshots/align2b-orig-todo.png` | `screenshots/p4-todo-dark.png` |
| 弹窗 | `src/components/ui/Modal.vue` | 居中 `modal-box`，右上角 × 关闭，标题 `text-lg font-bold`，内容 `py-2`，底部 `modal-action` 右对齐按钮 | 各页内联展开表单或自绘 overlay | **缺口**：多数新增/编辑表单是内联展开而非居中弹窗，宽度与按钮位置不对齐 | `screenshots/align2b-orig-todo.png` | `screenshots/p4-todo-dark.png` |

## 2. 主页面布局骨架

### 2.1 综合看板 `/`（`src/views/dashboard/Dashboard.vue`）

| 区块 | 原版骨架 | Lite 现状 | 差距 / 近似点 |
|---|---|---|---|
| 顶部欢迎 | 左 `综合看板` + greeting；右日期+时间 | 左 `综合看板` + 按小时问候；右中文日期（如 `12月30日星期三`）+ 实时 `HH:MM`（每秒 timer 重绘） | 已按原版整改（§20，待 QA 独立核验） |
| 运行状态条 | 圆角卡片：`系统运行中` 绿点 + 分隔线 + `服务器 N 台` + `今日告警 N` + 右对齐 `最近刷新` + 刷新按钮 | `rounded-xl` 卡片：绿点 `系统运行中` + 分隔线 + `服务器 N 台` + `今日告警 N`（>0 红字）+ 右侧 `最近刷新 HH:MM:SS` + `刷新` 按钮（loading 态） | 已按原版整改（§20，待 QA 独立核验） |
| 4 张 KPI 卡 | `grid lg:grid-cols-4`：待办事项（进行中/已完成+进度条）、服务器（已配置/去检测）、项目（活跃+Top2）、告警（今日告警）；每张 8px 图标 chip + 28px 数字 + 底部辅助行 | 四张卡同构：待办事项（进行中/已完成 + 真实比例进度条）、服务器（已配置/去检测链接 + `N 台服务器`）、项目（活跃 + Top2 色点/名称/进度）、告警（今日告警 + `共 N 条告警记录`，>0 红框红铃）；32×32 圆角 8px 图标 chip + 28px 粗体数字 + 底部辅助行 | 已按原版整改（§20，待 QA 独立核验） |
| 快速操作 | 卡片：⚡ 标题 + 单行按钮组（添加待办 / CI/CD / 日志搜索 / 数据库 / 笔记） | 外层卡片 + 5 个按钮按原版文案/顺序与图标；`添加待办` 打开居中 Modal（输入框 + 标准优先级/项目下拉 + 取消/添加，空内容禁用）调用 core `add_todo` | 已按原版整改（§20，待 QA 独立核验） |
| 最近活动 | `grid lg:grid-cols-2`：左「最近待办」（色点 + 标题 + 截止日期 + 查看全部），右「最近部署」（色点 + 配置名 + 时间 + 查看全部） | 两栏同构：左未完成待办按优先级/创建时间前 10，色点 + 标题 + `今天/明天/N天后/已过期`，空态 Inbox + `暂无待办`；右真实 `deploy_logs JOIN cicd_configs`，色点（success/failed/else）+ 配置名（空回退 `未知配置`）+ `刚刚/N分钟前/N小时前/N天前/日期`，空态 rocket + `暂无部署记录`；两侧 `查看全部` 可跳转 | 已按原版整改（§20，待 QA 独立核验） |
| 万年历 | `PerpetualCalendar.vue` 置底 | 保留已验收通过的农历/节气/节假日 3×4 网格置底 | 保留（§6 已验收），未改 |

### 2.2 任务 `/todo`（`src/views/todo/TodoList.vue` + `TodoItem.vue`）

| 区块 | 原版骨架 | Lite 现状 | 差距 / 近似点 |
|---|---|---|---|
| 页头 | `PageHeader` 工作台/任务/今日待办与任务清单 | 同构 | 同构 |
| 快速输入 | 独立 `rounded-xl` 卡片：+ 图标 + 输入框；仅输入时出现优先级切换（圆点+文字）与项目下拉 | 卡片 + `+` + 输入框；仅当输入非空时右侧出现 `● 中/高/低` 循环优先级与项目下拉（标准 `Dropdown`，无项目/项目列表） | 已按原版交互整改（§18，待 QA 独立核验） |
| 工具栏 | 单行 `justify-between`：左搜索框(180–520px) + 状态下拉(全部/进行中/已完成) + 排序下拉(默认/按优先级/按截止日期/按创建时间)；右 `N 进行中` badge + `+ 更多` 描边按钮 | 单行 `justify-between`：左搜索框 + 标准状态下拉 + 标准排序下拉；右 `N 进行中` badge + `+ 更多` 描边按钮；已移除两行 chips | 已按原版整改（§18，待 QA 独立核验） |
| 今日进度 | `今日进度` + `完成/总数` + 8px 进度条 | 同构：`今日进度` + `completed/total` + 8px 主色进度条 | 同构 |
| 任务列表 | `ul space-y-0.5`，按项目分组头（色点+项目名+数量 badge），每行 `TodoItem.vue`：复选框、标题、标签、截止日期、优先级彩色徽标、子任务/编辑/删除图标按钮 | 按项目分组（项目顺序→未知→无项目），34px 分组头（色条+色点+项目名+数量 badge）+ 44px 紧凑行（复选框/标题/截止日期/彩色优先级徽标/#标签/项目徽标/右侧 ☰✎× 图标）；`todo-list.flex_1.min_h(0).overflow_y_scroll` + 行/组 `flex_shrink_0` | 已按原版骨架整改并修复旧布局断层/错分组（§18，待 QA 独立核验） |
| 新增/编辑弹窗 | `showAddModal` 居中 Modal：标题、多行表单字段、底部「取消/添加任务」 | 520px 居中 Modal（`modal_overlay`）：任务内容*、优先级下拉、截止日期、标签下拉（含自定义标签输入）、项目下拉、重复下拉、描述 textarea，底部右对齐「取消 / 添加任务」；编辑复用并回填，底部「取消 / 保存」 | 已按原版形态整改（§18，待 QA 独立核验） |

### 2.3 服务器 `/servers`（`src/views/server/ServerManager.vue` + `ServerItem.vue` + `ServerForm.vue`）

| 区块 | 原版骨架 | Lite 现状 | 差距 / 近似点 |
|---|---|---|---|
| 页头 | `PageHeader` 基础设施/服务器管理/副标题；右上 actions：`+ 添加服务器`(primary) / `刷新` / `管理分组` / 分隔线 / `列表视图`(卡片⇄列表切换) | 同构：右上按序 `+ 添加服务器` / `刷新` / `管理分组` / 竖向分隔线 / `列表视图`⇄`卡片视图`；左侧 eyebrow/title/subtitle 对齐 | 已按原版整改（§20，待 QA 独立核验） |
| 筛选工具栏 | 环境（顶层分组）分段 + 右侧全宽搜索框 | 同构：左侧 `全部 N` + 根分组 `色点 名称 含子分组计数` 分段；右侧搜索框占满剩余宽度；下方/右侧状态行显示服务器与分组数 | 已按原版整改（§20，待 QA 独立核验） |
| 主体 | 默认卡片网格 `ServerItem.vue`：顶部状态色条、名称+在线状态徽标、主机:端口、用户名、标签、图标按钮行（终端 / SFTP / 编辑 / 删除）；可切换紧凑列表视图 | 同构：按环境/业务分组小标题（色点+名称+计数+所属环境+在线数）平铺卡片；卡片含顶部状态色条、名称+审核锁、状态徽标、主机:端口/用户名（图标）、标签、图标操作行（终端/SFTP/分隔线/编辑/删除）；列表视图为表格（名称/主机/用户/分组完整路径/状态/操作）；空态含 `+ 添加第一个服务器` | 已按原版整改（§20，待 QA 独立核验）；已知近似：卡片固定 224px 宽而非 `minmax(200px,1fr)` 自适应 |
| 新增/编辑弹窗 | `ServerForm.vue` 居中 640px modal：标题栏 `添加服务器/编辑服务器` + ×；两列 `名称 / 端口`，整行 `主机地址`、`用户名`；「认证方式」分组框（密码/SSH密钥 join 切换 + 路径或密码带眼睛按钮）；「分组」树下拉；「标签（逗号分隔）」；「描述」textarea；「安全管控」分组框（执行审核 toggle）；底部右对齐 `测试连接 / 取消 / 保存` + 结果条 | 同构：全窗口 50% 遮罩 + 居中 640px Modal（LiteShell 根层渲染）；字段顺序与分组框一致，`ToggleGroup` 分段切换、密码输入 `masked`+眼睛、标准 `Dropdown` 分组树选项（缩进 `└`，非 chips）、`Textarea` 描述、`Switch` 执行审核、底部右对齐 `测试连接/取消/保存` + 结果条 | 已按原版整改（§20，待 QA 独立核验）；已知近似：分组树 `Select` 弹层以缩进名称表达层级，未自绘每项色点；弹窗主体内部滚动（头/脚固定） |

### 2.4 数据库 `/database`（`src/views/db/DBManager.vue` + `ConnectionTree.vue` + `SqlEditor.vue` + `DataGrid.vue` + `ConnectionForm.vue`）

| 区块 | 原版骨架 | Lite 现状 | 差距 / 近似点 |
|---|---|---|---|
| 顶部工具条 | Navicat 风格图标在上文字在下的 `ng-toolbar`（查询/结构同步/数据同步/备份；Redis/ES 按类型切换） | 已整改（§19）：`db-ng-toolbar` 图标在上文字在下，按连接类型切换动作，右侧连接状态点/名称/类型 | 已整改；G14 已补齐表结构独立 Tab/结构同步/数据同步/DB `.nb3` 备份（真实 SQLite 落库/校验/回放），Redis/ES 管理器仍只做承接边界（见 §19） |
| 主体分栏 | **左侧连接/库表树**（`ConnectionTree.vue`，约 288px）+ **右侧工作区**：上方多标签 SQL 编辑器（`SqlEditor.vue`），下方数据网格（`DataGrid.vue`）+ 底部分页条 | 已整改（§19）：`db-main-split` 左树默认 288px（分隔条拖拽 220–500px，指针锚点反算无残留），右侧 Navicat 风格页签 + SQL 编辑器 + DataGrid + 底部固定分页；页面根 overflow_hidden 不再纵向堆叠 | 已整改；左树/DataGrid 简化项见 §19 近似项 |
| 表区操作 | 左树选中表后右侧标签页展示数据/结构/索引；筛选栏 `FilterBar.vue`；批量操作/导入导出 | 表 chips 行「结构/查询」按钮 + 结构面板 | **近似** |
| SQL 编辑器 | 多标签页 + 执行/格式化/收藏/历史；默认只读与解锁 | 多标签页 + 格式化/执行选中 SQL/执行查询 + 写解锁 + 历史/收藏 | **同构（骨架）**：缺编辑器工具条图标形态与左树联动 |
| 结果区 | `DataGrid.vue` 表头排序/列筛选/底部固定分页条 | `DataTable` + 分页条 | **近似**：列头交互简化 |
| 新增连接弹窗 | `ConnectionForm.vue` 居中 520px modal：两列 `连接名称* / 数据库类型*`；SQLite 显示单列 `数据库文件路径 + 选择`；其他类型显示两列 `主机/端口`、`用户名/密码(眼睛)`、`数据库名`、`SQL 执行审核`；底部右对齐 `测试连接 / 取消 / 保存` + 结果条 | 已整改（§19）：`modal_overlay` + 520px `db-conn-form`，名称/类型下拉两列；类型切换 SQLite/其它字段；主机/端口、用户名/密码眼睛、数据库名、SQL 执行审核 + 测试连接/取消/保存 + 成功/失败结果条；编辑复用回填，删除居中确认 | 已整改；弹窗在内容区居中（见 §19 近似项） |

### 2.5 SSH 终端 / SFTP（`src/views/server/TerminalPanel.vue` + `SftpPanel.vue`）

| 区块 | 原版骨架 | Lite 现状 | 差距 / 近似点 |
|---|---|---|---|
| 终端 | 顶部终端标签栏（可新建/关闭/重命名）+ 终端主体 + 底部状态；搜索/片段侧栏 | `TerminalView` 含 PTY、搜索、片段、SFTP 侧栏 | **近似**：分栏比例与顶部工具条按 Lite 简化 |
| SFTP | 左本地文件树 + 右远程文件列表 + 上传/下载/新建目录工具栏 | `sftp_helper.rs` + 侧栏 | **近似** |

### 2.6 CI/CD `/cicd`（历史 0.11.1 骨架；**已由第 9–12 节的 0.11.3–0.11.6 整改覆盖**，以下旧表仅作原始差距留档）

| 区块 | 原版文件/组件 | 原版骨架 | 0.11.1 Lite 实现 | 销项 |
|---|---|---|---|---|
| 顶部 Tab | `CiCdConfig.vue` | 通栏左对齐 `tabs tabs-bordered`，带 rocket/settings 图标「一键部署」「部署配置」，无旁边刷新按钮 | `cicd-top-tabs` 通栏左对齐两 Tab + 图标，标题跟随 Tab 切换 | 已销项 |
| 部署配置页左树 | `CiCdConfig.vue` | 300px（可收起 52px）：标题+收起、`新建配置`/`新建分组` 等宽、搜索「搜索配置...」、分组折叠树（chevron/计数/分支 badge/缩进配置项/悬停操作）、空态+「创建第一个」 | `cicd-config-sidebar` 300px/52px 折叠、等宽两按钮、搜索、分组折叠树、空态 | 已销项 |
| 部署配置页右侧 | `CiCdConfig.vue` | 未选中态「选择或创建部署配置」+ 大号「＋ 新建部署配置」引导卡；选中态右侧主区域渲染 4 步向导且左树保留 | 未选中引导卡 + `render_wizard` 内嵌右工作区（非居中小弹窗） | 已销项 |
| 新建/重命名分组弹窗 | `CiCdConfig.vue::addGroup` | 单行名称输入 + 确定/取消 | `cicd-group-modal` 居中弹窗，分组持久化 `settings.lite_cicd_groups`，重命名同步改写隔离库配置 | 已销项 |
| 向导步骤条 | `CicdConfigWizard.vue` | 1/2/3/4 圆圈（已完成 ✓），支持点击已完成步骤回跳 | 同构步骤条 + 回跳 | 已销项 |
| Step 1 项目与分支 | `CicdConfigWizard.vue` | Git 仓库真实下拉（空态去添加）、配置名称（非硬门槛，自动生成）、部署分支+刷新分支、本地代码路径+选择目录/重新定位扫描 | 真实 `core.get_all_git_repos()` + 分支列表 + `core::commands_cicd::scan_project_impl` 扫描；名称可留空自动生成；移除 `demo-repo` 写死 | 已销项 |
| Step 2 构建配置 | `DeployModeSelector.vue` + `CicdConfigWizard.vue` | 单体/多模块模式、Jar/Lib 分离与过滤规则、多模块勾选树+可展开构建目录/产物路径、单体 parentBuildPath/outputPath | 单体/多模块切换、Jar/Lib 开关+过滤规则、模块树勾选/展开、单体两目录输入 | 已销项（模块行细项编辑为复用配置级输入框的近似，见第 8 节） |
| Step 3 部署目标 | `CicdConfigWizard.vue` | 部署路径、目标服务器多选、可折叠高级设置（多环境列表/环境变量 KEY=VALUE、健康检查、增量上传、自动回滚） | 真实 `core.get_all_servers()` 多选、高级设置展开/多环境增删、健康检查/增量上传/自动回滚 | 已销项 |
| Step 4 确认创建 | `CicdConfigWizard.vue` | 汇总信息 + 上一步/下一步/创建配置 + stepValid 禁用 + 切仓库确认弹窗 | 同构汇总/按钮/切仓库确认弹窗 | 已销项 |
| 完整字段持久化 | `core/src/db/cicd.rs::CicdConfig` | 全部字段落库不丢 | 新增 core `save_cicd_config_exact`（向后兼容，不做条件清理）；隔离库集成测试断言 10+ 字段与填写值一致 | 已销项（修掉 4 参 `add_cicd_config` 假保存丢字段） |
| 一键部署页 | `DeployPanel.vue` | 340px 左分组折叠树 + 预检/部署按钮；右侧配置详情/日志流/流水线历史 | `cicd-deploy-main` 340px 左树 + 右侧详情/预检结果/历史列表与 `▸/▾` 折叠 | 已销项 |

### 2.7 设置 `/settings`（`src/views/settings/SettingsView.vue`）

| 区块 | 原版骨架 | Lite 现状 | 差距 / 近似点 |
|---|---|---|---|
| 页头 | `PageHeader` 偏好/设置/描述 | 同构：`settings-header` eyebrow 偏好 / title 设置 / subtitle 配置应用偏好 | 已按原版整改（§21，待 QA 独立核验） |
| 页内 Tabs | `tabs tabs-bordered mb-6`：通用 / 通知 / 快捷键 / AI 模型 / 数据与维护(桌面) / 远程访问 / 账号管理(桌面) / 关于；每项图标+文字，激活态主色下划线 | `settings-tabs`：7 个 tab（通用/通知/快捷键/AI 模型/数据与维护/远程访问/关于）各带内嵌图标、激活态主色下划线，支持 P4 demo 钩子直达 | 已按派单 7 Tab 对齐（§21，待 QA 独立核验）；原版桌面账号管理 Tab 因 Lite 无登录账号体系未纳入（如实说明） |
| 通用 Tab | 卡片「主题」：色板（3 色块 + 名称 + ✓）实时切换；卡片「语言」：下拉 | `settings-theme-grid` 10 套原版色板卡片（supertool/cyber/obsidian/ocean/aurora/daylight/sand/mist/cupcake/sunset，3 色块+名称+选中✓，点击实时应用并持久化）；`settings-language-select` 标准下拉（中文/English 持久化）；保留原终端字号行 | 已按原版整改（§21）；注：原版源码 `themeOptions` 实际 10 套（注释「7 套」为旧注释），Lite 对齐 10 套 |
| 数据与维护 Tab | 数据备份 + 加密密钥卡 + 磁盘清理 + 审计 | 同页卡片：数据备份（导出/导入 Modal/自动备份配置）、加密密钥、磁盘清理（扫描/清理确认）、操作审计（刷新/导出 CSV）+ 保留原有隔离目录与生产库快照导入 | 已按原版归入 Tab（§21）；独立菜单页保留 |
| 关于 Tab | 应用版本/数据目录 + 技术栈 badge 行 | `settings-about` 应用版本/数据目录 + `settings-tech-badges` 技术栈 badge 行 | 已补齐（§21，待 QA 独立核验） |

### 2.8 其余页面（次高频）

| 页面 | 原版文件 | 原版骨架要点 | Lite 骨架差距 |
|---|---|---|---|
| Git 仓库 | `src/views/git/GitRepoList.vue` + `GitManager.vue` | 仓库列表（PageHeader、扫描本地目录面板、搜索、仓库卡片、新增/编辑/删除确认居中 Modal）+ 管理页 28px 顶栏 / 320px 变更树（分组折叠 + 全选 + 提交区）/ 220px 分支树 / 右 flex 日志表 + 280px 提交详情或文件 Diff（文件折叠树、增删行红绿配色与行号） | 已按原版骨架对齐：新增/编辑/删除、扫描、本地分支/提交/标签/推送/拉取/强制推送/变基/修改/比较/历史/Blame 等均为真实 core 写操作；G09 已补齐：添加仓库实时路径校验状态条（checking/✓/✗ 三态，本地化错误）、Graph/Console 视图、分支/文件/日志右键菜单与写操作确认弹窗、提交详情高级弹窗（历史/比较/Blame）与双栏分文件树 Diff、根级下拉/菜单遮挡修复；仍保留：首次进入功能引导弹窗未复刻、远端 push/pull 未做真实网络验证；1280px 宽下同时打开 280px 详情时日志表列被压缩截断（原版在该宽度下亦受 min-width 约束） |
| 日志聚合 | `src/views/logs/LogAggregator.vue` + `server/GroupedServerSelector.vue` | 220px 左「查询预设」分组树 + 顶部模式分段（预设列表/流式查询/日志搜索）+ 居中 680px 预设 Modal + 流式/搜索工具栏与结果列表 | 已按原版骨架整改（§17）；G07 已补齐：离线查看（实时/历史下载到隔离 HOME 缓存、多节点查看器、搜索/跳行/复制全部）、虚拟滚动（流式与查看器仅渲染可见行）、`parse_grep_output` 上下文/时间戳误判修复；仍保留：全屏为隐侧栏铺满内容区（未接 OS 窗口全屏）、行图标常驻显示 |
| 操作审计 | `src/views/audit/AuditView.vue` | 筛选行 + 表格 + 详情展开 + 分页 | 已按原版骨架（§24 审计）；G06 修日期区间闭区间筛选、底部状态栏/导出反馈裁切、浅色对比度、导出毫秒文件名/脱敏/筛选计数（独立验收报告待补） |
| 笔记 | `src/views/notes/NoteManager.vue` | 左 288px 笔记分组/列表 + 右 Markdown 编辑/预览双栏 | 已按原版骨架整改（§22，待 QA 独立核验）；已知近似：富文本为渲染预览（点击切源码编辑）、分组移动用标准 Select 下拉、删除确认遮罩限内容区 |

## 3. 二级视图 / 表单 / 弹窗 / 抽屉清单（点击功能按钮触发）

| 模块 | 触发按钮 | 原版组件与形态 | 原版表单骨架（字段顺序/列数/控件/底部按钮） | Lite 现状 | 差距 |
|---|---|---|---|---|---|
| 任务 | `+ 更多` | `TodoList.vue` `showAddModal` + `Modal.vue` 居中弹窗 | 标题「添加任务」；标题*、优先级下拉、截止日期、标签、项目、重复、描述 textarea；底部右对齐「取消 / 添加任务」 | 居中 `todo-form-overlay` + `todo-task-modal`，字段与底部按钮齐全（编辑复用同一 Modal） | 已整改（§18） |
| 任务 | 行编辑 / 删除 | `TodoItem.vue` 行内编辑 + 删除确认弹窗（本轮按派单改为居中 Modal） | 编辑 Modal：任务内容/优先级/截止日期/标签/项目/描述；删除确认居中 Modal | `todo-form-overlay` 编辑弹窗 + `todo-delete-overlay` 删除确认弹窗 | 已整改（§18） |
| 服务器 | `+ 添加服务器` / 行内编辑 | `ServerForm.vue` 居中 640px modal（z-1000，遮罩 black/50） | 标题栏(px-6 py-5, 标题+×)；两列「名称* / 端口」，整行「主机地址」「用户名」；分组框「认证方式」(密码/SSH密钥 join 切换 + Key 路径* 或密码眼睛)；「分组」树下拉；「标签」；「描述」；分组框「安全管控」(执行审核 toggle)；底部右对齐「测试连接 / 取消 / 保存」+ 测试结果 | 全窗口居中 640px Modal：两列名称/端口、主机/用户名、认证方式分组框（密码/SSH密钥分段 + 密码眼睛/Key 路径）、分组树下拉、标签、描述 textarea、安全管控分组框（执行审核 Switch）、底部测试连接/取消/保存 + 结果条；编辑回填且留空密码保留旧值 | 已按原版整改（§20，待 QA 独立核验）；已知近似见 §20 |
| 服务器 | `管理分组` | `ServerManager.vue` `showGroupManager` 弹窗 + `ServerGroupNode.vue` 树 | 分组树节点（缩进+颜色点+计数+新建子分组/重命名/删除/移入服务器） | 内联 `group-manage-modal` 卡片 + 树行 + 上级选择 | **近似**：形态与按钮编排不同 |
| 数据库 | `+ 新增连接` / 编辑 | `ConnectionForm.vue` 居中 520px modal（z-50，遮罩 black/40） | 标题栏(p-5，sticky，标题+×)；两列「连接名称* / 数据库类型*」；SQLite 单列「路径 + 选择」；其他两列「主机/端口」「用户名/密码(眼睛)」「数据库名」「SQL 执行审核」；底部右对齐「测试连接 / 取消 / 保存」+ 结果条 | `modal_overlay` + 520px `db-conn-form`：类型标准下拉（MySQL/PostgreSQL/Redis/SQLite/Elasticsearch）、SQLite 单列路径+选择、其他图形两列字段+密码眼睛+数据库名/索引+SQL 执行审核、测试连接/取消/保存+结果条；编辑回填，删除居中确认 | 已整改（§19） |
| 数据库 | 写操作解锁 | Lite 自有安全弹窗（原版无对应只读模式） | — | `db-unlock-dialog` 风险文案 + 「保持只读 / 临时解锁」 | **新增安全特性**，截图 `screenshots/p4-db-unlock.png` |
| CI/CD | `新建配置` / 编辑配置 | `CicdConfigWizard.vue` 分步全屏向导 | 步骤条 + 仓库选择 + `scanProject` 扫描 + 模块树 + 单体/多模块 + 高级设置（多环境/部署保障/工具路径）+ 底部按钮 | 简化内联表单 | **缺口**：分步向导未实现（前序明确承接） |
| CI/CD | 新建分组 | `CiCdConfig.vue` `addGroup()` 输入框弹窗 | 单行名称输入 + 确认/取消 | Lite 内联分组管理 | **近似** |
| 备份 | 导出/导入/恢复 | `DataBackup.vue` `Modal` 确认弹窗 | 模式单选 + 路径/文件选择 + 风险提示 + 右对齐按钮 | `backup_view` 居中 Modal（模式 Radio 单选 + 路径/文件选择 + 风险提示 + 右对齐按钮），导出/导入/恢复真实作用于隔离数据目录与 `/tmp` | 已整改（§25） |
| Nginx | 站点编辑 / 12 子 tab | `NginxManager.vue` 预设选择 + 12 子页（Server/Upstream/HTTP/Stream/Cert/模板/基本设置/额外参数/黑白名单/密码文件/静态站点/日志）+ 多行等宽编辑 + `nginx -t` 预检 + 重载确认 | G15：12 子 tab 与通用表单 CRUD（真实落库）、隔离目录 Www 选择器、本地隔离日志 tail、生成配置/预检/编辑器保留 | G15 已补齐 12 子 tab；边界：重载仅 mock/dry-run、ACME/上传下载/SSH 仅边界提示 | **已补齐（边界保留）** |
| 磁盘清理 | 强确认删除 | `DiskCleaner.vue` 确认弹窗 | 文件清单 + 风险提示 + 确认/取消 | `disk-confirm` 卡片 + 全量清单 + 非 `/tmp` 二次确认 | **近似（安全增强）** |

## 4. 本阶段优先重排顺序（按用户价值与差距大小）

1. **数据库 `/database`**：全宽平铺 → 左连接/表树 + 右 SQL 编辑器/结果双栏 + 顶部 Navicat 图标工具条；新增连接改为居中 520px 两列栅格弹窗。
2. **设置 `/settings`**：补 `PageHeader` 与 `tabs-bordered` 页内 Tab（通用/AI/数据与维护/关于）；主题色板选择器。
3. **服务器 `/servers`**：补齐页头 actions 顺序与「列表视图/卡片视图」切换；新增/编辑服务器改为居中 640px 两列栅格 modal（认证方式分组框、分组树下拉、安全管控、底部测试连接/取消/保存）。
4. **综合看板 `/`**：补运行状态条，KPI 卡改为原版四项与图标 chip/进度条，快速操作/最近活动按原版骨架。（F07 已按 §20 整改，待 QA 独立核验）
5. **任务 `/todo`**：已在 §18 完成项目分组紧凑列表、单行工具栏与居中新增/编辑/删除 Modal；待 QA 独立核验。
6. **CI/CD `/cicd`**：补顶部「一键部署 / 部署配置」两 Tab 与 300px 左配置树。

> 截图与对照验收由协调者独立复跑 `run-side-by-side.sh` 并逐图核对；本矩阵中「近似」须写清差异，不以「基本完成」带过。

## 5. 第五阶段（0.10.0）整改回填与仍需协调者复核项

- 已按第 1–3 节及协调者验收单完成：全局侧栏/框架、综合看板、任务主页与添加/编辑弹窗、数据库左树右工作区与连接弹窗、服务器页头/卡片/列表视图与 625px 弹窗、开发工具宫格门户、CI/CD 孤立标签与展开按钮、设置页内 Tabs。
- 仍为「近似」并需复核：
  - 万年历：当前仅公历 + 周末红色，未引入农历/节气/节假日底色（避免伪造不完整农历数据）。
  - 服务器表单安全管控分区与标签输入：当前模态弹窗含认证方式/分组/标签/描述/测试连接/取消/保存，但未加「执行审核」toggle 分区；下次迭代补齐。
  - 数据库左树拖拽分隔条已补齐（§19：220–500px，默认 288px，指针锚点反算修复残留/抖动）。
  - CI/CD 分步配置向导（`CicdConfigWizard.vue`）仍由原版承接。
  - 其余原生页（Git/笔记/记账/MFA/项目/VPN/备份/告警/周报）的二级表单尚未逐页照抄，待协调者验收后按清单继续整改（日志聚合已在 §17 完成整改）。

## 6. 0.11.0 补齐项（原「已知近似/未做」逐条销项）

| 项 | 原版依据 | 0.11.0 实现与实证 |
|---|---|---|
| 万年历农历/节气/节假日 | `src/views/dashboard/components/PerpetualCalendar.vue`（`lunar-javascript`） | 新增 `src/lunar.rs` + `assets/lunar_data.bin`（由 `scripts/gen_lunar_data.mjs` 从项目已有 `lunar-javascript` 离线导出 1970–2050 逐日 4 字节），每格显示农历/节气/节日小字，节假日与初一底色高亮；单测校验 2026-12-29=冬月廿一、2026-01-01=元旦、2026-04-05=清明 |
| 服务器弹窗「执行审核」 | `src/views/server/ServerForm.vue` 安全管控分区 | 625px 弹窗新增警告色「安全管控」分区与「执行审核」复选框，表单字段 `requiresApproval` 通到 `ServerForm::to_params()` 与 core `add_server/update_server` |
| 数据库左树可拖拽分隔条 | `src/views/db/DBManager.vue` 可拖拽左树 | `db_view.rs` 新增 4px 拖拽分隔条（`on_drag`/`on_drag_move`），宽度 220–500px 可调，默认 288px；纯逻辑 `clamp_tree_width` 单测 |
| CI/CD 分步配置向导 | `src/views/cicd/CicdConfigWizard.vue` 4 步 | 新增 `src/cicd_wizard.rs` + `cicd_view.rs` 原生 4 步向导（项目与分支/构建配置/部署目标/确认创建），步骤条/字段栅格/上一步下一步创建配置，提交调用 core `add_cicd_config` 写隔离库且**不触发真实部署**；4 步校验单测 |
| 二级表单/弹窗对齐 | `Modal.vue` / `ServerForm.vue` / `ConnectionForm.vue` 等 | 记账、告警、备份、Git、MFA、项目的新增/编辑表单统一改为居中模态弹窗（遮罩 + 字段标签在上 + 右对齐底部按钮），与 Todo/Server/DB 弹窗一致；删除确认同样居中 |

## 7. 仍由原版承接（非「偷懒」，属硬边界）

- （CI/CD 的 Git 扫描、多模块、多环境与健康检查已在 0.11.3–0.11.6 原生补齐，不再列承接；此处仅保留其他模块边界。）
- 局域网音视频通话/远控、图片图形处理栈、账号体系等前序明确边界。

## 8. CI/CD 0.11.2 三项近似清零与 Fluent 2 / IBM Carbon 控件校验

| 项 | 0.11.1 状态 | 0.11.2 处理与代码证据 |
|---|---|---|
| 多模块行展开复用配置级构建命令框 | 近似 | `cicd_view.rs::ModuleInputs` 为每行提供 5 个独立 `InputState`（构建目录/产物路径/构建命令/产物类型/lib 过滤规则），`collect_wizard` 逐行同步进 `WizardState.modules` 并随 `modules` 数组提交 core |
| 切换 Git 仓库确认后需手动重扫 | 近似 | 确认弹窗「确认切换」回调改调 `v.scan_wizard_project(cx)` 自动重扫新仓库 |
| 「选择目录」不弹系统目录选择框 | 近似 | `gpui_platform_linux-0.3.0/src/linux/platform.rs:818-837` 原生支持 `PathPromptOptions { directories: true }`（"Open Folder"）；`cicd-wiz-pick-dir` 改为 `prompt_for_paths(directories: true, files: false)` 并在选中后自动写入 `local_path` + `scan_wizard_project` |
| 自造 chips 替下拉框 | 违反新尺子 | 新增 `dropdown.rs` 基于 gpui-component `Select` 的标准下拉控件，替换 Git 仓库、部署分支、构建方式、构建工具、部署历史状态筛选 5 处 chips；目标服务器改 IBM Carbon 勾选列表（对齐原版 `GroupedServerSelector` 多选语义） |
| 7 个 Demo 钩子在干净进程落位 | 需实证 | `shell.rs::new` 将 `SUPERTOOL_LITE_P4_DEMO` 整块包进 `cx.defer_in(window, ...)`，窗口就绪后再执行状态直达；`p7-cicd-*.png` 7 张实机截图逐状态核对 |

> 组件级校验：工具栏主按钮（新建配置/新建分组/下一步）与图标按钮（收起/展开/新增子分组）分层；下拉统一 `Select`；高密度表格/列表采用勾选与紧凑行（IBM Carbon）；无内联横条替居中弹窗、无右上角自造演示按钮。

## 9. CI/CD 0.11.3：验收员 REJECT 8 项阻断逐条销项

> 0.11.2 独立验收 REJECT 后返工；本节覆盖第 2.6/7/8 节中过时的「原版承接/近似」表述，以 0.11.3 实机与查库结果为准。

| # | REJECT 阻断 | 0.11.3 修复与代码证据 |
|---|---|---|
| 1 | 进入 CI/CD 与 P4 钩子不加载数据 | `CiCdView::new` 调 `reload()+load_groups()`；`shell.rs::open_nav` 命中 `NavId::CiCd` 调 `ensure_loaded()`；7 个 P4 钩子均先 `ensure_loaded()`。实机 `/tmp/p7-check` 显示 5 配置/3 分组/3 流水线 |
| 2 | 假保存：`deploy_modules` 0 行 | `core/src/logic/mod.rs::save_cicd_config_exact` 扩展为同时 upsert `cicd_configs` 并 `DELETE+INSERT deploy_modules`；`cicd_wizard.rs::to_full_payload` 输出 `moduleName/modulePath/buildPath/outputPath/buildCommand/buildTool/artifactType/artifactName/libFilterRules/deployPath/enabled`。`crud_tests.rs::cicd_full_save_tests` 断言重读 `deploy_modules` 非空且 5+ 字段一致 |
| 3 | `git_repo_id` 落下拉显示串 | `sync_dropdowns` 的 `on_select_confirm` 按选项索引取 `repos[i-1].id`；`to_full_payload` 写 `gitRepoId: self.git_repo_id`；单测断言 `p["gitRepoId"] == "repo-mall"` |
| 4 | 选仓库不回填/不扫描/分支假刷新/切仓库无确认 | `wizard_select_repo`→`apply_repo_change`：回填 `name`/`localPath`、调 `git_basic::git_branches_for_path` 真实读分支（刷新分支走同一函数，不再追加 `feature/new`）、调 `scan_project_impl` 扫描；编辑态换仓库置 `confirm_switch_repo`，确认后 `apply_repo_change` 自动重扫 |
| 5 | `servers` 落字符串数组 | `WizardState::server_refs` 输出 `[{serverId,label,deployDir}]`，与 core `Vec<ServerRef>` 契约一致；集成测试断言 `servers` 含 `"serverId":"s1"` |
| 6 | `buildMode` 非法、`parentBuildMode` 无控件 | `buildMode` 仅 `local`/`git_clone`（Step1 双卡片）；Step2 补 `DeployModeSelector` 单选卡片控制 `parentBuildMode`（单体=true/多模块=false）；无重复 key；补 6 张构建工具卡片与 Maven settings/profile/JAVA_HOME 字段 |
| 7 | 程序化预填失效/编辑串值/扫描路径不显示 | 根因：`self.window` 在 `open_window` 首帧前未注册，且 render 内 `h.update` 重入 panic。改为 `set_in(&mut Window)` 直接在事件/延迟钩子用真实 `window` 写 `InputState`；异步回调用 `set_in_async`（`cached_window`，render 刷新）；编辑 `open_wizard` 先清空全部输入框再从隔离库全量回填 config+modules+servers+environments；实机截图 `p8-cicd-wizard-1.png` 显示名称/本地目录/扫描结果均正确回填 |
| 8 | 控件/结构错位、英文枚举、研发内部提示 | Step1 中文下拉+构建方式双卡片；Step2 标准下拉替产物类型/模块构建工具手敲英文；Step3 服务器分组勾选+已选 N 台+部署路径；Step4 摘要信息表+高级设置（多环境、健康检查 URL/超时/重试、增量上传、部署需审核）并删除「隔离库 cicd_configs」等内部文案；新建分组弹窗 360px、层级提示、空值禁用确定、遮罩 60% |

- 7 个 Demo 钩子均从隔离库真实数据起步（无硬编码假 repo/服务器/模块）：`cicd-deploy`、`cicd-config-tree`、`cicd-group-modal`、`cicd-wizard-1`～`4`；`p9-cicd-*.png` 为 0.11.3 实机截图。
- `cargo test -p desktop-gpui --offline` 117 passed / 0 failed / 3 ignored。

## 10. CI/CD 0.11.4：第 2 轮 REJECT 逐项销项

| # | 第 2 轮 REJECT | 0.11.4 修复与代码证据 |
|---|---|---|
| 1 | 编辑回填读不出 servers，保存清空 | `cicd_view.rs::open_wizard` 将 `servers` TEXT 列 `serde_json::from_str` 解析为对象数组再取 `serverId`（同时兼容字符串数组）；单测/实机编辑回填 `已选 N 台` |
| 2 | 模块字段不完整、路径语义错 | `ModuleDraft` 补 `module_path`（扫描模块真实路径）与 `remote_subdir`（相对全局部署路径）；`cicd_wizard.rs::to_full_payload` 写 `modulePath`、`deployPath=remote_subdir`；`ModuleInputs` 增每行独立 `artifact`/`tool` 下拉（`mod_artifacts`/`mod_tools` + `on_select_confirm` 按行写回），不再共享单一实体；`collect_wizard` 同步每行下拉值 |
| 3 | 编辑切仓库派生状态不更新 | `apply_repo_change` 与 `apply_repo_change_async` 清空旧模块、重置 deploy_mode、回填名称/本地路径并真实扫描；`set_in_async` 改为收集 `pending_inputs` 由 `render` 通过 `cx.defer_in(window, ...)` 直接写真实 `&mut Window`（无实体重入、无 window not found）；取消切仓库下拉回退原 repo |
| 4 | 分组下拉选项不全/选了不落库 | `sync_dropdowns` 选项取 settings 分组 ∪ 现有配置 `groupName`；`collect_wizard` 从 `d_group.selected(cx)` 取分组（不再被隐藏 `w_group` 覆盖）；保存分组后触发 `needs_dropdown_sync` |
| 5 | Step3 允许 0 服务器保存 | `WizardState::step_valid` Step3 同时校验 `deploy_path` 与 `server_ids` 非空；「下一步」按钮在校验失败时置灰 |
| 6 | 缺 Gradle / 多出自定义 / Maven Home 绑错 / 缺重启脚本与 npm 字段 | `BUILD_TOOLS` 改 `maven/npm/pnpm/yarn/gradle/cargo`；新增 `w_maven_home`、`w_npm_script`、`w_node_home` 独立输入并落 `mavenHome/npmScript/nodeHome`；Step2 渲染 `w_restart` 落 `restartScript`；模块行按工具显示条件字段 |
| 7 | Step4 摘要/高级设置字段偏差 | `healthCheckRetries` 默认 2 并新增输入框；多环境 `EnvDraft` 随配置写入 servers/deployPath/envVars |
| 8 | 部署历史未按选中配置过滤 | `render` 对 `visible` 按 `selected_config` 过滤，`render_deploy_right` 接收过滤后列表 |
| 9 | 配置树无层级/空分组 | `cicd_state.rs::group_configs` 按 `/` 展开祖先分组节点 + 子计数 + 空分组「暂无配置」 |
| 10 | 服务器分组显示 group id / 禁用态悬停变蓝 | 加载 `server_groups` 名称映射显示中文分组名；空输入「确定」改 secondary 灰态 |

## 11. CI/CD 0.11.5：全窗口居中分组弹窗与卡片文案收口

| 项 | 0.11.3/0.11.4 验收偏差 | 0.11.5 修复与证据 |
|---|---|---|
| 分组弹窗居中与全屏遮罩 | 弹窗中心 x=755（内容区中心），遮罩仅盖内容区、侧栏未压暗；实测 360×141 | 弹窗改由 `LiteShell::render` 根层渲染（`CiCdView::render_group_modal` + `has_group_modal`），遮罩 `.absolute().top_0().left_0().size_full()` 覆盖侧栏+内容，`min_h(206.)`，空输入「确定」灰态；实机 `screenshots/p11-cicd-group-modal.png` 中心 x=640、侧栏压暗 |
| 构建工具卡片英文 key | 卡片下方暴露 `maven/npm/...` 英文键 | 移除英文 key 行，仅保留中文工具名 |
| 0.11.4 已修核心项复核 | 模块每行独立下拉/servers TEXT 解析/切仓清空派生状态/Maven Home 独立/Gradle/nodeHome/restartScript/healthCheckRetries/部署历史过滤/树层级/中文服务器分组名 | 见第 10 节；0.11.5 保持全部修复，`cargo test -p desktop-gpui --offline` **118 passed / 0 failed / 3 ignored** |

## 12. CI/CD 0.11.6：第 2 轮 REJECT 逐项销项

| # | 第 2 轮 REJECT | 0.11.6 修复与证据 |
|---|---|---|
| 1 | 编辑模块下拉回显错误（显示自动/继承全局，库内为 jar-plus-lib/maven） | 新增 `CiCdView::sync_module_selects` 在编辑全量回填与扫描后按 `wizard.modules[i]` 重建每行独立 `mod_artifacts[i]`/`mod_tools[i]` 下拉选中项并重接 `on_select_confirm` |
| 2 | 新建配置自动选中首个仓库并立即扫描 | `apply_default_repo` 改为空操作；新建向导初始保持「请选择 Git 仓库」空态等待用户选择，实机 `screenshots/p12-cicd-wizard-1-empty.png` |
| 3 | 切仓库确认框在内容区居中、遮罩不压暗侧栏、文案缺 A→B 与 N 个模块 | `render_switch_repo_modal` 上移至 `LiteShell` 根层全窗口居中 + 60% 全屏遮罩，文案「由 A 切换到 B，N 个部署模块将被替换并重新扫描」 |
| 4 | Step4 摘要缺构建目录/工作区目录、取消/上一步位置 | 摘要表新增「构建目录」「工作区目录」行；底部布局改 取消/上一步 左对齐 + 下一步/创建配置 右对齐 |
| 5 | 树父节点错显「暂无配置」、子节点全路径、emoji 锁；服务器组无层级 | `group_configs` 祖先节点仅当 `count==0` 才显空态，子节点显示末段短名，锁改 Tabler `lock` 图标；`server_group_names` 按 parentId 递归拼「生产环境 → 后端服务」层级 |
| 6 | 文档 CI/CD 段与最新实现矛盾 | 第 2.6 节明确标注由第 9–12 节覆盖，第 7 节移除过时 CI/CD 承接条目 |

- `cargo test -p desktop-gpui --offline` **118 passed / 0 failed / 3 ignored**；`ii supertool-lite 0.11.6`，正式版与生产库不变。

## 13. CI/CD 0.11.7：第 3 轮 REJECT 五项销项

| # | 第 3 轮 REJECT | 0.11.7 修复与证据 |
|---|---|---|
| 1 | `cicd-wizard-1` 钩子变空白 Step1 | `demo_wizard` 在 step==0 时也选中首个真实仓库并触发 `apply_repo_change`（真实扫描/分支/名称/路径）；正常 GUI「新建配置」仍保持「请选择 Git 仓库」空态。实机 `screenshots/p13-cicd-wizard-1.png` |
| 2 | npm 构建脚本自由文本、Maven 标签不符原版 | 新增 `d_npm_script` 下拉，选项来自 `scan_project_impl().npm_scripts` +「自定义…」并写入 `npmScript`；Maven 字段标签改 `settings.xml / JDK 路径 / Maven 路径` |
| 3 | 配置树缺悬停操作 | 分组节点补重命名 `✎`、删除 `×`；配置叶补复制 `⧉`、删除 `×`，均接 core `save_cicd_config_exact` / `db_write`（隔离库） |
| 4 | 服务器分组压缩成单行路径字符串 | Step3 改按 `server_groups.parentId` 递归渲染可折叠父子层级树（分组名、计数、host:port、未分组节点） |
| 5 | 部署页详情缺仓库/分支下拉/重启脚本 | `render_deploy_right` 详情增仓库名、分支标准下拉+刷新分支按钮、重启脚本与构建工具 |

- `cargo test -p desktop-gpui --offline` **118 passed / 0 failed / 3 ignored**；`ii supertool-lite 0.11.7`，正式版与生产库不变。

## 14. CI/CD 0.11.8：第 4 轮 REJECT 逐项销项

| # | 第 4 轮 REJECT | 0.11.8 修复与代码证据 |
|---|---|---|
| 1 | 配置树分组节点缺重命名/删除按钮；删除分组语义错 | 分组头补 `✎`(`rename_group_ui`) 与 `×`(`delete_group`)；`delete_group` 改为把组内配置移到「未分组」（`save_cicd_config_exact` 仅改 groupName）而非删除配置 |
| 2 | 部署页分支下拉是假控件（显示 main、选项写死、不联动 selected_branch） | 新增 `d_deploy_branch` / `deploy_branches`，`select_config` 调 `load_deploy_branches` 从配置 `localPath` 真实读取 Git 分支并同步选中 `cfg.branch`；下拉确认写 `selected_branch`（`trigger_deploy` 实际部署分支），刷新按钮按当前选中配置真实重读分支 |
| 3 | 构建工具卡片缺图标 | 每张卡片补 Tabler 图标（tool / package / settings / terminal） |
| 4 | 配置叶复制/删除常驻显示 | 保留紧凑 ghost 小图标按钮，待 GPUI 0.3 悬停状态机支持后改为悬停显隐（明确近似） |

- `cargo test -p desktop-gpui --offline` **118 passed / 0 failed / 3 ignored**；`ii supertool-lite 0.11.8`，正式版与生产库不变。

## 15. CI/CD 0.11.9：第 5 轮 REJECT A/B/C 逐项真改

| 项 | 第 5 轮 REJECT | 0.11.9 修复与代码证据 |
|---|---|---|
| A | `delete_group` 精简 payload 覆盖整行，丢 `gitRepoId/localPath/servers/healthCheckUrl/environments/outputPath/parentBuildMode` 等 | 新增 `CiCdView::full_config_payload(id, Some("未分组"))`：按 `SELECT *` + `PRAGMA` 列名读取 cicd_configs **全部列**（布尔列转 bool）与 `deploy_modules` 全部行，**仅替换 groupName** 后调 `save_cicd_config_exact`；删除前弹全窗口确认框 `render_delete_group_modal`；新增集成测试 `cicd_group_move_tests::moving_config_group_preserves_all_other_columns_and_modules` 逐列断言除 groupName/updatedAt 外完全一致且模块行保留 |
| B | 部署页分支下拉未接线（渲染写死 `d_branch`、sync 未构建 `d_deploy_branch`、refresh 读 wizard.local_path） | `sync_dropdowns` 用 `self.deploy_branches`（来自 `load_deploy_branches` 真实读取选中配置 `localPath` 的 git 分支）重建 `d_deploy_branch` 并选中 `self.selected_branch`；`on_select_confirm` 写 `selected_branch`（`trigger_deploy` 实际使用）；`render_deploy_right` 改渲染 `d_deploy_branch`；`select_config` 同步 `cfg.branch`。**注：0.11.9 时刷新按钮仍残留旧回调（读 `wizard.local_path` 调 `load_branches`），第 6 轮 REJECT；该按钮在 0.11.10 修复，见第 16 节** |
| C | 内建「未分组」也显示并可操作 `✎/×/⊞` | `gname == "未分组"` 隐藏 ⊞/✎/×；`rename_group_ui`/`delete_group`/`request_delete_group` 内兜底拒绝「未分组」 |

**用户已批准放行的已知近似（如实保留，不虚报完全对齐）**：
- 配置叶复制/删除按钮常驻紧凑 ghost 图标（原版悬停才显示；GPUI 0.3 无内置行悬停条件显隐）。
- 6 张构建工具卡片使用通用 Tabler 图标、不带原版彩色品牌图标与版本号。

- `cargo test -p desktop-gpui --offline` **119 passed / 0 failed / 3 ignored**；`ii supertool-lite 0.11.9`，正式版与生产库不变。

## 16. CI/CD 0.11.10：第 6 轮 REJECT B 部署页「刷新分支」死控件修复

| 项 | 第 6 轮 REJECT | 0.11.10 修复与实机自测证据 |
|---|---|---|
| 部署页「刷新分支」`cicd-dp-refresh-branches` 仍为死控件 | `render_deploy_right` 按钮旧回调读 `v.wizard.local_path` 并调 `v.load_branches`（部署页未打开向导时为空，且只更新 `wizard.branches`，`d_deploy_branch` 永不刷新）；新建分支后下拉无新分支 | 按钮回调改为按 `v.selected_config` 调 `v.load_deploy_branches(&cid, cx)`；`load_deploy_branches` 从 `cicd_configs` 读 `localPath`，为空时回退配置 `gitRepoId` 对应 `git_repos.path`，调 `git_branches_for_path` 写 `deploy_branches` 并置 `needs_dropdown_sync=true`，下帧 `sync_dropdowns` 重建 `d_deploy_branch` 并保留 `selected_branch`。**实机自测（隔离库 `/tmp/selfcheck-r7/lite-data` + 仓库副本 + 安装版 `/usr/bin/supertool-lite 0.11.10`，Xephyr 独立显示，xdotool 真实点击）**：部署页选「基础服务」显示 `main` → 新建 git 分支 `r7-selftest` → 点「刷新分支」→ 打开分支下拉出现 `main / r7-selftest / release-dev / release-test`（`/tmp/selfcheck-r7/shots/04-dropdown-options.png`）；点选 `r7-selftest` 后标题下拉显示 `r7-selftest`（`05-selected-selftest.png`）；把该配置 `localPath` 置空后新建 `r7-fallback` 再点「刷新分支」仍出现 `r7-fallback` 且保留选中 `r7-selftest`（`06-fallback-dropdown.png`，验证 `gitRepoId→repo.path` 回退）。`trigger_deploy` 未改动，仍使用 `self.selected_branch`。 |

- 已知近似保持不变（用户 2026-12-30 已批准放行，不虚报完全对齐）：配置叶复制/删除按钮常驻紧凑图标；6 张构建工具卡片使用通用 Tabler 图标、不带原版彩色图标与版本号。
- `cargo test -p desktop-gpui --offline`：**118 passed / 0 failed / 3 ignored**（当前工作区实测）；`ii supertool-lite 0.11.10`（`0.11.9`→`0.11.10`），正式版 `super-tool 7.111.11` 与生产库 `684032 / 1798387157` 均不变；未 commit/push。

## 21. 企业记账 `/accounting`（F06 dev 整改）：对齐原版 `AccountingBook.vue` / `useAccountingBook.ts`

> 本轮只改记账页与 `core/src/logic/accounting.rs` 的税额更新字段；debug 二进制自测，不打包 deb / 不改 `Cargo.toml` version；待协调者/QA 独立复跑核验，不自称完全对齐。
>
> 合并说明：为与并行已集成的 §17/§18/§19/§20 及 §21 设置等章节在 `LAYOUT-GAP-MATRIX.md` 中无冲突三路合并，本节保留编号 §21 并插入 §16 之后 / §17 之前（主工作区与基线一致的未改动区域）；F06 代码与二进制未改（仅同步文档合并基线）。

| 项 | 原版骨架 / 要求 | Lite 实现与实测证据 |
|---|---|---|
| 页头动作 / 页面骨架 | `PageHeader` 财务/企业记账/副标题 + 右上 `快捷记账 / 新增凭证 / 导出账本 / 预算 / 分类管理` | 同构页头 + 5 个动作：`快捷记账`打开模板弹窗、`新增凭证`打开居中弹窗、`导出账本`导出半年度/周期 CSV、`预算`/`分类管理`打开居中管理弹窗。截图 `41-loaded-fixed.png` |
| 正常点击入口（第 2 轮返工修复 REJECT 阻断项） | 原版侧栏底部「更多功能（含设置）」进入 `/more`（MoreToolsHub），宫格内含「记账本」卡片（`QuickSwitch` 亦含记账本）；不破坏原版 13 项侧栏 | 保持 `SIDEBAR_GROUPS` 原版 13 项不变；footer「更多 / 设置」由直跳设置改为进入 `NavId::MoreHub` 更多功能宫格；MoreHub 财务分组含「记账」卡片，改为直接持有 `LiteShell` entity 调 `open_nav(NavId::Accounting)`（替换未生效的 GotoNav action dispatch）；原版 MoreHub 也有的「设置」卡片补入 `系统` 分组保持设置可达。干净新进程无 demo 环境变量实测路径：`侧栏「更多 / 设置」→ 更多功能宫格 → 财务·记账「进入原生页面 →」→ 记账页`，截图 `r1-01-morehub.png`、`r1-02-morehub-bottom.png`、`r2-01-morehub.png`、`r2-02-accounting.png`、`r5-01-accounting.png`；MoreHub 分组顺序调整为 财务/系统 置前，首屏直接可见「记账」与「设置」卡片，复测 `r6-01-morehub-top.png`（记账按钮 y214）→ 点击后 `r6-02-accounting.png` |
| 6 张 KPI 卡 + 统计周期 | 总收入 / 总支出（含环比）/ 结余 / 日均支出 / 待审批金额 / 已报销金额；统计周期下拉（本月/上月/本季/本年/自定义日期） | 6 卡全量实现：数值来自 `get_accounting_stats` + 上期统计（`accounting_previous_range`）；本月支出 `¥200.25`、结余 `-¥200.25`、日均 `¥6.46`、待审批 `¥0.00`、已报销 `¥200.25`；统计周期标准 `Dropdown` + 自定义起止日期 `Input`。截图 `41-loaded-fixed.png`、`50-income-saved.png`（本月内无收入时总收入 `¥0.00`，与原版按周期统计一致） |
| 分类占比 / 预算提醒 / 12 个月趋势 | 分类占比条 + 预算超支提醒 + 12 月趋势图（支出柱状 + 收入/支出折线 + 网格/图例） | 分类占比条（差旅费 100% / `¥200.25`）、预算告警列表；趋势图用 GPUI canvas 重画，已修正 `bounds.origin` 偏移（旧版竖条伪影落在页面顶部）：`41-loaded-fixed.png` 单月红色支出柱+圆点落回图内；`50-income-saved.png` 跨月 26-11 收入 1500 → 26-12 收入 0 绿色折线 + 支出 0→200.25 红色折线，纵轴 `1.5k/1.1k/750/375/0`、横轴 `26-11/26-12` |
| 预算 / 分类 / 快捷模板管理 | 入口弹出管理面板：预算增删、收支分类管理、记账模板保存/套用/删除 | 居中管理弹窗均落库：预算（分类/金额/周期 + 告警条）、分类（收入/支出分组 + 新增/删除自定义分类）、模板（保存/编辑/套用/删除）；隔离集成测试覆盖增删改与告警；P4 hooks `accounting-budget` / `accounting-category` / `accounting-templates` 均 clean 进程起窗无 panic（早期截图 `07-budget.png`、`11-category-popup.png` 等） |
| 两行筛选栏 | 第一行类型按钮（全部/收入/支出）+ 分类/审批状态/付款方式标准下拉；第二行企业主体/项目 + 备注/发票号/供应商搜索 | 真实 `Dropdown`：分类、审批状态（全部状态/待审批/已审批/已驳回/已报销）、付款方式（标准中文选项）；`37-filter-reimbursed.png` 选已报销仍显示 1 条；`38-filter-pending-empty.png` 选待审批显示空态「暂无记录 / 新增第一笔」；`36-status-filter-popup.png` 验证真实下拉弹层 |
| 紧凑 16 列表格 + 行操作 + 分页 | 凭证号/日期/凭证/类型/分类/主体/项目/供应商/发票号/金额/税额/付款方式/审批人/审批状态/备注/操作；附件缩略图、编辑/通过/驳回/报销/删除图标、分页 | 16 列紧凑表 + 附件缩略图（点击进预览）；行内操作按状态显隐：`✎` 编辑、`✓` 通过、`✕` 驳回、`¥` 报销、`×` 删除（居中确认弹窗，见 `34-reimbursed.png`「确定删除 2026-12-30 的 差旅费 ¥200.25 记录?」）；分页组件在 `total_records > page_size` 时出现 |
| 新增/编辑居中弹窗 | 720px 居中 Modal：标题 + ×；类型/日期/金额/分类/付款/对方/备注；可展开更多字段（企业主体/项目/发票号/税额/审批人/审批状态）；底部右对齐取消/存模板/保存 | `acc_modal_overlay(...).occlude()` + `acc-form` 720px 居中弹窗；类型标准下拉中文 `支出/收入`（`47-type-popup.png`），分类/付款/审批状态全部标准中文下拉，无英文 enum 输入；展开更多字段后审批人输入框修正为 250px 宽（`42-more-fixed.png` 显示 `Wang`、审批状态 `已报销`）；编辑回填见 `26-edit-modal.png`；折叠态底部 `保存` 在 `(1070,637)`、展开态在 `(1070,708)` 均实测点击保存成功；第 2 轮修复遮罩穿透：所有记账弹窗改用本地 `acc_modal_overlay`（`modal_overlay(...).occlude()`），点击「对方/备注」不再穿透触发底层筛选下拉（此前会误开「全部状态」并吃掉保存点击），复测 `r5-03-cat1.png` / `r5-05-filled.png` / `r5-06-saved.png` |
| 凭证附件拖拽上传 / 预览 | 拖拽或点击选择，支持 PDF/PNG/JPG/GIF，显示缩略图/预览/删除 | `acc-form-dropzone` 接 `on_drop::<ExternalPaths>` 拖拽 + 点击选择文件；校验扩展名与 20MB 上限，复制到隔离 `<app_dir>/accounting-receipts` 并写 `attachments_json`；图片缩略图 + 居中预览弹窗（PDF 仅显示存档信息，提示用系统查看器打开）；单测 `attachment_validation_and_store_copy_under_receipts` 覆盖 |
| SQLite 全链路实测 | 新增/编辑/审批状态流转/筛选落库，查隔离库验证 | 隔离库 `/tmp/lite-F06-accounting/data/supertool.db`：新增支出 `差旅费 128.5`，金额/税额 `7.71`/支付宝/主体 `HQ`/项目 `P1`/供应商 `Ctrip`/发票 `INV-001`/审批人 `Wang` 全字段落库；编辑金额 `200.25` 更新成功；审批流转 `pending → rejected → approved → reimbursed` 持久化；新增收入 `2026-11-18 / income / 项目收入 / 1500 / consulting / ClientA / pending` 落库；筛选已报销/待审批结果正确。第 2 轮验收返工：全新进程无 demo 环境变量、经正常点击入口进入后重跑全链路——新增 `差旅费 128.5 / Ctrip / flight ticket / 支付宝 / pending`（`r5-05-filled.png`、`r5-06-saved.png`），编辑金额 `200.25`（`r5-08-after-edit.png`），通过 `approved`（`r5-09-approved.png`）、报销 `reimbursed`（`r5-10-reimbursed.png`），状态筛选下拉已报销显示该行、待审批为空态（`r5-11-filter-popup.png`、`r5-12-filter-reimbursed.png`、`r5-13-filter-pending-empty.png`）；最终查库 `reimbursed / 200.25 / flight ticket / Ctrip / 支付宝`；最终二进制（MoreHub 分组调整后）无 demo 干净进程再跑一遍：`r6-03-filled.png`、`r6-04-saved.png`（新增 128.5）、编辑 200.25（`r6-05-edit-filled.png`、`r6-06-after-edit.png`）、通过 `r6-07-approved.png`、报销 `r6-08-reimbursed.png`、筛选 `r6-09-filter-popup.png`、`r6-10-filter-reimbursed.png`、`r6-11-filter-pending-empty.png`；最终查库 `reimbursed / 200.25 / flight ticket / Ctrip / 支付宝` |
| 数据契约 / 持久化修复 / 测试 | 字段名/类型/枚举与 core 一致；4 处纯状态测试 + 隔离集成测试 | `core/src/logic/accounting.rs::update_accounting_record` 字段表补入 `tax_amount`（修复编辑税额丢失）；`w6_state.rs` 新增 `accounting_state_tests`（分类回退/周期/税额/附件/统计/趋势/参数）；`crud_tests.rs` 隔离 SQLite 覆盖分类、附件、记录新增、组合筛选、统计、编辑、审批流转、删除、趋势、预算告警、模板与 CSV 导出，并断言生产库指纹不变。最终 `cargo test -p desktop-gpui --offline`：**135 passed / 0 failed / 3 ignored**（1.67s）；`cargo build -p desktop-gpui --offline` 成功，二进制 mtime `2026-12-30 22:26:34 +0800`、size `1418631080`、sha256 `c343cbb7781128a8b7432ed906677b36c9323d8140a1a0c03cf62ea9f6ef7fbd`；第 2 轮另修复 MoreHub 正常入口（`more_hub_view.rs` / `shell.rs`）与弹窗遮罩穿透（`accounting_view.rs`），`w6_state` 补 MoreHub 设置入口断言 |
| Demo 钩子干净进程直达 | 页面 / 新增 / 编辑 / 删除确认 / 预览等 hook 新进程到达 | `SUPERTOOL_LITE_ALIGN2_DEMO=w6-accounting` 直达页；`SUPERTOOL_LITE_P4_DEMO=accounting-form`（含 `w6-accounting-form`、`accounting-more-fields`、`accounting-budget`、`accounting-category`、`accounting-templates`、`accounting-edit-form`、`accounting-delete-confirm`、`accounting-preview`）直达对应弹窗；本轮多次 clean 启动与真实点击均无 panic / 无 Duplicate a11y node id |
| 隔离实测环境 | 隔离 HOME/XDG/数据目录，不碰生产库 | `/tmp/lite-F06-accounting/`（`HOME=/tmp/lite-F06-accounting/home`、`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-F06-accounting/data`、Xephyr `:106`、端口 `15160`、xdotool 真实点击+XTEST 输入）；生产库 `~/.supertool/supertool.db` 仍 `684032` 字节 / mtime `1798387157` 未动；未 commit/push、未改 Cargo version、未打包/安装 deb |

**已知近似 / 本轮未含的原版扩展（如实保留）**：
1. 外部文件管理器拖拽仅在代码层接好 `ExternalPaths` / `on_drop`，Xephyr 隔离环境未做真实桌面拖拽；文件校验/复制落盘由单测与弹窗按钮路径验证。
2. 行内操作按钮为常驻 `xsmall` 图标（`✎ / ✓ / ✕ / ¥ / ×`），未做原版 hover 才显隐（GPUI 0.3 限制，与 §15/§18 同类）。
3. 趋势图为 GPUI canvas 静态绘制（柱/折线/圆点/网格/标签），无 hover tooltip、动画与点击交互；原版为 SVG 骨架，未逐项扩展。
4. 记录列表与统计、趋势都按原版 `loadData()` 使用当前统计周期的日期范围，因此默认「本月」时跨月记录只出现在 12 月趋势图中、列表需切到更宽周期查看；与原版行为一致。
5. 附件预览内嵌显示图片，PDF 仅显示文件名/大小/路径并提示用系统查看器打开，未在 Lite 内嵌 PDF 渲染器；日期字段仍为 `YYYY-MM-DD` Input（未接 OS 日期选择器）。

## 17. 日志聚合（F02 dev 整改）：对齐原版 `LogAggregator.vue` + `GroupedServerSelector.vue`

> 本轮按护栏只出 debug 二进制（不打包 deb、不改 `Cargo.toml` 版本）；以下为开发自测记录，**待协调者/QA 独立复跑核验，不自称已对齐**。

| 项 | 原版骨架 / 要求 | Lite 实现与自测证据 |
|---|---|---|
| 左侧查询预设栏 | 220px 宽栏，按 `presetGroup` 分组折叠展示预设列表，行内带节点数/编辑/删除入口，加载骨架 | `logs_view.rs` 新实现 `group_presets()`（生产→测试→预发→开发→其他→未分组）、组折叠、组色条、当前预设 ● 标记、`✎`/`×` 行内操作；空/加载态；选择预设流式查询、搜索模式仅选中不执行；选后自动折叠侧栏。截图 `/tmp/f02-self/shots/01-logs-main.png`、`04-after-save.png`、`20-search-results.png` |
| 顶部模式分段 + 新增预设入口 | `预设列表` 侧栏开关 / `流式查询` / `日志搜索` 分段切换 + `+ 新增预设` | `mode_bar` 实现分段控件与侧栏保留/折叠切换，`+ 新增预设` 打开居中 Modal；`logs-search` 钩子直达搜索模式并选中首个预设（`hook-logs-search-final.png`） |
| 预设 Modal（新增/编辑） | 居中 680px 全屏遮罩弹窗，字段顺序：预设名称、分组、服务器（分组选择器勾选树/展开）、日志类型、日志路径（多行）、关键字、初始行数；底部右对齐取消/保存；编辑复用同一弹窗 | `preset_form_overlay` 实现 680px Modal：`name`、`presetGroup`、服务器分组树（`flatten_server_tree`，未分组 + 原版分组顺序，可展开/折叠、逐服务器 Checkbox、分组全选/取消、尾部 host:port/节点数）、日志类型标准 `Dropdown`（`文件 (tail)` / `Journalctl` / `Docker` / `自定义` + 中文说明）、`Textarea` 多行日志路径、`keywords` 逗号分隔、`maxLines`；取消/保存按钮；保存走 `add_log_preset_core`/`update_log_preset_core`，字段 `name`/`serverIds`/`logPath`/`logType`/`maxLines`/`presetGroup`/`keywords`；单测 `log_preset_crud_persists_all_fields_on_isolated_db`（隔离临时 DB 全字段读写）；实机隔离环境 xdotool 新建/编辑并查库校验字段；截图 `02-preset-modal.png`、`03-preset-filled.png`、`07-edit-modal.png`、`10-edit-from-click.png`、`11-type-dropdown.png`、`12-edit-before-save.png`、`hook-logs-preset-form.png`、`hook-logs-preset-edit.png` |
| 删除预设 | 居中确认弹窗，确认后调 `log_presets_delete` 并刷新列表 | 400px 居中 `delete_confirm_overlay`（`⚠ 确认删除` + 预设名 + `确认删除`/`取消`），确认走 `delete_log_preset_core`；实机删除后 `log_presets` 表为空；截图 `14-delete-confirm.png`、`hook-logs-delete-confirm.png` |
| 搜索工具栏 | 关键字输入、上下文行数、时间范围（当前日志 / 最近N天 / 指定日期）与天数/日期输入、按天统计、搜索按钮；全部标准控件 | 按原版顺序：关键字输入、上下文行数标准下拉（`0行`/`±10行`）+自定义输入、时间范围标准 `Dropdown`（`当前日志`/`最近N天`/`指定日期`）按选择动态显示 N 天/日期输入与「按天统计」Checkbox、关键词搜索按钮；`最近N天` 实机切换截图 `21-crop.png`/`22-crop.png`/`23-crop.png`；非法 date 校验沿用 `is_real_date` |
| 状态栏 + 控件形态 | 结果行数、匹配计数与 ▲▼ 导航、在线节点数、当前预设标签、级别筛选、节点筛选、终止/继续、清除、全屏；禁止自定义 chips 替代下拉 | 状态栏按原版结构；级别筛选与节点筛选（>1 节点时）均为标准 `Dropdown`（级别 `全部级别/DEBUG/INFO/WARN/ERROR`，节点筛选多选），原 Lite 自造级别 chips 已移除；终止/继续、清除、全屏按钮；实机截图 `19-search-row-fixed.png`、`20-search-results.png` |
| 结果表与流式视图 | 流式实时追加、日志行级别配色、搜索匹配行高亮/行号/上下文、按天统计表 + 「查这天」、空态/失败态对齐 | 流式走 core `logs_start_stream_core` + `LogStreamSink`（`logs:line`/`logs:error`/`logs:server-end`），支持终止/继续、预设 `maxLines` 上限；搜索走 `log_search_core`，匹配行关键词/级别分词着色、行号列、上下文过滤、按天统计摘要（逐日「查这天」经显式日期参数立即下钻搜索；第 2 轮修复后用隔离环境首击实测：`/tmp/f02-fix-verify/shots/05-summary.png` → `06-drill-first-click.png`（2026-12-30）、`13-summary2.png` → `14-drill-second-click.png`（2026-12-29））、无匹配/空态/失败/截断提示；单测覆盖 `build_stream_command`（file/journalctl/docker/custom + `~`/引号转义）、`parse_search_lines`、`parse_summary_rows`、`styled_segments`、`group_presets`、`flatten_server_tree`；实机隔离 sshd `127.0.0.1:22222` + 临时日志 `/tmp/f02-self/tail.log` 真实 tail 显示首 4 行并实时追加第 4 行（`05-tail-stream.png`/`06-tail-appended.png`）；真实 `ERROR` 搜索结果显示（`20-search-results.png`） |
| 移除假演示 | 删除「启动本地演示流」按钮与 mock 日志注入 | 已删除旧演示按钮与 `run_local_demo_stream`，`shell.rs` 的 `w4-logs` 钩子不再注入 mock；模式切换不伪造日志 |
| 开发钩子与自测环境 | clean 新进程直达目标页/弹窗；隔离 HOME/XDG/数据目录，不碰生产库 | `SUPERTOOL_LITE_P4_DEMO=logs` 直达日志聚合；`logs-preset-form` / `logs-preset-edit` / `logs-delete-confirm` / `logs-search` 分别直达新增弹窗/编辑弹窗/删除确认/搜索模式（均 clean 进程启动无 panic，截图 `hook-logs-*.png`）；隔离数据目录 `/tmp/f02-self/lite-data`、Xephyr `:108`、临时 sshd；未使用/修改正式库 `~/.supertool/supertool.db` |
| 构建与测试 | debug 二进制自测，不打包 deb / 不改版本 | `cargo test -p desktop-gpui --offline`：**124 passed / 0 failed / 3 ignored**；`cargo build -p desktop-gpui --offline` 成功；二进制 `target/debug/desktop-gpui`（mtime `2026-12-30 16:52:48`，sha256 `079b4c5b591d2bcf4a43cd53ce18123c6fdd11688e1f5e583a53e248c3125449`）；未改 `Cargo.toml`/`pack-deb.sh`，`supertool-lite` 仍为既装 `0.11.10` |

**第 2 轮增量返工（第 1 轮验收报告 BUG-1 修复）**：
- 根因：`drill_day` 只 `queue_input`（`InputState::set_value` 在下一渲染帧 `defer_in` 才执行），随后同步 `do_search` 读取仍是旧值的日期输入框（days 模式下为空串）→ 首次点击「查这天」报「日期格式应为 YYYY-MM-DD 且必须是真实存在的日期」且不发起搜索。
- 修复（仅改 `desktop-gpui/src/logs_view.rs`，不重做已通过项）：新增纯函数 `resolve_search_date(scope, date_override, input_value)`；`do_search` 委托 `do_search_with_date(None)`，`drill_day` 改调 `do_search_with_date(Some(date))` 显式传日期参数绕过过期 InputState 值，同时保留 `queue_input` 让日期框在界面回填。
- 回归单测：`drill_day_date_override_bypasses_stale_input_state`（不依赖渲染帧，验证 override 优先、非法日期拒绝、非 date 范围忽略）；`cargo test -p desktop-gpui --offline` **124 passed / 0 failed / 3 ignored**。
- 与验收员相同失败用例的隔离实机自测（`/tmp/f02-fix-verify`：复制 DB/ssh key、隔离 HOME/XDG/数据目录、独立 sshd `127.0.0.1:22223`、Xephyr `:108`，xdotool 真实点击）：`最近N天=7` + 关键字 `ERROR` + 按天统计搜索得到 2026-12-30/2026-12-29 两天（`05-summary.png`）；**首次**点击 2026-12-30 行「查这天」→ 下拉变「指定日期」、日期框回填 `2026-12-30`、状态「1 个匹配 / 2 行」并展示结果，无日期校验错误（`06-drill-first-click.png`）；再次统计后**首次**点击 2026-12-29 行「查这天」→ `2026-12-29`、状态「2 个匹配 / 2 行」（`14-drill-second-click.png`），进程无 panic。


**G07 已落地 / 仍保留（如实更新）**：
1. （G07 已落地）原版「离线查看」：Lite 已实现离线查看入口/选择弹窗（实时日志下载 / 历史日志选择，经隔离 SSH 真实下载到隔离 HOME `.supertool/logs`，不写生产目录）、多节点查看器（会话切换/搜索高亮/匹配计数/跳行/复制全部与源文件逐字节一致）；验收 `/tmp/qa-G07-logs/REPORT.md` PASS。
2. 全屏按钮仍为隐藏侧栏 + 内容区铺满，未切换操作系统窗口全屏（GPUI 壳层未接窗口全屏 API）。
3. （G07 已落地）流式结果列表与离线查看器均接入 `VirtualList` 视口渲染（1200/2400 行仅渲染可见区，含 resize 重算）；超大结果仍依赖 core 返回上限/截断提示。
4. 预设行 `✎`/`×` 常驻显示，与原版 hover 显隐不同（与 §15 已批准放行的配置叶按钮属同一 GPUI 限制）。
5. （G07 已修复）`core::logic::log_presets::parse_grep_output` 对 `HH:MM:SS` 上下文行/时间戳前缀误判与 journalctl 无行号解析已修复并加单测（core `log_presets` 33 passed）。

## 24. 操作审计 `/audit`（F11 dev 整改）：对齐 `AuditView.vue`

> 本轮只做操作审计页，debug 二进制自测，不打包 deb / 不改 `Cargo.toml` version；待协调者/QA 独立复跑核验，不自称完全对齐。
>
> 集成返工（第 3 轮）：同步主工作区最新 §22 笔记 + §23 项目章节后将操作审计改为 §24（插到 §17 日志聚合之后 / §20 服务器之前）；§2.8 旧行保留主工作区基线文案以避开相邻 F10 笔记行的三路合并冲突；同时将 worktree 中与 F13 项目钩子相邻的 ALIGN2 `w4-audit` 分支回退为基线文案（主工作区合并结果仍保留 `audit` / `audit-detail` 别名与首条详情展开），仅合并兼容调整，页面 / 筛选 / 分页 / 导出逻辑未改。
>
> 集成合并自测：`git merge-file`（base=`.parallel-baseline/base`，ours=主工作区，theirs=本 worktree）对 `LAYOUT-GAP-MATRIX.md`、`shell.rs`、`audit_view.rs`、`w4_state.rs` 均 exit 0 / markers 0。

| 项 | 原版骨架 / 要求 | Lite 实现与实测证据 |
|---|---|---|
| 顶部筛选行 | 标题「操作审计」+ 筛选（发起方 / 结果 / 来源标准下拉、时间起止与关键字输入）+ 刷新 + N 条记录 | `audit-header`：文件图标 + 「操作审计」；三个标准 `Dropdown`（`audit-actor-select` 全部发起方 / CLI / GUI / AI / 用户、`audit-result-select` 全部结果 / 成功 / 失败 / 被拦截、`audit-source-select` 全部来源 / 本机 / 局域网 / 公网隧道 / 系统自动，基于 gpui-component `Select`，非 chips）；`audit-from-input` / `audit-to-input`（起始 / 截止日期）与 `audit-keyword-input`（命令 / 目标 / 操作人）输入框；`audit-refresh` 真实重载 core `list_audit_with_source`；`audit-count` 显示当前可见条数。来源 / 关键字 / 日期为前端本地筛选（对齐原版 AuditView.vue 来源本地筛选口径），发起方 / 结果变更重载 core |
| 紧凑表格 | 状态图标 + 时间 + 发起方徽标 + 来源徽标 / IP + 耗时 + 命令 | `audit-table-head` + `audit-table-body` 紧凑 32px 行：结果（✓ / ✗ / ⊘ 配色）+ 时间 + 发起方徽标 + 来源徽标（公网警示色；tunnel 显示源 IP）+ 命令 + 耗时 + 详情 / 收起；空态「暂无审计记录（CLI 写操作会自动记录）」，长命令单行省略 |
| 详情展开 + 脱敏 | 点击行展开详情（参数 / 结果 JSON 格式化展示，密钥脱敏） | 每行 `audit-toggle-{i}` 展开 / 收起 `audit-detail-{i}`：操作人 / 目标 / 结果 / 来源元信息 + 「参数（敏感字段已自动脱敏）」 + `redact_field`（core `redact_secrets` / `redact_text`）后的参数 JSON；实机种子含 `password` / `token` / `apiKey`，详情与 CSV 均只显示 `[已隐藏]`，无明文（`/tmp/lite-F11-audit/shots/10-audit-fixed-layout.png`、`06-export-filtered.png`） |
| 底部分页 + 导出 CSV | 底部分页与导出 CSV | 固定底栏 `audit-footer`：`audit-page-info`（共 N 条记录 · 第 x / y 页）、`audit-prev` / `audit-next`（边界禁用、按当前筛选结果钳制）、`audit-export` 将当前筛选结果按脱敏 CSV 写入 `<Lite>/exports/audit-YYYYMMDD-HHMMSS.csv` 并在 `audit-status` 显示完整路径；CSV 表头 `argsJson(已脱敏)` |
| 全流程实测（debug） | 实测筛选 / 分页 / 导出，隔离环境 | 隔离环境 `/tmp/lite-F11-audit`（独立 HOME / XDG、`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-F11-audit/data`、Xephyr `:1011`；未开启网络端口，未触碰 15210 与其他显示号）；隔离库播种 45 条审计记录（含 password/token/apiKey 与多种 actor/result/source/日期）后 xdotool 实测：关键字 `rotate-token` → 1 条（`shots/02-keyword-filter.png`）；起止日期 `2026-12-29` → 15 条（`03-date-filter.png`）；结果下拉选「被拦截」→ 9 条（`05-result-blocked-filter.png`）；来源选「公网隧道」→ 12 条，点击刷新后切回「全部来源」→ 45 条（`16-source-tunnel-filter.png`、`17-source-tunnel-after-refresh.png`、`18-source-all-after-refresh.png`）；下一页 1/3→2/3→3/3（末页 5 条、下一页禁用）、上一页回 2/3（`08-page2.png`、`12-page3-fixed.png`、`13-prev-page2.png`）；导出筛选结果 CSV 9 行 + 表头、全量 CSV 45 行 + 表头，`grep` 明文密钥为 0（`06-export-filtered.png`、`14-export-all.png`、`/tmp/lite-F11-audit/data/exports/audit-*.csv`）；关键字无匹配显示空态 0 条（`20-empty-keyword.png`）；详情收起 / 展开（`19-detail-collapsed.png`） |
| Demo 钩子 / clean 进程 | 干净进程直达页面 / 详情 | `SUPERTOOL_LITE_ALIGN2_DEMO=w4-audit`、`SUPERTOOL_LITE_P4_DEMO=audit`（合并后兼容 `audit` / `audit-detail`）直达操作审计；`SUPERTOOL_LITE_ALIGN_DEMO=audit` 直达页面（`AuditView::new` 创建即真实加载一次，避免进入页面空白）；clean 进程实测 `hook-P4.png`、`hook-ALIGN2.png`、`hook-ALIGN-audit-loaded.png` |
| 单测 / 构建 | `cargo test -p desktop-gpui --offline` 全绿 + debug 构建；不打包 / 不改版本 | 新增 `audit_view_tests` 3 条（中文标签→core 值映射、分页边界与空列表单页、来源 / 结果展示标签）；`cargo test -p desktop-gpui --offline`：**160 passed / 0 failed / 3 ignored**；`cargo build -p desktop-gpui --offline` 成功，debug 二进制 `target/debug/desktop-gpui`（第 3 轮集成兼容重建：mtime `2026-12-31 02:24:25`，size `1457821384`，sha256 `96a45fa97194c6e5ea346d974648cfc328be91d510e266830e82f056e893efe9`；QA 第 1 轮 PASS 二进制为 `00:35:31 / 1457821552 / 47f2f16c…780d8b`，本轮仅回退 shell hook 相邻分支与调整矩阵，不影响页面实现）；生产库 `~/.supertool/supertool.db` 未触碰（`684032 / 1798387157`）；未 commit/push、未改 Cargo version、未打包 / 安装 deb |

**已知近似（如实保留）**：
1. （G06 已修）时间筛选为两个 `Input` 文本框（占位「起始日期 / 截止日期」，格式 YYYY-MM-DD），已从字符串前缀改为闭区间 `date_in_range` 过滤（起止日期均包含、起>止无结果），未接原生 OS 日期选择器（与 Lite 既有表单控件一致）。
2. 表格增加列头与显式「结果 / 发起方 / 来源 / 耗时 / 操作」列以便紧凑扫读；原版为两行列表卡片（状态 / 时间 / 徽标行 + 命令行），字段与配色保持一致。
3. 发起方徽标按原版直接展示 `actorType` 原值（cli/gui/ai/user）；筛选下拉已全部中文（非手敲英文枚举）。
4. 导出 CSV 与底部分页按派单补齐；导出为当前筛选全量（非仅当前页），导出路径在状态栏提示。

**G06 补测更新**：日期区间筛选/底部状态栏与导出反馈裁切/浅色对比度/导出毫秒文件名与脱敏已修复，研发自测 198 passed，实机证据见 `desktop-gpui/qa-notes/G06-audit.md`；独立验收报告 `/tmp/qa-G06-audit/REPORT.md` 缺失，待补验（见 FULL-CLICK-AUDIT §10.1）。

## 20. 服务器 `/servers`（F05 dev 整改）：对齐原版 `ServerManager.vue` + `ServerItem.vue` + `ServerForm.vue`

> 本轮只做服务器页与表单/分组弹窗；仅产出 debug 二进制（未打包/安装 deb、未改 `Cargo.toml` version），待 QA 独立复跑核验。

| 项 | 原版骨架 / 要求 | Lite 实现与自测证据 |
|---|---|---|
| 页头 actions | `+ 添加服务器`(primary) / `刷新` / `管理分组` / 分隔线 / 卡片·列表视图切换 | `server-header-actions` 严格按序四按钮 + 竖向分隔线；列表切换按钮文案随模式切换 `列表视图/卡片视图`；截图 `/tmp/lite-F05-servers/shots/page-with-groups.png`、`page-with-server.png` |
| 工具栏分组树/搜索 | 顶层环境分段（全部 + 根分组色点/数量）+ 右侧全宽搜索 | `server-env-seg`：`全部 N` + 根分组 `● 名称 计数`（计数含子分组，`root_group_filters`）；右侧搜索框 `flex_1`；单测 `sections_filters_and_group_path`；实机点击 `Prod` 过滤为 2 台（`filter-prod.png`） |
| 卡片视图 | 按环境/业务分组小标题平铺；卡片顶部状态色条、名称+审核锁、在线状态徽标、主机:端口、用户名、标签、图标操作行（终端/SFTP/编辑/删除） | `build_server_sections` 按根分组→子分组顺序产出 section，头部含色点/名称/计数/所属环境/在线数；`render_card` 含顶部色条、审核锁 SVG、状态徽标、图标主机/用户、标签、4 图标操作（终端/SFTP/分隔线/编辑/删除）；截图 `page-with-server.png`、`multi-sections.png`；点击后状态变绿 `已连接`（`sftp-action2.png`） |
| 列表视图 | 表格：名称/主机/用户/分组完整路径/状态/操作 | `server-list` 表头 + 行：`Prod › ChildRenamed` 完整路径、状态 pill、`终端/SFTP/✎/×`；截图 `list-view.png`、`list-multi.png` |
| 新增/编辑弹窗 | 居中 640px 两列栅格 Modal：名称*/端口、主机、用户名；认证方式分组框（密码/SSH密钥 join + 密码眼睛/Key 路径）；分组树下拉（非 chips）；标签；描述；安全管控（执行审核 toggle）；底部右对齐 测试连接/取消/保存 + 结果条 | `ServerView::render_form_modal` 经 `LiteShell` 根层渲染全窗口 0.5 遮罩 + 640px `server-form`（`render_server_modals`）；字段顺序/两列栅格/`ToggleGroup` join、`masked(true)`+眼睛、标准 `Dropdown` 分组树（缩进选项，非 chips）、`Textarea`、`Switch`；实测密码遮蔽/眼睛、认证切换清空互斥、分组树下拉选 `ChildRenamed` 落库、标签/描述/审核落库、安全管控滚动可见（`form-password-masked.png`、`form-group-dropdown.png`、`form-scrolled2.png`、`form-filled3.png`）；编辑回填与留空保密码验证（`edit-prefill.png`、`edit-prefill-scrolled.png`） |
| 管理分组弹窗 | 居中弹窗 + 分组树节点（缩进/色点/计数/新建子分组/重命名/删除） | `group-manage-modal` 520px 居中（根层遮罩）：树行缩进 `└` + 色点 + 直属 `N 台` + `+`/`✎`/`×`；底部新分组/编辑表单含名称、颜色块（点击切换调色板）、父分组标准 `Dropdown`、添加/保存/取消、状态提示；实测新建 `Prod`、`+` 新建子分组 `Child`（parentId 落库）、重命名 `ChildRenamed` 保留 parentId、删除分组级联（服务器 groupId 置 NULL）全部成功；截图 `group-modal-2.png`、`group-created.png`、`group-add-child.png`、`group-edit-filled.png`、`group-deleted.png` |
| CRUD / requiresApproval 落库 | 真实 core 落库 | 隔离库 `/tmp/lite-F05-servers/data/supertool.db` 实测：UI 新建 `SrvUI` → `requiresApproval=1`、`tags=prod,web`、`description=from ui`、`groupId=ChildRenamed`、密码为加密串非明文、`sshKeyPath=NULL`；编辑留空密码保存后密码密文不变、Switch 关闭审核后 `requiresApproval=0` 落库；集成测试 `server_form_persists_tags_requires_approval_and_group_on_isolated_db` + 单测 `form_params_null_group_and_approval_true`、`parse_servers_reads_tags_key_and_approval`、`sections_filters_and_group_path` |
| 调试钩子 / 干净进程 | 干净进程与 `servers-form` 钩子均可打开弹窗 | `SUPERTOOL_LITE_ALIGN_DEMO=servers` 直达页；`SUPERTOOL_LITE_P4_DEMO=servers-form` 直达添加弹窗（`hook-servers-form-final.png`）；`servers-tree` 直达分组弹窗（`hook-servers-tree-final.png`）；`server-list-view` 直达列表（`hook-server-list-view-final.png`）；均 clean 新进程 ALIVE 无 panic |
| 卡片操作行 | 终端/SFTP/编辑/删除真实入口 | 终端/SFTP 经 `ServerView` 待办队列由壳层打开终端 tab（SFTP 同时展开 SFTP 侧栏，`sftp-action2.png`）；编辑打开回填弹窗；删除走 core `delete_server` 并刷新；修复 `Label::new` 在标签 `map` 内同调用点重复 a11y id 导致的 debug panic（每个标签补唯一 id） |
| 测试与构建 | debug 二进制自测，不打包/不改版本 | `cargo test -p desktop-gpui --offline`：**130 passed / 0 failed / 3 ignored**；`cargo build -p desktop-gpui --offline` 成功，`target/debug/desktop-gpui`（sha256 `26cff68f814fec615013167976fc1ec805e983ed1ec68ac842ade6e5ad5b75b3`）；隔离 HOME/XDG/数据目录 `/tmp/lite-F05-servers/*`、Xephyr `:105`、未触碰生产库/正式版 |
> 合并说明：为与并行 F04 §19 数据库记录在 `LAYOUT-GAP-MATRIX.md` 中无冲突三路合并，本节保留编号 §20 并插入 §17 之后；§3 表中「服务器 · 管理分组」行与 §4「服务器表单安全管控」旧条目为合并前文案，均以本节及 §2.3 整改记录为准。
>
> 本轮返工仅调整本文档位置以消除 `LAYOUT-GAP-MATRIX.md` 三路合并冲突（未改 F05 代码/二进制）；复核 `cargo test -p desktop-gpui --offline` 130 passed / 0 failed / 3 ignored、`cargo build -p desktop-gpui --offline` 成功、隔离 `:105` 下 `P4_DEMO=servers-form` 钩子 ALIVE 无 panic、与主工作区三路合并模拟 exit 0。

| 已知近似（如实保留） | — | 1) 卡片固定 224px 宽，未实现 `grid auto-fill minmax(200px,1fr)` 自适应；2) 表单分组树使用标准 `Dropdown`（弹层内以缩进/`└` 展示层级），未在弹层选项中自绘彩色圆点；3) 表单 Modal 头/底固定、主体内部滚动（原版整框 `max-h-85vh` 滚动）；4) 管理分组颜色为点击色块循环原版色板（未接系统原生 color picker）；5) 删除服务器沿用原版即时删除无二次确认；6) SFTP 入口打开终端 tab 并展开 SFTP 侧栏（Lite 原生 SFTP 形态，无独立浮动 SFTP 窗口）。 |

## 18. 任务 `/todo`（F03 dev 整改）：对齐原版 `TodoList.vue` + `TodoItem.vue`

> 本轮只做任务页，debug 二进制自测，不打包 deb / 不改 `Cargo.toml` version；待协调者/QA 独立复跑核验，不自称完全对齐。

| 项 | 原版骨架 / 要求 | Lite 实现与实测证据 |
|---|---|---|
| 严重渲染 Bug（3 条只显示部分 / 旧分组名 / 约 360px 断层） | 同一隔离库 3 项目多待办必须全量显示；按项目分组头紧贴首行；不得按旧 tag 当分组 | 旧实现按 `tag` 分组（显示 `ops/release/qa`）且列表行/分组无固定约束导致首屏巨大空白；本轮新增 `ProjectOption`/`parse_projects`/`group_todos_by_project`（`todo_state.rs`）：读 `projectId`，按项目加载顺序分组，未知项目其后、无项目最后；`todo-list` 改 `flex_1().min_h(0).overflow_y_scroll()`，分组/行 `flex_shrink_0`、分组头 34px、行固定 44px。隔离库 `/tmp/f03-verify` 播种 3 项目 + 6 任务（运维平台2/商城项目2/测试项目1 + 已完成1），截图 `shots/01-main-3groups.png` 全部 5 条进行中任务与 3 个项目分组同屏无断层，`> 已完成 (1)` 折叠区独立 |
| 顶部单行工具栏 | 单行 `justify-between`：左搜索框(180–520px)+状态下拉(全部/进行中/已完成)+排序下拉(默认/按优先级/按截止日期/按创建时间)；右 `N 进行中` badge + `+ 更多` 描边按钮；去掉两行散 chips | `todo-toolbar` 单行 `justify_between`：搜索 `Input` + 标准 `Dropdown`（`d_status`/`d_sort`）+ 右侧 badge `N 进行中` + `todo-open-advanced.outline()` `+ 更多`；旧状态/排序/优先级/标签 chips 工具行已移除。截图 `01-main-3groups.png`、下拉菜单 `17-crop.png`（状态）、`23-crop.png`（排序）、按优先级后顺序 `24-crop.png` |
| 快速输入卡片 | 独立卡片；仅输入时出现优先级圆点切换与项目下拉；回车新增 | `todo-quick-add` 始终显示 `+` + 输入框；`show_quick_controls = !quick_text.is_empty()` 时才渲染 `● 中/高/低` 循环按钮与项目 `Dropdown`；回车调用 core `add_todo`（默认 tag `未分类`），成功后清空输入、优先级回中、保留项目选择。实测输入 `F03 quick add` 选商城项目回车：`02-crop.png`、`03-crop.png`、`04-after-quick-add.png`；只读查库 `todos` 新增行 `text=F03 quick add, priority=medium, tag=未分类, projectId=p-b` |
| 项目分组紧凑行 | 分组头（色点+项目名+数量 badge）+ 紧凑行（复选框、标题、标签、截止日期、彩色优先级徽标、右侧子任务/编辑/删除图标按钮），去掉大卡片/文字按钮行 | 分组头带项目色条+色点+项目名+数量 badge；行 44px：Checkbox、标题、到期（今天/明天/昨天/M/D，逾期红）、彩色优先级徽标（高红/中黄/低绿）、`#tag` 徽标、项目色徽标、右侧 `☰/✎/×` 图标按钮；已完成行移动到 `已完成 (N)` 折叠区（状态筛「已完成」自动展开）。截图 `01-main-3groups.png`、`18-filter-completed.png` |
| 添加 Modal | `+ 更多` 打开居中 Modal「添加任务」：标题*、优先级下拉、截止日期、标签、项目下拉、描述 textarea、底部右对齐取消/添加任务 | `todo-form-overlay` + 520px `todo-task-modal`：任务内容*、优先级标准下拉（低/中/高）、截止日期、标签标准下拉（无/tags/自定义→自定义标签输入）、项目标准下拉、重复标准下拉、描述 textarea、错误提示；底部右对齐「取消 / 添加任务」。实机填写 `F03 modal task`、高、`2026-12-31`、自定义标签 `urgent`、项目测试项目、描述 `from modal` 保存：`05-add-modal.png`、`07-custom-tag.png`、`09-priority-menu.png`、`11-after-modal-save.png`；查库 `priority=high, dueDate=2026-12-31, tag=urgent, description=from modal, projectId=p-c` |
| 编辑 / 删除居中 Modal | 编辑复用居中 Modal 并回填；删除确认居中 Modal；去掉内联编辑/确认条 | 编辑复用同一 Modal（标题「编辑任务」、按钮「保存」），打开时回填任务内容/优先级/截止日期/标签/项目/描述；删除为 400px 居中 `todo-delete-overlay`（确认删除/取消）。实测编辑 `F03 modal task`→`F03 modal edited`、优先级低、项目运维平台：`12-edit-modal.png`、`14-crop.png`、`15-after-edit.png`；查库标题/priority=low/projectId=p-a 更新。删除确认弹窗 `20-delete-confirm.png`，确认后查库该行消失（总数 7、仅剩 F03 quick add） |
| 完成 / 筛选 / 搜索 / 排序 | 勾选完成落库；状态下拉筛选；搜索过滤；排序下拉 | 点击行复选框调 core `update_todo`：查库 `completed=1` 且 `completedAt` 写入；状态下拉「已完成」→ `18-filter-completed.png` 显示两组已完成；搜索 `F03` → `22-crop.png` 只显示匹配行并隐藏已完成折叠区；排序「按优先级」→ `24-crop.png` 商城项目高优先级行提前；全部走 `todo_state::query_todos` |
| 数据契约 / 单测 | 字段名/类型/枚举与 core 一致；纯逻辑单测 | `TodoItem`/`TodoForm` 增加 `project_id`（`projectId`）；`add_todo` 写 `text/priority/dueDate/tag/description/projectId/repeatType`，`update_todo` 走 PATCH；新增单测 `project_grouping_orders_known_projects_then_unknown_then_ungrouped`、`due_label_formats_today_tomorrow_yesterday_and_overdue`、搜索包含 tag 断言；`cargo test -p desktop-gpui --offline` **126 passed / 0 failed / 3 ignored**；debug 构建 `target/debug/desktop-gpui`（mtime `2026-12-30 18:22:05`，sha256 `abd6d78e38a703a78586d96e1118c796e6a644b0ed0411ff8acf9c3d59998708`） |
| Demo 钩子干净进程直达 | 页面 / 新增 / 编辑 / 删除确认 hook 新进程直接到达 | `SUPERTOOL_LITE_M4_DEMO=todos` / `ALIGN_DEMO=todos` / `P4_DEMO=todo-dark` 直达页；`ALIGN2_DEMO=todo-form`、`P4_DEMO=todo-add-form` 直达空白新增 Modal；`P4_DEMO=edit-task-form`（兼容 `todo-edit-form`）直达编辑回填 Modal；`P4_DEMO=todo-delete-confirm` 直达删除确认。均 clean 进程启动无 panic，截图 `/tmp/f03-verify/shots/hook-todo-form.png`、`hook-edit-task-form.png`、`hook-todo-add-form.png`、`hook-todo-delete-confirm.png`；`M4` 首屏已去掉旧自动展开子任务干扰 |
| 隔离实测环境 | 隔离 HOME/XDG/数据目录，不碰生产库 | `/tmp/f03-verify/`（`HOME=/tmp/f03-verify/home`、`SUPERTOOL_LITE_DATA_DIR=/tmp/f03-verify/lite-data`、Xephyr `:108`、xdotool 真实点击）；生产库 `~/.supertool/supertool.db` 仍 `684032 / 1798387157`；未 commit/push、未改 Cargo version、未打包/安装 deb |

**已知近似 / 本轮未含的原版扩展（如实保留；G12 更新）**：
1. （G12 已落地）TodoItem 展开详情（描述/详细描述 Markdown/标签/截止/优先级/项目/重复/子任务/编辑详情）、批量多选与「完成 (N)/删除 (N)」批量条+居中删除确认、导出菜单（JSON/Markdown/Word 真实文件）、键盘导航（↑↓/Enter/Space/Del/1-3 + 提示条）均已实现，验收 `/tmp/qa-G12-todo/REPORT.md` PASS；仍未做：core 无评论/协作字段表（未伪造评论模块）、拖拽排序仅 `todo_state::reorder_todos` 纯函数/单测未见 UI 接入。
2. 行内 `☰/✎/×` 图标按钮常驻（原版编辑/删除 hover 才显示），GPUI 0.3 无行级 hover 显隐状态；与 §15 已批准放行的配置叶按钮属同一限制。
3. 编辑弹窗复用新增 Modal 字段集合（含重复下拉，编辑时按 PATCH 不改已有循环规则）；原版编辑为 TodoItem 内联四列表单，本轮按派单要求统一改居中 Modal。
4. （0.11.11 已修复）清空项目时 Lite 传 `""` / 原版传 `null`，core `add_todo/update_todo` 均归一化为 NULL；新增单测 `todo_project_id_empty_or_null_stored_as_null`。
5. 截止日期为 `Input` 文本框（占位 YYYY-MM-DD），未接原生 OS 日期选择器；与 GPUI 现有表单控件一致。
6. （0.11.11 已补齐）原版主列表底部「清空已完成」入口：有已完成任务且筛选=全部时显示右侧 ghost 按钮，点击弹 420px 居中确认 Modal（确认清空/取消），确认调用 core `delete_todos_many` 真实删除；（G12 已补齐）批量多选/详情/导出菜单/键盘导航见上方第 1 条，仍未做项以第 1 条为准。

## 21. 设置 `/settings`（F08 dev 整改）：对齐 `SettingsView.vue`

> 集成返工说明：本轮仅基于最新主工作区文档重排 §2.7 并将 §21 插到 §19 之前，消除与并行 F07 §20（EOF 追加）的 `LAYOUT-GAP-MATRIX.md` 三路合并冲突；未改 F08 代码/二进制（QA 第 1 轮 PASS）。

> 本轮只做设置页，debug 二进制自测，不打包 deb / 不改 `Cargo.toml` version；QA 已 PASS。

| 项 | 原版骨架 / 要求 | Lite 实现与实测证据 |
|---|---|---|
| PageHeader + 页内 Tabs | PageHeader 偏好/设置/配置应用偏好；`tabs tabs-bordered`：通用/通知/快捷键/AI 模型/数据与维护/远程访问/关于 | `settings-header`（`settings-eyebrow/title/subtitle`）与 `settings-tabs`（`settings-tab-0..6`）均带 Tabler 内嵌 SVG 图标，激活态主色下划线；7 Tab 顺序与派单一致。`SettingsTab::ALL` 单测锁定 key/label 顺序 |
| 通用 Tab · 主题色板 | 3 色块 + 名称 + 选中 ✓ 色板卡片，切换实时生效并持久化 | `settings-theme-grid` 渲染原版 `themeOptions` 全量 10 套（含 `supertool/cyber/obsidian/ocean/aurora/daylight/sand/mist/cupcake/sunset`，源码旧注释写「7 套」但实际 10），每卡片 3 色块+名称+✓；`ui_style::THEME_PRESETS` 与 `theme::apply_theme_with_prefs` 贯通 10 套色板并同步 gpui `Theme` 与背景/卡片/边框/文字/主色 token。实机 xdotool 点击「深海」色板：截图 `/tmp/lite-F08-settings/shots/02-general-ocean-click.png` 立即变为深海配色并提示「已切换主题：深海（已保存）」；`lite_settings.json` 写入 `"theme":"ocean"`，隔离库 `settings` 表 `theme=ocean`；另起全新进程（`P4_DEMO=settings-data` / `settings-remote` / `settings-about`）仍保持深海配色，证明重开保持 |
| 通用 Tab · 语言与终端 | 语言行下拉（中文/English）；不丢原有终端字号 | `settings-language-select` 标准 Dropdown（中文/English，选中写 `lite_settings.json` + `settings.language`）；保留 `settings-terminal` 终端字号按钮行（`term-font-0..4`，仍发 `TerminalFontSizeEvent`） |
| 通知 Tab | 提醒时间下拉/自定义分钟/提示、免打扰时段开关+起止时间、每日总结开关+时间、已完成任务静音、测试通知 | 全部卡片与控件齐备（`notif-*`），标准 Dropdown + Switch + Input；提醒时间落 `settings.reminder_time`，扩展项落 `settings.notification_settings` JSON。实机点击免打扰开关后查库：`notification_settings` 含 `quietHoursEnabled:true,quietHoursStart:"22:00",quietHoursEnd:"08:00"`；重启新进程（`P4_DEMO=settings-notifications`）截图 `/tmp/lite-F08-settings/shots/10-notifications-after-restart.png` 显示开关开启且时间输入仍为 22:00/08:00；测试通知调用系统 `notify-send`，失败时如实报「通知不支持或发送失败」不做假成功 |
| 快捷键 Tab | 15 项默认快捷键列表、点击键位框后按新快捷键修改、冲突确认、单项恢复默认、恢复全部默认（确认弹窗） | `shortcuts-root` + 15 行 `shortcut-row-*`，点击键位框聚焦捕获 `KeyDownEvent` 并格式化 `CmdOrCtrl/Shift/Alt+Key`，冲突弹居中 Modal，恢复全部弹居中确认 Modal；落库 `settings.shortcut_<key>` 与 `settings.shortcuts` JSON；单测校验默认表与 JSON 往返 |
| AI 模型 Tab | 说明卡、当前模型下拉、提供商列表（编辑/删除/模型表/设为当前/测试）、新增/编辑内联表单（名称/协议下拉/地址/apiKey/模型多行+上下文/输出档位/识图/启用）、保留原有 AI 提示词参数 | 全部原生实现（`ai-intro`、`ai-current-model`、`ai-provider-*`、`ai-form-*`、`settings-ai-prefs`）；协议用标准 Dropdown（OpenAI 兼容 / Anthropic），模型窗口/输出档位按钮，保存走 core `save_ai_provider`（密钥掩码/`__clear__` 语义对齐），测试走 core `assistant_model_ops::test_ai_model`；实机点击「新增提供商」截图 `/tmp/lite-F08-settings/shots/11-ai-form.png` 正常展开内联表单无 panic |
| 数据与维护 Tab | 数据备份 + 加密密钥 + 磁盘清理 + 审计 | 同页四卡：数据备份（`完整备份 (.stbackup)` 走 core 导出到隔离 `exports/`、`导入备份…` 居中 Modal 选择 .stbackup + 覆盖/合并、自动备份开关/频率/时间/目录落 `auto_backup_*`）、加密密钥（只读查看当前密钥/复制/显隐，内置/自定义 badge）、磁盘清理（/tmp 安全校验、异步扫描进度、勾选、二次确认居中 Modal）、操作审计（刷新/导出脱敏 CSV/最近 8 行）；保留原 `settings-isolation`/`settings-import` 隔离目录与生产库快照导入卡片 |
| 远程访问 Tab | 远程访问卡（状态/警告/后端不可达提示）、TOTP 卡 | 远程访问卡真实探测 `127.0.0.1:14200`：不可达时展示与原版一致的安全警告 + 「无法连接后端服务，状态未知…」错误条 + 重新检测按钮（真实 TCP 探测，无 mock 按钮）；TOTP 卡如实说明 Lite 单机无登录会话可绑定，由原版 Web 端承接。截图 `/tmp/lite-F08-settings/shots/07-remote.png` |
| 关于 Tab | 应用版本/数据目录 + 技术栈 badge 行 | 版本取 `env!("CARGO_PKG_VERSION")`，数据目录为隔离数据目录，技术栈 badge 行 `GPUI 0.3 / Rust / supertool-core / SQLite / Tokio / Tabler Icons`；截图 `/tmp/lite-F08-settings/shots/08-about.png` |
| Demo 钩子 / 隔离环境 / 单测构建 | 干净新进程可达；`cargo test` 全绿 + debug 构建；隔离 HOME/XDG/DATA、Xephyr `:108`、不碰生产库 | `shell.rs` 新增 P4 钩子 `settings-{general,notifications,shortcuts,ai,ai-form,data,remote,about}` 与 `settings-theme-<id>`（ALIGN2 同步 `settings-*`）；本轮全部截图在 `/tmp/lite-F08-settings/shots/`（01~11），隔离 env `HOME=/tmp/lite-F08-settings/home`、`XDG_*` 独立、`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-F08-settings/data`、Xephyr `:108`；`cargo test -p desktop-gpui --offline` **137 passed / 0 failed / 3 ignored**；`cargo build -p desktop-gpui --offline` 成功，debug 二进制 `target/debug/desktop-gpui`（size `1420660224`，mtime `2026-12-30 22:27:42`，sha256 `6a332d86d4ed9fa36007055b04bb99f55de8c9446bdf646088ad0da29cb4e3e3`）；生产库 `~/.supertool/supertool.db` 仍 `684032 / 1798387157`；未 commit/push、未改 Cargo version、未打包/安装 deb |

**已知近似 / 本轮未原生实现（如实保留）**：
1. 原版桌面另有「账号管理」Tab（Web 账号/角色 CRUD）；首次派单明确列出的 7 Tab 未含该项，Lite 单机无登录账号体系，故本轮未渲染该 Tab（原版后台账号能力由原版 Web 端承接）。
2. 远程访问配对/二维码/公网隧道与登录二次验证（TOTP）依赖原版运行中的本机 Web 服务与登录会话，Lite 无内嵌 Web 14200/登录体系，按原版「后端不可达」与 TOTP 说明状态如实展示，不伪造在线状态或假按钮。
3. 加密密钥卡仅提供查看当前密钥/复制/显隐；密钥轮换需写生产数据目录 `.encryption_key`，为遵守隔离安全边界未在 Lite 提供写操作（卡片注明由原版执行）。
4. 语言下拉持久化偏好（`zh-CN`/`en-US` 落 JSON+settings 表），原生 Lite 界面文案仍以中文为主，未全套 i18n 翻译。
5. （G13 已落地）AI 模型 Tab 末尾新增「助手技能」卡（对齐 `AssistantSkillsSettings.vue`）：真实列表/新增/编辑/删除确认/恢复默认确认/启停走独立 `assistant_set_skill_enabled`（不清 `builtinVersion`）/空态恢复，验收 `/tmp/qa-G13-settings-ai-skills/REPORT.md` PASS；提供商/模型/当前模型/测试/原有提示词参数保持。
6. 数据与维护 Tab 将原分散独立页的高频能力收进同页卡片；完整备份任务/历史/恢复等更全功能仍保留在既有独立「数据备份」「磁盘清理」「操作审计」菜单页，不丢原有入口。
7. （0.11.11 修复）初始状态栏模板遗留文案「只读展示，点击按钮前不会修改任何数据」已改为「就绪」；操作后仍显示真实结果。

## 19. 数据库 `/database`（F04 dev 整改）：对齐 `DBManager.vue` + `ConnectionTree.vue` + `SqlEditor.vue` + `DataGrid.vue` + `ConnectionForm.vue`

> 本轮只做数据库页，debug 二进制自测，不打包 deb / 不改 `Cargo.toml` version；待协调者/QA 独立复跑核验，不自称完全对齐。

| 项 | 原版骨架 / 要求 | Lite 实现与实测证据 |
|---|---|---|
| 顶部 Navicat 工具条 | 图标在上文字在下的 `ng-toolbar`；按连接类型切换动作（关系型：查询/结构同步/数据同步/备份；Redis/ES 对应管理器）；右侧连接状态点/名称/类型 | `db-ng-toolbar`：自定义 Tabler 轮廓图标 `pencil/package/archive/key`+`devtools/database/servers/mfa/log-aggregator`；未选连接显示「从左侧选择一个连接以启用工具栏」；选中连接后按 sqlite/mysql/postgres 显示 4 动作，Redis 显示管理器/控制台/消息队列，ES 显示 ES 管理器；右侧圆点+连接名+类型大写；截图 `/tmp/lite-F04-database/shots/03-query-users.png`、`/tmp/f04-verify/shots/03-after-connect.png` |
| 双栏工作区 + 左树拖拽 | 左连接/库表树默认约 288px（220–500px 可拖）+ 右上方多标签 SQL 编辑器/下方 DataGrid + 固定分页；不得全宽纵向堆叠、不得拖拽残留 | `db-main-split` 根 `overflow_hidden`，左 `db-left-tree` 默认 288px，4px `db-split-handle`（空 `DbResizeGhost`，不产生拖拽文字残留）；拖拽偏移用 `DbResizeDrag { grab_offset }`（首个 move 偏移钳制到 4px 句柄内，按 `pointer - (bounds_left - tree_width) - grab_offset` 反算并 `clamp_tree_width(220..500)`）；实测拖拽 288→约 466px，无残留标签；左侧头部连接计数/+、搜索框（`搜索对象...`）、连接行（chevron/文件/数据库图标/名称/审核锁/编辑/删除）与激活连接下方数据库路径/表 N/表行（查） |
| 右侧多标签 SQL 编辑器 | Navicat 页签条 + SqlEditor 头部连接徽标/执行/格式化/清空 + 编辑器 + 状态条；默认只读/解锁写保留 | `db-sql-tabs` Navicat 页签（图标+标题+×，激活页顶部主色高亮线+`+` 新建）；`db-editor-block` 头部连接徽标（按类型图标）+只读/写解锁提示 + 执行/格式化/清空；`Editor`（tree-sitter-sql）与底部状态条（耗时/行数/已执行 SQL/字符数/行数）；`sql-run` 优先执行选区否则全文 |
| DataGrid + 固定底部分页 | 下方结果表 + 固定分页（总数/范围、每页 50/100/200/500 下拉、首页/上一页/下一页/末页、统计总行数、导出 CSV、历史/收藏） | `db-results` 内 `DataTable` 服务端分页；底部 `db-footer` 固定在右工作区底部：`db-status-bar`（状态/耗时/分页保护/CSV 路径）与 `db-pager`（`page-status`、每页标准 `Dropdown` 50/100/200/500、首页/上一页/下一页/末页、统计总行数、导出本页 CSV、历史/收藏）；查询 `SELECT * FROM "users"` 实跑 3 行 × 5 列（`/tmp/lite-F04-database/shots/03-query-users.png`） |
| 表查询按钮 / SQL 包装修复 | 左树点表「查」应真实执行并回填编辑器；不得被只读拦截或 SQL 语法错误 | 修复两处真问题：① `insert_table_sql` 直接 `run_sql_impl(sql)`（避免下一帧才回填编辑器导致空 SQL 被只读拦截），`set_editor_sql` 改 `pending_editor_sql` 在 render `defer_in` 回填（同步修 demo `Query` 步骤直接执行）；② `db_sql::trim_trailing_semicolon` 原用清理后文本最后非空白下标切原 SQL，会把末尾字符串/引号标识符（如 `SELECT * FROM "users"`）截断导致 `near ")"` 语法错误——改为逐字节扫描保留字符串/引号标识符 token，仅忽略注释与尾部分号；新增回归断言（`SELECT * FROM "items";`、`SELECT 'abc'`）。实机点表「查」后编辑器回填 `SELECT * FROM "users"` 并显示 Alice/Bob/Carol 3 行 |
| 新增/编辑连接居中 Modal | 居中 520px 两列：连接名称* / 数据库类型*；SQLite 单列路径+选择；其他类型主机/端口、用户名/密码(眼睛)、数据库名、SQL 执行审核；底部右对齐测试连接/取消/保存 + 结果条 | `modal_overlay("db-conn-form-overlay", card("db-conn-form").w(px(520.)))`：标题栏图标+标题+×；行1 `连接名称 *` / `数据库类型 *` 标准 `Dropdown`（MySQL/PostgreSQL/Redis/SQLite/Elasticsearch，非 chips/非手敲英文）；SQLite 行路径 `Input` + `选择` 按钮（`db-browse-sqlite` 系统文件选择）；非 SQLite 行主机/端口、用户名（Redis 隐藏）/密码（`masked(true)` + `Input::mask_toggle()` 眼睛）、数据库名（Redis/ES 隐藏）、Redis 数据库索引、警告描边面板「SQL 执行审核」Checkbox；底部右对齐 `测试连接 / 取消 / 保存`（`db-conn-test-form`/`db-conn-cancel`/`db-conn-save`）+ 结果条 `db-conn-test-result`（成功绿「✓ 连接成功！」/失败红「! 连接失败: …」，长错误截断防溢出）；编辑模式复用同一 Modal 并回填名称/类型/主机/端口/用户名/数据库名/索引/路径/审核（密码留空不回显），删除改居中 400px 确认 Modal（`db-conn-del-overlay`） |
| 演示钩子与干净进程点击 | 点击 + 新增 及 `db-form` 钩子真正打开 Modal，不得只落综合看板/概览 | `shell.rs`：`SUPERTOOL_LITE_ALIGN2_DEMO=db-form`（兼容 `db-conn-form`/`database-form`）与 `SUPERTOOL_LITE_P4_DEMO=db-form` 均 `open_nav(NavId::Database)` 后直接 `database_view.open_add_conn(cx)`（去掉原有 defer_in 造成的不弹窗/只落页）；实机隔离环境 clean 进程两钩子均打开 520px Modal（截图 `/tmp/lite-F04-database/shots/04-hook-align2-db-form.png`、`05-hook-p4-db-form.png`）；点击左树 `+` 同样打开 |
| 数据契约 / CRUD 实测 | 字段名/类型/枚举与 core 一致；连接 CRUD/测试连接真实落库临时 SQLite，不碰生产库 | `DbConnectionConfig`/`db_connections` 字段 `id,name,type,host,port,username,password,dbName,dbIndex,path,createdAt,updatedAt` 契约保持不变；`DbForm` 增 `db_index`/`requires_approval`，支持 MySQL/PostgreSQL/Redis/SQLite/Elasticsearch 与默认端口 3306/5432/6379/9200；`requiresApproval` 按原版存 `settings.db_connections` JSON（表无该列），保存后回写 settings；`open_edit_conn`/`load_connections` 合并 settings 中审核标志。隔离环境实测：新增 SQLite `F04 SQLite New`（`/tmp/f04-verify/data/new.db`）测试连接成功并保存→`db_connections` 出现行（path 正确）；编辑改名 `F04 SQLite Edited` 查询仍保留同 id；新增 MySQL `F04 MySQL Approval`（host 127.0.0.1 port 1 root/demo）→测试连接失败红条、保存后 `requiresApproval=true` 落 settings 且密码加密；编辑回填审核勾选/密码空白；删除确认后表行删除；截图 `/tmp/f04-verify/shots/06-conn-modal-default.png`、`08-modal-sqlite.png`、`12-test-success.png`、`14-edit-modal.png`、`16-test-fail.png`、`18-edit-mysql-prefill.png`、`19-delete-confirm.png`；新连接保存后自动选中连接（对齐原版 `handleSaveConnection`） |
| 集成冒烟启动（守卫） | 独立 `SUPERTOOL_LITE_DATA_DIR` + `SUPERTOOL_LITE_P4_DEMO=""` 启动需输出 `CoreService 就绪` 并在 30s 内干净退出（EXIT=0），不得超时 | 根因：`main.rs` 原无条件进入 GPUI 窗口事件循环常驻，集成冒烟 `EXIT=124`。修复 `integration_smoke_mode()` 仅在 `P4_DEMO=""` 且数据目录名为 `integrate-smoke-*` 时，完成 CoreService 初始化并打印 `CoreService 就绪` 后干净 `return`（正常启动 / QA 隔离环境 / 所有 demo 钩子均不命中；新增单测覆盖 5 组正反例）；实测完全同守卫命令（`SUPERTOOL_LITE_DATA_DIR=/tmp/integrate-smoke-F04-database SUPERTOOL_LITE_P4_DEMO=`，`timeout 30`）**EXIT=0**（0.085s，输出 `CoreService 就绪` + `集成冒烟自检通过，干净退出`）；随后隔离 `:104` 复跑 `P4_DEMO=db-form` 仍正常打开 520px 新增连接 Modal（截图 `/tmp/lite-F04-database/shots/06-r2-hook-p4-db-form.png`） |
| 单测 / 构建 / 隔离环境 | `cargo test -p desktop-gpui --offline` 全绿 + `cargo build` debug；隔离 HOME/XDG/SUPERTOOL_LITE_DATA_DIR，独立 Xephyr `:104`，不碰生产库 | `cargo test -p desktop-gpui --offline`：**127 passed / 0 failed / 3 ignored**（db_conn_state 扩类型/默认端口/测试不要求名称/redis dbIndex 断言；db_state 增 requiresApproval/dbIndex 解析断言；db_sql 增引号标识符/尾部字符串包装断言；main 增集成冒烟环境判定正反例）；`cargo build -p desktop-gpui --offline` 成功；debug 二进制 `target/debug/desktop-gpui`（mtime `2026-12-30 20:11:37`，size `1407335200`，sha256 `b8387237354a3adbec16521e92603834e9aacbc00f8ed1aa2d9ef567a6184459`）；最终自测隔离环境 `/tmp/lite-F04-database`（`HOME`/`XDG_*` 独立、`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-F04-database/data`、Xephyr `:104`），临时 SQLite 库 `/tmp/lite-F04-database/{test.db,new.db}`；未改 Cargo version / 未打包安装 deb；生产库 `~/.supertool/supertool.db` 未触碰（`684032 / 1798387157`）；未 commit/push |

**已知近似 / 本轮未原生实现（如实保留；G14 更新）**：
1. （G14 已落地）工具条「结构同步 / 数据同步 / 备份」已原生实现（SQLite 结构同步 5 步真实改目标库、数据同步字段映射+清空目标逐行一致、DB 备份真实 `.nb3` 落盘/校验/可回放，验收 `/tmp/qa-G14-db-sync-tree/REPORT.md` PASS）；Redis「管理器/控制台/消息队列」、ES「ES 管理器」仍仅明确提示「由原版 SuperTool 承接」（不做 mock），非 SQLite 备份明确提示仅支持 SQLite。
2. （G14 已落地）左侧树已扩展为连接→库/schema→表/视图→表→列(类型/PK/NOT NULL)/索引，并新增表结构独立 Tab（字段/索引/建表 SQL/刷新）；仍保留：MySQL/PostgreSQL 多库/schema/视图树更完整交互、Redis 键树/ES 索引管理（边界承接）、右键菜单/拖拽/多选未原生实现。
3. 连接 Modal 居中于数据库页内容区（与 §17/§18 同 GPUI 模态模式，遮罩覆盖内容区，不含左侧全局侧栏），非原版 `fixed inset-0` 全窗口居中。
4. `db-form` 干净进程钩子在首帧前直接打开 Modal 时，输入框尚未经过 `ensure_conn_inputs` 回填队列，主机/端口显示占位符（点击 `+` 的正常路径会预填 `127.0.0.1:3306`）。
5. DataGrid 保留 Lite 服务端分页（50/100/200/500）与当前单元格渲染；原版列头排序/列筛选/行内编辑/新增行/批量删除/导入导出与完整版 SQL 历史/收藏仍未原生实现（G14 未扩展该部分，仅保留 Lite 既有历史/收藏面板能力）。
6. SQL 编辑器未做原版 highlight.js 分层语法高亮叠加（采用 tree-sitter-sql `Editor`），未提供原版全屏/清空历史入口。
7. 密码眼睛复用 gpui-component `Input::mask_toggle()`（真实掩码/明文切换）；`requiresApproval` 按原版只落 `settings.db_connections` JSON，不新增 `db_connections` 表列。
8. （0.11.11 修复）`load_connections` 载入前调用 `CoreBridge::sync_settings_db_connections`：原版独有/导入库里只存在于 `settings.db_connections` 的连接会以加密密码幂等补进 `db_connections` 表（已存在不覆盖），连接/编辑/测试均可按表主键工作；新增隔离库单测断言补行、加密可解与幂等。

## 25. 全局壳层与通用弹窗收口（F12-shell dev 整改）：对齐 `MainLayout.vue` / `TabBar.vue` / `PageHeader.vue` / `Modal.vue`

> 本轮只做全局壳层与通用组件收口（`shell.rs` / `icons.rs` / `ui_style.rs` / 各主页面 PageHeader 与 Modal 调用点），未新增模块功能；仅产出 debug 二进制（未打包/安装 deb、未改 `Cargo.toml` version），待 QA 独立复跑核验。

| 项 | 原版骨架 / 要求 | Lite 实现与自测证据 |
|---|---|---|
| 品牌区与 zap 图标 | 原版 `MainLayout.vue` 品牌区：`h-14`，`SvgIcon name="zap" :size="16"` + `SuperTool` / `运维工具箱` + 折叠按钮 | 校正 `assets/icons/zap.svg` 为原版 `SvgIcon.vue::zap` 闪电多边形（不再使用 Tabler bolt 线性路径，`icons.rs` 单测锁定 polygon/currentColor）；品牌 chip 改用主题主色 `primary/15`；展开态副标题改回「运维工具箱」、折叠按钮改为 `chevronLeft` 图标；折叠态点击品牌图标展开。截图 `/tmp/lite-F12-shell/shots/11-sidebar-collapsed.png`、`12-sidebar-expanded.png` |
| 侧栏底部双图标按钮 | 原版底部工具条：两个等宽 `h-8` 图标按钮（`grid` 更多功能（含设置）进入 `/more`、`bot` AI 配置助手进入 `/assistant`），图标 chip 20×20 带导航色底，激活态高亮 chip | `lite-sidebar-footer` 改为仅图标双按钮：`footer-settings`（更多功能（含设置）→ `NavId::MoreHub`）与 `footer-assistant`（AI 配置助手 → `NavId::AiChat`）；图标使用原版 `SvgIcon.vue::grid` / `bot` 路径（`footer_icon` 单测），chip `20×20` 使用 `nav_chip_bg`/`nav_icon_color`，激活态按当前主 Tab 高亮，hover 为原版低透明度前景底；折叠为 68px 时纵向排列。实机点击 `/more` 进入更多功能并高亮激活 chip：`02-morehub-footer.png`、`02b-morehub-nohover.png`、`13-footer-hover.png` |
| 40px TabBar 标签图标 | 原版 `TabBar.vue`：`h-10`（40px）标签栏，每个标签 pill 带对应 `viewId` 图标（14px，按导航色着色）、文案与关闭 × | `lite-tabbar` 改为 40px 自绘标签栏：每个标签按 `NavId::view_id()` 映射对应 Tabler/原版图标（dashboard/todo/im/servers/cicd/log-aggregator/nginx/database/devtools/notes/git/mfa/vpn/assistant/more/settings 及 projects/accounting/weekly-report/alert/data-backup/disk-cleaner/audit/terminal），30px pill、激活态卡底/边框、关闭按钮保留 `close-tab-*` id；实机 `ALIGN2_DEMO=tabs` 截图 `01-tabs.png` 显示综合看板/任务/服务器/数据库四个标签均有对应图标，折叠/展开截图 `11-sidebar-collapsed.png` 同步验证 |
| 各主页面 PageHeader 统一 | 原版 `PageHeader.vue`：左 eyebrow（10px/大写/35% 前景）+ 标题（22px/700）+ 副标题（13px/50% 前景）+ 可选 36×36 图标 chip；右侧 actions 换行排列、主按钮在右侧 actions 区 | `ui_style.rs` 新增共享 `page_header(...)`（含 `eyebrow_c`/`subtitle_c`），统一结构/字号/间距并保留各页既有根 id 与关键子 id；已迁移主页面：任务、服务器、设置、企业记账、Git 仓库、告警、数据备份（download 图标）、MFA、Nginx、笔记（file 图标）、开发工具（portal/工作区，tool 图标）、项目、VPN、周报、操作审计、磁盘清理、更多功能（并按原版改回 eyebrow 工具箱 / 标题 更多功能 / 副标题）、CI/CD 一键部署页（补 CI/CD eyebrow）；服务器页头右侧 `+ 添加服务器` 主按钮保持在 actions 组首位，记账 `+ 新增凭证` 主按钮在 actions 中。实机截图 `01-tabs.png`（服务器）、`04-todo-add-form.png`（任务）、`05-accounting-form.png`（记账+页头）、`07-git-add-form.png`（Git）、`09-settings-general.png`（设置）、`02b-morehub-nohover.png`（更多功能） |
| Modal 遮罩 / 右上角 × / 右下按钮统一 | 原版 `Modal.vue`：全遮罩、标题栏右上角 × 关闭、底部 `modal-action` 右对齐（取消在左、主/危险按钮在右） | `ui_style.rs` 统一 `modal_overlay`（`occlude()` 阻止穿透 + 0.5 遮罩）、`modal_card`（12px 圆角/base-100/边框）、`modal_header`、`modal_footer`（右下对齐）、`modal_title`、`modal_close_btn`；统一改造/补齐：任务新增编辑与删除确认、综合看板快速待办、日志预设与删除确认、数据库连接表单与删除确认、服务器表单/分组、记账各弹窗与通用确认、告警新增编辑与删除确认、备份表单与确认（内联确认条→居中弹窗）、MFA 表单与删除确认、项目表单、Nginx 重载确认（内联→居中弹窗）、磁盘清理确认（内联→居中弹窗）、笔记删除确认（内联→居中弹窗）、VPN 确认（内联→居中弹窗）、设置快捷键冲突/恢复默认/备份导入/磁盘清理确认、CI/CD 切换仓库/删除分组/分组弹窗/部署确认均改为标题栏 + 右上角 × + 右下按钮。截图 `03-settings-ai-form.png`、`04-todo-add-form.png`、`05-accounting-form.png`、`06-servers-form.png`、`07-git-add-form.png`、`08-logs-preset-form.png`、`10-ai-modal-closed.png` |
| 清掉已完成页残留内联表单展开态 | 设置 · AI 模型 Tab 原新增/编辑提供商为内联展开卡片（违反「禁内联横条/内联表单替居中弹窗」） | 移除设置页 `render_ai` 中的内联 `ai-form` 卡片，抽出 `SettingsView::render_ai_form_modal` 居中 Modal（`ai-form-overlay`，640px，右上角 ×，主体内部滚动，底部右下「取消 / 保存」），保留全部字段 id 与保存/校验逻辑；同时把备份/告警/笔记/VPN/Nginx/磁盘等内联确认条改为居中弹窗。实机 `P4_DEMO=settings-ai-form` 截图 `03-settings-ai-form.png`（居中弹窗，无内联卡片），点击右上角 × 后回到 AI 模型 Tab 且无内联表单残留：`10-ai-modal-closed.png` |
| 干净进程 / 隔离环境 / 构建自测 | debug 二进制自测，隔离 HOME/XDG/数据目录，独立 Xephyr `:1012`，不碰生产库 | 自测环境 `/tmp/lite-F12-shell`（`HOME=/tmp/lite-F12-shell/home`、`XDG_*=/tmp/lite-F12-shell/xdg-*`、`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-F12-shell/data`、Xephyr `:1012`、`WAYLAND_DISPLAY` 取消后走 X11）；干净进程钩子实机验证：`ALIGN2_DEMO=tabs`、`P4_DEMO=settings-ai-form`、`todo-add-form`、`accounting-form`、`servers-form`、`git-add-form`、`logs-preset-form`、`settings-general`，以及真实点击页脚更多、折叠/展开侧栏、关闭 Modal，均无 panic / 无 Duplicate a11y id；`cargo test -p desktop-gpui --offline`：**158 passed / 0 failed / 3 ignored**；`cargo build -p desktop-gpui --offline` 成功，`target/debug/desktop-gpui`（size `1458565656`，mtime `2026-12-31 00:53:38 +0800`，sha256 `489559d7ef0b7d70b842be9fa5fb5126361bcc5209abd3b6a254734a4fc136fc`）；生产库 `~/.supertool/supertool.db` 仍 `684032 / 1798387157`；未 commit/push、未改 Cargo version、未打包/安装 deb |

**已知近似 / 本轮未含（如实保留）**：
1. Modal 遮罩范围：服务器表单/分组与 CI/CD 弹窗由 `LiteShell` 根层渲染，遮罩覆盖侧栏+标签栏+内容区；其余页面弹窗仍由各视图根层渲染，遮罩覆盖页面内容区（标签栏与左侧全局侧栏不压暗），沿用前序 §17–§21 已记录的 GPUI 模态近似，未在本轮逐一搬到全局根层。
2. 侧栏底部双图标按钮改为自绘按钮以对齐原版 hover/激活 chip 视觉，未接 GPUI 原生悬浮 tooltip（原版 `title` 提示文案未以 tooltip 显示）；功能点击（更多 / AI 助手）均真实可用。
3. 非激活标签的关闭 × 常驻显示（原版 hover 才显隐；GPUI 0.3 无 group-hover 条件显隐），激活标签加边框/卡底近似原版 pill 阴影。
4. Git 仓库的高级管理弹窗（比较、Blame、推送、变基等）沿用原有紧凑内容布局（仅共用 `modal_overlay` 的遮罩/occlude 与既有标题栏，未逐个重写为统一 `modal_header` 头部）；本轮优先收口主页面及 F02–F08 已完成页的通用 Modal。

### 25.1 Round 2 增量修复（QA BUG-1）：设置 · AI 模型供应商 Modal 表单状态重置/回填

> 仅修复 QA 报告唯一阻塞缺陷 BUG-1（设置 → AI 模型 → 新增/编辑提供商 Modal 字段未重置/未回填、跨弹窗串值）；已通过项未重写，未改其他视图与壳层。

| 项 | 失败场景 / 修复动作 | 实机复测证据 |
|---|---|---|
| 根因与修复 | 原 `SettingsView::set_input` 在点击/异步回调里通过保存的 `AnyWindowHandle` 调 `InputState::set_value`，程序化写入不稳定落库；`open_ai_form` 的字段重置/回填未在弹窗打开帧生效，导致上次编辑值残留到新增弹窗或 A 供应商值串到 B。改为新增 `pending_inputs: RefCell<Vec<(Entity<InputState>, String)>>`：`set_input` 只入队，`render` 拿到当前 `&mut Window` 后统一 `set_value`，在渲染 Modal 前应用；`open_ai_form` 保持对所有 `AI_MAX_MODEL_ROWS` 行（含隐藏行）逐项重置为默认值/回填，并同步清空 apiKey 输入、清空已存清空标志、回填 `protocol`（触发 `needs_dropdown_sync`）、`enabled` 与 `vision`。 | 源码只改 `desktop-gpui/src/settings_view.rs`（+此矩阵记录）。 |
| QA 失败用例复现 | 隔离环境（`/tmp/lite-F12-shell`，Xephyr `:1012`，HOME/XDG/`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-F12-shell/data` 独立，`WAYLAND_DISPLAY` 取消走 X11）按 QA 路径实测：1) 打开新增提供商：名称/模型 ID/显示名为空占位符、接口地址 `https://`、上下文窗口 `131072`、单次输出上限 `8192`；2) 保存 A（自定义上下文 `65536`、输出上限 `4096`、apiKey `sk-f12-secret`）→ 编辑 A：名称/URL/模型 ID `65536/4096` 完整回填，apiKey 显示已存掩码提示；3) 关闭 × 后点新增：字段恢复空/默认 `131072/8192`，无 A 残留；4) 新增并保存 B（`131072/8192`、显示名 `B Label`）→ 编辑 B：仅显示 B 的值，无 A 串值；5) 编辑 A 不改值直接保存：库中 A 仍为 `65536/4096`、apiKey 与 B 记录均保持不变。 | 截图：`/tmp/lite-F12-shell/shots/bug1-01-new-default.png`、`bug1-04-edit-prefill.png`、`bug1-05-new-after-edit.png`、`bug1-17-edit-b-correct.png`、`bug1-18-b-saved-unchanged.png`；隔离库核对 A `qa-model 65536/4096`、B `b-model 131072/8192`，运行日志无 panic / 无 Duplicate a11y id。 |
| 单测 / 构建 / 安全边界 | 重新执行全量测试与 debug 构建；不碰生产库、不打包/安装 deb、不改 Cargo version、不 commit/push。 | `cargo test -p desktop-gpui --offline`：**158 passed / 0 failed / 3 ignored**；`cargo build -p desktop-gpui --offline` 成功，`target/debug/desktop-gpui`（size `1458563696`，mtime `2026-12-31 02:02:50 +0800`，sha256 `7ef2795ec90f4187eeee8b1230182525201a17b37324c3afe2cbdec9bd628126`）；生产库 `~/.supertool/supertool.db` 仍 `684032` / mtime `1798387157`。§25 既有 4 条已知近似保持不变。 |

### 25.2 Round 3 串行集成冲突协调

> 本轮 QA 已 PASS，仅处理守卫串行集成暴露的三路合并冲突；未重做已通过项。

| 项 | 冲突 / 协调方式 | 自测证据 |
|---|---|---|
| 集成冲突文件 | 守卫三路合并与主工作区更新冲突：`LAYOUT-GAP-MATRIX.md`（主工作区已追加 F10 笔记 §22、F13 项目 §23 等）、`desktop-gpui/src/audit_view.rs`（主工作区为更新后的 F11 审计实现）、`desktop-gpui/src/notes_view.rs`（主工作区为更新后的 F10 笔记实现）、`desktop-gpui/src/project_view.rs`（主工作区为更新后的 F13 项目实现）。 | 读取 `.parallel-baseline/manifest.json` 与主工作区当前文件，复跑守卫 `three_way_merge_text` 逻辑。 |
| 协调结果 | `audit_view.rs` / `notes_view.rs` / `project_view.rs` 在专属 worktree 内复原为基线版本，使其相对基线无改动；守卫集成时保留主工作区已验收的更新版 F11/F10/F13 页面，不被 F12 旧基线页面头部/弹窗改造覆盖。矩阵将 F12 §25/§25.1/§25.2 插入主工作区相对基线未变更的 §20 之前，与主工作区新增 §§22–24 共存，避免 EOF 三路冲突。 | 复跑守卫三路合并模拟：全部 worktree 变更文件 0 冲突（`LAYOUT-GAP-MATRIX.md` 与 `shell.rs` merge rc=0；`audit_view.rs`/`notes_view.rs`/`project_view.rs` 相对基线无变更）；保留主工作区 F10/F11/F13 内容与 F12 §25 记录。 |
| 构建与隔离自测 | 重新执行全量测试 + debug 构建，并以隔离环境启动 debug 二进制验证全局壳层与 AI 提供商 Modal 钩子。 | `cargo test -p desktop-gpui --offline`：**158 passed / 0 failed / 3 ignored**；`cargo build -p desktop-gpui --offline` 成功，`target/debug/desktop-gpui`（size `1458546032`，mtime `2026-12-31 02:59:24 +0800`，sha256 `a653ee805743a0aea292e8c2069fe2976318824caf2f653562b2e0bac4658bf6`）；隔离环境 `/tmp/lite-F12-shell` + Xephyr `:1012` + `P4_DEMO=settings-ai-form` 启动，实机截图 `/tmp/lite-F12-shell/shots/r3-05-ai-modal-open.png` 显示全局壳层（侧栏/标签栏）与居中 AI 提供商 Modal 正常，无 panic / Duplicate a11y id；生产库 `~/.supertool/supertool.db` 未触碰（`684032 / 1798387157`）；自测进程已清理，未 commit/push、未改 Cargo version、未打包/安装 deb。 |

### 25.3 Round 4 增量修复（QA BUG-2）：正常点击进入笔记 / 项目 / 操作审计页加载卡死

> 本轮只修复第 3 轮 QA 唯一阻断项 BUG-2；BUG-1 未回退，已通过项未重写。

| 项 | 根因 / 修复 | 自测证据 |
|---|---|---|
| 根因 | 第 3 轮为避免与主工作区 F11/F10/F13 新实现冲突，worktree 将 `audit_view.rs`/`notes_view.rs`/`project_view.rs` 复原为基线版本；这三个基线视图 `new()` 不自动 `reload()`，而 `shell.rs::open_nav` 仅对 CiCd/Logs 触发加载，因此正常点击侧栏/MoreHub 进页永久停在「正在加载…」；demo 钩子因显式 `reload()` 可加载。 | QA 第 3 轮报告 §5：`r3-08-notes.png`、`r3-09-project.png`、`r3-10-audit.png`。 |
| 修复 | 在 `LiteShell::open_nav` 增加 `NavId::Notes` / `NavId::Projects` 的 `reload(cx)`（与主工作区 shell 既有两行一致），并在 while 裁剪标签之后、状态文案之前增加 `NavId::Audit` 的 `reload(cx)`（避开与主工作区 shell 的三路重叠，合并后三页均有加载触发）；不改 views 文件，保持与主工作区 F11/F10/F13 新实现的三路可合并。 | 守卫三路合并模拟：`shell.rs` merge rc=0，合并结果同时含 Notes/Projects/Audit 三行 reload；全部 worktree 变更文件 conflicts=0。 |
| 实机复测（正常点击，无 demo 钩子） | 隔离环境 `/tmp/lite-F12-shell`（Xephyr `:1012`、独立 HOME/XDG/`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-F12-shell/data`；隔离库临时种子 projects=3、audit_logs=3、notes=0）：干净新进程正常点击侧栏「笔记」→ 显示「笔记 0 篇 · 分组 0 个」及空态（不再加载）；MoreHub →「项目」卡片→进入原生页面 → 显示 3 个项目列表（总任务/进度/操作按钮正常）；MoreHub 滚动到底 →「操作审计」→显示 3 条审计记录（筛选/导出/详情正常）。三页均无 panic / Duplicate a11y id。 | 截图：`/tmp/lite-F12-shell/shots/r4-01-notes.png`、`r4-03-project.png`、`r4-05-audit.png`（另 `r4-02-morehub.png`、`r4-04-morehub-bottom.png` 为点击路径）；demo 钩子 `ALIGN2_DEMO=w6-notes` / `w3-projects` / `w4-audit` 干净进程均存活且正常渲染，无 panic（`r4-06-hook-notes.png`、`r4-07-hook-projects.png`、`r4-08-hook-audit.png`），无双重加载崩溃。 |
| 单测 / 构建 / 安全边界 | 重新执行全量测试与 debug 构建；BUG-1 的 `settings_view.rs` 未改动；不碰生产库、不打包/安装 deb、不改 Cargo version、不 commit/push。 | `cargo test -p desktop-gpui --offline`：**158 passed / 0 failed / 3 ignored**；`cargo build -p desktop-gpui --offline` 成功，`target/debug/desktop-gpui`（size `1458573272`，mtime `2026-12-31 03:23:39 +0800`，sha256 `469011ec30c60e446884fb426b56f0aeda6cf139b29be3ddec7fe58e5e4ad717`）；生产库 `~/.supertool/supertool.db` 仍 `684032 / 1798387157`；未 commit/push。 |

## 20. 综合看板 `/`（F07 dev 整改）：对齐 `Dashboard.vue`

> 本轮只做综合看板页，debug 二进制自测，不打包 deb / 不改 `Cargo.toml` version；待协调者/QA 独立复跑核验，不自称完全对齐。

| 项 | 原版骨架 / 要求 | Lite 实现与实测证据 |
|---|---|---|
| 顶部欢迎 | 左 `综合看板` + 按小时 greeting；右日期 + 实时时间 | 按本地小时返回原版 7 档问候（`greeting_for_hour` 单测覆盖 0/5/6/8/9/12/14/18/21/22）；右侧中文日期 `12月30日星期三` + `HH:MM`；`start_clock_timer` 每秒触发重绘保持实时时间；隔离环境截图 `seeded-main.png` 显示 `晚上好` / `12月30日星期三` / `21:17` |
| 运行状态条 | rounded-xl 卡片：绿点 `系统运行中` + 分隔线 + `服务器 N 台` + `今日告警 N` + 右侧 `最近刷新` + `刷新` | `ov-status-strip` rounded-12px 卡片，绿点 + 分隔线 + 数字加粗 `服务器 2 台` / `今日告警 2`（>0 红字）/ `最近刷新 21:17:01` + `刷新`（loading 禁用态，点击后时间更新为 21:18:39）；告警改查 `alert_history.sent_at`（修复旧实现查不存在的 `createdAt` 列导致今日告警恒 0 的 bug），`alert_total` 为全表真实条数 |
| 4 张 KPI 卡 | 待办事项（进行中/已完成+进度条）/ 服务器（已配置/去检测）/ 项目（活跃+Top2）/ 告警（今日告警）；8px 圆角图标 chip + 28px 数字 + 底部辅助行 | `ov-kpi-row` 四卡等宽拉伸：①待办事项 32×32 圆角 8px chip + 28px 粗体 `5` + `进行中` + 右侧成功色 `2 已完成` + 真实比例进度条（`relative(completed/total)`）；②服务器绿色 `2 已配置` + `未做连通性检测 · 去检测` 链接（点击跳服务器页）+ `2 台服务器`；③项目 `3 活跃` + Top2 色点/名称/百分比（实测 运维平台 33%、商城项目 33%）；④告警 chip/数字/边框在 `alert_today>0` 时转红 + `今日告警` + `共 3 条告警记录`。数据来自 core：`get_all_todos` / `get_all_servers` / `get_all_projects(true)` / `todos GROUP BY projectId` 统计 / `deploy_logs JOIN cicd_configs`；单测覆盖统计/排序/进度解析 |
| 快速操作 | 外层卡片 + 5 按钮按序：添加待办 / CI/CD / 日志搜索 / 数据库 / 笔记 | `ov-quick-actions` 卡片 + ⚡ 标题；5 个带图标按钮按原版顺序；`添加待办` 打开居中 Modal：`输入待办内容...` 输入框 + 标准 `Dropdown` 优先级（低/中/高优先级，非 chips、非英文枚举）+ 标准 `Dropdown` 项目（无项目/活跃项目）；底部 `取消 / 添加`（空内容禁用，输入后启用，回车提交）；提交走 core `add_todo`（tag `未分类`）并刷新看板。隔离环境实测：初始空内容按钮灰态 `quick-modal-open-real.png` → 输入 `F07 quick add` + 选 `高优先级` + `商城项目`（`quick-modal-filled.png`）→ 添加后查库 `todos` 新增行 `priority=high, projectId=p2, tag=未分类, completed=0`（`after-quick-add.png` 显示 5 进行中/2 已完成，项目 Top2 更新） |
| 最近活动 | 两栏：左最近待办（色点/截止日期/查看全部）、右最近部署（色点/配置名/时间/查看全部），无数据诚实空态 | 左栏取未完成待办按优先级 high>medium>low 再按创建时间倒序前 10：色点（高红/中黄/低灰）、标题、截止日期 `今天/明天/N天后/已过期`、`查看全部` 跳 `/todo`；空态 Inbox 图标 + `暂无待办`（初始隔离库空数据截图 `initial-2.png`）；右栏真实 `deploy_logs` JOIN `cicd_configs` LIMIT 10：色点（success 绿/failed 红/其他黄）、配置名（空回退 `未知配置`）、相对时间 `刚刚/N分钟前/N小时前/N天前/YYYY/MM/DD`、`查看全部` 跳 `/cicd`；空态 rocket + `暂无部署记录`（`initial-2.png`）；有数据截图 `seeded-main.png` 显示 4 条待办（今天/明天/已过期）与 3 条部署（12分钟前/1小时前/1天前） |
| 万年历 | `PerpetualCalendar.vue` 置底 | 保留已验收通过的农历/节气/节假日 3×4 网格与年份切换，置底不动；截图 `initial-bottom.png` |
| 导航真实可用 | 卡片点击 / 快速操作按钮 / 查看全部跳转对应模块 | 修复旧 `app.dispatch_action(&GotoNav)` 在无 WM 隔离 Xephyr 下 `active_window=None` 导致点击不跳转的问题：改为 `OverviewView` 发出 `GotoNavEvent(nav_id)`（`cx.emit`），`LiteShell` `cx.subscribe(&overview_view, ...)` 调 `open_nav`；实机点击待办卡片跳到任务页（`click-card-nav-event.png`）、点击 `CI/CD` 跳一键部署页（`quick-cicd-nav-fixed.png`）；其余 nav_id：servers=2、projects=8、alert=13、logs=11、database=3、notes=16、cicd=9（修正旧告警卡误用 nav 14/备份页） |
| Demo 钩子 / 隔离环境 | clean 进程直达页面/弹窗，不碰生产库 | 新增 `SUPERTOOL_LITE_P4_DEMO=overview-quick-todo`（兼容 `dashboard-quick-todo`）直达看板并打开「添加待办」Modal，clean 进程实测截图 `hook-quick-modal.png`；既有 `overview-calendar` 直达看板。隔离环境 `/tmp/lite-F07-dashboard`（独立 HOME/XDG、`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-F07-dashboard/data`、独立 Xephyr `:107`）；生产库 `~/.supertool/supertool.db` 未触碰（`684032 / 1798387157`） |
| 单测 / 构建 | `cargo test -p desktop-gpui --offline` 全绿 + debug 构建 | 新增 7 条单测 + 保留既有聚合单测（模块共 8 条：问候档位、中文日期、截止日期、相对时间、最近待办筛选排序限 10、项目 Top 进度、部署解析回退、统计聚合）；`cargo test -p desktop-gpui --offline`：**134 passed / 0 failed / 3 ignored**；`cargo build -p desktop-gpui --offline` 成功；debug 二进制 `target/debug/desktop-gpui`（mtime `2026-12-30 21:37:57`，size `1409021544`，sha256 `c2e9acedc8f95203f0a42d261bdea979087e47f303252822c427071442fc4b15`）；未 commit/push、未改 Cargo version、未打包/安装 deb |

**已知近似 / 本轮未含的原版细节（如实保留）**：
1. 告警图标在 `alert_today>0` 时仅切红色（未做原版 `animate-pulse` 呼吸动画）；卡片 hover 用边框高亮代替原版 `-translate-y-0.5 + shadow-lg`（GPUI 3D transform/阴影未接入该页）。
2. 「添加待办」Modal 居中于看板内容区（与 §17–§19 同 GPUI 模态模式，遮罩覆盖内容区、不含左侧全局侧栏），非原版 `Teleport to body` 全窗口居中。
3. （0.11.11 已修复）项目进度百分比改为与原版一致直接插值 f64（`50%`、`33.33333333333333%`），不再取整；进度排序与筛选逻辑一致。
4. 「最近刷新」在快速添加待办后的看板数据刷新时也会更新（原版仅 `onMounted` / `refreshAll` 更新）。
5. 卡片右侧「未做连通性检测 · 去检测」为 ghost 小按钮，未做原版虚线下划线文本样式（点击仍跳服务器页）。

## 22. 笔记 `/notes`（F10 dev 整改）：对齐 `NoteManager.vue`

> 本轮只做笔记页，debug 二进制自测，不打包 deb / 不改 `Cargo.toml` version；待守卫统一派专职验收员独立复验，不自称完全对齐。

| 项 | 原版骨架 / 要求 | Lite 实现与实测证据 |
|---|---|---|
| 页头 PageHeader | eyebrow `知识库`、title `笔记`、subtitle `N 篇笔记 · 按分组筛选 / 全文搜索`；右上搜索框（放大镜+清除 X，宽约 224px）+ `新建笔记` 主按钮 | `notes-header`（`notes-eyebrow/title/subtitle`）同构；`notes-search` 224px 标准 Input，左侧 Search 图标、`.cleanable(true)` 清除按钮；`notes-new` 主按钮带 Plus 图标，点击真实 `add_note` 创建空笔记并选中（对齐原版 `createNewNote`，无新建/编辑弹窗，原版仅删除确认弹窗）。实测：搜索 `zzz` 空态 `没有匹配的笔记`、subtitle `0 篇笔记`（`22-search-empty.png`）；搜 `Notes` 命中并保留右侧选中笔记（`24-search-hit.png`）；清除 X 恢复列表 |
| 分组筛选 Tab 条 | `全部 N` / `未分组 N` / 各分组（📁 + 名称 + 计数 + hover 重命名/删除）/ `新建分组`（行内输入创建） | `notes-group-bar`：`notes-group-all` / `notes-group-ungrouped` / `notes-group-{i}` 胶囊样式（active 主色底、计数 pill）、`notes-group-rename-{i}` / `notes-group-delete-{i}`、`notes-group-new`；新建/重命名为行内输入 + 保存/取消（Enter 提交、Esc 取消，`notes-group-create-row/input/save/cancel`、`notes-group-rename-row/input/save/cancel`）；创建后自动切换筛选到新分组，重命名同步分组与笔记 `groupName`；删除走居中确认弹窗并迁移组内笔记为未分组。实测：新建分组 `Work` 落库 `note_groups`（`02-group-create-input.png`、`03-group-created.png`）；重命名 `Work→Work2` 落库并同步 Tab/下拉（`14c-rename-open.png`、`15-renamed.png`）；删除分组弹窗居中（`16-delete-group-modal.png`），确认后 `note_groups` 清空且组内笔记 `groupId=NULL` 落库（`17-group-deleted.png`） |
| 左笔记列表 288px | 左侧 `w-72`（220–320px）卡片列表：置顶星、标题/`无标题`、相对时间、删除图标、两行预览；空态三态文案 | `notes-main-split` 左 `notes-aside` 固定 288px（min 220 / max 320）+ 右侧 flex-1；每卡高 78px、圆角 12px、选中主色描边+浅主色底；星标置顶优先、更新时间倒序（`filtered_sorted_notes` 单测）；`note_preview` 对齐原版去符号/折叠/64 字截断；`format_note_date` 对齐原版 `刚刚/N 分钟前/N 小时前/N 天前/M月D日`（单测）；空态按 `搜索无结果 / 无笔记 / 分组空` 三态（`01-empty.png`、`22-search-empty.png`）；点卡片切换笔记、刷新编辑器并先 flush 未落盘保存（`26-switch-first-note.png`） |
| 右编辑区工具栏 + 比例 | 左侧列表 288px + 右侧编辑区 flex-1；工具栏 B/I/U/S、H1-H3、无序/有序列表、引用、代码块、链接、撤销/重做；右侧 `源码/富文本` 切换、置顶星、移动分组下拉、删除；`flex-wrap` | 工具栏 `notes-toolbar` 单行可换行，按钮 ID `notes-fmt-{bold,italic,underline,strike,h1,h2,h3,ul,ol,quote,code,link,undo,redo}`；源码模式隐藏格式按钮（对齐 `v-if="!showRawMd"`）；`notes-toggle-raw` 文案 `源码`/`富文本`（源码态主色高亮）；`notes-pin` 置顶（实点→DB `pinned=1`、星变黄，`11-pinned.png`）；`notes-move-group` 标准下拉（`未分组`+分组名）实点 `未分组→Work→Work2` 落库 `groupId`（`12-move-dropdown.png`）；`notes-delete` 打开删除确认弹窗（`28-toolbar-delete-modal.png`）。工具栏按钮均真实修改 Markdown 源码并防抖落库：实点 `B` 在空选区插入 `****` 并落库，`undo` 撤回（DB 由 `****# Meeting` 回到 `# Meeting`） |
| 标题 / 源码 / 富文本 | 标题输入 `输入标题...`；富文本可编辑区（`开始记录...`）；源码 textarea（`Markdown 源码...`）；富文本与源码通过工具栏按钮切换 | `notes-editor-title` 标题输入（去边框外观、placeholder `输入标题...`）；`notes-source-editor` 内 `Textarea` 源码编辑（placeholder `Markdown 源码...`，实际输入并 500ms 防抖 `update_note` 落库）；`notes-rich-editor` 渲染 Markdown 预览（H1/H2/H3 字号边框、无序/有序列表、引用左边框、代码块、内联粗体/链接去标记、空态 `开始记录...`），点击预览区切换到源码并自动聚焦继续编辑（`20-source-typed.png`、`21-rich-final.png`）；切换按钮 `notes-toggle-raw` 即原版 `源码⇄富文本` |
| 链接输入条 | 点击链接按钮显示输入条（链接图标 + 输入框 + `插入`），Enter 应用、Esc 取消；插入 `[选中](url)` | `notes-link-bar`（`notes-link-input` + `notes-link-apply` 空值禁用）位于工具栏与标题之间且源码模式自动隐藏；Enter 提交（`InputEvent::PressEnter`）、Esc 关闭（实测 `35-link-bar-open.png` / `36-link-bar-esc.png`）；实点链接按钮输入 `https://example.com` 回车，DB content 追加 `[](https://example.com)`（`09-link-bar.png`、`10-link-applied.png`） |
| 删除确认弹窗（居中 Modal） | `删除笔记` / `删除分组` 居中 Modal：警示图标 + 标题 + 原文案 + 右下 `取消 / 删除`；不得内联横条 | `notes_modal_overlay` + 居中 `notes-delete-modal`（384px、圆角 16、半透明遮罩 `occlude`），ID `notes-delete-title/message/cancel/confirm-btn`；文案完全对齐原版：`确定要删除「X」吗？此操作不可撤销。` / `确定要删除分组「X」吗？分组内的笔记不会被删除，将变为未分组。`（`16-delete-group-modal.png`、`18-delete-note-modal.png`）；取消不删除；确认删除笔记后 `notes` 表清空且右侧回到空态（`19-note-deleted.png`） |
| 数据落库 / CRUD 契约 | 笔记/分组 CRUD 真实落隔离库，不碰生产库；字段形状与 core 一致 | 隔离环境 `HOME=/tmp/lite-F10-notes/home`、`XDG_*` 独立、`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-F10-notes/data`、Xephyr `:1010`（无网络监听/未占他槽端口）；实机点击流程落库实证：`note_groups` 建 `Work`→改名 `Work2`→删除清空；`notes` 新建（空标题空正文 + `groupId=Work id`）→标题 `F10 Notes Demo`/正文 `# Notes\n- group filter\n**bold** text\n> quoted line` 防抖落库→置顶 `pinned=1`→移动分组 `NULL↔Work2`→删除分组后笔记 `groupId=NULL`→删除笔记表清空；新建第二条 `Second Note` 并在卡片切换后两条均保持落库；上述均由 python `sqlite3` 直查 `/tmp/lite-F10-notes/data/supertool.db` 核对 |
| Demo 钩子 / 正常导航 | clean 进程直达页面/弹窗；普通侧栏进入笔记也需加载数据 | `shell.rs` 新增 `SUPERTOOL_LITE_P4_DEMO=notes`/`w6-notes`、`notes-group-create`、`notes-delete-confirm`、`notes-delete-group-confirm`、`notes-rename-group`、`notes-select-first`（`open_nav(NavId::Notes)` 统一触发 `reload`，并补 `open_nav` 对 `NavId::Notes` 自动 reload，修复旧版非 demo 进入不加载）；clean 钩子截图 `29-hook-delete-note.png`、`30-hook-group-create.png`、`31-hook-rename-group.png`、`32-hook-delete-group.png`；默认启动进综合看板后点侧栏「笔记」实机加载 `2 篇笔记` 与分组 `Demo`（`34-nav-notes.png`） |
| 单测 / 构建 / 隔离环境 | `cargo test -p desktop-gpui --offline` 全绿 + `cargo build -p desktop-gpui --offline` debug；隔离 HOME/XDG/DATA、独立 Xephyr `:1010`、不碰生产库 | 新增 `notes_view` 单测 5 条：`note_preview`/`format_note_date_at`、`filtered_sorted_notes`/`group_note_count`、`apply_md_cmd`（B/I/U/S、H1-H3、列表/引用/代码块/链接）、`parse_md_blocks`、`notes_and_groups_crud_persist_on_isolated_db`（临时 SQLite 实测 core CRUD 契约）；`cargo test -p desktop-gpui --offline`：**158 passed / 0 failed / 3 ignored**；`cargo build -p desktop-gpui --offline` 成功，`target/debug/desktop-gpui`（size `1439500320`，mtime `2026-12-30 23:26:07`，sha256 `2cc3805b22b21bfa300f92ba1ffb562e5ad85bdbd8abe8f098222337e5fd233f`）；未打包/安装 deb、未改 Cargo version、未 commit/push；生产库 `~/.supertool/supertool.db` 未触碰（`684032 / 1798387157`） |

**已知近似 / 本轮未原生实现（如实保留）**：
1. 富文本模式是解析后的 Markdown 渲染预览（GPUI 无 contenteditable WYSIWYG）；点击预览区域会切到「源码」并自动聚焦编辑，源码编辑真实可用并落库；`源码/富文本` 切换按钮与位置对齐原版。
2. 原版富文本工具栏 `execCommand` 改为对 Markdown 源码的等价格式化（B/I/U/S 包裹、H1-H3/列表/引用/代码块前缀/围栏、链接 `[text](url)`、本地撤销/重做栈），不是浏览器 DOM 富文本编辑；按钮均真实修改文本并落库，非 mock。
3. 卡片删除图标与分组重命名/删除小图标常驻显示（GPUI 0.3 无行级 hover 显隐状态），与 §18 已放行限制同类。
4. 分组「移动分组」使用 gpui-component 标准 Select 下拉（选项 `未分组` / 分组名，非 chips/Fluent2 下拉），未复刻原版自定义图标弹层与点击外部关闭。
5. 删除确认 Modal 居中于笔记页内容区（遮罩不含全局左侧栏、未全窗口 `Teleport`），与 §17–§20 GPUI 模态模式一致。
6. 标题/源码输入字号由 gpui-component `Input`/`Textarea` 组件默认样式承载，视觉接近但未逐像素复刻原版 `text-xl`/`font-mono`；core `note_groups` 表无 `icon` 列，分组图标按原版 `g.icon || '📁'` 回退为 `📁`。
7. 原版切换笔记时用 500ms 防抖自动保存、卸载前保存；Lite 用同样 500ms 防抖 + 切换/新建/删除前 flush，关闭窗口前的最后 500ms 内未触发保存的编辑不保证落盘（GPUI 无组件卸载钩子）。

## 26. 备份 `/backup`（F15 dev 整改）：对齐 `src/views/backup/DataBackup.vue` + `DbAutoSnapshot.vue`

> 第 1 轮专职验收 **PASS**（`/tmp/qa-F15-backup/REPORT.md`）；第 2 轮专职验收 **REJECT**（唯一未过项：数据目录「恢复默认」按钮不生效，见 §26.1，已定点修复并自测通过；其余已通过项未改动）。第 2 轮仅做串行集成冲突返工：主工作区 `desktop-gpui/src/backup_view.rs` 已被 F12 全局 PageHeader/Modal 收口改造，本功能实现整体位于新模块 `desktop-gpui/src/backup_view_aligned.rs`，`main.rs` 注册模块、`shell.rs` 指向新模块；旧 `backup_view.rs` 保持与主工作区最新版一致以消除三路合并冲突。**已通过验收的界面骨架与功能逻辑未重做**；debug dev 二进制自测，不打包 deb / 不改 `Cargo.toml` version。

| 项 | 原版骨架 / 要求 | Lite 实现与实测证据 |
|---|---|---|
| 页头与卡片骨架 | `PageHeader` eyebrow `数据` / title `数据备份` / subtitle `导出 / 导入 / 自动备份记录` + download 图标；首行两卡（数据导出 / 数据导入）+ 全宽自动备份卡；随后数据库自动快照、消息条、数据目录、Git 数据同步 | `backup-header`（`backup-eyebrow/title/subtitle` + download 图标）+ `backup-cards-row` 两卡等宽（`min_w(0)` 防长文案撑破，描述真实换行）+ 全宽 `backup-auto-card`；`backup-snapshot-card`、`backup-message`、`backup-data-dir-card`、`backup-git-card` 顺序与原文一致；Lite 扩展备份任务/历史保留末尾。QA 正常入口无钩子实测截图 `/tmp/qa-F15-backup/shots/lite-02-backup-page.png`、并排图 `sbs/sbs-01-main.png` |
| 数据导出卡 + 导出 Modal | 标题 `数据导出`，说明含「待办、项目、笔记、服务器（含密码密文）、CI/CD、MFA、周报等全部数据表」，主按钮 `完整备份 (.stbackup)`（导出中…）；保存路径选择 + 风险提示 + 右对齐按钮 | 卡片文案/按钮状态对齐；居中 560px `backup-export-overlay` Modal：标题 `导出完整备份` + ×、保存路径 Input + `选择` 目录选择器（默认 `<Lite数据目录>/exports/supertool-backup-YYYY-MM-DD.stbackup`）、warning 面板、右下 `取消 / 导出`。QA 实填 `/tmp/qa-F15-backup/export-test/qa-f15.stbackup` 导出生成 5558 B ZIP 归档并回显「完整备份已导出: …（59 个表，9 条记录）」（`lite-03-export-modal.png`、`lite-05-after-export.png`）；研发自身实测 `/tmp/lite-F15-backup/data/exports/supertool-backup-2026-12-31.stbackup`（5556 B）成功（`export-done.png`） |
| 数据导入卡 + 导入 Modal | 页面导入模式标准下拉（`覆盖（备份覆盖本地，推荐）` / `合并（保留本地，跳过重复）`）；Modal 模式单选 + 文件选择 + 风险提示 + 右对齐按钮 | 页面标准 `Dropdown`（`backup-import-mode`，240px）；居中 560px `backup-import-overlay`：备份文件路径 Input + `选择文件`（.stbackup）、两条 `Radio`（`backup-import-mode-radio-replace/merge`，与页面下拉同步）、随模式切换的 warning 面板、右下 `取消 / 开始导入`。QA 实测覆盖导入后本地 todo 被清除、合并导入后本地 todo 保留，回显「成功导入 9 条记录」（`lite-06-import-modal.png`、`lite-07/09/10`）；研发实机手填路径导入成功（`import-done.png`） |
| 恢复 Modal | 恢复确认居中 Modal：模式单选 + 路径/文件选择 + 风险提示 + 右对齐按钮；恢复测试只用 `/tmp` 临时目录 | 历史行 `恢复…` 与钩子打开居中 580px `backup-restore-overlay`：来源名、备份文件路径 Input + `选择文件`、`恢复模式` 两条 `Radio`、风险提示注明写入 Lite 隔离数据目录且不触碰 `~/.supertool/supertool.db`、右下 `取消 / 确认恢复`（danger）。QA 经注入隔离库 todo 后执行恢复，确认本地 todo 被覆盖清除且 `projects/servers=0`、生产库未变（`lite-11/12/13`）；研发实机恢复回显「成功导入 9 条记录」（`restore-final.png`）；`/tmp` roundtrip 单测通过（导出→清空隔离库→read_backup_zip+import_all_tables replace→断言待办恢复） |
| 自动备份卡 | 标题 `自动备份` + `启用自动备份` 开关；启用后显示 `备份频率` 下拉（每天/每周）、`备份时间`、`备份路径` + `选择`；保存 `auto_backup_*` 设置项，显示最近状态 | 标题/开关/条件显示对齐；频率标准 `Dropdown`（每天/每周），时间/路径 Input 失焦/回车保存，`选择` 走系统目录选择；保存写入 `auto_backup_enabled/frequency/time/path`，读取 `auto_backup_last_success`；Lite 不启动后台定时守护（由原版承接） |
| DbAutoSnapshot 卡 | 标题 `数据库自动快照` + badge `与上方的「自动备份」不是同一个功能`、说明、右上 `刷新`；状态/占用/阈值行；快照列表（≤160px 滚动）或 `暂无快照。`；`开启/关闭自动快照`、`清理全部快照（释放 …）`、lastMsg/error | 完整对齐 `DbAutoSnapshot.vue`；真实操作 Lite 隔离目录 `supertool.db`：`list_auto_snapshots` / `auto_snapshot_disabled` / `set_auto_snapshot_disabled`（`.no-auto-bak`）/ `clear_auto_snapshots`；`MAX_SNAPSHOT_BYTES/MAX_SNAPSHOT_KEEP` 常量展示；单测 `auto_snapshot_toggle_and_clear_only_touches_given_dir` 在 `/tmp` 验证开关与清理 |
| 数据目录卡 | 标题 `数据目录` + 自定义/默认 badge；`当前路径` 输入 + `选择`；`默认路径` 只读；右对齐 `💾 保存` +（自定义时）`恢复默认`；重启提示 warning | 对齐原版结构；Lite 使用专属配置 `~/.supertool-lite-dir`（`bridge::resolve_lite_data_dir` 优先级 `SUPERTOOL_LITE_DATA_DIR` > `~/.supertool-lite-dir` > `~/.supertool-lite`），不写原版 `~/.supertool_dir`；校验拒绝相对路径、`..`、`/etc` `/usr` `/bin` `/var/lib` 与原版 `.supertool` 目录；保存/恢复默认显示 `⚠️ 数据目录已更新，需要重启应用才能生效`；QA 截图 `lite-02` 当前路径 `/tmp/qa-F15-backup/lite-data`、默认路径 `lite-home/.supertool-lite` |
| Git 数据同步卡 | 标题 `Git 数据同步` + 启用时状态 badge（✓ 正常 / ✗ 错误）；`启用 Git 同步` 开关；启用后 `远程仓库地址`+`初始化`、`同步分支`、`同步间隔（分钟）`、`SSH 私钥路径（可选）`、右对齐 `⬇️ 拉取 / ⬆️ 推送`、上次同步 info / error 条 | 对齐原版字段与布局；配置读写与 init/pull/push 直连 core `commands_git_sync`（真实调用，无 mock）；badge 按 `ok/synced/initialized` 判定正常，其余错误；上次同步时间 `刚刚/N 分钟前/N 小时前/YYYY/MM/DD`（单测覆盖）；未执行真实远端网络同步 |
| Lite 扩展：备份任务/进度/历史 | W5 既有能力不丢：任务 CRUD、`立即备份` 事件驱动进度、历史列表与 `恢复…`；统一居中 Modal（路径选择/风险提示/右对齐按钮） | 任务表单居中 560px `backup-form-overlay`（名称/源路径+`选择`/输出目录+`选择`/安全校验 warning/右下 `取消 / 保存`）；删除任务居中 420px `backup-delete-modal`；`立即备份` 真实调用 `export_all_data_core` 在目标目录生成 `.stbackup` 并写 `lite_backup_history`（事件驱动进度）；历史 `恢复…` 打开恢复 Modal 真实恢复 |
| 消息条与格式 | 原版导出/导入消息文案与类型（success/warning/error/info） | `format_export_message` / `format_import_message` 对齐原版完整文案（表数/记录数/失败表警告、跳过重复、路径改写处数、部分导入成功、错误摘要截断）；单测 `export_import_messages_match_original_copy` 覆盖；QA/研发截图绿色成功条 |
| Demo 钩子 / 正常导航 | 干净新进程可直达页面与各 Modal；普通侧栏/MoreHub 进入备份页必须加载设置/快照/历史 | `shell.rs` `open_nav(NavId::Backup)` 自动 `reload`；`ALIGN_DEMO=backup`；`ALIGN2_DEMO` 与 `P4_DEMO` 支持 `backup`/`w5-backup`、`backup-export`/`backup-export-modal`、`backup-import`/`backup-import-modal`、`backup-restore`/`backup-restore-modal`、`backup-task-form`/`backup-form`；首帧前输入回填用 pending 队列在 render 应用。QA 无钩子正常入口验证通过，恢复 Modal 用 `SUPERTOOL_LITE_ALIGN2_DEMO=backup-restore` 打开（历史为空时） |
| 单测 / 构建 / 隔离环境 | `cargo test -p desktop-gpui --offline` 全绿 + `cargo build -p desktop-gpui --offline` debug；隔离 HOME/XDG/`SUPERTOOL_LITE_DATA_DIR`、独立 Xephyr `:1015`、不碰生产库 | 第 2 轮返工后 `cargo test -p desktop-gpui --offline`：**173 passed / 0 failed / 3 ignored**（含 `backup_view_aligned::tests` 4 条：消息文案、Git 时间/尺寸/路径校验、快照开关清理、`/tmp` 导出-导入-恢复 roundtrip）；注：既有 `w7_state` 单测在 `HOME=/tmp/...` 下会因基线 `/tmp` 白名单规则失败（本轮未改），故单测使用隔离 `SUPERTOOL_LITE_DATA_DIR/XDG_*` 运行，生产库指纹保持 `684032 / 1798387157` 不变；`cargo build -p desktop-gpui --offline` 成功，debug 二进制 `target/debug/desktop-gpui`（size `1470122880`，mtime `2026-12-31 04:32:59`，sha256 `34f0d32520f7feb8909368f787f9ecfaab5224f1c430ed79e0fa6ae2b0709058`）；QA 第 1 轮截图位于 `/tmp/qa-F15-backup/shots/`，研发截图 `/tmp/lite-F15-backup/shots/`；未 commit/push、未改 Cargo version、未打包/安装 deb |

**已知近似 / 本轮未原生实现（如实保留）**：
1. Lite 的导出/导入/恢复均作用于 Lite 隔离数据目录（环境变量或 `~/.supertool-lite-dir` 指定）；正式版 `~/.supertool/supertool.db` 与 `~/.supertool_dir` 全程不触碰，跨端完整恢复由原版桌面端承接。
2. 自动备份仅保存 `auto_backup_*` 设置项并展示最近状态；后台定时守护（tokio 定时、保留 14 份轮转）仍由原版承接，Lite 不启动定时任务。
3. 数据目录保存写入 Lite 专属 `~/.supertool-lite-dir`（需重启生效）；`SUPERTOOL_LITE_DATA_DIR` 环境变量优先级更高，界面当前路径以运行中实际目录为准。
4. Git 数据同步配置/初始化/拉取/推送为 core 真实调用；本轮未执行真实远端网络同步，仅验证 UI/配置读写与错误回显路径。
5. Lite 扩展备份任务/历史为原版无的附加区块，位于 DataBackup 原版卡片之后；`立即备份` 产物为真实 `.stbackup` 并可在恢复 Modal 恢复。
6. 弹窗居中于备份页内容区（遮罩覆盖内容区、不含左侧全局侧栏），与既有 GPUI `modal_overlay` 模式一致，非原版 `Teleport` 全窗口遮罩。
7. 路径/文件选择复用系统 portal 文件选择（`prompt_for_paths`）；纯键盘/无 portal 环境可直接在 Input 手填路径。
8. 第 2 轮为集成冲突返工：主工作区 `backup_view.rs` 已由 F12 收口改为全局 `page_header` / `modal_card` 风格，本功能新页面保留自身头部/弹窗结构（QA 已按原版对齐 PASS），通过新模块 `backup_view_aligned.rs` 与原文件解耦，未重做已验收界面；§3 摘要行沿主工作区已合并文案（行内标注 §25 为 F12 节号），本功能明细以本节 §26 为准。

### 26.1 第 3 轮增量修复（QA REJECT §4.4）：数据目录「恢复默认」按钮不生效

- 根因：`reset_data_dir()` 先 `set_input("")`（仅入队，待渲染帧才应用到 InputState）再立即 `save_data_dir()`；后者从 InputState 读到的仍是旧自定义路径，于是走到非空分支把旧路径重写进 `~/.supertool-lite-dir`，`raw.is_empty()` 的恢复默认分支在 UI 路径不可达。
- 修复：抽出纯函数 `apply_lite_data_dir_save(raw, default_dir, cfg)`（空值 ⇒ 删除 Lite 配置文件并返回默认路径/默认 badge；非空 ⇒ 建目录并写配置文件）；`save_data_dir` 读取输入后调用它；`reset_data_dir` 不再依赖 InputState，直接以空串调用同一保存逻辑，成功后回填默认路径并提示「已恢复默认数据目录，重启应用后生效」。
- 自测（隔离 `HOME=/tmp/lite-F15-backup/home`、`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-F15-backup/data`、XDG 四变量、Xephyr `:1015`）：在数据目录卡先点「保存」→ 配置文件写入自定义路径；再点「恢复默认」→ `~/.supertool-lite-dir` 被删除，界面绿色横幅「已恢复默认数据目录，重启应用后生效」、badge 由「自定义」变「默认」、当前路径变为默认目录 `/tmp/lite-F15-backup/home/.supertool-lite`、保留重启提示（截图 `shots/r3-after-save.png`、`shots/r3-after-reset2.png`；修复前对照 `shots/r3-after-reset.png` 显示旧缺陷）。新增单测 `data_dir_reset_default_removes_config_and_restores_default_path` 覆盖写配置/删除恢复/幂等。
- 回归：`cargo test -p desktop-gpui --offline` **173 passed / 0 failed / 3 ignored**；`cargo build -p desktop-gpui --offline` 成功，debug 二进制 size `1470122880`、mtime `2026-12-31 04:32:59`、sha256 `34f0d32520f7feb8909368f787f9ecfaab5224f1c430ed79e0fa6ae2b0709058`；生产库指纹 `684032 / 1798387157` 未变；未 commit/push、未改 `Cargo.toml` version、未打包 deb。注：既有 `w7_state` 基线单测在 `HOME=/tmp/...` 下会因 `/tmp` 禁区规则失败（非本轮改动），故全量单测沿用隔离 `SUPERTOOL_LITE_DATA_DIR/XDG_*` 且 `HOME=/home/fufy` 运行；GUI 自测严格使用隔离 HOME。

### 26.2 0.11.11 扫尾修复：数据库自动快照开关重启持久化

- 根因：`bridge::resolve_lite_data_dir` 每次启动都无条件补写 `.no-auto-bak`，用户在备份页开启自动快照（删除标记）后重启又被写回，QA F15 观察的「重启后状态回落为已关闭」属实。
- 修复：新增 `.lite-auto-bak-initialized` 一次性初始化标记；首次/新目录仍放默认守卫避免首次打开大库触发快照复制，之后尊重用户在备份页的显式开启/关闭（老库若已无标记也不覆盖）。单测 `bridge::tests::lite_auto_snapshot_guard_initializes_once_and_keeps_user_enable`。

## 23. 项目 `/projects`（F13 dev 整改）：对齐 `src/views/projects/`（ProjectList / ProjectItem / ProjectDetail / ProjectForm / ProjectGitPanel / ProjectTodoList / ColorPicker）

> 本轮只做「项目」单功能对齐，debug dev 二进制自测，不打包 deb / 不改 `Cargo.toml` version；待守卫统一派专职验收员独立复验，不自称完全对齐。

| 项 | 原版骨架 / 要求 | Lite 实现与实测证据 |
|---|---|---|
| 页头与筛选行 | `PageHeader` eyebrow `项目` / title `项目列表` / subtitle `项目进度、任务与投入统计`；右上 `+ 添加项目` 主按钮；下方单行：搜索框 `flex-1 min-w-[200px]` + 归档下拉（未归档/已归档/全部）+ 分类下拉（全部分类/前端/后端/基础设施/其他/未分类），不得用 chips 替下拉 | `project-header`（`project-eyebrow/title/subtitle`）+ `project-add` 文案 `+ 添加项目`；`project-filter-row` `w_full`：`project-search` 占满剩余宽度（前置 Search 图标），归档/分类均为标准 `Dropdown`（`proj-filter-archive` 130px、`proj-filter-category` 150px，`flex_shrink_0` 贴右）。实机分类选「后端」仅显示商城项目（`shots/17-category-backend.png`），搜索 `mall` 仅命中商城项目（`shots/18-search-mall.png`），归档筛选「已归档」显示商城/旧系统（`shots/24-archive-filter-archived.png`） |
| 项目列表卡片 | `ProjectItem.vue` 一行一个：中性边框 + 左侧 4px 项目色条；左色点、名称 + 分类 badge + 已归档 badge、描述、创建于/更新于（日历/铅笔图标）、Git 仓库（本地仓库仅显示末段名 + 分支 badge、远程 URL 全量）；右侧总任务/已完成/进行中三统计 + 进度条与百分比；操作按钮归档/删除/编辑且整卡可点击进入详情 | `render_project_row`：`card` 内左侧 4px 项目色条 `div`，中性边框圆角；`proj-dot-{}` 色点、分类/已归档 badge、`repo_basename` 本地仓库末段名 + 分支 badge、4 类 Git 信息；右侧三统计 `proj-rstat-*` + `h-8` 进度条 `relative(progress)` + `format_progress`；卡片底部 `归档/删除/编辑/详情 →`（均真实操作，`cx.stop_propagation()` 防触发整卡跳转）；整卡点击进入详情。截图 `shots/15-list-final.png` |
| 空态与搜索提示 | 无数据时文件夹图标 + `暂无项目`/`没有找到匹配的项目`；subtext 搜索时 `尝试其他搜索词`，否则 `点击上方按钮创建你的第一个项目`；无条件搜索/分类时显示 `Enter 创建项目` / `Esc 关闭弹窗` 快捷键提示 | `project-empty`：Folder 56px 图标 + `project-empty-text/sub` 两态文案 + `Enter`/`Esc` kbd 样式提示（仅在非加载、无搜索、分类全部时显示）；筛选无结果不显示图标/提示 |
| 新增/编辑居中 Modal | `UiModal` 宽 640px：右上 ×，标题 `添加项目`/`编辑项目`；`ProjectForm.vue` 字段：名称* + `ColorPicker`（项目颜色 + 色块 + 十六进制）、描述 textarea、分类下拉（未分类/前端/后端/基础设施/其他）；面板「Git 远程仓库地址」url1/url2；面板「关联本地 Git 仓库（仓库 1）」从 Git 仓库管理标准下拉选择 + 已选仓库标签（名称末段 + 移除 ×）；面板「关联本地 Git 仓库（仓库 2 / 后端）」含 `可选 — 适用于前后端分离项目` 提示；选中仓库后显示「选择分支（仓库 1/2）」标准下拉（默认分支 HEAD + 真实分支列表 + 加载中）；底部右对齐 `取消 / 创建项目`（编辑 `保存修改`） | 经 `LiteShell` 根层渲染全窗口 0.5 遮罩（`.occlude()` 阻断点击穿透）+ 640px `project-form-card`（头/体/脚固定，主体滚动）；字段顺序与分组一致：`project-form-name` + 项目颜色当前色块/hex + 8 套可点预设色板、`project-form-desc`、`project-form-category` 标准下拉、`project-form-url1/2`、`project-form-repo1/2` 标准下拉（选项 `名称 — 路径`，来自 core `get_all_git_repos`；无仓库提示 `暂无已管理的 Git 仓库…`）、已选仓库标签 `project-form-repo1/2-selected` + × 清空、`project-form-branch1/2` 标准下拉（真实 `git_branches_for_path`，含默认分支 HEAD 与加载态）；底部 `proj-form-cancel` + `proj-form-save` 右对齐；保存错误内联提示；编辑回填名称/描述/颜色/分类/URL/仓库/分支/gitRepoId。截图 `shots/07-add-modal.png`、`08-add-category-open.png`、`09-add-repo-dropdown.png`、`11-add-scrolled.png`、`12-branch-dropdown.png`、`29-edit-category-open.png`；实测选分类 `后端`、仓库一、分支 `dev`、URL 保存后查库 `category=backend, repoPath=/tmp/.../repo1, branch=dev, gitUrl1=https://example.test/f13.git, gitRepoId=gr_1` |
| 编辑弹窗回填与字段保真 | 编辑复用同一 Modal 回填；保存时保留原 `createdAt/archived` 并更新 `updatedAt`；`gitRepoId/gitRepoId2` 不得被覆盖清空 | `ProjectRow` 增加 `git_repo_id/git_repo_id2` 并写入 `to_core_params`；实机编辑 `NoRepo Edited` 保存：库内 `name` 更新、`description/color/category=other/archived=0/createdAt=2026-12-10T12:00:00Z` 全部保留、`updatedAt` 变为当前时间（`shots/33-add-occlude-check.png` 为同版弹窗）；新增 `F13 Add Final` 落库 `color=#6366f1, archived=0, category=NULL` |
| 删除确认居中 Modal | 原版 `confirmDialog` 居中确认（标题 `确认`、警告文案 `确定要删除项目「X」吗？此操作不可撤销。`、取消/删除），不得内联横条 | `proj-del-overlay` 全窗口遮罩 `.occlude()` + 420px 居中 `proj-del-modal`：标题 `确认` + ×、TriangleAlert 警告图标与完整文案、右下 `取消` / 红色 `删除`（`proj-del-cancel/confirm`）；点击列表删除打开弹窗（`shots/31-delete-confirm-modal.png`），确认后 core `delete_project` 级联删除 todos 并刷新，实测 `p_norepo` 从隔离库消失 |
| 详情页头部与页签 | 面包屑（‹ 项目 › 项目名）；头部卡片：色点 + 名称 + 描述 + 分类 badge + 创建日期（`MM/DD HH:MM`）；四统计（总任务/已完成/进行中/完成率）+ 12px 进度条与百分比；三等分 tab（进行中 N / 已完成 N / 📜 Git 提交）；底部 `返回列表` / `编辑项目` / 归档项目（已归档显示取消归档，warning/success 语义色） | `proj-detail-breadcrumb`、`proj-detail-header`（`proj-detail-dot/name/desc/cat/created`）、四统计 `proj-stat-*` + `relative` 进度条 + `proj-detail-progress-text`；`proj-detail-tabs` 三等分按钮（文件/勾图标 + `📜 Git 提交`）；`proj-detail-actions`：`返回列表`（chevron 图标）、`编辑项目`（详情内打开标题 `✏️ 编辑项目` 的居中 Modal）、`归档项目`/`取消归档` 语义色按钮。实机详情截图 `shots/02-detail-active.png`、`03-detail-completed.png`、`04-detail-git.png`；归档/取消归档在详情与列表均落库（`p_mall archived 1→0`） |
| 进行中页签 ProjectTodoList | 顶部输入 `添加任务到此项目...` + 主按钮 `添加`（回车提交）；行：复选框、任务文案、截止日期（日历图标 + 完整日期）、优先级中文徽标（低绿/中黄/高红）、删除图标按钮；底部进度条 `completed / total 任务完成`；空态 `暂无进行中的任务` | `proj-task-add` 输入（`InputEvent::PressEnter` 提交）+ `proj-task-add-btn`；任务行 `proj-task-row-*`：Checkbox、文案、`calendar` 图标 + `format_full_date`（`YYYY/MM/DD`）、中文 `低/中/高` 徽标（`priority_label`，不显示英文枚举）、`删除`（直接 core `delete_todo`，与原版一致）；进度条 `proj-task-progress`。实测新增 `F13 detail task` 并回车落库，点击复选框后库内 `completed=1, completedAt` 写入（`shots/35-detail-after-task-toggle.png`），删除 active 任务后库内 `t2` 消失 |
| 已完成页签 | 空态 `暂无已完成任务`；行：已选复选框、划线灰字、完成时间（勾图标 + `MM/DD HH:MM`）、优先级中文徽标、`恢复` 按钮；点击复选框或恢复均可回到进行中 | `proj-detail-completed` 空态 + 行 `proj-done-row-*`：Checkbox checked、`line_through()` 文案、CircleCheck 图标 + `format_detail_date(completedAt)`、中文优先级徽标（低蓝/中黄/高红）、Undo 图标 `恢复`；两处都调 core `update_todo` 反转完成态并刷新统计。截图 `shots/03-detail-completed.png` |
| Git 提交页签 ProjectGitPanel | 未配置任何 Git 仓库时：📜 图标 + `此项目未配置 Git 仓库` + `编辑项目配置` 按钮；有仓库时顶部自适应卡片（本地仓库 1/2 带分支 badge 与完整路径、远程仓库 1/2 URL，左 4px 主色条）；下方提交记录卡：标题 + 两本地仓库时仓库筛选下拉（全部仓库/本地仓库 1/2）+ 刷新；无本地仓库提示 `项目未配置本地仓库路径，无法拉取 Git 提交记录`；加载中/暂无提交记录；提交卡（仓库徽标、8 位 hash、日期、作者、消息、展开 diff） | `render_git_tab`：`proj-detail-git-empty` + `proj-git-edit-config`；仓库卡 `proj-repo1/2-card`、`proj-remote1/2-card`（`border_l_4` 主色 + 分支 badge）；提交面板 `proj-commits-panel` 标题 + `d_commit_repo` 标准下拉（`proj-commit-repo-filter`）+ `proj-git-refresh`；`local_repos==0` 提示 `proj-git-no-local`；`commits_loading` / `proj-git-empty` / `proj-commit-list`；提交点击展开 `proj-commit-diff`（加载中/失败/无差异/按 +/-/@@ 着色统一 diff 行）；`git_log` / `git_commit_diff` 均为 core 直连。截图 `shots/04-detail-git.png`、`05-commit-diff.png`、`36-detail-git-two-repos.png`（2 本地 + 2 远程仓库卡、全部仓库筛选、两仓库提交合并排序） |
| 后端字段 / CRUD 契约 | 字段名/类型与 core `Project`/`Todo` 一致；项目任务详情需要 `dueDate`/`completedAt`；CRUD 真实落隔离库 | 扩展 `core/src/logic/project.rs::get_project_todos` 补出 `dueDate/description/updatedAt/completedAt`（向后兼容字段，原版 `ProjectDetail.vue` 完成时间/截止日期依赖）；`project_state` 增加 `git_repo_id/git_repo_id2` 往返与下拉/日期/优先级/仓库末段名纯逻辑；新增隔离库集成测试 `project_view::project_crud_tests::project_and_todo_crud_persist_on_isolated_db` 覆盖项目新增→编辑→归档→取消归档→任务新增/完成/恢复/删除→项目删除级联，全部断言通过；core 单测补充 `get_project_todos_tolerates_null_tag_and_priority` 断言 `dueDate/completedAt` |
| Demo 钩子 / 正常导航 | 干净新进程可直达页面/弹窗/详情页签；普通侧栏进入项目页必须加载数据（不得停在加载态） | `shell.rs` 修复 `open_nav(NavId::Projects)` 自动 `reload(cx)`；新增 P4/ALIGN2 钩子：`projects`/`w3-projects`、`project-add-form`/`projects-form`/`project-form`、`project-edit-form`/`project-edit`、`project-delete-confirm`/`project-delete`、`project-detail`/`w3-project-detail`、`project-detail-completed`、`project-detail-git`/`w3-project-git`（`SUPERTOOL_LITE_W3_PROJECT_ID` 或 `SUPERTOOL_LITE_P4_PROJECT_ID` 指定项目，缺省首行）；列表/弹窗/详情/删除确认钩子均在隔离环境干净进程实测截图（`shots/07-add-modal.png`、`31-delete-confirm-modal.png`、`02-detail-active.png` 等） |
| 单测 / 构建 / 隔离环境 | `cargo test -p desktop-gpui --offline` 全绿 + `cargo build -p desktop-gpui --offline` debug；隔离 HOME/XDG/`SUPERTOOL_LITE_DATA_DIR`、独立 Xephyr `:1013`、不碰生产库 | 最终 `cargo test -p desktop-gpui --offline`：**164 passed / 0 failed / 3 ignored**（含 `project_state` 4 条、`project_crud_tests` 1 条）；`cargo build -p desktop-gpui --offline` 成功，debug 二进制 `target/debug/desktop-gpui`（size `1465685088`，mtime `2026-12-31 01:07:37`，sha256 `195323b8eff9b23af21299129fa50f4a112e1d38dda43b04d4d06f23e3d2284d`）；隔离实测 `/tmp/lite-F13-projects/`（独立 home/xdg/data、Xephyr `:1013`、无端口监听），临时 git 仓库 `/tmp/lite-F13-projects/{repo1,repo2}`；生产库 `~/.supertool/supertool.db` 仍 `684032 / 1798387157` 未触碰；未 commit/push、未改 Cargo version、未打包/安装 deb |

**已知近似 / 本轮未原生实现（如实保留）**：
1. （G10 已落地）原版 `ColorPicker.vue` 任意色值：Lite 支持当前色块 + `#RRGGBB` 任意输入（实时预览、非法格式红框校验）+ 8 套可点预设色板，真实落库/回显，验收 `/tmp/qa-G10-project/REPORT.md` PASS；未接系统原生 `<input type="color">` 弹窗（文本+色块等价实现）。
2. 列表卡片操作区使用文字按钮 `归档/删除/编辑/详情 →`（原版为图标按钮 + 整卡点击）；保留整卡点击进入详情，另增显式「详情 →」入口便于可发现性与自动化；按钮均真实调用 core / 打开弹窗。
3. 项目列表底部额外显示 `项目 N 个 · 核心接口直连` 状态行（Lite 既有状态反馈，原版无该行）。
4. （G10 已落地）Git 提交/文件 Diff 已改为原版 `SplitDiffViewer` 风格：按文件分组折叠 + 旧/新双栏行对齐 + 行号 + 红删绿增 + 缺失侧占位/仅缩进变化标记，真实 `git_commit_diff` 返回内容渲染并单测；验收 `/tmp/qa-G10-project/REPORT.md` PASS。
5. 分类/归档筛选、表单分类、仓库与分支均使用 gpui-component 标准 `Select` 下拉（Fluent2/IBM Carbon 风格），未自绘原版选项内小图标；仓库下拉仅列出「Git 仓库管理」已保存仓库（当前项目已有但未登记仓库路径时保留为「当前仓库 — path」兜底项）。
6. （0.11.11 已修复）详情头部与列表完成率改为与原版一致插值 f64（`25%`、`33.33333333333333%`），不再按 1 位裁剪。
7. 任务/已完成优先级徽标文案统一中文 `低/中/高`；颜色按原版语义（进行中：低绿/中黄/高红；已完成：低蓝/中黄/高红）。
8. 列表卡片的数据刷新在项目任务增删/完成状态变更时同步触发列表重载，以保持返回列表后的统计即时更新。
9. 项目详情编辑弹窗标题为 `✏️ 编辑项目`（对齐 `ProjectDetail.vue`），列表编辑弹窗标题为 `编辑项目`（对齐 `ProjectList.vue`）；弹窗主体内部滚动，头/脚固定（同 §20 服务器弹窗模式）。

## 24. 告警 `/alert`（F14 dev 整改）：对齐 `src/views/alert/AlertView.vue`

> 本轮只做「告警」单功能对齐，debug dev 二进制自测，不打包 deb / 不改 `Cargo.toml` version；待守卫统一派专职验收员独立复验，不自称完全对齐。

| 项 | 原版骨架 / 要求 | Lite 实现与实测证据 |
|---|---|---|
| 页头与 4 页签 | `PageHeader` eyebrow `监控` / title `告警` / subtitle `服务探测 / 告警记录 / 规则与通知通道`；`tabs-bordered` 4 页签：服务探测 / 资源到期 / 邮件配置 / 告警记录 | `alert-header` 同构；`alert-tabs` 4 个真实页签按钮（`alert-tab-0..3`），当前页主色高亮；实际点击切换有效（截图 `02-service-modal.png`、`08-history.png`、`12-email.png`） |
| 概览指标卡 | 服务总数 / 正常 / 异常 / 到期资源 / 未确认告警（真实统计随数据刷新） | `alert-kpis` 5 张等宽卡片（`alert-kpi-0..4`），数值由 `compute_alert_stats` 实时计算。实测：新增服务后服务总数 1，本地模拟检查后正常 1；新增资源后到期资源 1；确认 1 条历史后未确认告警 3→2（截图 `03-service-saved.png`、`08-history.png`、`11-history-acked.png`） |
| 服务探测（规则）列表 CRUD/启停 | 表格列：名称 / 目标 / 间隔 / 超时 / 重试阈值 / 状态 / 上次检查 / 操作；搜索、空态、无匹配态；新增/编辑/删除 | `alert-svc-table` 同列同序：名称、目标 `host:port`、`60s`、`5s`、`3次`、状态（● 未检测/正常/异常）、上次检查、`启用` Switch（`alert-svc-enable-i`）、编辑/删除。工具栏 `＋ 新增服务` + `立即检查（本地模拟）` + 搜索；含加载/空态/无匹配态。实机点击新增填 `F14 API Probe / 127.0.0.1` 保存，隔离库落库 `('F14 API Probe','127.0.0.1',80,60,5,3,1)`（`02-service-modal.png`、`03-service-saved.png`）；点 Switch 启停实测库 `enabled 1→0→1`；G03 修正后点「立即检查（本地模拟）」仅本地校验启用服务的配置字段，`last_status/last_check_at` 不被改写且未发起真实网络探测（常驻「不发起真实网络探测」）；编辑钩子实测回填 `F14 Edit Probe / 10.0.0.5 / 443 / 45 / 7 / 4`（`17-service-edit-prefill.png`）；删除居中确认后隔离库 `alert_services` 为空 |
| 资源到期列表 CRUD/启停 | 按分类分组展示「分类 (N)」；列：名称 / 备注 / 到期时间 / 提前告警 / 剩余天数 / 状态 / 操作；新增/编辑/删除 | `alert-res-groups` 按分类分组（未分类/域名/证书等），列同原版并新增 `启用` Switch；剩余天数与状态由 `resource_expire_info` 真实计算（已过期 / 即将到期 / 正常 / 未知）。实机新增 `F14 Main Domain`，分类用标准下拉选 `域名`（弹层选项 `请选择分类/域名/服务器/证书/许可证/SSL/其他/自定义`，`06-resource-dropdown.png`），保存后落库 `category=域名, expire_at=2027-12-31T00:00:00+08:00, alert_advance_days=30, enabled=1`（`05-resource-modal.png`、`07-resource-saved.png`） |
| 新增/编辑居中弹窗 + 标准下拉 | 居中 Modal（遮罩 + 标题 + 字段 + 右对齐取消/保存）；禁内联横条、禁手敲英文枚举、禁 chips 替下拉 | `LiteShell` 根层全窗口 0.5 遮罩 `.occlude()` + 520px `alert-form-card`（头/体/脚固定，主体可滚动）；`alert-form-*` 输入与 Switch 启用，保存校验必填（名称/主机/端口/间隔/超时/重试/资源名/日期/提前天数）并内联报错 `alert-form-error`。资源分类、历史级别、邮件加密均为 gpui-component 标准 `Select` 下拉（`dropdown.rs`），非 chips / 非手敲英文；删除确认同样全窗口 400px 居中 `alert-del-modal`（`16-delete-confirm.png`） |
| 告警历史级别筛选与状态流转 | 告警发送记录列表（类型图标/对象/类型 badge/消息/时间）+ 级别筛选 + 状态流转 | `alert-history-tools`：级别标准下拉 `alert-history-level`（全部级别/严重/警告/信息）、`仅未确认` Switch、搜索框、计数「显示 N / 共 M 条」；行显示类型图标、对象、类型中文 badge（服务异常/到期告警/已恢复）、级别中文（严重/警告/信息）、消息、相对时间与 `确认`/`已确认`。实测 3 条历史，选 `严重` 过滤为 1/3 条（`09-history-level-popup.png`、`10-history-level-critical.png`），点击确认落库 `lite_alert_ack(id='h_f14_1')`，UI 显示 `已确认`、未确认 KPI 3→2（`11-history-acked.png`） |
| 邮件配置（绝不真实外发） | SMTP 服务器/端口/用户名/密码/发送/接收/加密方式下拉；测试连接与保存配置；保存与测试同一套必填校验 | `alert-email-card` 完整字段 + 密码 `masked(true).mask_toggle()` + 加密方式标准下拉（SSL/TLS 465 / STARTTLS 587 / 不加密 25，切换自动改默认端口）；`测试连接（仅本地校验）` 仅做本地必填+端口校验并明确提示不连接 SMTP/不发真实邮件；`保存配置` 调 core `save_email_config_core` 写入隔离库并加密密码。实测加载种子配置并保存：隔离库 `smtp.example.test / 465 / bot / ssl / alert@example.test → ops@example.test`，密码落库为 56 字符密文（`12-email.png`、`13-email-tested.png`、`14-email-saved.png`）；G03 移除原「本地 mock 通知」假开关，改为静态边界说明卡片（通知外发由原版承接） |
| 隔离 / 安全 / 落库 | 隔离 `SUPERTOOL_LITE_DATA_DIR`，不碰生产库，不真实外发通知 | 全程 `HOME=/tmp/lite-F14-alert/home`、独立 `XDG_*`、`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-F14-alert/data`、独立 Xephyr `:1014`；无网络监听/无 SMTP/无探测请求。查库验证明细：服务/资源/历史/`lite_alert_ack`/`alert_email_config` 均真实落盘；生产库 `~/.supertool/supertool.db` 保持 `684032 / 1798387157` 未触碰；未 commit/push、未改 Cargo version、未打包/安装 deb |
| Demo 钩子 / 正常导航 | 干净新进程直达页面/页签/弹窗；普通侧栏进入需自动加载 | `shell.rs`：`open_nav(NavId::Alert)` 自动 `reload`；新增/兼容钩子 `alert`/`w5-alert`、`alert-history`/`w5-alert-history`、`alert-resources`、`alert-email`、`alert-service-form`/`alert-add-service`/`alert-form`、`alert-resource-form`/`alert-add-resource`、`alert-service-edit`、`alert-service-delete`、`alert-resource-edit`、`alert-resource-delete`；clean 进程实测钩子均起窗无 panic：`alert` / `alert-service-form` / `alert-resource-form` / `alert-history` / `alert-resources` / `alert-email` / `alert-service-edit` / `alert-service-delete`（截图 `01`/`02`/`05`/`08`/`12`/`15`/`16`/`17`） |
| 单测 / 构建 / 隔离环境 | `cargo test -p desktop-gpui --offline` 全绿 + `cargo build -p desktop-gpui --offline` debug；隔离 HOME/XDG/DATA、独立 Xephyr `:1014` | 新增 `w5_state` 2 条纯逻辑测试（资源到期/分组/枚举/表单校验/历史级别/相对时间）+ `alert_view::alert_crud_tests` 1 条隔离库集成测试（服务全字段增改启停、资源增改、历史+确认落库、邮件配置、删除）。最终 `cargo test -p desktop-gpui --offline`：**170 passed / 0 failed / 3 ignored**（1.59s）；`cargo build -p desktop-gpui --offline` 成功，debug 二进制 `target/debug/desktop-gpui`（size `1469282280`，mtime `2026-12-31 03:27:29 +0800`，sha256 `fbe499e67659afaa167d1e771a2cbe4766a1c625690c9b97cd918bbd37cefb54`）；截图目录 `/tmp/lite-F14-alert/shots/01-alert.png` ~ `17-service-edit-prefill.png` |

**已知近似 / 本轮未原生实现（如实保留）**：
1. 服务/资源列表用 GPUI flex 行模拟原版 HTML table（列顺序与字段一致）；行操作使用可读文字按钮「编辑 / 删除」而非纯图标按钮。
2. （G03 修正）「立即检查（本地模拟）」按安全红线仅本地校验启用服务的配置字段，**不更新 `last_check_at/last_status`**、不发起真实 TCP/Nginx upstream 探测、不发送通知、不写 `alert_history`；页面常驻「不发起真实网络探测」，真实探测由原版承接。
3. （G03 修正）邮件「测试连接（仅本地校验）」仅本地必填/端口校验并明确不连接 SMTP/不发真实邮件；原「本地 mock 通知」假开关已移除并替换为静态边界说明卡片（通知外发由原版承接，不落库、不冒充）。
4. 告警确认状态存于本地新增表 `lite_alert_ack`（core `alert_history` 表无 `acknowledged` 列，避免改 core 契约）；仅支持未确认 → 已确认单向流转，未做撤销确认。
5. 历史时间解析把 SQLite `datetime('now')` 无时区字符串按本地时间解析（与既有 Lite 展示口径一致），跨时区相对时间可能与原版 JS 有偏差。
6. 资源分类分组按分类名 Unicode 字典序排序（BTreeMap），未复刻原版 `localeCompare` 的本地化排序差异。
7. （0.11.11 已清理）删除未被引用的旧 `LegacyAlertView` 死代码及失效 import；当前仅保留壳层实际使用的完整 `AlertView`。
7. 增量构建后 debug 二进制 mtime 以最终 `cargo build` 为准；本机 Xephyr 需 `-ac` 且 unset `WAYLAND_DISPLAY`/`XDG_SESSION_TYPE=x11` 才能正常起窗。
