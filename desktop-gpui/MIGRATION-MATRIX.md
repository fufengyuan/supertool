# SuperTool Lite 迁移矩阵（Tauri 路由 → GPUI 页面）

| 原版路由 | 原版页面 | Lite 状态 | 完成度 | 截图路径 | 已知差异 / 承接方式 |
|---|---|---|---|---|---|
| `/` | 综合看板 Dashboard.vue | ✅ 原生完整 | 高 | `screenshots/align2b-dashboard-calendar.png`, `screenshots/align2b-release-0.4.0.png` |
| `/todo` | 任务 TodoList.vue | ✅ 原生完整 | 高 | `screenshots/align2b-compare-todo.png`, `screenshots/align2b-todo-batch-dialog.png` |
| `/projects` | 项目列表 ProjectList.vue | ✅ 原生完整 | 高 | `screenshots/w3-compare-projects.png`, `screenshots/w3-projects-list.png` |
| `/project/:id` | 项目详情 ProjectDetail.vue | ✅ 原生完整 | 高 | `screenshots/w3-project-detail.png`, `screenshots/w3-project-git-tab.png` |
| `/servers` | 服务器 ServerManager.vue | ✅ 原生完整 | 高 | `screenshots/align2a-compare-servers.png`, `screenshots/align2b-servers-buttons-dark.png` |
| `/cicd` | CI/CD CiCdConfig.vue + DeployPanel.vue | ⚠️ 原生部分 | 中高 | `screenshots/w3-compare-cicd.png`, `screenshots/w3-cicd-pipeline-detail.png`, `screenshots/w3-cicd-log-stream.png` |
| `/database` | 数据库 DBManager.vue | ⚠️ 原生部分 | 高 | `screenshots/align2a-compare-database.png`, `screenshots/align2b-db-sqlite-browse.png` |
| `/image` | 图像处理 ImageTool.vue | ❌ 承接页 | — | — | 独立路由承接；DevTools「图像处理」工具已真实实现压缩/格式/尺寸，输出 `*_lite.ext`；二维码图片解析明确边界 |
| `/login` `/pair` | 登录/配对 | ❌ 承接页 | — | — | 多用户 JWT 与设备配对属原版账号体系，Lite 单机隔离免登录 |
| `/messages` | 消息 LanChatApp.vue | ✅ 原生（核心三项） | 高 | `qa-notes/MSG-messages/chat-view.png` | 仅迁局域网聊天 / LocalSend 互传 / RustDesk 远控，不迁游戏/模型/桌宠；本机 Wayland portal 缺屏幕共享能力时抓屏需 `RUSTDESK_FORCED_DISPLAY_SERVER=x11`；详见 `qa-notes/MSG-messages.md` |
| `/alert` | 告警 AlertView.vue | ⚠️ 原生部分 | 中高 | `screenshots/w5-compare-alert.png`, `screenshots/w5-alert-history.png` |
| `/git` | Git 仓库管理 GitRepoList.vue + GitManager.vue | ⚠️ 原生部分 | 高 | `screenshots/w4-compare-git.png`, `screenshots/w4-git-commit-diff.png` |
| `/logs` | 日志聚合 LogAggregator.vue | ⚠️ 原生部分 | 中高 | `screenshots/w4-compare-logs.png`, `screenshots/w4-logs-stream.png` |
| `/audit` | 操作审计 AuditView.vue | ✅ 原生完整 | 高 | `screenshots/w4-audit-detail.png` |
| `/nginx` | Nginx 管理 NginxManager.vue | ⚠️ 原生部分 | 中高 | `screenshots/w5-compare-nginx.png`, `screenshots/w5-nginx-editor.png` | G15：原版 12 个子 tab（Server/Upstream/HTTP/Stream/Cert/模板/基本设置/额外参数/黑白名单/密码文件/静态站点/日志）已补齐并真实落库；空库有「＋ 新增预设」(`nginx-empty-add-preset`) 入口；配置编辑器/预检/core 解析真实，重载仅 mock/dry-run 记录、绝不执行真实 reload；ACME 签发、SSH/SFTP 上传下载仅边界说明，静态站点目录/日志查看限隔离目录（独立验收 `/tmp/qa-G15-nginx-tabs/REPORT.md` PASS） |
| `/backup` | 数据备份 DataBackup.vue + DbAutoSnapshot.vue | ⚠️ 原生部分 | 中高 | `screenshots/w5-compare-backup.png`, `screenshots/w5-backup-progress-or-history.png` |
| `/notes` | 笔记 NoteManager.vue | ✅ 原生完整 | 高 | `screenshots/w6-compare-notes.png`, `screenshots/w6-notes-editor.png` | 原生笔记列表/编辑/分组/删除确认 |
| `/mfa` | MFA 动态口令 MfaManager.vue | ✅ 原生完整 | 高 | `screenshots/w6-mfa-totp.png` |
| `/weekly` `/report` | 周报 WeeklyReport.vue + 任务报告 TodoReport.vue | ✅ 原生完整 | 中高 | `screenshots/w6-weekly.png` |
| `/accounting` | 记账 AccountingBook.vue | ⚠️ 原生部分 | 中高 | `screenshots/w6-compare-accounting.png`, `screenshots/w6-accounting.png` |
| `/vpn` | VPN 管理 VPNManager.vue | ⚠️ 原生部分 | 中高 | `screenshots/w7-vpn.png` | 已知差异：仓库缺 `lite_vpn_configs` 建表/迁移，当前仅能验空态与 mock 状态刷新；真实 WireGuard 隧道/连接由原版承接 |
| `/disk-cleaner` | 磁盘清理 DiskCleaner.vue | ⚠️ 原生部分 | 中高 | `screenshots/w7-disk-cleaner.png` |
| `/devtools` `/tools` | 开发工具 DevTools.vue | ⚠️ 原生部分 | 高 | `screenshots/w7-devtools-box.png`, `screenshots/w7-devtools-workspace.png` | 门户 9 分类 + 40 工具工作台、统一文件选择器；AES/SM4/DES/3DES/Rabbit/SM2/RSA/QR/条码/图像等真实实现；二维码图片解析、Bcrypt、`wss://` 明确边界 |
| `/settings` | 设置 SettingsView.vue | ⚠️ 原生部分 | 中高 | `screenshots/align2b-settings-light-theme.png` |
| `/assistant` | AI 配置助手 | ⚠️ 原生部分 | 中高 | `screenshots/align2b-ai-params.png`, `screenshots/m8-ai-tool-confirmed.png` |

## 第五阶段（0.10.0）布局骨架与表单整改状态

| 页面 / 表单 | 0.10.0 状态 | 说明 |
|---|---|---|
| 全局侧栏/框架 | 已整改 | 激活项统一蓝灰底+左蓝竖条+右蓝点；蓝色闪电 logo；去掉重复底部状态栏；Tab 上限 6 |
| 综合看板 | 已整改 | 状态胶囊条、4 KPI（待办/服务器/项目/告警）、快速操作 5 按钮、最近待办/部署双栏；万年历农历/节假日仍为近似 |
| 任务 + 添加/编辑弹窗 | 已整改 | 纯快捷输入+单行工具栏、今日进度、项目分组/已完成折叠、唯一复选框、中文优先级色块、520px 居中 3+2 栅格弹窗 |
| 数据库 + 连接弹窗 | 已整改 | 顶部 Navicat 图标工具条、左 288px 连接/表树 + 右工作区、520px 居中两列栅格连接弹窗 |
| 服务器 + 添加/编辑弹窗 | 已整改 | 页头 4 按钮、紧凑 224×134 卡片+4 图标钮、列表视图切换、625px 居中弹窗含表单内测试连接 |
| 开发工具 | 已整改 | 5 列分类工具宫格门户 + 搜索过滤，点卡片进入工作台 |
| CI/CD | 已整改 | 去孤立状态筛选标签、通栏展开详情改小箭头 |
| 设置 | 已整改 | PageHeader + tabs-bordered 页内页签 + 主题色板 |
| 其余原生页（Git/日志/笔记/记账/MFA/项目/VPN/备份/告警/周报） | 待协调者逐页验收 | 按 LAYOUT-GAP-MATRIX.md 第 2.8/3 节清单继续核对 |

> 详细差距与截图索引见 `LAYOUT-GAP-MATRIX.md`、`PHASE5-REPORT.md`；本阶段改动仅留本地，待协调者亲自验收后再决定是否提交推送。
