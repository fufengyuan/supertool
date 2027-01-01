# G01-accounting 研发补测与修复记录

隔离环境：`/tmp/lite-G01-accounting`（`data/`、`home/`、`xdg-*`），`theme=aurora`（浅色），Xephyr `:1016`（1440×900），未触碰主工作区/生产库/其它显示号。
测试二进制：`/home/fufy/workspace/supertool/.parallel-wt/G01-accounting/target/debug/desktop-gpui`（最终构建于 core 修复后）。

## A1 记账凭证 分类/付款 Dropdown 选中与保存链路

### 复现与定性
- 按真实路径（MoreHub → 记账 → 新增凭证，带「← 返回更多功能」横条）与 `SUPERTOOL_LITE_P4_DEMO=accounting-form` 直开表单两种布局，在隔离库实测：
  - 点击「分类」Dropdown → 菜单展开（显示 选择分类/服务器费用/办公采购/差旅费/…）；点击菜单项 → 立即回显（业务招待、办公采购、差旅费等）；点击「付款」Dropdown → 选择支付宝/微信 → 立即回显。
  - 键盘操作同样可用：展开后 `Down` + `Return` 选中「客户回款」，状态即时更新。
  - 点击「保存」→ 隔离库 `accounting_records` 真实新增行，字段核对：
    - `type=expense / category=业务招待 / payment_method=支付宝 / amount=12.34 / supplier=QA-G01-Vendor / description=QA-G01-Note / date=2027-01-01`。
    - 第二笔：`category=差旅费 / amount=22.5 / supplier=QA-G01-HubVendor / description=QA-G01-HubNote / payment_method=支付宝`。
    - 编辑后再保存：`category=办公采购 / payment_method=微信 / status=approved`（仍为同一 id，未新增行）。
  - 重启并按 MoreHub → 记账重进页面：KPI/分类占比与表格真实回显 3 条记录（68.34 合计、办公采购 56.00、业务招待 12.34），隔离库行数 3。
  - 取消 / × 关闭：填写分类+金额后分别点「取消」与右上「×」，`accounting_records` 行数保持 3，不落库。
- 第 5 轮报告 §C 的失败原因复核：QA 截图 `26-cat-open.png` / `26a-cat-selected.png` / `26b-pay-selected.png` 中下拉菜单未展开、焦点落在「日期/金额」输入框；其点击坐标来自无 hub 横条布局，而实际页面有「← 返回更多功能」横条使表单整体下移约 26px，点击落点偏移到了上一行输入框，并非 Dropdown 选中/保存逻辑缺陷。本次在两种布局（有/无 hub 横条）均按实际截图坐标真实点选通过。
- 同页全部 Dropdown 实测：
  - 页面筛选：统计周期（本月→本年→本月）、分类筛选、状态筛选、付款方式筛选（微信过滤后仅 1 条，恢复全部）。
  - 表单：类型（支出↔收入，切换后分类清空且改为收入分类列表）、分类、付款、更多字段中的审批状态（待审批→已审批并保存生效）。
  - 分类管理：类型（支出→收入）；预算管理：分类 Dropdown 选择办公采购并添加预算；模板编辑器：类型（支出→收入联动分类）、分类、付款方式，均展开/选中/保存/回显正常。
- 原版 Vue 校验对照：`formValid = category && amount > 0 && date`（付款方式非必填），与 `validate_voucher_form` 一致；未改动校验语义。

### 本轮修复的真实缺陷（均为实机发现）
1. **分类管理弹窗「新增分类」名称输入框塌陷**：`acc-cat-name` 所在 `div().flex_1()` 被前面的 gpui-component `Select`（根节点 `size_full()`）挤占，输入框实际仅约 22px 宽、placeholder「分类名称」不可见、无法正常输入，导致无法新增分类。修复：Dropdown 放入固定宽度容器 `div().w(px(88.)).flex_shrink_0()`，图标输入放入 `div().w(px(58.)).flex_shrink_0()`，名称输入 `div().flex_1().min_w(px(0.))`。修复后实测新增成功并写库：`accounting_categories(name=G01LightCat, type=income, icon=📌, sortOrder=99)`；删除确认（取消不删 / 确认删除）后表清空、内置分类回退恢复。
2. **模板编辑弹窗布局溢出错位**：`acc-tpl-type/acc-tpl-category` 两个下拉固定 210px 导致整行超出 560px 弹窗；`acc-tpl-supplier` 被后面的固定标签+下拉挤成约 22px 不可见。修复：类型/分类/付款下拉放入 174px 固定容器（76+174+60+174+3×12=520 匹配原版 560px 弹窗内宽），供应商输入 `div().flex_1().min_w(px(0.))` 后正常占满 174px。修复后实测类型/分类联动、付款方式选择（支付宝→保存后再编辑改微信）、模板新增/编辑落库 `templates` 正确（`name=差旅费, type=income, category=客户回款, payment_method=支付宝→微信, supplier=QA-G01-TplVendor, amount=88`）。
3. **统计周期 Dropdown 也未包固定宽度容器**：统一包进 `div().w(px(104.)).flex_shrink_0()`，避免与自定义日期输入同排时被 `size_full()` 挤压。

## A2 浅色（theme=aurora）弹窗检查与修复

逐个实机打开并截图检查（隔离库 theme=aurora）：
- 新增凭证 Modal（含更多字段展开、附件区）、编辑凭证 Modal：白底卡片深色文字，字段/标签/输入框/按钮对比正常，无白底白字/深色块；校验错误「请选择分类」/删除确认可读。
- 分类管理弹窗（新增分类行修复后）：白底深色文字、分类标签浅灰底深色文字；类型下拉弹层浅色正常。
- 快捷记账模板列表弹窗（空态 + 有模板行）与模板编辑弹窗（修复后）：浅色卡片、收入/支徽标、主/次/危险按钮文字清晰，无溢出。
- 预算管理弹窗（空态 + 已添加预算行 + 预算预警卡）：浅色正常，下拉/输入/添加预算/删除可读。
- 确认弹窗（删除分类/预算/模板）：浅色正常，标题与消息可读，取消/确认按钮对比正常；取消不执行、确认真实删除。
- 全页硬编码亮色文字在浅色主题下对比不足（如 PRIMARY #5fc8f5 / DANGER #f87171 / SUCCESS #10b981 / WARNING #f59e0b 用于白底小字和 KPI 大数字）。修复：`accounting_view.rs` 新增 `tone(hex)` 语义色助手——浅色主题映射为高对比深色（success #047857 / danger #dc2626 / warning #b45309 / primary #0369a1 / muted 用 theme muted），深色主题保持原亮色；替换该页所有 `color(...)` 语义色调用（含凭证号、错误提示、状态/类型徽标、KPI、预算预警、确认/删除按钮），浅色下对比明显改善，无硬编码深色块。

## 额外发现并修复的记账时间边界缺陷（core 最小改动）
- 自测 `cargo test -p desktop-gpui --offline` 时在本地跨年时刻（本地 2027-01-01 05:xx，UTC 仍 2026-12-31）`crud_tests::accounting_tests::accounting_full_crud_approval_filter_stats_budget_template_on_isolated_db` 失败：预算预警 `spent` 期望本月（本地 1 月）150.25 实得 200.0（上月记录）。根因：`core/src/logic/accounting.rs::check_budget_alerts` 用 `chrono::Utc::now()` 取月份，而账目日期与页面周期均按本地日期（`chrono::Local`）。
- 最小修复：改为 `chrono::Local::now()`。修复后该用例通过；实机隔离页面预算预警由 0% / ¥0.00 变为正确的 11% / ¥56.00 / ¥500.00。

## 自测结果
- `cargo test -p desktop-gpui --offline`：**192 passed / 0 failed / 3 ignored**（全绿，含记账 core CRUD 用例）。
- `cargo build -p desktop-gpui --offline`：成功，二进制 `target/debug/desktop-gpui`（06:27 构建，mtime 晚于源码）。
- `cargo test -p supertool-core --offline`（因改了 core 按派单执行）：580 passed / 3 failed，失败项为 `logic::cicd_deploy::java_home_validation_tests::apple_stub_dir_is_rejected`、`logic::git::git_basic::branches_for_path_tests::symbolic_ref_lines_are_filtered`、`logic::wireguard_tunnel::tests::af_header_strip_and_prepend`，与记账改动无关（未触碰这些模块）；记账相关 core 行为由上述 desktop-gpui 记账 CRUD 用例覆盖并通过。
- 证据截图目录（临时隔离环境，不纳入仓库）：`/tmp/lite-G01-accounting/shots/`（如 18-cat-hub-open.png、20-hub-filled.png、21-hub-saved.png、22-edit-form.png、41-category-modal.png、60-cat-fixed.png、70-tpl-editor-fixed.png、76-templates-list.png、84-final-form.png、86-final-filled.png、92-reentry-table.png、93-final-budget-alert.png 等）。

## 改动文件
- `desktop-gpui/src/accounting_view.rs`（Dropdown 布局修复 + 浅色语义色 `tone()`；另保留本 worktree 既有的附件 file_picker 改动）。
- `core/src/logic/accounting.rs`（仅 `check_budget_alerts` 月份取本地时间，2 行最小改动）。
- `desktop-gpui/qa-notes/G01-accounting.md`（本证据文件）。
- 未改共享文档、共享 state、shell/main/Cargo 文件；未 commit/push/merge；未打包/安装 deb。
