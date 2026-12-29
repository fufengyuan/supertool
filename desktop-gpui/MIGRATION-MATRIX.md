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
| `/image` | 图像处理 ImageTool.vue | ❌ 承接页 | — | — | 压缩/转格式/尺寸调整依赖图形栈，由原版承接 |
| `/login` `/pair` | 登录/配对 | ❌ 承接页 | — | — | 多用户 JWT 与设备配对属原版账号体系，Lite 单机隔离免登录 |
| `/messages` | 消息 LanChatApp.vue | ❌ 承接页 | — | `screenshots/w8-compare-messages-or-hub.png` |
| `/alert` | 告警 AlertView.vue | ⚠️ 原生部分 | 中高 | `screenshots/w5-compare-alert.png`, `screenshots/w5-alert-history.png` |
| `/git` | Git 仓库管理 GitRepoList.vue + GitManager.vue | ⚠️ 原生部分 | 高 | `screenshots/w4-compare-git.png`, `screenshots/w4-git-commit-diff.png` |
| `/logs` | 日志聚合 LogAggregator.vue | ⚠️ 原生部分 | 中高 | `screenshots/w4-compare-logs.png`, `screenshots/w4-logs-stream.png` |
| `/audit` | 操作审计 AuditView.vue | ✅ 原生完整 | 高 | `screenshots/w4-audit-detail.png` |
| `/nginx` | Nginx 管理 NginxManager.vue | ⚠️ 原生部分 | 中高 | `screenshots/w5-compare-nginx.png`, `screenshots/w5-nginx-editor.png` |
| `/backup` | 数据备份 DataBackup.vue + DbAutoSnapshot.vue | ⚠️ 原生部分 | 中高 | `screenshots/w5-compare-backup.png`, `screenshots/w5-backup-progress-or-history.png` |
| `/notes` | 笔记 NoteManager.vue | ❌ 承接页 | 高 | `screenshots/w6-compare-notes.png`, `screenshots/w6-notes-editor.png` |
| `/mfa` | MFA 动态口令 MfaManager.vue | ✅ 原生完整 | 高 | `screenshots/w6-mfa-totp.png` |
| `/weekly` `/report` | 周报 WeeklyReport.vue + 任务报告 TodoReport.vue | ✅ 原生完整 | 中高 | `screenshots/w6-weekly.png` |
| `/accounting` | 记账 AccountingBook.vue | ⚠️ 原生部分 | 中高 | `screenshots/w6-compare-accounting.png`, `screenshots/w6-accounting.png` |
| `/vpn` | VPN 管理 VPNManager.vue | ⚠️ 原生部分 | 中高 | `screenshots/w7-vpn.png` |
| `/disk-cleaner` | 磁盘清理 DiskCleaner.vue | ⚠️ 原生部分 | 中高 | `screenshots/w7-disk-cleaner.png` |
| `/devtools` `/tools` | 开发工具 DevTools.vue | ⚠️ 原生部分 | 中高 | `screenshots/w7-devtools-box.png`, `screenshots/w7-devtools-workspace.png` |
| `/settings` | 设置 SettingsView.vue | ⚠️ 原生部分 | 中高 | `screenshots/align2b-settings-light-theme.png` |
| `/assistant` | AI 配置助手 | ⚠️ 原生部分 | 中高 | `screenshots/align2b-ai-params.png`, `screenshots/m8-ai-tool-confirmed.png` |
