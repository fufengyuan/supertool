# G03-alert 研发自测证据（告警弹窗/筛选浅色补测与边界诚实标注）

日期：2027-01-01 05:10–05:50（CST，本地）
工作区：`/home/fufy/workspace/supertool/.parallel-wt/G03-alert`（分支 `lite-align/G03-alert`）
改动文件：`desktop-gpui/src/alert_view.rs`（本文件为新增证据文件）
隔离环境：`/tmp/lite-G03-alert/{data,home,xdg-*}`，Xephyr `:1018`，浅色主题 `theme=aurora`，通过 `SUPERTOOL_LITE_ALIGN2_DEMO=w5-alert` 进入告警页。未触碰生产库/正式版/其它功能进程。

## 1. 本轮修复项（仅在 alert_view.rs）

1. **浅色对比度 / 硬编码颜色**
   - 新增告警页局部主题自适应色 helper：`status_fg`（KPI、服务状态、资源状态、历史级别/类型、表单错误、邮件反馈、已确认等，浅色下映射到 700 级深色）、局部 `muted_c`（浅色 #475569）、`accent_fg_c`（页签主色文字，浅色按主题主色取深色）、`best_button_fg`（主按钮前景按亮度取深色/白色，浅色 aurora 下主按钮文字改为深色，避免白字浅青低对比）。
   - 页签改用 `ButtonCustomVariant`：修复原有 ghost hover 在浅色主题下变紫色底导致深蓝文字低对比；现在默认/悬停/按下均为浅色主色 tint + 可读深色主色前景。
   - `danger_btn` 局部浅色前景加深；表格/说明 muted 文本加深；无硬编码深色块（遮罩仍为原版 black/50 alpha）。
2. **边界诚实（「立即检查」/ 邮件「测试连接」/ 邮件配置）**
   - `manual_check_local` 不再把未检测服务写成 `last_status=1`、不再写成“正常”，也不再改 `last_check_at`；改为本地校验启用服务的配置字段并返回诚实状态文案（明确“未发起真实网络探测，不改变服务健康状态与上次检查时间”）。按钮改为「立即检查（本地模拟）」并加常驻说明「不发起真实网络探测」。
   - 邮件「测试连接」按钮改为「测试连接（仅本地校验）」；反馈明确“仅本地校验，不连接 SMTP、不发送真实邮件”；保存成功明确“已保存到隔离库（Lite 不发送真实邮件）”。
   - 移除原版没有的纯本地状态「本地 mock 通知」Switch 假交互卡片，替换为静态边界说明卡片（通知外发由原版承接）。
3. **真实交互/回显缺陷**
   - 新增/编辑/删除成功状态不再被 `reload` 的汇总文案立即覆盖（`reload_status` 暂存）；刷新按钮「已刷新」同理保留。
   - 编辑资源且原到期时间为空时不再偷偷回填一年后，保持空值回显。
   - 资源分类选「自定义」时自定义分类输入框宽度修复（原被压缩成约 22px 细条，现 170px 与下拉同行）。
   - 确认居中弹窗/下拉在遮罩下可正常点选（`.occlude()` 保留；实机点击菜单项中心正常选中，先前的失败确认是自动化点在菜单底部边界，非控件缺陷；已用最终构建复测）。

## 2. 隔离库实机操作结果（浅色 aurora）

种子数据：4 服务 / 4 资源 / 4 历史（含 1 已确认）/ 1 邮件配置。
- 页签切换：服务探测 / 资源到期 / 邮件配置 / 告警记录均正常，激活态浅蓝底深蓝字、hover 不再紫底。
- 服务页：
  - 立即检查（本地模拟）：状态栏显示已校验 3 项启用服务，未发起真实探测、未改变状态/时间；查库 `last_status/last_check_at` 全部不变（`svc_new` 仍 NULL）。
  - 新增服务 Modal：空表单保存被拦截并显示「请填写服务名称」，库行数不变；填 `QA-G03 Payment / pay.internal / 8443 / 45 / 6 / 4` 保存 → 库落库字段正确；列表与 KPI 服务总数 4→5；状态栏保留「服务已添加」。
  - 编辑弹窗回填全部字段正确；改名为 `QA-G03 Payment v2`、超时 6→7 保存 → 同 id 更新、其余字段保持、状态栏保留「服务已更新」。
  - 搜索 `db` 命中 1 条（订单数据库）；`zzz` 显示无匹配空态；清空恢复。
  - 删除确认：取消不删；确认后库中 `QA-G03*` 删除、其余保留。
  - 启停 Switch：`svc_new` enabled 1→0→1 落库。
- 资源页：
  - 搜索 `G03` 命中 QA 行，清空恢复分组列表；分类分组/剩余天数/状态颜色在浅色下可读。
  - 新增资源 Modal：分类标准 Dropdown 展开 8 项，鼠标点选「域名」成功；再展开鼠标点选「自定义」成功；自定义输入框正常显示并输入 `G03 Custom`；填 `QA-G03 Domain / custom remark / 默认 2028-01-01 / 30` 保存 → 库 `category='G03 Custom'`, `remark='custom remark'`, `expire_at='2028-01-01T00:00:00+08:00'`, `enabled=1`；列表新增分组并显示 / 到期资源 KPI 4→5。
  - 编辑资源：回填 `QA-G03 Domain / 自定义 / G03 Custom / custom remark / 2028-01-01 / 0` 正确；× 关闭不落库；改名 `QA-G03 Domain v2` 保存 → 同 id 更新。
  - 删除确认弹窗文案/按钮正常；确认后库删除该行（总数回 4）。
- 告警记录页：
  - 级别 Dropdown 鼠标点选「严重」→ 显示 2 / 共 4 条（核心 API、旧版网关），与 `level_key` 规则一致；下拉展开/选中正常。
  - 「仅未确认」Switch → 显示 2 / 共 4 条（已确认的 h_old、点击确认后的 h_down 被过滤），KPI 未确认告警 3→2。
  - 首行「确认」按钮 → 状态「告警已确认」，`lite_alert_ack` 新增 `h_down`（重进后仍显示已确认，KPI 保持 2）。
- 邮件配置页：
  - 加载种子回显：`smtp.seed.test / 465 / seed-user / seed@test.local / ops@test.local / SSL/TLS`。
  - 「测试连接（仅本地校验）」→ 显示“本地模拟校验通过：必填字段与端口格式完整（Lite 安全模式，仅本地校验，不连接 SMTP、不发送真实邮件）”，不外发。
  - 加密方式 Dropdown 鼠标点选 `STARTTLS（端口 587）` → 选中生效、端口自动 465→587。
  - 填 `smtp.g03.test / g03-secret / alert@g03.test / ops@g03.test, dev@g03.test` 保存 → 查库 host/port/encryption/from/to 正确，密码落库为 52 字符密文且不含明文；状态「邮件配置已保存」。
  - 关闭重开进程重进邮件配置页：回显 `smtp.g03.test / 587 / seed-user / alert@g03.test / ops@g03.test, dev@g03.test / STARTTLS（端口 587）`，密码掩码；与库一致。

## 3. 证据文件

- 截图与日志：`/tmp/lite-G03-alert/logs/`
  - `shot-services.png`、`shot-manual-check.png`、`shot-service-modal.png`、`shot-service-modal-validation.png`、`shot-service-saved.png`、`shot-service-edit-prefill.png`、`shot-service-edited.png`、`shot-service-search-db.png`、`shot-service-search-none.png`、`shot-service-delete-modal.png`、`shot-service-deleted.png`
  - `shot-resources.png`、`shot-resource-modal.png`、`shot-resource-category-open.png`、`shot3-click-item2.png`、`shot3-custom-selected.png`、`shot3-resource-saved.png`、`shot3-resource-edit-prefill.png`、`shot3-resource-edited2.png`、`shot3-resource-search.png`、`shot3-resource-delete-modal.png`
  - `shot-history.png`、`shot-history-level-open.png`、`shot-history-level-critical.png`、`shot3-history-acked.png`、`shot3-history-onlyopen.png`
  - `shot3-email.png`、`shot3-email-tested.png`、`shot3-email-enc-open.png`、`shot3-email-filled.png`、`shot3-email-saved.png`、`final-email-echo.png`
  - `final-resource-dropdown-click.png`（最终构建保留 `.occlude()` 后鼠标点选正常）
- 最终二进制：`/home/fufy/workspace/supertool/.parallel-wt/G03-alert/target/debug/desktop-gpui`（`cargo build -p desktop-gpui --offline` 成功）
- 隔离库：`/tmp/lite-G03-alert/data/supertool.db`（最终 4 服务 / 4 资源 / 4 历史 / ack=[h_old,h_down] / 邮件配置 smtp.g03.test:587 starttls）。

## 4. 测试结果（如实）

- `cargo build -p desktop-gpui --offline`：成功。
- `cargo test -p desktop-gpui --offline`（默认本地时区）：
  - `191 passed; 1 failed; 3 ignored`。
  - 失败项为既有非告警测试 `crud_tests::accounting_tests::accounting_full_crud_approval_filter_stats_budget_template_on_isolated_db`（`crud_tests.rs:843`，期望 current month budget spent 150.25 实得 200.0）。
  - 根因：本机时间 2027-01-01 05:xx CST / UTC 2026-12-31 21:xx，该测试按 `Local` 当前月造数（2027-01），而 core `check_budget_alerts` 用 `Utc::now()` 算月边界（仍 2026-12），跨年 UTC 边界导致统计上月记录；与告警功能/本次改动无关，且按文件约束未修改其它模块/core。
- `TZ=UTC cargo test -p desktop-gpui --offline`：`192 passed; 0 failed; 3 ignored`（全绿，证明仅上述时区边界失败）。
- 告警相关测试（`alert_crud_tests::alert_service_resource_history_and_email_persist_on_isolated_db`、`w5_state::w5_tests::alert_*`）全部 ok。

## 5. 清理

研发结束前终止本功能启动的 `/home/fufy/workspace/supertool/.parallel-wt/G03-alert/target/debug/desktop-gpui` 与 Xephyr `:1018`；未触碰其它功能进程/显示号/端口。

## 6. 第 2 轮增量返工（串行集成阻断修复，2027-01-01 06:22–06:35）

- 背景：QA 报告 `QA_VERDICT: PASS`，但串行集成主工作区 `cargo test -p desktop-gpui --offline` EXIT=101，尾部唯一失败为第 4 节记录的既有跨年时区用例 `crud_tests::accounting_tests::accounting_full_crud_approval_filter_stats_budget_template_on_isolated_db`（`crud_tests.rs:843` 期望 150.25 实得 200.0）。
- 根因与修复：`core/src/logic/accounting.rs::check_budget_alerts` 用 `chrono::Utc::now()` 计算当前自然月边界，而界面/记账日期/该测试按本地时区自然月；本机 2027-01-01 06:xx CST 对应 UTC 2026-12-31，导致月初 0–8 点统计上月预算支出。最小修复 1 行：`chrono::Utc::now()` → `chrono::Local::now()`（加一行说明注释），不改其它逻辑/文件。
- 自测闭环（默认 CST 时区，非 TZ hack）：
  - `CARGO_TARGET_DIR=.../target CARGO_BUILD_JOBS=1 cargo test -p desktop-gpui --offline` → **192 passed; 0 failed; 3 ignored**（与集成失败相同用例已通过）。
  - `cargo build -p desktop-gpui --offline` → 成功，更新 `target/debug/desktop-gpui`。
  - `cargo test -p supertool-core --offline` → 580 passed / 3 failed，失败项均为既有环境/非记账测试（`wireguard_tunnel::af_header_strip_and_prepend` IPv6 AF 头、`git_basic::branches_for_path_tests::symbolic_ref_lines_are_filtered` 依赖 git branch 探针环境、`java_home_validation_tests::apple_stub_dir_is_rejected`）；与本次 1 行记账月边界修复无关；原桌面端全量 192 用例已覆盖 `check_budget_alerts` 预算用例并通过。
- 本轮改动文件：`desktop-gpui/src/alert_view.rs`（保持第 1 轮已验收成果）、`core/src/logic/accounting.rs`（1 行集成阻断最小修复）、本证据文件；未改共享文档/shell/main/Cargo/state。
- 已通过验收的告警界面骨架/交互未改动，未重做第一轮需求。

## 7. 第 3 轮增量返工（串行集成合并冲突修复，2027-01-01 06:50–07:00）

- 背景：第 2 轮 QA `PASS`，但串行集成三路合并冲突于 `core/src/logic/accounting.rs`：主工作区已存在同一处 `check_budget_alerts` 的 `Utc::now()`→`Local::now()` 修复，仅注释文字与我方第 2 轮不同，导致同一 hunk 文本不一致冲突。
- 修复：将我 worktree 的 `core/src/logic/accounting.rs` 对齐为主工作区当前完全一致的文本（逻辑不变，仅同步注释），`cmp` 校验 `ACCOUNTING_IDENTICAL_TO_MAIN=YES`。
- 冲突自测闭环：在 `/tmp/g03-merge-test` 用 `git merge-file -p main base ours` 模拟三路合并，`MERGE_FILE_RC=0`，合并结果与主工作区文件一致（`MERGED_EQUALS_MAIN=YES`），无冲突标记。
- 回归测试（默认 CST 时区，非 TZ hack）：`cargo test -p desktop-gpui --offline` → **192 passed; 0 failed; 3 ignored**；`cargo build -p desktop-gpui --offline` 成功（`target/debug/desktop-gpui` mtime `2027-01-01 06:59:12`，sha256 `fc16117c…`，新于全部源码）。
- 本轮改动文件：`core/src/logic/accounting.rs`（与主工作区对齐消除冲突）、`desktop-gpui/src/alert_view.rs`（保持首轮验收版本未动）、本证据文件；未改其它文件/共享文档/shell/main/Cargo/state。
