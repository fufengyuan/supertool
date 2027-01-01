# G06-audit 研发自测与浅色补测证据（操作审计筛选/详情/导出）

日期：2027-01-01 08:00–08:27（CST，本地）
工作区：`/home/fufy/workspace/supertool/.parallel-wt/G06-audit`（分支 `lite-align/G06-audit`）
改动文件：`desktop-gpui/src/audit_view.rs`（本文件 `desktop-gpui/qa-notes/G06-audit.md` 为新增证据文件）。
未修改：`shell.rs` / `main.rs` / `Cargo.toml` / `Cargo.lock` / `bridge.rs` / 共享 state（w4_state.rs 未改） / core / 共享文档；未 commit / push / merge；未打包或安装 deb。

## 1. 隔离环境

- 数据与环境：`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-G06-audit/data`、`HOME=/tmp/lite-G06-audit/home`、`XDG_CONFIG_HOME=/tmp/lite-G06-audit/xdg-config`、`XDG_DATA_HOME=/tmp/lite-G06-audit/xdg-data`、`XDG_CACHE_HOME=/tmp/lite-G06-audit/xdg-cache`。
- 浅色主题：`data/lite_settings.json` 设置 `{"theme":"aurora","light_theme":true}`。
- 显示：独立 Xephyr `:1021`（1440×900，`-nolisten tcp -ac`）；运行前显式 `unset WAYLAND_DISPLAY`、`XDG_SESSION_TYPE=x11`、`DISPLAY=:1021`。
- 启动入口：`SUPERTOOL_LITE_ALIGN_DEMO=audit` 直开操作审计页；二进制为本 worktree 的 `target/debug/desktop-gpui`。
- 未触碰生产库 `~/.supertool/supertool.db`、正式版、其它功能 worktree/进程/显示号；Lite 无内嵌监听端口（未占用 15310）。
- 自测结束已终止本功能启动的 `desktop-gpui` 与 Xephyr `:1021`。

### 隔离库种子（直接写入隔离 SQLite `audit_logs`，共 28 条）

| 维度 | 分布 |
|---|---|
| 发起方 | cli 13 / ai 6 / gui 4 / user 5 |
| 结果 | success 19 / failed 5 / blocked 4（id 5,8,16,24） |
| 来源 | local 16 / lan 5 / self 3 / tunnel 3（id 8,16,24）/ 空来源 1（id 28 老记录） |
| 日期 | 2026-12-27(1) / 12-28(5) / 12-29(7) / 12-30(9) / 12-31(5) / 2027-01-01(1) |
| 脱敏样本 | id 27 args 含 `password`/`token`；id 1/8/23/26 含明文密码；id 2/17 含 token/apiKey；id 15/5 等含登录密码 |

## 2. 本轮修复的真实缺陷（仅 audit_view.rs）

1. **时间范围筛选只能命中同一天（真实数据缺陷）**
   - 原实现直接复用 `filter_audit` 的 `created_at.starts_with(date_from/date_to)`：起止日期区间（如 `2026-12-29`～`2026-12-30`）返回 0 条；截止日期也无法包含之前记录。
   - 修复：审计页新增本地 `date_in_range()` / `filter_audit_view()`：起始日期 `>=`、截止日期 `<=`（纯日期截止包含当天全天），沿用 w4_state 的发起方/结果/来源/关键字口径，不修改 w4_state.rs。渲染、分页/下一页与导出统一走 `AuditView::filtered_rows()`，避免各处口径漂移。
   - 实测：筛选 `2026-12-29`～`2026-12-30` 显示 16 条，与隔离库 `SUBSTR(created_at,1,10) BETWEEN '2026-12-29' AND '2026-12-30'` 的 16 条一致（修复前为 0）。
2. **底部导出反馈/状态栏被窗口底边裁掉（真实布局缺陷）**
   - 原根容器 `.size_full()` 在 shell 内容列中作为 flex 子项受内容最小高度影响：20 行分页或展开详情时根高度被撑大到 ~833px，`panel.overflow_hidden()` 把底部状态栏（导出成功/失败提示）整段裁出窗口。
   - 修复：根容器改为 `.flex_1().min_h(px(0.)).w_full()`（不改 shell.rs）。实测 20 行列表与展开详情后，底部分页与状态栏均完整可见，表格 body 在固定高度内滚动，导出成功提示（真实文件路径）可见。
3. **浅色主题对比度 / 硬编码表面色**
   - 语义色（结果成功/失败/被拦截、发起方/来源徽标、来源 IP、状态反馈）在浅色主题下由原亮色（#10b981/#f87171/#f59e0b/#5fc8f5/#60a5fa/#8b99ad）映射为高对比 700 级深色（#047857/#b91c1c/#b45309/#0369a1/#1d4ed8/#475569），深色主题保持原色；徽标底色在浅色下改为 12% 同色系淡底。
   - muted 文本在浅色下改为 #475569（表格时间/耗时/表头/计数/状态/详情提示，原 #64748b 偏淡）；详情 JSON 正文浅色 #334155。
   - 表头/详情展开区底色由固定暖灰 `surface_alt_c()` 改为浅色取当前主题 `base_200`（aurora 下 #f5f8fc），不再出现与主题脱节的硬编码色块；深色仍保留原表面色。
   - 「导出 CSV」主按钮前景按底色亮度选择深/白（aurora 浅青主色下用 #0b1220 深字，避免白字浅青低对比）；导出成功/失败状态分别用深绿/深红。
   - 关键词输入框 placeholder 缩短为「关键字（命令/目标/操作人）」并加宽到 190px，修复原 placeholder 被截断（「…」不可见）。
4. **导出文件覆盖风险与错误反馈**
   - 导出时间戳增加毫秒（`audit-YYYYMMDD-HHMMSS-mmm.csv`），极端同毫秒重名追加序号，避免同秒连续导出覆盖前一份真实文件；创建导出目录失败也会在状态栏明确报错，不再静默忽略。
5. **状态摘要与陈旧操作反馈**
   - 加载成功文案改为「已加载审计记录 28 条（敏感参数已脱敏）」；有本地筛选时动态显示「已加载 28 条审计记录 · 当前筛选 N 条（敏感参数已脱敏）」，与顶部记录数/底部分页一致。
   - 本地筛选（来源下拉/关键字/起止日期）变化时重置状态为加载摘要，避免切换筛选后仍显示上一条「已导出 N 条」的陈旧反馈；actor/result 后端重载本身已重置状态。

## 3. 浅色实机逐项操作结果（最终构建）

截图目录：`/tmp/lite-G06-audit/shots/`；隔离导出目录：`/tmp/lite-G06-audit/data/exports/`。

| 操作 | 实机结果 / 与隔离库对照 | 证据截图 |
|---|---|---|
| 初始进入（all） | 28 条记录；第 1 / 2 页；20 行可见；白卡深字、日期/命令/耗时/详情/分页/导出/状态栏完整，表头浅蓝灰底可读；无硬编码深色块 | `01-audit-light-main.png`、`20-main-crop.png`、`40-final-main.png` |
| 发起方下拉 | 展开 5 项（全部发起方/CLI/GUI/AI/用户），菜单白底深字；鼠标选 CLI → 13 条，与库 `actor_type='cli'` 13 一致；恢复全部回 28 | `02-actor-dropdown-crop.png`、`03-actor-cli-main.png`、`29-actor-cli-crop.png` |
| 结果下拉 | 展开 4 项（全部结果/成功/失败/被拦截）；鼠标选「被拦截」→ 4 条（id 24,16,8,5），与库 `result='blocked'` 4 一致 | `04-result-dropdown-crop.png`、`05-result-blocked-main.png`、`31-result-blocked-crop.png` |
| 来源下拉 | 展开 5 项（全部来源/本机/局域网/公网隧道/系统自动）；选「公网隧道」→ 3 条（id 24,16,8，含来源 IP 高亮）；叠加结果=被拦截仍 3 条与库一致；选「本机」等本地过滤即时生效 | `06-source-dropdown-crop.png`、`07-source-tunnel-crop.png`、`32-blocked-tunnel-crop.png` |
| 关键字输入 | 输入 `restart` → 3 条（id 19,7,6）；清空恢复；输入 `deploy` → 7 条（id 27,22,18,12,11,2,1）与库 command/target/actor_name LIKE 结果一致 | `10-keyword-restart-crop.png`、`13-keyword-deploy-crop.png`、`22-keyword-deploy2.png` |
| 起始/截止日期 | 填 `2026-12-29`～`2026-12-30` → 16 条，与库区间 16 条一致；清空恢复 28 条；单测覆盖仅起始/仅截止/越界/起>止 | `11-date-range-crop.png` |
| 组合筛选 + 刷新 | `deploy` + 来源「本机」→ 6 条（id 27,22,18,11,2,1，排除 self 的 id12），状态「已加载 28 条审计记录 · 当前筛选 6 条」；点刷新后重载仍保留筛选 6 条 | `23-deploy-local-crop.png`、`24-refreshed-bottom.png` |
| 分页 | 全部 28 条点「下一页」→ 第 2 / 2 页，显示 8 条（id 8..1：delete-record/restart×2/login/update-setting/analyze-logs/deploy-prod×2），上一页可用、下一页置灰；点「上一页」回第 1 / 2 页 28 条 | `27-page2-crop.png`、`28-back-page1.png` |
| 详情展开（脱敏） | 展开 id 27（`deploy-prod`）：元信息「操作人: ops / 目标: svc-alpha / 结果: 成功 (success) / 来源: 本机」；参数区显示 `"password": "[已隐藏]"`、`"token": "[已隐藏]"`、`"note": "release ok"`，明文不出现；按钮变「收起」；20 行列表中展开后表格滚动、底部分页和状态栏不被裁切 | `09-detail-secret-crop.png`、`21-detail-crop.png` |
| 导出 CSV（真实文件） | 筛选 `deploy`（7 条）点「导出 CSV」→ 真实写入 `/tmp/lite-G06-audit/data/exports/audit-20270101-082457-011.csv`，状态显示绿色「已导出 7 条脱敏审计记录到 …」；文件解析为 7 数据行，id 27,22,18,12,11,2,1 与库筛选结果逐项一致，4 处 `[已隐藏]`，`ProdSecret1`/`TopSecret!G06`/`tok_G06_abcdef123456`/`tok_legacy_12345678` 均不存在；组合筛选 `deploy`+本机导出文件同样 6 行与库一致（`audit-20270101-081840-505.csv`） | `14-export-status-crop.png`、`25-export-combined-bottom.png`、`41-final-export-bottom.png` |
| 状态反馈重置 | 导出后切换来源为「本机」→ 旧「已导出 7 条」状态被「已加载 28 条审计记录 · 当前筛选 6 条（敏感参数已脱敏）」替代，不残留陈旧导出提示 | `42-final-filter-after-export-crop.png` |

### 共享组件主题观察（受文件约束未改共享文件）

- gpui-kit 标准 `Select` 弹层的高亮行使用全局 `tokens.accent`（aurora 下 `theme.rs` 设 `accent=secondary #7c3aed`）且 `accent_foreground` 未在共享 `theme.rs::apply_theme_with_prefs` 覆盖，导致选中项为紫底深字（计算对比度约 2.8:1）。该现象在 G01/G03 既有浅色截图中同样存在，属共享 `theme.rs`/gpui-kit 组件 token，不在本功能文件约束内；审计页三个筛选下拉均使用标准 `Dropdown`（未用 chips 替代），可展开、鼠标点选、回显、筛选结果均正常。若后续 G16 统一修共享主题，将 `accent_foreground` 按 accent 对比度设为白/深色即可一并改善。

## 4. 自测命令与结果（如实）

- `CARGO_TARGET_DIR=/home/fufy/workspace/supertool/.parallel-wt/G06-audit/target CARGO_BUILD_JOBS=1 cargo build -p desktop-gpui --offline`：成功；最终二进制 `/home/fufy/workspace/supertool/.parallel-wt/G06-audit/target/debug/desktop-gpui`（mtime 2027-01-01 08:23）。
- `CARGO_TARGET_DIR=... CARGO_BUILD_JOBS=1 cargo test -p desktop-gpui --offline`：**198 passed; 0 failed; 3 ignored**（最终构建后复跑，全绿）。
- 本轮在 `audit_view.rs` 新增单测：
  - `date_range_is_inclusive_interval_not_exact_day_prefix`（覆盖起止区间、仅起、仅止、区间外、起>止）
  - `combined_filters_match_db_semantics_and_redact_detail`（组合筛选 + 详情脱敏）
  - 原 `dropdown_labels_map_to_core_values` / `pagination_bounds_clamp_and_keep_one_page_when_empty` / `source_and_result_display_labels_match_original` 保持通过。
- 未改 core，无需跑 core 测试。
- 未打包/安装 deb，未改版本号。
