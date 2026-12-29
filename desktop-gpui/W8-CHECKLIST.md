# W8 — 全路由逐页核对表 + 入口/主题总核对 + 剩余高价值页盘点

## 1. 全路由核对表（对照 `src/router/index.ts`）
| 路由 path | 原版菜单/入口名称 | Lite 状态 | Lite 页面组件 | 实测点击结论 |
|---|---|---|---|---|
| `/login` `/pair` | 登录/配对 | 承接页（原版账号体系） | 设置页说明 | 由原版/Web 承接，多用户 JWT 不在 Lite 范围 |
| `/` | 综合看板 | 原生完整 | `OverviewView` | 4 KPI + 快速操作 + 最近待办 + 12 月万年历 |
| `/todo` | 任务 | 原生完整 | `TodoView` | 快速/高级表单、搜索排序、批量确认、CSV/JSON/MD 导出 |
| `/messages` | 消息 | 承接页 | `HandoffPage` | 见第 2 节：lanchat 深度绑 AppHandle，不做假聊天窗口 |
| `/weekly` | 周报 | 原生完整 | `WeeklyView` | 周期选择、真实数据聚合、Markdown 预览/复制/导出 |
| `/projects` | 项目 | 原生完整 | `ProjectView` | 列表/详情/页签/CRUD/归档 |
| `/project/:id` | 项目详情 | 原生完整 | `ProjectView` | 进行中/已完成/Git 提交 + diff |
| `/servers` | 服务器 | 原生完整 | `ServerView` | 卡片网格、CRUD、分组 chips、测试连接 |
| `/database` | 数据库 | 原生部分 | `DatabaseView` | 连接 CRUD/双存储、表过滤/索引、只读 SQL + **W8 补「执行选中 SQL」**；写通道/多标签由原版承接 |
| `/alert` | 告警 | 原生中高 | `AlertView` | 4 页签/指标卡/CRUD/确认流转；真实通知外发由原版承接 |
| `/cicd` | CI/CD | 原生中高 | `CiCdView` | 一键部署/配置树/事件日志/预检/触发取消回滚；完整向导由原版承接 |
| `/git` | Git 仓库 | 原生高 | `GitView` | 仓库 CRUD/分支/提交 diff 红绿高亮/工作区状态；Stash/远端推拉由原版承接 |
| `/logs` | 日志聚合 | 原生中高 | `LogsView` | 预设/流式+搜索/级别高亮/事件驱动；远程 grep 由原版承接 |
| `/audit` | 操作审计 | 原生高 | `AuditView` | 筛选/脱敏详情/分页/脱敏 CSV |
| `/nginx` | Nginx | 原生中高 | `NginxView` | 预设/站点/core 生成与 `nginx -t` 临时预检/重载确认；12 子页签由原版承接 |
| `/vpn` | VPN | 原生中高 | `VpnView` | 隔离 mock 隧道/私钥脱敏/启停确认；真实接口由原版承接 |
| `/backup` | 数据备份 | 原生中高 | `BackupView` | 导出/导入/自动备份设置/任务/进度/历史/恢复确认；定时守护由原版承接 |
| `/disk-cleaner` | 磁盘清理 | 原生中高 | `DiskCleanerView` | `/tmp` 隔离扫描/排行/风险标签/强确认；重复查找由原版承接 |
| `/mfa` | MFA | 原生高 | `MfaView` | 令牌 CRUD/URI 导入/TOTP 倒计时/复制；二维码识别由原版承接 |
| `/accounting` | 记账 | 原生中高 | `AccountingView` | 账目 CRUD/筛选/月度卡/分类条/CSV；预算审批由原版承接 |
| `/report` | 任务报告 | 原生中高 | `WeeklyView` | 与周报同源（周报/任务报告切换 + 真实聚合导出） |
| `/devtools` | 开发工具 | 原生中高 | `DevToolsView` | 16 个完整纯 Rust 工具；其余由原版承接 |
| `/image` | 图像处理 | 承接页 | `HandoffPage` | 压缩/转格式/尺寸调整依赖图形栈，由原版承接 |
| `/assistant` | AI 配置助手 | 原生中高 | `AiView` | 白名单只读工具/会话持久化/AI 参数；知识库技能由原版承接 |
| `/more` | 更多功能 | 原生完整 | `MoreHubView` | 原生入口网格，已转直达具名 Tab，未转明确承接 |
| `/settings` | 设置 | 原生中高 | `SettingsView` | 主题/终端字号/AI 偏好/快照导入；账号管理由原版承接 |

侧栏 4 组 13 项顺序/名称/图标色与原版 `MainLayout.vue` 完全一致；已转原生入口的侧栏、更多功能卡片、TabBar 名字、底部「当前模块」四处一致（单测 `w6_tests` 遍历断言全部已迁 nav 在 MORE_HUB_ENTRIES 为 native）。

## 2. 消息路由（`/messages` → `src/lanchat/LanChatApp.vue`）技术盘点
- `src/router/index.ts` 注释明确：旧 `core/lan.rs` + `lan_*` 命令已于 2026-12-04 删除，消息由移植自 `DumKing/lanchat` 的独立库接管，独立数据库 `lanchat.sqlite3`。
- `tauri/src/commands/lanchat_bridge.rs`、`tauri/src/lan_message_notify.rs`、`tauri/src/main.rs` 中共有 **225 处 `AppHandle` 宿主耦合**（mDNS 发现、TCP/UDP 传输、系统通知、桌宠全局快捷键、WebRTC 音视频、30fps 远控画面），core 没有可独立直连的纯文本消息/文件互传接口。
- **结论**：按硬约束不强行迁移、不做假聊天窗口与假收消息；Lite 提供对齐原版「消息」视觉风格的清晰承接页（标题 + 卡片说明 + 引导使用正式版），自动化测试不向局域网广播或发送任何消息/文件。

## 3. 浅色 `cupcake` 主题排雷
- 在 `ui_style.rs` 新增 `surface_alt_c()`、`fg_c()`、`code_fg_c()`、`code_muted_c()`、`diff_context_c()`/`diff_add_c()`/`diff_del_c()`/`diff_hunk_c()`；将 W3–W7 新页面（日志/代码/输出区、Diff 增删行、Markdown 预览等）硬编码 `0x141418`/`0x1b2130`/`0xdce3ec`/`0x8b99ad` 替换为主题感知 helper。
- niri 实机切 `cupcake` 浅色遍历 Git / DevTools 等新页面，证据 `w8-light-git.png`、`w8-light-devtools.png`；卡片边界、文字对比度、输入框、表格、chips 均清晰可读，无浅底白字或突兀黑块；测完切回默认深色 `supertool`。

## 4. W8 补的小缺口
- **SQL 编辑器「执行选中 SQL」**：`DatabaseView::run_selected_sql` 读取 `Editor::selected_text()`，经 `db_sql::selected_or_full_sql` 纯函数（无选区回退整段）与原有 `check_read_only_sql` 只读保护后调用 `db_query`；新增单测 `selection_tests::selected_sql_falls_back_to_full_when_empty`。

## 5. 截图与剩余给 W9 项
- 截图：`w8-morehub-final.png`、`w8-light-git.png`、`w8-light-devtools.png`、`w8-compare-messages-or-hub.png`、`w8-release-0.7.0.png`。
- 留给 W9：总回归、Release 终版包 0.8.0 与晨间报告；承接页模块（消息/WebRTC、图像、AI 知识库技能、CICD 完整向导、Nginx 12 子页签、记账预算审批等）维持清晰说明。
