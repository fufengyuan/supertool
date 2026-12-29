# SuperTool Lite 通宵迁移终版报告（W9 收口）

## 1. 一句话结论与数字

今夜从 W1（0.3.0）→ W2（0.4.0）→ W3/W4（0.5.0）→ W5（普通 build）→ W6（0.6.0）→ W7（普通 build）→ W8（0.7.0）→ W9，按 `MIGRATION-MATRIX.md` 的 **25 条路由条目**（覆盖 `src/router/index.ts` 全部 26 个路由路径，其中 `/weekly` `/report` 与 `/devtools` `/tools` 合并统计）达成：**原生完整 8 项、原生部分 13 项、原版承接 4 项**，即 **21 个页面组已原生实现**（其中 8 个功能完整、13 个核心功能已转、剩余高级子能力由原版承接）。已打包并安装终版 **`supertool-lite 0.8.0`**（`ii 0.8.0`，正式版 `super-tool 7.111.11` 保持 `ii` 不受影响）。

- 全量单测：`cargo test -p desktop-gpui --offline` **99 passed / 0 failed / 3 ignored**；core 相关子集全绿（详见第 4 节）。
- 生产 `~/.supertool/supertool.db` 字节与 mtime 全程不变（`684032 / 1798387157877459742`）。
- 终版 deb：`desktop-gpui/dist/SuperTool-Lite-0.8.0-linux-amd64.deb`（13 MB）；二进制 `/usr/bin/supertool-lite`（63 MB）；`ldd` 无缺失库。

## 2. 已原生转换页面总表（截图路径均相对 `desktop-gpui/`）

| 模块 / 路由 | 核心功能点 | 状态 | 代表实机截图 |
|---|---|---|---|
| 综合看板 `/` | 4 KPI、快速操作、最近待办、12 月万年历 | 原生完整 | `screenshots/w9-final-0.8.0.png`, `screenshots/align2b-dashboard-calendar.png` |
| 任务 `/todo` | 快速/高级表单、搜索排序、多选批量确认、CSV/JSON/Markdown 导出 | 原生完整 | `screenshots/align2b-compare-todo.png`, `screenshots/align2b-todo-batch-dialog.png` |
| 服务器 `/servers` | 卡片网格、CRUD、分组 chips 与管理弹窗、测试连接 | 原生完整 | `screenshots/align2a-compare-servers.png`, `screenshots/align2b-servers-buttons-dark.png` |
| 数据库 `/database`（含 SQL 编辑器） | 连接 CRUD/双存储同步、原生 SQLite 文件选择、表过滤/索引、分页/历史/CSV、只读 SQL + W8「执行选中 SQL」 | 原生部分 | `screenshots/align2a-compare-database.png`, `screenshots/align2b-db-sqlite-browse.png`, `screenshots/m7-1-paging-schema.png` |
| SSH 终端 / SFTP / 文件管理 | PTY 流式、中文输入、搜索/片段/SFTP 上传下载/重命名 | 原生部分 | `screenshots/m2-terminal-utf8.png`, `screenshots/m6-1-sftp.png`, `screenshots/m6-2-search.png` |
| AI 配置助手 `/assistant` | 白名单只读工具 + 用户确认闭环、会话持久化、系统提示词/temperature/max_tokens、遮蔽自定义端点 | 原生部分 | `screenshots/m8-ai-tool-confirmed.png`, `screenshots/align2b-ai-params.png` |
| 设置 `/settings` | 深浅主题切换、终端字号、AI 偏好、生产库只读快照导入 | 原生部分 | `screenshots/align2b-settings-light-theme.png` |
| 项目 `/projects` `/project/:id` | 列表/详情、页签、CRUD、归档、项目任务、本地提交 diff | 原生完整 | `screenshots/w3-compare-projects.png`, `screenshots/w3-project-detail.png`, `screenshots/w3-project-git-tab.png` |
| CI/CD `/cicd` | 配置分组树、状态筛选、预检、DeploySink 事件驱动日志、触发/取消/重试/回滚确认 | 原生部分 | `screenshots/w3-compare-cicd.png`, `screenshots/w3-cicd-log-stream.png` |
| Git 仓库 `/git` | 仓库 CRUD/扫描、分支新建与切换（改动拦截）、提交 diff 按文件折叠与红绿行号、工作区状态 | 原生部分 | `screenshots/w4-compare-git.png`, `screenshots/w4-git-commit-diff.png` |
| 日志聚合 `/logs` | 预设、流式/搜索、级别与关键字高亮、LogStreamSink 事件驱动增量追加、导出与清空确认 | 原生部分 | `screenshots/w4-compare-logs.png`, `screenshots/w4-logs-stream.png` |
| 操作审计 `/audit` | 发起方/结果/来源/关键字/日期筛选、脱敏详情、分页、脱敏 CSV 导出 | 原生完整 | `screenshots/w4-audit-detail.png` |
| 告警 `/alert` | 指标卡 + 服务探测/资源到期/邮件配置/告警记录 4 页签、CRUD、确认流转 | 原生部分 | `screenshots/w5-compare-alert.png`, `screenshots/w5-alert-history.png` |
| 数据备份 `/backup` | 导出/导入模式、自动备份设置、DB 快照说明、任务 CRUD、事件驱动进度、历史与恢复强确认 | 原生部分 | `screenshots/w5-compare-backup.png`, `screenshots/w5-backup-progress-or-history.png` |
| Nginx `/nginx` | 预设/站点状态、core 生成多行等宽编辑+行号、`nginx -t` 临时预检、重载 mock 确认 | 原生部分 | `screenshots/w5-compare-nginx.png`, `screenshots/w5-nginx-editor.png` |
| 笔记 `/notes` | 分组、搜索、置顶、CRUD、Markdown 编辑/预览 | 原生完整 | `screenshots/w6-compare-notes.png`, `screenshots/w6-notes-editor.png` |
| MFA `/mfa` | 令牌 CRUD、otpauth URI 导入、TOTP 实时 6 位码与 30s 倒计时、复制动态码（仅 RFC 测试密钥演示） | 原生完整 | `screenshots/w6-mfa-totp.png` |
| 记账 `/accounting` | 账目 CRUD、类型/分类/月份筛选、月度收支结余卡、分类占比条与 CSV 导出 | 原生部分 | `screenshots/w6-compare-accounting.png`, `screenshots/w6-accounting.png` |
| 周报/任务报告 `/weekly` `/report` | 周期选择、隔离库真实数据聚合、Markdown 预览/复制/导出 .md | 原生部分 | `screenshots/w6-weekly.png` |
| VPN `/vpn` | 隔离 mock 隧道/Peer、私钥 `***` 脱敏、启停确认 | 原生部分 | `screenshots/w7-vpn.png` |
| 磁盘清理 `/disk-cleaner` | `/tmp` 隔离异步扫描、占用排行、风险标签与勾选、强确认删除 | 原生部分 | `screenshots/w7-disk-cleaner.png` |
| 开发工具 `/devtools` | 16 个完整纯 Rust 工具（JSON/Base64/URL/Hex/HTML/Unicode/哈希/HMAC/JWT/正则/Diff/变量名/进制/颜色/时间戳/UUID） | 原生部分 | `screenshots/w7-devtools-box.png`, `screenshots/w7-devtools-workspace.png`, `screenshots/w8-light-devtools.png` |
| 更多功能 `/more` | 原生分组入口网格，已转直达具名 Tab，未转明确承接 | 原生完整 | `screenshots/w8-morehub-final.png` |

## 3. 仍由正式版承接的模块与原因

| 模块 | 原因（人话） |
|---|---|
| 消息 `/messages` + 音视频/远控 | 独立 `lanchat` 库与 `lanchat.sqlite3`，Rust 侧 225 处 `AppHandle` 宿主耦合，含 mDNS/TCP/UDP、WebRTC 音视频与 30fps 远控画面，core 无干净可直连纯文本接口；不做假聊天窗口，不向局域网发测试消息。 |
| 图片处理 `/image` | 压缩/转格式/尺寸调整依赖图形处理栈，纯 GPUI 不重复造轮子。 |
| CI/CD 完整配置向导与分栏 Diff | 1320 行向导涉及 5 张表、多环境覆盖、Maven/npm 单体与多模块判定，缩水重写易破坏已验证的 `deploy_core` 契约；分栏 Diff 同理。 |
| DevTools 未收录工具 | RSA/国密/AES/二维码/条码/农历/IP 查询/房贷计算等依赖 JS/Go 加密与图形或在线栈，工具箱底部统一注明，不放未实现占位卡。 |
| 数据库写通道/多标签、Nginx 12 子页签、记账预算审批、AI 知识库/技能、多级分组树、数据/结构同步与 ES/Redis、定时备份守护与真实通知外发 | 涉及生产安全边界、复杂表单联动与后台任务/外发权限；Lite 保留只读或展示/模拟并在对应页面写明由原版承接。 |
| 登录/配对 `/login` `/pair` | 多用户 JWT 与设备配对属原版账号体系，Lite 单机隔离免登录。 |

## 4. 性能对比与测试汇总

同一口径：30ms 轮询 `niri msg --json windows` 等窗口 Title map，Intel 核显硬件 Vulkan，窗口出现后 5s 稳定 RSS、再 5s CPU。

| 版本 | 冷启动 1 / 2 / 3（ms） | 中位数（ms） | RSS（MB） | CPU（%） | 二进制 / deb |
|---|---|---|---|---|---|
| 0.1.0（历史） | — | 383.9 | 117.9 | — | 58 MB / 12 MB |
| 0.2.0（历史） | — | 478.0 | 124.0 | — | — |
| **0.8.0 终版** | **2175.4 / 292.7 / 300.7** | **300.7** | **131.2** | **3.2** | **63 MB / 13 MB** |

客观评价：首次冷启动 2175ms 受磁盘/页缓存影响，热缓存后中位数 300.7ms，优于 0.1.0 的 383.9ms 与 0.2.0 的 478.0ms；模块从几个涨到 21 个页面组后，稳定 RSS 仅从 117.9MB 增至 131.2MB（+11.3%），空闲 CPU 3.2%，二进制与 deb 各增约 5MB / 1MB，无 WebView 开销，增长克制。

**测试汇总**
- `desktop-gpui`：**99 passed / 0 failed / 3 ignored**（含 W3–W8 全量纯逻辑单测、RFC 6238 向量、更多功能原生映射一致性、磁盘危险路径拒绝、VPN 私钥脱敏、16 个 DevTools 全分支、生产库字节与 mtime 不变断言）。
- core 回归子集：`todo` 14、`database` 18、`ssh` 27、`pty_stream` 2、`project` 12、`backup` 5、`nginx` 120、`mfa` 21，全部 0 failed。
- 安全验证：生产 `~/.supertool/supertool.db` 字节与 mtime 不变；自动化只用 `/tmp` 隔离库、本地回环临时 sshd 与 `/tmp` 测试目录；MFA 仅 RFC 6238 标准测试密钥（`GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ`）；不广播局域网、不 reload 生产 Nginx、不真实外发通知、不打 `wg-quick`；14200/49152/49154/18400/22222 无残留监听。

## 5. 给用户的上手指引

1. 打开 `/usr/bin/supertool-lite`（或应用菜单「SuperTool Lite」）；若旧窗口还在先关掉。默认数据目录 `~/.supertool-lite` 与正式版 `~/.supertool` **完全隔离**，不占正式版 14200/49152/49154 端口。
2. 想把正式版数据带进 Lite 体验：进入「设置」→ 点「复制生产库快照」把生产库只读复制到 Lite 目录（不会写生产库），重启生效。
3. 主题切换：左下「更多 / 设置」→「设置」页选择「深色科技 supertool」或「浅色 cupcake」，即时换肤并持久化到 `~/.supertool-lite/lite_settings.json`（默认深色，与正式版一致）。
4. AI 工具确认闭环：打开「AI 配置助手」，默认本地 Mock SSE 可安全试用 `agent` 场景，工具调用会先出确认卡片，用户点确认后才执行白名单只读工具，凭据不进模型上下文。
5. 建议用户亲手验收的一项：**SSH 终端里真实中文输入法候选框的手感**（GPUI 自定义输入上下文已完成合成字节流与回车上屏验证，但候选窗位置/选词与 fcitx5/ibus 强相关，需真实桌面输入法实测）。

## 6. 今夜波次时间线 W1–W9

| 波次 | 核心产出 | 模型 |
|---|---|---|
| W1 | 视觉收口 + 服务器/数据库连接 CRUD + 0.3.0 deb | Hy4-Flash |
| W2 | 待办完整度 + 万年历 + 深浅主题/终端字号 + AI 参数 + 0.4.0 deb | Hy4-Flash |
| W3 | 项目与 CI/CD 流水线 + DeploySink 事件驱动日志（普通 build） | Hy4-Flash |
| W4 | Git/日志/审计 + 0.5.0 deb | Hy4-Flash |
| W5 | 告警/备份/Nginx（普通 build） | Hy4-Flash |
| W6 | 笔记/MFA/记账/周报 + 原生「更多功能」入口 + 0.6.0 deb | Hy4-Flash |
| W7 | VPN/磁盘清理/16 个 DevTools（普通 build） | Hy4-Flash |
| W8 | 全路由/入口/主题总核对 + 执行选中 SQL + 0.7.0 deb | Hy4-Flash |
| W9 | 全量回归、警告清理、性能复测、终版 0.8.0 deb 与本总报告 | Hy4-Flash |

`state.json` 当前摘要：`active_dev_model: Hy4-Flash`、`fallback_reason: null`、`current_wave: W9`、`completed_waves` 含 W1–W8；今夜全程未触发 503 降级，均以 Hy4-Flash 完成（如有临时看门狗调度以 `state.json` 记录为准）。定时任务 `lite-overnight-watchdog` 与 `lite-overnight-wrap-0800` 未改动，留协调者验收后统一处理。
