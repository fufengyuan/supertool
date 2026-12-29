# W6 — 笔记 + MFA + 记账 + 周报/报表 + 更多功能入口 原版功能核对清单

## 核对范围
- `/notes` → `src/views/notes/NoteManager.vue`
- `/mfa` → `src/views/mfa/MfaManager.vue`
- `/accounting` → `src/views/accounting/AccountingBook.vue`
- `/weekly` → `src/views/weekly/WeeklyReport.vue` + `ReportConfig.vue` + `ReportContent.vue` + `ReportActions.vue`
- `/report` → `src/views/reports/TodoReport.vue`
- `/more` → `src/views/misc/MoreToolsHub.vue`

## 1. 笔记 `NoteManager.vue`
| 原版功能 | W6 状态 |
|---|---|
| 笔记本/分组列表（新建/重命名/删除分组）、按分组筛选 | ✅ 已实现并实测 |
| 笔记列表（标题/内容预览/更新时间/置顶标记）、标题与正文搜索 | ✅ 已实现并实测 |
| 新建笔记、编辑标题与正文（多行 Textarea）、保存、重命名、删除二次确认 | ✅ 已实现并实测 |
| 置顶/收藏（pinned 字段，置顶排序优先） | ✅ 已实现并实测 |
| 编辑 / 预览切换，Markdown 预览（标题/列表/代码块/粗体可读） | ✅ 已实现并实测 |

## 2. MFA `MfaManager.vue`
| 原版功能 | W6 状态 |
|---|---|
| 令牌列表（issuer/名称/账号、按 issuer 分组或搜索） | ✅ 已实现并实测 |
| 手动新增（名称、issuer、账号、Base32 密钥校验、算法/位数/周期，默认 SHA1/6 位/30s） | ✅ 已实现并实测 |
| otpauth:// URI 解析导入（core `parse_otp_auth_uri`） | ✅ 已实现并实测 |
| 编辑与删除二次确认 | ✅ 已实现并实测 |
| TOTP 实时 6 位动态码 + 30 秒倒计时进度条（local timer，不轮询后端；core `generate_totp`） | ✅ 已实现并实测 |
| 点击验证码一键复制到剪贴板 + 「已复制」提示 | ✅ 已实现并实测 |

## 3. 记账 `AccountingBook.vue`
| 原版功能 | W6 状态 |
|---|---|
| 账目列表（日期、收支类型、分类、金额、账户/备注、状态） | ✅ 已实现并实测 |
| 按收支类型/分类/月份筛选、搜索 | ✅ 已实现并实测 |
| 新增/编辑/删除（金额非负合法小数校验、两位小数格式化） | ✅ 已实现并实测 |
| 月度收入/支出/结余汇总卡 | ✅ 已实现并实测 |
| 分类占比条/柱状图（GPUI canvas/quad 纯数据图形） | ✅ 已实现并实测 |
| CSV 导出/导入、预算与模板、报销审批流程 | 受限未实现（见末尾） |

## 4. 周报 / 报表 `WeeklyReport.vue` / `TodoReport.vue`
| 原版功能 | W6 状态 |
|---|---|
| 周期选择（本周/上周或日期范围）、基于隔离库真实任务/项目/告警/备份数据聚合 | ✅ 已实现并实测 |
| Markdown 内容预览（core `get_weekly_report`/`save_weekly_report` 或纯数据汇总） | ✅ 已实现并实测 |
| 「复制 Markdown」+「导出 .md 到 Lite exports/」并显示路径 | ✅ 已实现并实测 |
| 报表模板选择/通知设置 | 受限未实现（见末尾） |

## 5. 更多功能入口 /more
| 原版功能 | W6 状态 |
|---|---|
| 卡片网格入口（按原版分组风格），已转原生页面点击进入具名可关闭 Tab；未转显示承接说明 | ✅ 已实现并实测 |
| 底部工具条清晰「更多功能」按钮 + 保留「更多 / 设置」入口 | ✅ 已实现并实测 |

## 受限未实现项（原因与原版承接方式）
1. **记账 CSV 导入导出、预算/模板/多审批流与附件上传**：原版 `AccountingBook.vue` 含预算告警、报销审批与附件，涉及多表联动与文件系统权限；Lite 实现账目 CRUD、筛选、月度统计与分类图形，完整财务流程由原版承接。
2. **报表模板管理与定时通知**：原版 `ReportConfig.vue` 的通知设置和模板涉及外部推送/定时任务，Lite 不后台外发，由原版承接。
3. **MFA 二维码图片导入**：core 已提供 `parse_otp_auth_uri` 字符串解析，Lite 实现 URI 粘贴导入；二维码摄像头/图片识别依赖原生图像处理，由原版承接（测试截图绝不使用真实二维码/密钥）。

## 安全红线确认
- MFA 自动化测试与截图只使用 RFC 6238 标准测试密钥 Base32 `GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ` 于 `/tmp` 隔离库自建演示令牌；绝不读取/拷贝/展示 `~/.supertool/supertool.db` 中的真实 MFA 密钥或真实验证码。
- 所有笔记/记账/周报测试只写 Lite 隔离库，生产 `~/.supertool/supertool.db` 字节与 mtime 不变。


## W6 验证结论
- `cargo test -p desktop-gpui --offline`：**92 passed / 0 failed / 3 ignored**（新增 TOTP RFC 6238 向量 `94287082` / 倒计时秒数 / 剪贴板格式、金额校验与月度收支统计、Markdown 预览与周报聚合、日期/周期筛选、更多功能入口映射等纯逻辑单测；`crud_tests::w6_security_tests` 断言只用 RFC 测试密钥且生产库字节与 mtime 不变）。core 新增 `mfa::totp_at_step` 向后兼容 helper（原 `totp_at` 保持私有不变），不改 Tauri 行为。
- MFA 保密：演示/测试仅使用 RFC 6238 标准测试密钥 `GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ` 于 `/tmp/supertool-lite-demo` 隔离库；截图 `w6-mfa-totp.png` 只显示 6 位动态码、倒计时与 issuer/账号，不显示密钥；绝不读取/拷贝生产库真实 MFA 密钥。
- 入口：侧栏 13 项中「笔记」「MFA」已切为真实页面；底部工具条新增「更多功能」按钮直达原生网格页（同时保留「更多 / 设置」），已转原生卡片点击进入具名可关闭 Tab，未转显示明确承接说明。
- 截图：`w6-compare-notes.png`、`w6-compare-accounting.png`、`w6-mfa-totp.png`、`w6-weekly.png`、`w6-morehub.png`、`w6-notes-editor.png`、`w6-accounting.png` 等。
