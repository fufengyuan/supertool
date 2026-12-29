# W5 — 告警 + 备份 + Nginx 原版功能核对清单

## 核对范围
- `/alert` → `src/views/alert/AlertView.vue`（4 页签：服务探测 / 资源到期 / 邮件配置 / 告警记录）
- `/backup` → `src/views/backup/DataBackup.vue` + `DbAutoSnapshot.vue`
- `/nginx` → `src/views/nginx/NginxManager.vue` 及其子页签（ServerPage / HttpPage / UpstreamPage / CertPage / BasicSettingPage / ParamPage / DenyAllowPage / PasswordPage / StreamPage / TemplatePage / WwwPage / NginxLogPage）

## 1. 告警 `AlertView.vue`
| 原版功能 | W5 状态 |
|---|---|
| 页面头「监控 / 告警 / 服务探测 / 告警记录 / 规则与通知通道」+ 4 页签 | ✅ 已实现并实测 |
| 概览指标卡（服务总数、正常/异常、到期资源、告警记录数） | ✅ 已实现并实测 |
| 服务探测表（名称/目标 host:port/间隔/超时/重试阈值/状态/上次检查）与搜索、加载态/空态/无匹配态、立即检查、新增/编辑/删除确认 | ✅ 已实现并实测 |
| 资源到期表（名称/分类/备注/到期日/提前告警天数/启用/上次告警）与搜索、新增/编辑/删除确认 | ✅ 已实现并实测 |
| 邮件配置展示（仅展示与本地 mock，不真实外发通知） | ✅ 已实现并实测（本地 mock 开关；SMTP 表单由原版承接） |
| 告警记录列表（类型/对象/消息/时间）与级别/状态筛选、确认/标记已处理状态流转 | ✅ 已实现并实测 |

## 2. 备份 `DataBackup.vue` / `DbAutoSnapshot.vue`
| 原版功能 | W5 状态 |
|---|---|
| 页面头「数据 / 数据备份 / 导出 / 导入 / 自动备份记录」 | ✅ 已实现并实测 |
| 数据导出（完整备份 .stbackup）与导入模式（replace/merge）+ 导入备份强确认 | ✅ 已实现并实测 |
| 自动备份设置（启用开关、频率 daily/weekly、时间、备份路径、最后状态提示） | ✅ 已实现并实测 |
| 数据库自动快照独立说明与开关 | ✅ 已实现并实测 |
| 备份任务列表与新增/编辑/删除（备份源/目标路径、类型 SQLite/文件） | ✅ 已实现并实测 |
| 「立即备份」触发并展示进度（core `ProgressSink`/回调事件驱动，不 200ms 轮询） | ✅ 已实现并实测 |
| 备份历史列表（文件大小、时间、状态）与「恢复」强确认弹窗 | ✅ 已实现并实测 |

## 3. Nginx `NginxManager.vue`
| 原版功能 | W5 状态 |
|---|---|
| 页面头「网关 / Nginx / 预设、站点、证书与日志管理」+ 左侧预设分组列表（新增/编辑/删除预设） | ✅ 已实现并实测 |
| 右侧工具栏：部署需审批、预览、预检测试、导入配置、发布、一键同步 | ✅ 已实现并实测 |
| 站点/配置列表（server_name、listen 端口、root、状态、启用状态）与搜索/状态筛选 | ✅ 已实现并实测 |
| 配置文件查看与编辑（多行等宽编辑器 + 行号 + 保存到指定路径；自动化测试只写 `/tmp/nginx-w5-test`） | ✅ 已实现并实测 |
| 配置语法解析/生成与预检输出（core `parse_nginx_config` / `generate_nginx_config` + `nginx -t` 临时目录） | ✅ 已实现并实测 |
| 「测试配置 `nginx -t`」针对临时目录 `-c /tmp/nginx-w5-test/nginx.conf -p /tmp/nginx-w5-test` 并展示输出；无 nginx 二进制走 core 解析校验 | ✅ 已实现并实测 |
| 「重载」按钮完整二次确认弹窗（自动化仅 mock/dry-run，绝不真实 reload） | ✅ 已实现并实测 |

## 受限未实现项（原因与原版承接方式）
1. **Nginx 12 个子页签的完整 GUI 构造器（ServerBlockCard/Upstream/Cert/Template/Www/DenyAllow/Password 等）**：原版 1165 行 `NginxManager.vue` + 12 个子页签依赖大量 Vue 表单联动，Lite 本期提供预设列表、站点配置查看/编辑、core 解析/生成与 `nginx -t` 预检、发布重载强确认；复杂可视化构造器由原版承接。
2. **真实邮件/SMS/Webhook/钉钉/飞书通知外发**：安全红线禁止自动化外发；Lite 邮件配置仅展示与本地 mock，真实通知由原版承接。
3. **真实 `nginx -s reload` / 同步到远端 SSH 服务器**：安全红线禁止重载生产服务；Lite 重载按钮仅弹确认并记录 mock/dry-run 状态，真实发布同步由原版承接。
4. **真实定时任务调度器（auto_backup tokio 定时）**：Lite 不启动后台定时守护（不占端口/不写生产目录），仅展示与编辑设置项；定时执行与 `.stbackup` 完整导入导出由原版桌面端承接。


## W5 验证结论
- `cargo test -p desktop-gpui --offline`：**88 passed / 0 failed / 3 ignored**（新增 4 项 W5 纯逻辑单测：告警指标/筛选/确认状态流转、备份路径与进度/字节格式化、Nginx 站点状态与配置摘要；附 `/tmp/backup-w5-test-*` 隔离备份集成测试并断言生产库字节与 mtime 不变）。
- core 回归：`backup` 5/5、`nginx` 120/120 通过，`alert` 0 测试（W5 仅使用 core 已有 CRUD）。
- 安全：所有备份/恢复测试仅针对 `/tmp/backup-w5-test-*`、`/tmp/nginx-w5-test` 与 Lite 隔离目录；生产 `~/.supertool/supertool.db` 字节与 mtime 不变；无真实邮件/Webhook/通知外发，无真实 `nginx -s reload`，未测 `/etc/nginx/nginx.conf`。
- 入口位置：原版 13 项主侧栏中仅 Nginx 属侧栏直连（运维组），已切换为真实页面；告警与备份在原版属「更多功能中心」/路由直达，Lite 通过左下「告警」「备份」按钮进入，不破坏 13 项侧栏一致性。
- 截图：`w5-compare-alert.png`、`w5-compare-backup.png`、`w5-compare-nginx.png`、`w5-backup-progress-or-history.png`、`w5-alert-services.png`、`w5-alert-history.png`、`w5-nginx-editor.png` 等。
