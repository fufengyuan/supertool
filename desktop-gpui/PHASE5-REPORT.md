# SuperTool Lite 第五阶段（0.10.0）布局骨架与表单整改报告

日期：2026-12-29 · 状态：**仅事实汇报，留待协调者（Matrix）亲自验收；本阶段改动未 commit、未 push**。

## 1. 版本与交付

- 交付包：`desktop-gpui/dist/SuperTool-Lite-0.10.0-linux-amd64.deb`（已安装到本机）
- `dpkg -l`：`ii super-tool 7.111.11`、`ii supertool-lite 0.10.0`
- 生产库 `~/.supertool/supertool.db` 字节与 mtime 不变（`684032 / 1798387157`）
- `cargo test -p desktop-gpui --offline`：**112 passed / 0 failed / 3 ignored**
- 无本阶段残留进程与监听端口（14200/49152/14321/14322 无监听；协调者独立 18400 实例未触碰）

## 2. 本阶段整改清单（按验收单优先顺序）

1. **全局框架** `src/shell.rs`：侧栏激活项统一深蓝灰底 + 左侧细蓝竖条 + 右侧蓝点（不再随图标色变）；品牌图标改蓝色闪电方块；移除 shell 底部重复 StatusBar（消除双状态行）；Tab 上限 6 个自动关闭最旧非活动标签。
2. **综合看板** `src/overview_view.rs`：补「● 系统运行中 | 服务器 N 台 | 今日告警 N | 最近刷新 + 刷新」状态胶囊条；4 KPI 卡改回待办事项/服务器/项目/告警（含进度条、告警红字、内联小字，删底部「查看」横按钮）；快速操作卡片 5 个独立按钮（+ 添加待办 / CI/CD / 日志搜索 / 数据库 / 笔记）；最近待办（色点+截止日期）| 最近部署双栏；副标题去「Lite 验证版」字样。
3. **任务 + 表单** `src/todo_view.rs`：纯快捷输入框；单行工具栏（搜索 + 状态 + 排序 + `N 进行中` + `+ 更多` + 工具折叠）；今日进度条；按项目分组头 + 已完成折叠行；修掉每行两个复选框（仅批量工具模式出现第二个选择框）；删 `[high]` 英文与一排文字按钮，改中文优先级色块（高/中/低）+ 日期小字 + #标签 + 图标操作；新增/编辑改为 520px 居中模态弹窗（3+2 栅格、循环间隔/结束日期、底部 `取消 / 添加任务`）。
4. **数据库 + 连接弹窗** `src/db_view.rs`：顶部 Navicat 风格图标工具条；左 288px 连接/表树（`连接 N [+]`、表过滤、表列表）+ 右工作区（SQL 多标签、编辑器、分页、结果）；520px 居中两列栅格连接弹窗（类型联动 SQLite 路径/浏览、网络主机端口用户名密码库名、`测试连接/取消/保存`）；保留默认只读与写解锁安全机制。
5. **服务器 + 弹窗** `src/server_view.rs`：页头 4 按钮（添加服务器/刷新/管理分组/列表视图）；筛选行左分组分段 + 右搜索；紧凑 224×134 卡片（顶部状态色条 + 4 个 28×28 图标方钮：终端/SFTP/编辑/删除）+ 表格列表视图切换；625px 居中模态弹窗（名称*+端口两列、主机、用户名、密码/SSH 密钥分段与显示切换、分组树、标签、描述、底部 `测试连接/取消/保存`，表单内测试连接可测当前输入）。
6. **开发工具** `src/devtools_view.rs`：首页改 5 列分类工具宫格门户（标题图标 + 工具数 + 右上搜索过滤 + 分类分区大图标卡片），点卡片进入工作台，工作台提供「← 返回宫格」。
7. **CI/CD** `src/cicd_view.rs`：去除孤立溢出的「状态筛选:」标签；通栏「展开详情」灰条改为小箭头 `▸/▾`。
8. **设置** `src/settings_view.rs`：补 PageHeader（偏好/设置/副标题）与 `tabs-bordered` 页内页签（通用/AI 模型/数据与维护/关于）+ 主题色板选择器。

## 3. 可复现对比环境脚本

脚本：`desktop-gpui/run-side-by-side.sh`

```bash
# 启动（隔离数据快照，Web 独立 HOME + 端口 14322，Lite 独立数据目录，绝不写生产库）
./desktop-gpui/run-side-by-side.sh start 14322 p5layout
# 截图（当前屏幕按窗口几何拼左原版|右Lite）
./desktop-gpui/run-side-by-side.sh shot desktop-gpui/screenshots/p5-sbs.png
# 停止本脚本启动的 Web/Lite/Chrome
./desktop-gpui/run-side-by-side.sh stop
```

- 原版 Web：`http://127.0.0.1:14322/`（隔离 HOME `/tmp/sbs-p5layout/orig-home`，账号 admin，密码见 `/tmp/sbs-p5layout/serve.log`）
- Lite：`SUPERTOOL_LITE_DATA_DIR=/tmp/sbs-p5layout/lite-data`，与 `~/.supertool-lite` 及生产库完全隔离
- 数据快照由隔离 HOME 下 `stool serve` 新建，不读取、不复制生产库内容

## 4. Demo 直达钩子（一键起干净实例截「点开按钮后」状态）

统一使用 `SUPERTOOL_LITE_DATA_DIR` 指向隔离目录，并通过环境变量直达：

| 环境变量 | 值 | 直达状态 |
|---|---|---|
| `SUPERTOOL_LITE_ALIGN2_DEMO` | `todo-form` | 任务「添加任务」模态弹窗 |
| `SUPERTOOL_LITE_P4_DEMO` | `edit-task-form` | 编辑第一条任务模态弹窗 |
| `SUPERTOOL_LITE_ALIGN2_DEMO` | `servers-form` | 服务器「添加服务器」625px 模态弹窗 |
| `SUPERTOOL_LITE_P4_DEMO` | `server-list-view` | 服务器表格列表视图 |
| `SUPERTOOL_LITE_ALIGN2_DEMO` | `db-form` | 数据库连接居中模态弹窗 |
| `SUPERTOOL_LITE_P4_DEMO` | `db-selected-tree` | 数据库已选连接 + 左树展开到表 + 右工作区 |
| `SUPERTOOL_LITE_ALIGN2_DEMO` | `settings-ai` / `theme-light` | 设置页页内页签 / 浅色主题 |
| `SUPERTOOL_LITE_ALIGN2_DEMO` | `w7-devtools` | 开发工具宫格门户 |
| `SUPERTOOL_LITE_P4_DEMO` | `devtools-tool-workspace` | JSON 工具工作台 |
| `SUPERTOOL_LITE_P4_DEMO` | `accounting-form` | 新增凭证居中弹窗 |
| `SUPERTOOL_LITE_ALIGN2_DEMO` | `overview-calendar` | 综合看板 |
| `SUPERTOOL_LITE_P4_DEMO` | `cicd-wizard` | CI/CD 原生 4 步配置向导弹窗 |
| `SUPERTOOL_LITE_ALIGN2_DEMO` | `overview-calendar` | 含农历/节气/节假日底色的综合看板 |
| `SUPERTOOL_LITE_P4_DEMO` | `todo-dark` / `todo-light` | 任务页深/浅主题 |
| `SUPERTOOL_LITE_P4_DEMO` | `servers-tree` | 服务器多级分组树管理弹窗 |
| `SUPERTOOL_LITE_P4_DEMO` | `db-unlock` | 数据库写解锁风险确认 |
| `SUPERTOOL_LITE_P4_DEMO` | `disk-whitelist` | 磁盘清理自定义白名单 |
| `SUPERTOOL_LITE_P4_DEMO` | `db-tabs` | 数据库多查询标签 |

## 5. 截图索引（本机产物，`desktop-gpui/screenshots/`）

| 文件 | 内容 |
|---|---|
| `p5-dashboard.png` | 综合看板：状态胶囊、4 KPI、快速操作、最近待办/部署、万年历 |
| `p5-todo-add-modal.png` | 任务页与 520px 居中「添加任务」3+2 栅格弹窗 |
| `p5-todo-edit-modal.png` | 编辑任务弹窗 |
| `p5-server-modal.png` | 服务器页紧凑卡片与 625px 居中弹窗 |
| `p5-server-list.png` | 服务器表格列表视图 |
| `p5-db-tree.png` | 数据库左 288px 树 + 右工作区 |
| `p5-db-form.png` | 数据库连接居中两列弹窗 |
| `p5-settings-tabs.png` | 设置页 PageHeader + 页内页签 + 主题色板 |

## 6. 已知近似 / 未做项（如实记录）

- 万年历：仅公历 + 周末红色，未引入农历/节气/节假日底色（避免伪造不完整农历数据）。
- 服务器弹窗：未加「安全管控 / 执行审核」toggle 分区；标签与描述字段已具备。
- 数据库左树：固定 288px，未实现可拖拽分隔条；表过滤已在左树内完成。
- CI/CD 分步配置向导仍由原版承接；其余原生页（Git/日志/笔记/记账/MFA/项目/VPN/备份/告警/周报）二级表单待协调者验收后按 `LAYOUT-GAP-MATRIX.md` 继续整改。

> 本阶段所有改动留在本地工作区，未 commit、未 push；请协调者独立启动窗口、点击按钮核对后给出验收结论。

## 7. 0.11.0 补齐交付（接续未做项，不 commit / 不 push）

- 交付包：`desktop-gpui/dist/SuperTool-Lite-0.11.0-linux-amd64.deb`
- `cargo test -p desktop-gpui --offline`：**115 passed / 0 failed / 3 ignored**（新增农历数据、左树宽度钳制、CI/CD 4 步向导校验与 core 提交单测）
- 逐条补齐：万年历农历/节气/节假日底色（离线导出真实 1970–2050 数据）；服务器弹窗执行审核 toggle 分区并落库；数据库左树 4px 可拖拽分隔条（220–500px）；CI/CD 原生 4 步配置向导（提交 core `add_cicd_config`，不触发部署）；记账/告警/备份/Git/MFA/项目新增编辑与删除确认统一居中模态弹窗。
- 新增 Demo 钩子：`SUPERTOOL_LITE_P4_DEMO=cicd-wizard`（CI/CD 4 步向导）、`SUPERTOOL_LITE_ALIGN2_DEMO=overview-calendar`（含农历/节气的综合看板）、`SUPERTOOL_LITE_ALIGN2_DEMO=servers-form`（含执行审核分区）、`SUPERTOOL_LITE_ALIGN2_DEMO=accounting-form`（居中凭证弹窗）、`SUPERTOOL_LITE_P4_DEMO=db-selected-tree`（左树含拖拽分隔条）。
- 所有改动留在本地工作区，待协调者独立起环境逐页/逐弹窗验收。

### 0.11.0 新增截图

| 文件 | 内容 |
|---|---|
| `p511-lunar-calendar.png` | 综合看板万年历：农历/节气/节日小字与节假日红色底色高亮 |
| `p511-cicd-wizard.png` | CI/CD 原生 4 步配置向导（项目与分支 / 构建配置 / 部署目标 / 确认创建） |
| `p511-server-approval.png` | 服务器 625px 弹窗含「安全管控 / 执行审核」分区 |
| `p511-accounting-modal.png` | 记账新增凭证居中弹窗 |
| `p511-db-splitter.png` | 数据库左树 + 可拖拽分隔条 + 右工作区 |

## 8. CI/CD 单功能完全对齐交付（0.11.1，仅 CI/CD，未打包日志聚合）

- 交付包：`desktop-gpui/dist/SuperTool-Lite-0.11.1-linux-amd64.deb`（已安装 `ii 0.11.1`，正式版 `7.111.11` 与生产库 `684032 / 1798387157` 不变）。**本 deb 仅含 CI/CD 整改**，日志聚合的重写保留在工作区、未进入本包。
- 测试：`cargo test -p desktop-gpui --offline` **116 passed / 0 failed / 3 ignored**（新增 `cicd_full_save_tests::save_cicd_config_full_preserves_every_wizard_field_on_isolated_db` 与 `cicd_wizard::wizard_tests`）。
- **假保存修复**：发现并修正 `add_cicd_config` 4 参包装丢弃 `gitRepoId/localPath/buildTool/buildCommand/buildMode/parentBuildMode/servers/healthCheckUrl/groupName` 等字段的问题；在 `core/src/logic/mod.rs` 新增向后兼容的 `CoreService::save_cicd_config_exact(Value)`（不做 `sanitize_cicd_config_conditional` 条件清理），Lite 向导改调该方法；隔离库集成测试逐字段断言重新读库与填写值一致。
- 7 个独立 Demo 钩子（`SUPERTOOL_LITE_P4_DEMO`）：
  - `cicd-deploy`（一键部署页，340px 左树 + 右日志/历史）
  - `cicd-config-tree`（部署配置页，300px 左树 + 未选中引导卡）
  - `cicd-group-modal`（新建分组居中弹窗）
  - `cicd-wizard-1`（内嵌向导 Step 1 项目与分支，真实仓库/分支/扫描示例）
  - `cicd-wizard-2`（Step 2 构建配置，单体/多模块 + 多模块树 + Jar/Lib）
  - `cicd-wizard-3`（Step 3 部署目标，服务器多选 + 展开高级设置/多环境）
  - `cicd-wizard-4`（Step 4 确认创建汇总）
- 截图：`screenshots/p6-cicd-deploy.png`、`p6-cicd-config-tree.png`、`p6-cicd-group-modal.png`、`p6-cicd-wizard-1.png` ~ `p6-cicd-wizard-4.png`。
- 改动均留本地，不 commit、不 push；待协调者按 7 状态亲自对照验收。

## 9. CI/CD 0.11.2 新尺子收口（仅 CI/CD，未打包日志聚合）

- 交付包：`desktop-gpui/dist/SuperTool-Lite-0.11.2-linux-amd64.deb`（`ii 0.11.2`，正式版 `7.111.11` 与生产库 `684032 / 1798387157` 不变，未 commit/push）。
- 测试：`cargo test -p desktop-gpui --offline` **117 passed / 0 failed / 3 ignored**。
- 按「整体骨架以原版 Vue 为准 + Fluent 2 / IBM Carbon 组件级规范、禁止自造替代控件」整改：
  - 新增 `src/dropdown.rs`（gpui-component `Select` 标准下拉），替换 Git 仓库、部署分支、构建方式、构建工具、流水线状态筛选 5 处 chips；目标服务器改勾选列表。
  - 自认 3 项近似全部补齐：多模块行 5 个独立输入框（`ModuleInputs`）、切仓库确认后自动重扫、「选择目录」调 GPUI 原生 `prompt_for_paths(directories: true)` 并自动扫描（附平台代码证据 `gpui_platform_linux-0.3.0/src/linux/platform.rs:818-837`）。
  - `shell.rs` 的 `SUPERTOOL_LITE_P4_DEMO` 整块改 `cx.defer_in(window, ...)`，确保 7 个 CI/CD 钩子在干净新进程直接落到对应状态。
- 7 个钩子（均已实机截图 `screenshots/p7-cicd-*.png`）：`cicd-deploy`、`cicd-config-tree`、`cicd-group-modal`、`cicd-wizard-1`、`cicd-wizard-2`、`cicd-wizard-3`、`cicd-wizard-4`。
- 日志聚合重写仍留在工作区，未进入本包；待协调者对 CI/CD 亲自验收通过后再单独交付。
