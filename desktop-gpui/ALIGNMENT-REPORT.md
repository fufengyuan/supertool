# SuperTool Lite 对齐原版专项（第一批：菜单/样式对齐 + 功能差距矩阵）

日期：2026-12-28 · 参照：`src/layouts/MainLayout.vue`、`src/router/index.ts`、`src/styles.css`、`src/features/navIconColors.ts`、`src/locales/zh-CN.ts` 与隔离启动的原版 Web 实例（`HOME=/tmp/stool-orig-ref` + `stool serve --port 18400`）

## 1. 第一批已完成的对齐点

| 对齐项 | 原版 | Lite 第一批 | 状态 |
|---|---|---|---|
| 默认主题 | `supertool` 深色科技风（base-100 `#1b2130`、base-200 `#232a3b`、base-300 `#2e3648`、primary 青 `#5fc8f5`） | `Theme::change(ThemeMode::Dark)` + `Theme::update` 对齐主色/背景/边框/圆角 8px，全部页面自动跟随 | ✅ |
| 侧栏宽度/品牌区 | 232px 展开 / 68px 折叠，h-14 品牌区（图标 chip + SuperTool / 运维工具箱 + 折叠按钮） | `desktop-gpui/src/theme.rs` + `shell.rs` 完全同构（232/68、56px 品牌区、SuperTool / 运维工具箱 · Lite、折叠按钮） | ✅ |
| 菜单分组/顺序/名称 | 业务（综合看板/任务/消息）、运维（服务器/CI·CD/日志聚合/Nginx）、开发（数据库/开发工具/笔记/Git 仓库）、安全（MFA/VPN） | `SIDEbar_GROUPS` 常量与 `src/locales/zh-CN.ts` 逐项一致，共 4 组 13 项 | ✅（单测断言） |
| 图标与配色 | `src/features/navIconColors.ts` viewId → 主色 + 12% / 26% 透明度 chip + Tabler 描边图标 | `nav_icon_color()`/`nav_chip_bg()`/`nav_icon()` 对齐色值，gpui-kit 标准图标替代 Tabler，选中态高亮底色 + 右侧主色小圆点 | ✅（图标形状有差异，见下） |
| 底部工具条 | 更多功能（含设置）+ AI 配置助手 | 「更多 / 设置」+「AI 助手」，点击进入对应模块 | ✅ |
| TabBar | 40px 高，原版动态打开路由 Tab（综合看板/任务/…），带关闭按钮 | 40px 高，第 0 项固定主视图 + 动态 SSH 终端会话，选中下划线；无重复堆 Tab | ✅ |
| 概览布局 | 综合看板标题 + 4 张 KPI 卡 + 快速操作 + 最近待办/最近部署 + 万年历 | 标题 + 4 张真实统计卡（待办事项/服务器/数据库连接/今日到期）+ 快速操作；最近待办/部署/万年历待补 | 🟡 部分 |
| 未迁模块入口 | 原版菜单完整展示 | 13 项全保留，未迁 9 项点击显示明确「由原版/Web 承接」说明页（无死按钮） | ✅ |

**并排对比截图**（左=原版隔离 Web，右=Lite GPUI，均存 `desktop-gpui/screenshots/`）：
- `compare-dashboard.png`（综合看板）
- `compare-todo.png`（任务）
- `compare-servers.png`（服务器）
- `compare-database.png`（数据库）

**仍存在的视觉差异原因**：
1. 图标为 gpui-kit 内置描边图标（约 107 种），与原版 Tabler Icons 形状不同；菜单配色/分组/顺序/选中行为已一致。
2. 原版使用 Tailwind/daisyUI 细粒度 CSS（渐变/阴影/万年历/紧凑行高），Lite 保持 GPUI 原生渲染：卡片密度、边框高光、字体层级更朴素，但无 WebView 开销。
3. 原版 TabBar 为每个路由开一个可关闭 Tab；Lite 自第二批 A 起已对齐为按菜单打开具名可关闭 Tab（重复点击聚焦、带「×」、全关保底综合看板），动态 SSH 终端会话在同一 TabBar 共存。

## 2. 原版功能完整度差距矩阵（基于 `src/` 与 core 实际接口）

### 2.1 待办 / 任务（`src/views/todo/TodoList.vue`）
| 原版功能 | Lite 现状 | core 接口 | 补齐计划 |
|---|---|---|---|
| 快速添加（回车、快捷优先级切换） | ✅ 已有（回车/点添加 + 高/中/低快捷按钮，默认中） | `add_todo` | 已对齐（第二批 B） |
| 高级添加弹窗（标题/优先级/标签/描述/dueDate/项目） | ✅ 置顶表单卡「新增任务 / 编辑任务」（标题/优先级/标签/多行描述/YYYY-MM-DD 日期校验；项目字段未迁见第 6 节） | `add_todo`, `update_todo` | 字段已对齐（第二批 B） |
| 搜索任务、状态筛选、排序（默认/优先级/截止/创建） | ✅ 已有（标题+描述大小写不敏感搜索、状态/优先级/标签筛选、4 种排序空截止日期排最后） | 纯 Rust 纯函数（含单测） | 已对齐（第二批 B） |
| 子任务展开/新增/勾选与父任务联动 | 已有 | `get_subtasks_for_todo`, `add_subtask`, `update_subtask`, `update_todo_completion_based_on_subtasks` | 保持 |
| 批量完成/批量删除/清空已完成 | ✅ 已有（前置勾选框+表头全选当前筛选，批量完成、批量删除/清空已完成二次确认弹窗） | `update_todo`, `delete_todos_many` | 已对齐（第二批 B） |
| 拖拽排序 | 缺失 | `update_todos_order` | 后续（GPUI 拖拽交互） |
| 导出 CSV/JSON/Markdown/Word | ✅ CSV（调 core 全量导出，按钮明确标「导出全部 CSV」）/ JSON / Markdown（当前筛选）；Word 未迁 | `export_todos_csv`, `serde_json` | CSV/JSON/MD 已对齐（第二批 B） |
| 项目/提醒/协作/重复待办 | 缺失 | `get_projects`, `create_repeat_instance` | 后续（项目页未迁） |

### 2.2 服务器 / SSH（`src/views/server/ServerManager.vue`）
| 原版功能 | Lite 现状 | core 接口 | 补齐计划 |
|---|---|---|---|
| 服务器列表、连接测试、终端/SFTP 直达 | ✅ 卡片视图 + 测试连接按钮（实测本地回环临时 sshd 连通） + 终端直达 | `get_all_servers`, `ssh_test_connection`, `sftp_*` | 已对齐（第二批 A） |
| 添加/编辑/删除服务器（凭据二选一） | ✅ 新增/编辑/删除（删除确认、密码留空传 None 保留旧密码、core 加密） | `add_server`, `update_server`, `delete_server` | 已对齐（第二批 A） |
| 分组管理（多级分组、环境筛选）、卡片/列表视图、搜索 | ✅ 卡片网格 + 聚合分组 chips（全部(N)/未分组(N)/各组计数）+「管理分组」真实弹窗（新建分组写 `server_groups`、移入目标服务器）+ 搜索；多级分组树未迁见第 6 节 | `get_all_server_groups`, `add_server_group` | 基本对齐（第二批 A/B） |
| 终端内搜索/片段/SFTP 上传下载/重连/重命名 | 已有（M6） | `pty_stream`, `sftp_*` | 保持 |
| 分屏/端口转发 | 缺失 | core 端口转发需核实 | 后续评估 |

### 2.3 数据库 / SQL（`src/views/db/DBManager.vue`）
| 原版功能 | Lite 现状 | core 接口 | 补齐计划 |
|---|---|---|---|
| 连接树、连接管理（新增/编辑/删除/测试） | ✅ 连接 CRUD/测试连接/双存储同步（`settings.db_connections` 与 `db_connections` 表） | `db_connect`, `db_disconnect` | 已对齐（第二批 A） |
| SQLite 原生文件选择 | ✅ 连接新增/编辑表单 SQLite 路径旁「浏览…」调 GPUI `cx.prompt_for_paths` 回填路径（回填纯函数单测） | `prompt_for_paths` | 已对齐（第二批 B） |
| 库/表切换与过滤、表结构/索引查看 | ✅ 表名过滤输入框、字段/类型/主键/可空 + SQLite 索引列表（PRAGMA index_list）；MySQL/PG 库切换未连真实实例见第 6 节 | `db_get_tables`, `PRAGMA index_list` | 已对齐（第二批 A） |
| SQL 编辑器（tree-sitter 高亮、行号、格式化、执行选中 SQL） | 部分（高亮/行号/格式化/全量执行；执行选中 SQL 与多标签未做，见第 6 节） | `db_query` | 剩余项明确承接 |
| 分页/历史/收藏/CSV 导出/只读保护 | 已有（M7） | `db_query`, `lite_db_tools.db` | 保持 |
| 非 SELECT 写操作 | 原版有写通道 | `db_execute_write` | Lite 默认拦截，后续可加显式解锁确认 |
| 数据同步/结构同步/ES/Redis | 原版有 | core 有 | **不在 Lite 原生范围**，明确承接提示 |

### 2.4 AI 助手（`src/views/assistant/AssistantPage.vue`、`src/composables/useAssistantChat.ts`）
| 原版功能 | Lite 现状 | core 接口 | 补齐计划 |
|---|---|---|---|
| Markdown 流式、思考区、工具卡片确认后真实执行并回灌 | 已有（M8 白名单 4 只读工具） | `stream_completion`, `ToolSpec`, `ChatMessage::tool` | 保持并扩充白名单 |
| 会话列表/新建/切换/删除/持久化 | 已有（M8 `lite_ai_sessions.db`） | 独立 SQLite | 保持 |
| 模型/端点选择、系统提示词、温度/上下文参数 | ✅ 已有（隔离库模型 + 自定义端点带明确标签与密码遮蔽 API Key + AI 页折叠参数面板 system/temperature/max_tokens，请求体结构有单测） | `stream_completion`, `ChatRequest` | 已对齐（第二批 B） |
| 附件/知识库/技能管理/悬浮窗 | 缺失 | core 有部分 | 后续评估 |

### 2.5 设置（`src/views/settings/SettingsView.vue`）
| 原版功能 | Lite 现状 | core 接口 | 补齐计划 |
|---|---|---|---|
| 主题切换、终端外观/字体、模型配置入口 | ✅ 已有（深色 supertool / 浅色 cupcake 即时全局换肤并持久化 `lite_settings.json`；终端字号 12/13/14/16/18 持久化并实时应用到已打开终端与 PTY resize；模型配置经 AI 页端点面板） | `settings` 表 / `lite_settings.json` | 已对齐（第二批 B） |
| 账号管理、备份、自动备份、局域网、Web 服务 | 缺失（属 Tauri/Web 范围） | core 有 | 明确承接提示 |

### 2.6 原版菜单中属于「不做原生重写」的 9 项
消息（lanchat 含 WebRTC）、CI/CD 部署、日志聚合、Nginx、开发工具、笔记、Git 仓库、MFA、VPN —— Lite 侧栏保留一致入口与顺序，点击展示清晰承接说明页（说明原因与「使用原版 SuperTool」），绝不留无提示死按钮。

## 3. 测试与构建（第一批）

- `cargo test -p desktop-gpui --offline`：52 passed / 0 failed / 2 ignored。
- 新增单测 `sidebar_matches_original_groups_order_and_labels` 断言 4 组 13 项名称与顺序与原版一致。
- 修复概览页重复 a11y id（两个卡片共用 nav_id 导致 debug panic）。

---

## 4. 第二批 A（视觉细节收口 + TabBar 具名可关闭 Tab + 服务器/数据库 CRUD）

### 已对齐与新增项

| 项 | 实现 | 证据 |
|---|---|---|
| 卡片与容器层级 | 新增 `ui_style.rs`（base-100 卡片底色 + base-300 1px 边框 + 8px 圆角 + 16px 内边距）；概览 4 张 KPI 卡带左上图标方块 chip，快速操作区与「最近待办 / 最近部署」双面板（部署记录如实标注由 CI/CD 承接，不伪造数据） | `align2a-lite-dashboard.png`、`align2a-compare-dashboard.png` |
| TabBar 具名可关闭 Tab | 新增 `tab_state.rs` 纯逻辑状态机：点侧栏打开对应名字的 Tab（已开则聚焦，不重复），每个 Tab 带「×」关闭按钮；关闭激活 Tab 切到相邻 Tab，全关光保底回「综合看板」；SSH 终端会话独立共存，切回内存 Entity 保留 | 3 个 `tab_state` 单测；`align2a-tabbar-tabs.png`（综合看板× 任务× 服务器× 数据库×，下划线在服务器） |
| 服务器页对齐原版默认卡片视图 | 头部「基础设施 / 服务器管理 + 副标题 + + 添加服务器 / 刷新」、分组 chips + 搜索框卡片、服务器卡片网格（名称/分组/host:port/user/备注 + 终端/测试连接/编辑/删除），添加/编辑表单上移置顶显示 | `align2a-lite-servers.png`、`align2a-servers-crud-dialog.png`、`align2a-compare-servers.png` |
| 服务器 CRUD / 搜索 / 分组 / 测试连接 | 走 core `CoreService::add_server`（自动加密密码）/`update_server`/`delete_server`/`get_all_server_groups`/`ssh_test_connection`；删除二次确认；密码/私钥不回显、不打印；编辑留空密码=保留库中旧密码（修正了 core 三态中 `""` 会清空密码的坑） | 隔离库 CRUD 往返单测；本地 127.0.0.1:22222 临时 sshd 实测 `ssh_test_connection` 成功（130ms）；生产库字节与 mtime 不变断言 |
| 数据库连接管理 + 库表增强 | 连接栏「测试 / 编辑 / 删除 / + 新增连接」，SQLite 路径表单（MySQL/PG 方言字段）；测试连接后台异步显示「连接成功（N ms）」；表名过滤输入框；表结构补索引信息（SQLite `PRAGMA index_list`） | `align2a-db-conn-test.png`（连接成功 0 ms、已连接 2 张表） |
| 数据库连接双存储同步 | 核实原版 GUI 读 `settings.db_connections`（JSON、core `set_db_connections` 加密）而连接池用 `db_connections` 表——Lite CRUD 同步写两边、删除同步删两边，密码统一由 core 加密 | 单测断言 `db_connections` 表与 `settings.db_connections` 同时有记录；原版隔离 Web 刷新后显示 `连接 · 1 · 本地 10 万行 SQLite` |
| 未迁 9 项承接页 | 统一套「原版功能入口 / 标题 / 副标题 + 承接说明卡片」排版 | `shell.rs` `handoff-card` |

### 测试与生产库不变证据

- `cargo test -p desktop-gpui --offline`：**62 passed / 0 failed / 3 ignored**（1 个新 ignored 为需本地 sshd 的连通性测试，单独启动 sshd 后跑通 1/1）。
- core 回归：`database` 18/18、`todo` 13/13、`ssh` 27/27、`pty_stream` 2/2。
- 安全测试断言：在隔离 `Database::new` 目录做服务器与数据库连接增删改，前后对真实 `~/.supertool/supertool.db` 计算 `(len, mtime)` 与完整字节快照比较，`assert_eq!(before, after)` 全部通过；测试连接只打 `127.0.0.1:22222` 本地临时 sshd 或 `/tmp` 下自建 SQLite 文件，绝不连生产服务器。

### 仍未对齐点与原因

1. 原版 Tabler 图标与 gpui-kit 图标形状不同；原版 Tailwind 阴影/渐变在 GPUI 原生控件中做了等价简化。
2. 原版万年历未画（已用「最近待办 + 最近部署承接说明」双面板把首屏撑满，不伪造部署数据）。
3. 服务器多级分组管理弹窗、数据库连接原生文件选择对话框（`prompt_for_paths`）、执行选中 SQL 待第二批 B 评估。
4. 数据库写操作（非 SELECT）仍默认拦截（只读保护），与原版的写通道隔离。


---

## 5. 第二批 B（待办完整度 + 万年历 + 主题/终端字号 + AI 参数 + 0.4.0）

### 5.1 第二批 A 遗留视觉问题收口
1. **按钮白胶囊根因修复**：排查确认 gpui-component `Button` 的 `.primary()`/`.secondary()` 读取的是 `theme.tokens.button_primary` / `button_secondary`，仅改 `theme.colors.primary` 不会刷新对应 button token（默认白底）。在 `theme.rs` 显式设置 `button_primary = #5fc8f5`、`button_primary_foreground = #0b1220`、`button_secondary = #30394d` 等 token，并在 `ui_style.rs` 统一封装 `primary_btn`（青底深字）、`secondary_btn`（`button_secondary` 深灰蓝底浅字，像素采样实测 0x30394d 已绘制）、`danger_btn`（outline 柔和红字红边）；`chip_btn` 选中态为低透明度青底 + 青字，未选中为 secondary 深底浅字。
2. **底部状态栏同步**：左下「当前模块：X」改为每次渲染直接从 `self.tabs.active` 派生（不再依赖点击时写入的字符串状态），切换 Tab、关闭 Tab、点侧栏菜单均严格同步。
3. **服务器分组 chips 与「管理分组」**：
   - 根因：演示库 `servers.groupId` 为 NULL 且 `server_groups` 空，聚合范围太窄。现 `build_group_chips` 合并 `server_groups` 表与行内 `groupId` 字段值，生成「全部 (N)」「未分组 (N)」与各分组计数 chips（含未匹配到表 id 的原始 groupId 值）。
   - 「管理分组」弹窗为真实可用：输入新名称调 core `add_server_group` 写入 `server_groups` 表；点「目标服务器」循环选择服务器，可「移入当前目标服务器」到任一现有分组（仅 UPDATE `servers.groupId`，不触碰加密密码/私钥）或改为未分组；服务器编辑表单内也增加分组选择 chips。多级分组树管理未迁（见第 6 节说明）。

### 5.2 任务（待办）完整度对齐 `TodoList.vue`
- 快速添加行：`高 / 中 / 低` 三个优先级小按钮（默认中，青色高亮选中），回车或点「添加」按所选优先级调 `add_todo`。
- 置顶表单卡（标题「新增任务」/「编辑任务」，行「编辑」按钮同样打开并预填）：字段含标题（必填）、优先级（high/medium/low 三按钮）、标签 tag、描述 description 多行（Textarea）、截止日期 dueDate（`YYYY-MM-DD` 且须为真实日历日，非闰年 2 月 29 拒绝；可留空）。保存按 id 分流 `add_todo` / `update_todo`（core PATCH 更新 text/priority/tag/description/dueDate）。
- 搜索与排序：搜索按**标题与 description** 大小写不敏感包含匹配（另有状态/优先级/标签筛选）；4 种排序（默认 orderNum 升序→创建时间新到旧、优先级高到低、截止日期近到远且**空日期排最后**、创建时间从新到旧），纯函数实现并带空日期/大小写/多条件组合单测。
- 多选与批量栏：每行最前置批量勾选 Checkbox（完成状态 Checkbox 次之），表头「全选当前筛选」Checkbox；选中 N 项时批量栏显示「批量完成 (N)」「批量删除 (N)」「清空已完成」「取消选择」，批量删除与清空已完成均弹出居中**二次确认弹窗**（遮罩 + 确认执行/取消），删除走 core `delete_todos_many` 后刷新列表与统计。
- 导出：「导出全部 CSV」调 core `export_todos_csv()`（core 该接口固定导出全量，按钮文案明确标注全量）；「导出筛选 JSON」用 `serde_json` 输出当前筛选任务数组；「导出筛选 Markdown」生成 `- [ ]` / `- [x]` 清单（当前筛选）。统一写入 `<Lite 数据目录>/exports/`，界面显示完整路径，格式转换有单测。
- 拖拽排序刻意不做（原因与后续方案见第 6 节），界面不放拖拽假手柄。

### 5.3 综合看板「万年历」
- 新增纯模块 `src/calendar.rs`：核对原版 `PerpetualCalendar.vue` 确认 `weekDays = ['日','一','二','三','四','五','六']`（**周日起始**）。`build_year_calendar(year, today)` 用 `chrono` 生成 1～12 月网格，每格星期对齐，非当月补位一律 `None` 留空（不串上月/下月日期），标出 `is_today` 与周末列。
- 布局为卡片内 **4 列 × 3 行**；头部含「万年历」标题、`‹` 上一年、`{year} 年`、`›` 下一年、「今年」重置按钮；当天用 sky-500（`#0ea5e9`）填充格高亮，周末列玫瑰色文字；当前年份的当月卡片带青色淡边框强调。在默认窗口尺寸下与 4 张 KPI 卡、快速操作、最近待办面板**同屏完整展示**（截图 `align2b-dashboard-calendar.png` 实测）。
- 单测覆盖：2024 闰年 2 月恰 29 天、首尾补位不串日期；2026-12-28 周一落在周日为第 0 列时的第 1 列；切到 2027 后跨年无残留今天高亮。
- 排坑：日历 365 个数字与 84 个星期字若用 `Label` 组件会因 Label 以文本派生 a11y id 触发 GPUI debug `Duplicate a11y node id` panic，已改用非 stateful 纯 `div` 文本节点规避。

### 5.4 设置页与 AI 参数
- **主题切换**：设置页可切「深色科技 supertool」与「浅色 cupcake」（`ThemeMode::Light` + daisyUI cupcake 薄荷绿 `#65c3c8` / 米白 `#faf7f5` / 正文 `#4b4453`），`ui_style` 背景/卡片/边框/正文/弱字色与 `theme.tokens` 同步切换，浅色下按钮为浅底深字、深色下不残留白底块。持久化文件为 `<Lite 数据目录>/lite_settings.json`（启动读取，兼容早期内部名回退读取），带读写往返单测。
- **终端字号调节**：设置页提供 12 / 13 / 14 / 16 / 18 档位按钮，写入 `lite_settings.json`；新打开终端按该字号初始化。实时生效通过 `SettingsView` emit `TerminalFontSizeEvent`，`LiteShell` 订阅后遍历所有已打开 `TerminalView` 调 `set_font_size`：按纯函数 `terminal_metrics` 重算 font_size/line_height/cell_width，`cx.notify()` 后下一次 canvas prepaint 以新 cell 宽高重算 cols/rows 并经 channel → `apply_size` 触发 `handle.resize(rows, cols)` PTY resize（列宽/网格纯计算有单测）。
- **SQLite 原生文件选择**：数据库连接新增/编辑表单 SQLite 路径旁有「浏览…」按钮，调 GPUI 内置 `app.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false })`，异步选回路径后通过 `WindowHandle` 回填 `conn_path_input`。回填路径选择纯函数有单测，按钮界面截图 `align2b-db-sqlite-browse.png`；原生系统文件对话框弹窗截图未抓取（Wayland xdg-desktop-portal 原生对话框为独立系统进程窗口，交互打开后未在自动截图脚本内做鼠标驱动，功能与回填逻辑本身已验证并写明）。
- **AI 对话参数与自定义端点**：AI 页模型行新增「AI 参数」折叠面板：系统提示词输入（默认「你是 SuperTool 运维助手，回答简洁专业。」，留空不注入）、`temperature` 输入与 0.2/0.7/1.0 快捷按钮、`max_tokens` 输入与 2048/4096 快捷按钮，存于内存并在 AI 页/设置页共享 `lite_settings.json` 默认值（绝不写 API Key）。发送经 `build_chat_request_with_prefs` 组装真实 `ChatRequest`：非空系统提示词作为首条 `ChatMessage::system`（已有 system 原位更新不重复插）、temperature 校验 0..=2.0、max_tokens 限幅 128..32768；单测直接断言 `ChatRequest` 的 `model`、`messages`、`tools` 开关、`temperature`、`max_output_tokens`。自定义端点区整理为带明确标签的 `Base URL` / `Model ID` / `API Key（密码遮蔽）` 三个输入框 + 「使用自定义端点」主按钮；API Key 使用 `InputState::new(...).masked(true)` 密码遮蔽并带眼睛切换按钮，截图 `align2b-ai-params.png` 无密钥明文。

### 5.5 测试与实机验证（0.4.0）
- `cargo test -p desktop-gpui --offline`：**72 passed / 0 failed / 3 ignored**（新增待办搜索排序边界/日期校验/导出格式、万年历闰年与星期对齐、主题与字号偏好持久化、字号列宽与网格计算、分组 chips 聚合、`ChatRequest` 结构组装、原生选路回填共 10 项纯逻辑单测）。`crud_tests` 中**生产 `~/.supertool/supertool.db` 字节与 mtime 不变断言保留通过**。core `todo` 13/13、`database` 18/18、`ssh` 27/27 回归全部通过。
- 截图（均在 `desktop-gpui/screenshots/`）：`align2b-compare-todo.png`（左原版 Web 任务页 / 右 Lite 任务页批量选择状态）、`align2b-todo-batch-dialog.png`（高级新增表单已填演示草稿）、`align2b-dashboard-calendar.png`（KPI+最近待办+12 月万年历整版）、`align2b-servers-buttons-dark.png`（深色下青主色按钮/分组 chips/柔和危险按钮，无白胶囊）、`align2b-settings-light-theme.png`（浅色 cupcake 设置页，文字清晰，使用独立临时库目录验证未污染默认深色），另附 `align2b-ai-params.png`（AI 参数+遮蔽 API Key）与 `align2b-db-sqlite-browse.png`（SQLite 浏览按钮）。所有截图 md5 均不同，已逐张人工查看核对，不含密码/密钥明文。

## 6. 截至 0.4.0 与原版仍存在的差距汇总

| 未对齐项 | 现状 | 原因与承接方式 |
|---|---|---|
| 图标形状差异 | 侧栏/卡片用 gpui-kit 描边图标 | 原版用 Tabler SVG 图标集，gpui-kit 内置图标形状不同；保留原版菜单分组/顺序/主色方块配色贴近观感，不逐个自绘 SVG path。 |
| 待办拖拽排序 | 未实现，界面无假拖拽手柄 | GPUI 0.3 跨行列表拖拽（含滚动容器自动滚动与插入占位预览）需自绘拖拽状态机，风险高于按钮排序收益；当前以 4 种显式排序按钮 + `orderNum` 字段代替。后续方案：引入 `Drag`/`DragMove` 列表项状态机，松手后按新顺序调 core `update_todos_order`。 |
| 待办项目 / 重复待办 / 提醒协作 | 表单无项目字段、无循环周期编辑器 | 依赖原版独立「项目」管理页（`projects` 表与项目过滤树）及提醒后台通知/系统托盘，属非原生重写边界；基础字段与子任务已可用，项目与重复实例由原版/Web 承接（core 有 `create_repeat_instance`，后续可在无项目耦合前提下单列循环编辑）。 |
| 多级分组树管理 | 有平铺分组 chips + 新建分组与服务器入组弹窗 | 原版 `server_groups.parentId` 支持任意层级树；当前已支持分组表入库与 `groupId` 关联，但未做树形缩进与拖拽挂载编辑器。多级需求通过「生产/华东/支付」命名分组 + 分组 chips + 搜索组合过滤承接。 |
| 数据库写通道 / 执行选中 SQL / 多标签 SQL / 数据同步 / 结构同步 / ES / Redis / MySQL·PG 真实实例 | 仅只读 SQL（非 SELECT 拦截），无多标签/选中执行/同步与 ES·Redis 面板；MySQL/PG 未连真实实例 | 安全与范围边界：避免误写生产库，`db_execute_write` 不对 Lite 开放；数据/结构同步与 ES 依赖原版后台任务与 WS 进度，属明确承接范围（引导使用原版 SuperTool）。选中 SQL 可后续在只读限制内基于选区提取补齐。自动化只连本地 SQLite 与回环临时 sshd，不连生产 MySQL/PG，连接管理与双存储逻辑已测通但未对真实 MySQL/PG 实例联调。 |
| AI 附件 / 知识库 / 技能管理 / 悬浮窗 / 写库提案卡片 | AI 为 4 个白名单只读工具 + 用户确认卡片 + 会话持久化；不支持附件上传、知识库 RAG、技能热编辑、悬浮独立窗口、写库提案卡片 | 原版 AI 助手有大量 Vue 交互组件（ProposalCard、技能编辑器、知识库、悬浮多 webview）。Lite 保持「AI 不直接写库、工具调用需人工确认、凭据不进上下文」红线；复杂写库配置、知识库与技能管理继续用原版「AI 配置助手」承接。 |
| 9 个非原生重写菜单模块 | 消息、CI/CD 部署、日志聚合、Nginx、开发工具、笔记、Git 仓库、MFA、VPN 点击进「原版功能入口」承接说明页 | 刻意范围决策：9 个模块在 Tauri/Web 已有完整实现，涉及 LAN WebRTC、流式日志、MFA 交互等。Lite 保留与原版完全一致的侧栏位置/图标色/名称，点击给清晰原因与原版承接路径，不做无响应死按钮。 |
| 账号管理 / 备份轮换 / 局域网互传 / 内嵌 Web 服务 | 设置页只展示隔离信息 + 手动复制生产库快照到 Lite 目录 | 原版桌面端与 `stool serve` 已覆盖多用户 JWT、定时备份、LAN 发现与 TCP 传输；Lite 定位单机轻量原生面板，刻意不监听 14200/49152/49154 以免与正式版冲突。 |
| 真实系统输入法（IME）候选窗体验 | 终端已接 GPUI `handle_input` 自定义输入上下文（M2 已测合成上屏逻辑） | Wayland 系统输入法候选框位置、重排键与词组选词体验与桌面环境/输入法引擎（fcitx5/ibus）强相关，自动化只能注入合成字符，建议用户在真实桌面用中文输入法亲手验收一次终端中文输入。 |
| Tailwind 细粒度阴影 / 渐变 / 原版字体与像素密度 | GPUI 原生绘制近似布局、边框、圆角与主题色 | 无 CSS 引擎与 Web 字体管线（原版 Fira Sans woff2 未打包进 GPUI），渲染更朴素但内存与启动开销低，无 WebView 依赖。 |

---

## 7. 通宵波次 W3（项目与 CI/CD 流水线转换，普通 build 波次）

### 7.1 实现范围
- **项目**（`src/project_state.rs` + `src/project_view.rs`，对应 `/projects`、`/project/:id`）：
  - 列表页：页面头（eyebrow「项目」/「项目列表」/「项目进度、任务与投入统计」/+ 新增项目）、搜索（名称/描述/仓库/Git 地址）、归档筛选（进行中/已归档/全部）、分类筛选（全部/前端/后端/基础设施/其他/未分类）、项目色竖条卡片、统计（总任务/已完成/进行中/项目色进度条）、归档/取消归档、删除二次确认、全字段新增/编辑表单（名称必填、8 色 ColorPicker、描述、分类、gitUrl1/gitUrl2、repoPath1/repoPath2、branch1/branch2）。
  - 详情页：面包屑返回、头部项目色圆点/名称/分类/描述/4 项统计、3 页签（进行中/已完成/Git 提交）、快速添加项目任务、勾选完成/恢复、删除（二次确认）、按 completedAt 倒序的已完成列表与进度条、仓库信息卡与本地仓库提交列表（短 hash/仓库/作者/消息/日期）+ 点击展开 `git_commit_diff` 文本 diff、底部返回/编辑/归档按钮。
- **CI/CD 流水线**（`src/cicd_state.rs` + `src/cicd_view.rs`，对应 `/cicd`）：
  - 「一键部署」：左侧配置分组树（`/` 层级分组折叠、计数、搜索、分支/台数/最近部署过/审核锁、选中高亮）、预检结果徽标、开始部署/审核部署按钮；右侧配置详情条（名称/分支/服务器/构建工具/部署路径/重启脚本/多环境选择）、部署状态与取消、事件驱动实时日志、部署历史（状态图标与边框色、触发人/时间/分支/环境/耗时/错误、running 进度条、重新部署/回滚/取消、展开详情按结构化步骤日志优先、失败回退原始日志）。
  - 顶部「一键部署 / 部署配置」页签；部署配置页明确展示完整向导由原版承接的说明，不做缩水假表单。
  - **实时日志流**：复用 core `DeploySink`（`DeployProgressSink`/`DeployLogIdSink`/`DeployNotificationSink`），通过 Tokio `mpsc` → GPUI `cx.spawn` 前台事件循环逐条消费（含 500 行环形缓冲与阶段着色），**零 200ms 轮询**；`core::commands_logs::LogStreamSink` 计划 W4 日志页复用。
  - **操作与确认**：审核部署、取消部署、重新部署、回滚均弹出二次确认弹窗，操作经 `deploy_core` / `cancel_deploy_core` / `rollback_core` 执行；自动化仅用本地 mock 演示与临时 `/tmp` 仓库，绝不触发真实线上发布。

### 7.2 核心容错修复（向后兼容）
- `core/src/logic/project.rs::get_project_todos`：原实现 `row.get::<_, String>("tag")?` 在原版库允许 `tag=NULL` 时会令**整个项目任务列表读取失败**（本项目演示库 3 条任务中 2 条 tag 为 NULL → 详情页显示「暂无进行中的任务」而统计显示 1/3）。改为 `row.get::<_, Option<String>>("tag")?.unwrap_or_default()`，`priority` 同理默认 `medium`，新增回归测试 `project_todos_null_tag_tests` 通过，不破坏 Tauri 行为。

### 7.3 验证与截图
- `cargo test -p desktop-gpui --offline`：**79 passed / 0 failed / 3 ignored**（新增 12 项 W3 纯逻辑单测）；`cargo test -p supertool-core --offline project` 12/12 过。
- 安全：全部自动化测试与演示写入 `SUPERTOOL_LITE_DATA_DIR=/tmp/supertool-lite-demo` 与 `/tmp/stool-orig-ref`，Git 提交来自 `git init` 的 `/tmp/w3-demo-repo`；生产 `~/.supertool/supertool.db` 字节与 mtime 未变（`684032 / 1798387157877459742`）；无真实线上部署、无生产服务器变更。
- 截图（`desktop-gpui/screenshots/`）：`w3-compare-projects.png`、`w3-compare-cicd.png`（左原版 Web 隔离库 / 右 Lite）、`w3-projects-list.png`、`w3-project-detail.png`、`w3-project-git-tab.png`、`w3-cicd-pipeline-detail.png`、`w3-cicd-log-stream.png`、`w3-orig-projects.png`、`w3-orig-cicd.png`；md5 均不同，已逐张核对，不含真实凭据/域名/内网 IP。
- 完整「原版功能核对清单」及逐项「已实现并实测 / 受限未实现」见 `W3-CHECKLIST.md`，路由级状态见 `MIGRATION-MATRIX.md`。

---

## 8. 通宵波次 W4（Git 仓库管理 + 日志聚合 + 审计，0.5.0 deb）

### 8.1 三模块实现
- **Git 仓库**（`src/git_view.rs`，侧栏「Git 仓库」由承接说明页切换为真实页面）：
  - 仓库列表：页面头「代码 / Git 仓库」、扫描本地目录（core `scan_local_repos`，已登记去重）、搜索、卡片（名称/路径/远程/分支）、新增/编辑/删除二次确认。
  - 仓库详情三栏：左侧工作区改动统计（modified/added/deleted/untracked）与文件列表；中间本地分支列表（当前分支 ★ 高亮、单击筛选日志、新建分支弹窗、切换分支未提交改动拦截确认）；右侧提交历史（关键字+作者+哈希搜索、分支筛选、加载更多）+ 点击「查看 diff」按 `diff --git` 分文件折叠、增删行红绿背景高亮、旧/新行号与 `+/-` 标记。
  - core 复用：`git_log`、`git_current_branch`、`git_branches`、`git_status`、`git_create_branch`、`git_checkout`、`git_commit_diff`、`scan_local_repos`。
- **日志聚合**（`src/logs_view.rs`）：左侧 core `log_presets` 分组预设列表；流式查询 / 日志搜索模式切换；级别 chips（全部/DEBUG/INFO/WARN/ERROR）与关键字大小写不敏感过滤及黄色高亮区间；实时流复用 core `LogStreamSink` 同构事件经 Tokio `mpsc` → GPUI `cx.spawn` **增量追加**（2000 行环形缓冲，不整表重建、零 200ms 轮询）；导出当前过滤结果到 `<Lite>/exports/`、清空与停止流二次确认（仅清空本地缓冲，不 truncate 系统日志）。
- **操作审计**（`src/audit_view.rs`）：core `list_audit_with_source` 支持发起方（CLI/GUI/AI/用户）、结果（成功/失败/被拦截）、来源（本机/局域网/公网隧道/系统自动）筛选 + 关键字 + 日期范围筛选；点击行展开参数/结果 JSON 格式化详情，统一经 core `redact_secrets`/`redact_text` 脱敏；分页与脱敏 CSV 导出到 `<Lite>/exports/` 并显示完整路径。

### 8.2 验证与截图
- `cargo test -p desktop-gpui --offline`：**84 passed / 0 failed / 3 ignored**；`/tmp/git-w4-test-*` 临时 git 仓库集成测试覆盖建分支/切分支/状态/日志/diff，并断言生产库字节与 mtime 不变。core `project` 12/12、`database` 18/18、`ssh` 27/27 通过（core `git` 22/23，唯一失败为预存的 `symbolic_ref_lines_are_filtered` 对当前 git 符号引用输出的假设，未改 `git_basic.rs`）。
- 截图：`w4-compare-git.png`、`w4-compare-logs.png`（左原版隔离 Web / 右 Lite）、`w4-git-commit-diff.png`（按文件折叠 + 红绿增删行）、`w4-audit-detail.png`（密码与 token 均显示 `[已隐藏]`）、`w4-logs-stream.png`、`w4-git-repo.png` 等，无凭据/真实内网 IP 泄露。
- 完整核对清单见 `W4-CHECKLIST.md`，路由状态见 `MIGRATION-MATRIX.md`。

---

## 9. 通宵波次 W5（告警 + 备份 + Nginx，普通 build 不打 deb）

### 9.1 三模块实现
- **告警**（`src/alert_view.rs`，左下「告警」按钮进入；原版属更多功能中心，不破坏 13 项侧栏）：5 张真实指标卡（服务总数/正常/异常/到期资源/未确认告警）+ 4 页签（服务探测/资源到期/邮件配置/告警记录）；服务与资源 CRUD（core 隔离库直连）、本地模拟立即检查（不外发探测）、邮件配置仅展示与本地 mock 开关（绝不真实外发）、告警记录按级别/状态/关键字筛选与「确认」状态流转。
- **备份**（`src/backup_view.rs`，左下「备份」按钮进入）：完整备份导出（core `export_all_data_core` 写 Lite 隔离 `exports/`，不写生产目录）、导入模式（replace/merge）与强确认、自动备份设置（启用/每天每周/时间/路径展示与编辑）、数据库自动快照独立说明；备份任务 CRUD（源/目标路径校验 `validate_backup_paths` 禁止 `~/.supertool/supertool.db`、`/etc/` 与 `..` 穿越）；「立即备份」经 `ProgressSink` 同构事件通道增量驱动进度条（零 200ms 轮询）；备份历史（大小/时间/状态）与「恢复」强确认弹窗（Lite 仅隔离校验，真实覆盖恢复由原版承接）。
- **Nginx**（`src/nginx_view.rs`，侧栏运维组 Nginx 由承接说明页切为真实页面）：预设列表与站点/配置列表（server_name/listen/启用状态、搜索与状态筛选）、core `generate_nginx_config` 生成多行配置 + 等宽编辑器 + 行号 + 保存到指定路径（只准 `/tmp/nginx-w5-test` 或 Lite 目录）、core `parse_nginx_config` 解析与 `nginx -t -c /tmp/nginx-w5-test/nginx.conf -p /tmp/nginx-w5-test` 临时预检输出、「重载」完整二次确认弹窗（仅 mock/dry-run，绝不执行 `nginx -s reload` 或改 `/etc/nginx`）。

### 9.2 验证与截图
- `cargo test -p desktop-gpui --offline`：**88 passed / 0 failed / 3 ignored**；core `backup` 5/5、`nginx` 120/120 通过；生产 `~/.supertool/supertool.db` 字节与 mtime 不变。
- 截图：`w5-compare-alert.png`、`w5-compare-backup.png`、`w5-compare-nginx.png`（左原版隔离 Web / 右 Lite）、`w5-backup-progress-or-history.png`（72% 事件驱动进度）、`w5-alert-services.png`、`w5-alert-history.png`、`w5-nginx-editor.png`（core 生成配置 + 行号）。无真实凭据/webhook/内网 IP。
- 完整核对清单见 `W5-CHECKLIST.md`，路由状态见 `MIGRATION-MATRIX.md`。当前已装 deb 仍为 `supertool-lite 0.5.0`（本波按计划普通 build 未打 deb）。

---

## 10. 通宵波次 W6（笔记 + MFA + 记账 + 周报/报表 + 更多功能入口，0.6.0 deb）

### 10.1 实现与入口
- **笔记**（侧栏开发组「笔记」切为真实页面）：core `get_all_notes`/`add_note`/`update_note`/`delete_note`/`get_all_note_groups`/`add_note_group` 直连；笔记本分组与新建、置顶、标题/正文搜索、新建/编辑/删除二次确认、编辑与 Markdown 预览切换（标题/列表/代码块/粗体/引用）。
- **MFA**（侧栏安全组「MFA」切为真实页面）：core `get_all_mfa_secrets`/`add_mfa_secret`/`update_mfa_secret`/`delete_mfa_secret`/`generate_totp`/`parse_otp_auth_uri` 直连；issuer 筛选与搜索、Base32 校验、otpauth:// URI 导入、编辑/删除二次确认；本地每秒 timer 驱动 TOTP 6 位码与 30 秒倒计时进度条（SHA1/6 位/30s），点击「复制动态码」写入系统剪贴板并提示（只复制动态码，不复制密钥）。core 新增向后兼容 helper `mfa::totp_at_step` 供 RFC 向量单测，原 Tauri 行为不变。
- **记账**：core `get_accounting_records`/`add_accounting_record`/`update_accounting_record`/`delete_accounting_record`/`get_accounting_categories` 直连；类型/分类/月份/关键字筛选、金额非负最多两位小数校验与两位小数格式化、月度收入/支出/结余汇总卡、GPUI 原生分类占比条、CSV 导出到隔离 `exports/`。
- **周报/报表**（`/weekly` 与 `/report`）：本周/上周周期切换、基于隔离库真实任务/项目/笔记/告警/备份记录聚合（不编造数字）、Markdown 预览、复制 Markdown 与导出 `.md` 到隔离 `exports/` 并显示路径。
- **更多功能入口**：底部工具条新增「更多功能」按钮直达原生网格页（保留「更多 / 设置」）；按原版分组列出全部入口，已转原生卡片点击进入具名可关闭 Tab，未转显示「由原版 SuperTool / Web 承接」说明。

### 10.2 安全与验证
- MFA 所有自动化与截图只用 RFC 6238 标准测试密钥 `GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ` 于 `/tmp` 隔离库自建令牌；绝不读取/拷贝/显示生产 `~/.supertool/supertool.db` 真实密钥或真实验证码；截图 `w6-mfa-totp.png` 仅显示 6 位动态码与倒计时。
- `cargo test -p desktop-gpui --offline`：**92 passed / 0 failed / 3 ignored**；生产库字节与 mtime 不变断言通过。
- 截图：`w6-compare-notes.png`、`w6-compare-accounting.png`、`w6-mfa-totp.png`、`w6-weekly.png`、`w6-morehub.png`、`w6-notes-editor.png` 等。核对清单见 `W6-CHECKLIST.md`，路由状态见 `MIGRATION-MATRIX.md`。

---

## 11. 通宵波次 W7（VPN + 磁盘清理 + 开发工具箱，普通 build 不打 deb）

### 11.1 三模块实现
- **VPN**（侧栏安全组「VPN」切为真实页面）：隔离/mock 隧道与 Peer 列表（名称、接口/地址、端点、状态徽标、收发流量；无真实统计显示 `↑ - ↓ -` 不编造数字）、配置只读详情中 `PrivateKey`/`PresharedKey` 一律脱敏为 `***`（单测断言无原文泄漏）、连接/断开二次确认弹窗（仅 mock 记录，绝不执行 `wg-quick up/down`、`ip link` 或修改 `/etc/wireguard`）。
- **磁盘清理**（加入「更多功能」网格已转原生入口）：路径安全校验仅允许 `/tmp/` 下隔离目录、拒绝 `/`、`/etc`、`/usr`、用户家目录（含 `~/.cache`、`target`）与 `..` 穿越；后台 Tokio 线程异步递归扫描 + `mpsc` 进度事件回 UI（已扫描文件数/当前目录，不卡主线程、不 200ms 轮询）；目录/大文件占用排行（大小 B/KB/MB/GB、文件数、占比条）、风险标签（安全可清/谨慎确认/不建议清理，高风险默认不勾选）、类型/风险筛选、选中合计大小与强确认删除弹窗（明确列出将删项与不可逆提示）。
- **开发工具箱**（侧栏开发组「开发工具」切为真实页面）：左分类 + 搜索 + 16 个原生工具列表，右工具名/说明/输入区/选项行/操作按钮/输出区（红字错误提示，切工具工作区干净隔离）。16 个工具：`devtools_logic.rs` 纯 Rust 实现 JSON 工具（2/4 缩进、压缩/校验）、BASE64（编解码/URL-safe）、URL（编解码/component）、Hex（编解码/大小写）、HTML 编解码、Unicode 互转、哈希（MD5/SHA1/SHA256/SHA512/大小写）、HMAC（MD5/SHA1/SHA256/大小写）、JWT 解码（明确仅解码不验签）、正则（i 标志/匹配列表/替换）、文本 Diff、变量名转换、进制转换（2/8/10/16）、颜色转换（HEX↔RGB + 色值格式化）、时间戳（秒/毫秒、日期互转）、UUID 批量生成（数量/大写/去横线）；提供执行/填充示例/复制输出/输入↔输出交换/清空，每个工具选项分支与非法/空输入均有单测。其余工具由原版承接并在页面底部统一注明，不放占位卡。

### 11.2 验证与截图
- `cargo test -p desktop-gpui --offline`：**98 passed / 0 failed / 3 ignored**；所有演示与测试仅使用 `/tmp/disk-w7-test-demo` 与 mock VPN 假配置；生产 `~/.supertool/supertool.db` 字节与 mtime 不变；已装 deb 仍为 `supertool-lite 0.6.0`（本波普通 build 未打 deb）。
- 截图：`w7-vpn.png`（PrivateKey/PresharedKey 均 `***`）、`w7-disk-cleaner.png`（`/tmp/disk-w7-test-demo` 排行与风险标签）、`w7-devtools-box.png`（JSON 格式化结果）、`w7-devtools-workspace.png`（文本 Diff 红绿增删行）。核对清单见 `W7-CHECKLIST.md`，路由状态见 `MIGRATION-MATRIX.md`。

---

## 12. 通宵波次 W8（全路由/入口/主题总核对 + 消息盘点 + 0.7.0 deb）

### 12.1 入口与全局一致性
- 核对并修复「更多功能」网格过期文案：VPN(22)、开发工具(21)、磁盘清理(23) 及此前已迁模块全部显示「进入原生页面 →」并直达原生页；新增单测遍历 `native_only` 全部已迁 NavId，断言在 `MORE_HUB_ENTRIES` 为 `Native` 且卡片文案不含「由原版承接」，防止后续再漏同步。
- 对照 `src/router/index.ts` 全 26 条路由写逐页核对表（见 `W8-CHECKLIST.md`）：侧栏 4 组 13 项 + 更多功能入口的侧栏、卡片、TabBar 名称、底部「当前模块」四处一致，承接页均有清晰说明无死按钮。
- 剩余高价值页盘点：`/messages` → `src/lanchat/LanChatApp.vue`，Rust 侧 `tauri/src/commands/lanchat_bridge.rs` + `lan_message_notify.rs` + `main.rs` 共 225 处 `AppHandle` 宿主耦合，独立 `lanchat.sqlite3` 与 mDNS/TCP/UDP、WebRTC、远控画面，core 无可独立直连纯文本接口；按约束不做假聊天窗口，保留清晰承接页（截图 `w8-compare-messages-or-hub.png`），自动化不向局域网发送任何消息/文件。`/image` 等维持明确承接。

### 12.2 浅色主题排雷与小缺口
- `ui_style.rs` 补 `surface_alt_c()`/`fg_c()`/`code_fg_c()`/`code_muted_c()`/`diff_*_c()`，替换 W3–W7 新页面硬编码深色输出区与浅色文字；niri 实机浅色 `cupcake` 遍历取证 `w8-light-git.png`、`w8-light-devtools.png`，无浅底白字或突兀黑块，随后切回默认深色 `supertool`。
- 小缺口 1 项：SQL 编辑器新增「执行选中 SQL」（`db_sql::selected_or_full_sql` 纯函数 + `check_read_only_sql` 只读保护 + 单测）。

### 12.3 验证与交付
- `cargo test -p desktop-gpui --offline`：**99 passed / 0 failed / 3 ignored**；生产 `~/.supertool/supertool.db` 字节与 mtime 不变；`supertool-lite 0.7.0` deb 安装并验证与正式版 `super-tool 7.111.11` 共存，默认隔离库 release 出窗无 panic。
- 完整核对表见 `W8-CHECKLIST.md`，路由状态见 `MIGRATION-MATRIX.md`。剩余给 W9：总回归、Release 终版 `0.8.0` 与晨间报告。
