# H01 — CI/CD 与日志聚合深度对齐（重点：实时日志彩色高亮）

- 工作树：`/home/fufy/workspace/supertool/.parallel-wt/H01-cicd-logs`
- 分支：`lite-align/H01-cicd-logs`（基线 `a8619535`，全部改动未提交；**未 commit / 未 push**）
- 原需求：fufengyuan 2027-01-01 11:23（Mira DM）：「平时最常用 CICD 与日志聚合，重点对齐这两个；实时日志页面有色彩高亮区分，gpui 版不够」
- 主工作区 `/home/fufy/workspace/supertool` 未做任何修改；本工作树使用独立 DB / HOME / SSHD 端口 / Xephyr 显示号，未触碰并行任务环境。
- 截图（浅/深色冒烟）：`desktop-gpui/qa-notes/H01-cicd-logs/`（13 张）；原始截图：`/tmp/lite-H01-cicd-logs/shots/`

## 1. 对齐依据（原版 Vue 源码）

- 日志聚合：`src/views/logs/LogAggregator.vue`、`src/utils/logFormatter.ts`（及 `__tests__/logFormatter.test.ts`）、`ansi-to-html` 的 `LIGHT_ANSI/DARK_ANSI` 调色板
- CI/CD：`src/views/cicd/DeployPanel.vue`（整体骨架/元信息条/预检/实时日志/历史列表/展开详情/审核弹窗）、`src/composables/useDeployPreflight.ts`、`DeployModeSelector/ModuleTreeNode`（配置页基线已有）
- core：`core/src/commands_cicd.rs`（`deploy_core`、`DeploySink`、`get_deploy_logs_core`、`get_deploy_step_logs_core`、`read_log_file_core`、`rollback_core`、`cancel_deploy_core`）

## 2. 主要改动

### 2.1 日志聚合：完整着色（`desktop-gpui/src/logs_view.rs`）

- 用 Rust 完整移植 `logFormatter.ts` 的 token 规则（替代旧的单一 `StyledSeg`）：
  - 时间戳、日志级别（TRACE/DEBUG/INFO/WARN/WARNING/ERROR/FATAL）、`[thread]`、`a.b.c` logger、`KEY:`、UUID、URL、IP；
  - JSON payload（serde 校验 + 字段级配色：key/string/number/bool/null/punct）、XML（tag/name/attr/string）、SQL（关键字/字符串/数字/注释/标识符）；
  - 搜索关键字 `<mark>`：warning 底色叠加，不吞掉 token 原色；搜索模式当前匹配行高亮（`34` 截图）。
- 完整 ANSI SGR 解析：`0/1/2/3/4/9/22-24/29`、`30-37/90-97`、`40-47/100-107`、`38/48;5;n`（256 色）、`38/48;2;r;g;b`（真彩色）；OSC / 简单转义剥离；`LIGHT_ANSI`/`DARK_ANSI` 16 色调色板；ANSI 分支立即返回、不再叠 token/keyword（与原版一致）。
- 浅/深主题：暗色调色板经 `theme_tone_for(is_light_mode(), hex)` 映射到浅色高对比色；浅色 `34`、深色 `37` 截图验证。
- 流式视口行与离线查看器共用 `render_styled_segments`；流式追加/自动滚底/暂离底部/搜索跳转/级别/节点筛选都保留着色。
- 新增/更新单元测试（`logs_view::tests` 共 16 个通过）：
  - `log_formatter_tokens_match_original` / `log_formatter_levels_and_keyword_mark_overlay`
  - `log_formatter_json_payload_coloring` / `log_formatter_xml_and_sql_coloring`
  - `log_formatter_ansi_colors_and_styles` / `log_formatter_light_theme_high_contrast_palette`
  - 原 `log_level_and_keyword_coloring_and_search_parsing` 同步更新

### 2.2 CI/CD 一键部署页（`desktop-gpui/src/cicd_view.rs` / `cicd_state.rs`）

- 布局严格对齐原版：`h-full min-h-0` 固定高度两栏；根节点补 `min_h_0`，展开历史详情时右栏内部滚动、左栏按钮不被挤出视口（`04/05/09` 截图）。
- 左栏 340px：按 `groupName` 分组可折叠配置树；行内 branch 胶囊、`· N台`、已部署 ✓、审核 lock 图标（修复原 `tabler_icon("lock")` 落到兜底 grid 图标 → 改映射 `mfa`）；底部真实操作卡（部署预检 / 开始部署 / 审核部署 / 部署中…，禁用态与 amber 审核态）。
- 右栏：
  - 元信息条：名称/仓库/分支下拉+刷新/部署环境下拉（仅多环境）/服务器（含分组标签、host:port）/构建工具/部署路径 pill/重启脚本 pill（仅 maven），逐项对齐原版。
  - 状态行：排队中/当前步骤+百分比/取消部署；完成后保留「部署成功！100%」；切换配置清空旧预检状态。
  - 预检：真实调用 core 配置完整性 + `CoreService::ssh_test_connection` + 本地 `mvn/jdk` 或 `node` 版本检查，chips 展示名/结果/详细信息（`06` 截图：SSH 127.0.0.1:15330 成功、Maven 3.10.2、JDK v21.0.13.1）。
  - 实时日志：绑定 `DeploySink` 真实事件流（`deploy_core`），时间/阶段/消息三段，阶段色按原版映射（git=green、maven/rollback=amber、ssh/deploy/info=primary、restart=purple、error=red、collect=orange、queue=amber、health=teal；未知阶段回退基础文本色）；仅贴底时自动跟随，离开底部显示「回到底部」；清空；错误行红色。
  - 部署历史：运行中本地状态 + 持久化 `deploy_logs` 合并；行布局与原版一致（状态图标/左侧色条、配置名、分组徽标、`(projectName)`、时间、触发人、分支徽标、环境徽标、回滚/取消按钮、失败错误框、运行进度条、已取消提示、空状态/记录数）；展开详情优先渲染结构化 `deploy_step_logs` 步骤卡，其次运行中实时日志、日志文件暗色面板、`logOutput`、读取中、暂无日志（`05/09/10` 截图）。
  - 审核确认弹窗：标题「审核确认」+ 副标题 + 原版文案 + 取消/确认部署（amber）；lock 图标在暗色 `42` 截图验证；预检未通过/取消/重试/回滚变体共用同一弹窗。
- 真实行为链路：
  - 删除 dead fake `demo_trigger_local`，移除 `shell.rs` 中 `w3-cicd-demo` 的调用；
  - `reload` 读 `get_cicd_configs_core` → 选最新部署配置 → `get_deploy_logs_core`；`enrich_logs` 补 group/project/branch；
  - `start_deploy_click` 真实走审核/预检后 `trigger_deploy_now` 调 `deploy_core`，`DeploySink` 通过 channel 驱动 UI（progress/log_id/notification）；
  - 取消部署 `cancel_deploy_core`、回滚 `rollback_core`、日志文件 `read_log_file_core`、步骤日志 `get_deploy_step_logs_core`；
  - `cicd_state.rs`：`apply_progress_event` 对齐原版 `progressHandler`（batch 行直接追加、queue 等 message 追加、错误判定），新增测试 `realtime_progress_events_append_lines_like_original`；`stage_color` 对齐原版。
- core 修复：`get_deploy_step_logs_core` 原先 `core.db_read(...)?` 少解一层，`serde_json::to_value(&Result<Vec, String>)` 输出 `{"Ok":[...]}`，前端按数组解析永远为空；改为 `??` 并在 `core/src/commands_cicd.rs` 新增回归测试 `step_logs_core_tests::get_deploy_step_logs_core_returns_json_array_not_result_wrapper`（通过）。
- `cicd_wizard.rs`：测试用 `ServerOption` 补 `port` 字段（随结构对齐，小改）。

## 3. 验证结果

- `cargo build -p desktop-gpui --offline`：成功（仅存量 warning）。
- `cargo test -p desktop-gpui --offline`：**219 passed, 0 failed, 3 ignored**（7.48s；含 logs_view 16、cicd_state 状态测试）。
- `cargo test -p supertool-core --lib step_logs_core_tests --offline`：1 passed。
- 端到端真实冒烟（独立环境，非假数据）：
  - 日志：预设 `H01实时日志` 流式拉取本机 sshd(15330) 上的 `app.log`（180 行 INFO + WARN/ERROR/DEBUG/TRACE/JSON/XML/SQL/ANSI 256/truecolor/中文级别）；关键字搜索 `timeout` 返回 6 匹配/34 行上下文、mark 高亮可见（`01/02/03`）；深浅主题截图。
  - CI/CD：
    - 预检：`mall-server` 全部通过（`06`）；`审核部署` 弹窗（`12`）。
    - 真实部署：`mall-h5`（npm 构建）从 `/tmp/lite-H01-cicd-logs/repo`（origin → `repo-origin.git`）构建 → 收集 `dist` → SFTP 上传到本机 sshd → `/tmp/lite-H01-cicd-logs/remote-deploy/site` 实际出现 `app.js/index.html/.deploy_manifest.json`；实时日志完整走完 git/npm/build/collect/ssh/deploy 阶段并着色（`07/08`）；成功后历史新增绿色 success 行、可展开真实日志文件（`09/10`）；失败路径（无 origin 仓库）真实红条错误框（`09` 下半）。
    - 历史四种状态（success/failed/cancelled/rolled_back）+ 审核锁 + 多环境元信息（`04/11`）；结构化 5 步 seed 日志展开（`05`）。

## 4. 复现环境（已保留，验收可直接用）

- 数据目录：`/tmp/lite-H01-cicd-logs/data`（`supertool.db`、`lite_settings.json` 现为浅色 `{"theme":"aurora","light_theme":true}`；深色改为 `{"theme":"supertool","light_theme":false}`）
- 独立 sshd：`/usr/sbin/sshd -f /tmp/lite-H01-cicd-logs/sshd/sshd_config`，监听 `127.0.0.1:15330`（当前仍在运行，pid 1616601；如停止请用该命令重启）
- 测试库配置：`cfg-mall-server`（maven/审核/多环境，4 条历史+5 步 seed 日志）、`cfg-local-site`（npm 真实部署，2 条真实冒烟日志）；服务器 `节点A/节点B` 指向 127.0.0.1:15330；git 仓库 `mall-h01` → `/tmp/lite-H01-cicd-logs/repo`
- 启动：
  ```bash
  BASE=/tmp/lite-H01-cicd-logs
  Xephyr :1035 -screen 1440x900 -ac -nolisten tcp &
  env -u WAYLAND_DISPLAY DISPLAY=:1035 XDG_SESSION_TYPE=x11 \
    HOME=$BASE/home XDG_CONFIG_HOME=$BASE/xdg-config XDG_DATA_HOME=$BASE/xdg-data XDG_CACHE_HOME=$BASE/xdg-cache \
    SUPERTOOL_LITE_DATA_DIR=$BASE/data SUPERTOOL_LITE_ALIGN2_DEMO=w4-logs \
    /home/fufy/workspace/supertool/.parallel-wt/H01-cicd-logs/target/debug/desktop-gpui
  # CI/CD 页把值换为 w3-cicd
  ```
  Xephyr 闲置约 60s 会黑屏，截图前先 `xdotool mousemove` 唤醒即可。
- 冒烟脚本/history：所有证据见 `qa-notes/H01-cicd-logs/`；原始大图在 `/tmp/lite-H01-cicd-logs/shots/`。

## 5. 已知差异 / 待验收确认

1. **实时日志长行**（已返工修复）：流式/搜索行改为单个 `StyledText` + highlight runs 渲染，GPUI 原生按可用宽度自动换行（含超长 URL/traceId 无空格断行），虚拟列表按 GPUI `shape_text` 实测换行数计算可变行高；浅/深色长行完整可读，整行 mark/token/ANSI 颜色保持。
2. **真实部署后的步骤日志**：core `deploy_core` 当前不落 `deploy_step_logs` 行（seed 历史有 5 步/3 步可证明步骤卡渲染；真实冒烟成功记录展开时走原版 fallback `loadedLogContent` 暗色日志文件面板，与原版 `v-else-if` 优先级一致）。
3. **空配置部署页**：无配置时使用左栏空态卡，代码文案已统一为「请先在 CI/CD 配置页面创建部署配置」+「前往配置页面」按钮（与本文档一致），未复刻原版整宽 package 图标空态；非空数据下不出现。
4. **历史状态图标**：状态色/左侧色条/徽标/按钮/布局对齐原版；图标用字符近似（✓ ✗ ◷ ■ ↺）而非原版内嵌 SVG（原版 SvgIcon）。
5. 主工作区仍有 26 个未提交文件（本次任务前置基线）；本工作树是在其快照上创建，改动文件与主工作区差异见 `git diff -- <file>`（涉及 `core/src/commands_cicd.rs`、`desktop-gpui/src/logs_view.rs`、`cicd_view.rs`、`cicd_state.rs`、`cicd_wizard.rs`、`shell.rs`）。合入主工作区/提交需用户明确确认。


---

## 6. 返工复验记录（2027-01-01 晚，针对 T-23 REJECT 四项）

**修复内容（全部在 H01 工作树，仍未提交）：**

1. **P0-1 分支下拉 + 假成功**
   - `cicd_state.rs` 新增 `normalize_branch_options` / `short_branch_name`（对齐 `DeployPanel.vue:726-740`：本地优先、`remotes/origin/` 剥前缀去重、过滤 HEAD），`cicd_view.rs::load_deploy_branches` / `sync_dropdowns` / `select_config` / `trigger_deploy_now` 统一使用短分支名；新增单测 `branch_options_match_original_dedupe_and_prefix_strip`。
   - `core/src/logic/cicd_deploy.rs`：`strip_branch_remote_prefix` 同时剥 `remotes/origin/` 与 `origin/`（本地/克隆/全新 clone 三处）；本地模式 `git pull` 失败不再只 warning 后继续，先恢复 stash 并返回 `Err("git pull 失败: ...")` → core 记 `deploy_logs.status=failed`，UI 走失败通知/错误行，不再出现 success/100%；新增单测 `branch_remote_prefix_tests::strips_origin_and_remotes_origin_prefixes`。
   - UI `trigger_deploy_now` 的 `bridge.request` Err 分支增加兜底：即使已有成功横幅也强制清除 running/100% 并写 error 行。
2. **P0-2 审核配置回滚确认**
   - `cicd_view.rs` 弹窗查找改为：`rollback` 先用部署日志 id 找到 `pipeline.config_id`，再查 `configs` 判断 `requires_approval`；risky 动作 `_` 不再用日志 id 直配配置 id。
   - 审核配置回滚显示「审核确认」+ 副标题「此配置已开启部署审核」+ lock 图标 + 正文「配置「xxx」已开启部署审核。\n\n请确认你要回滚到 <时间> 的版本，是否继续？」+ amber「确认回滚」按钮；非审核配置仍为「确认回滚部署」+ danger 按钮。
3. **P1-1 日志回到底部与切回流式跟随**
   - `logs_view.rs` 新增 `follow_tail` / `main_sizes_dirty` / `main_sizes_key`；新开流式、切回流式、清除时重建 `main_scroll` 并恢复 `follow_tail=true`；流式追加时若用户上翻则停跟随，贴底则继续；搜索/筛选变更 dirty 重算行高。
   - 日志区右下角新增原版浮动「↓ 回到底部」（`logs-scroll-bottom`），用户上翻时显示，点击恢复贴底并重新跟随；搜索结束仍按原版置顶。
4. **P1-2 长行换行**
   - `render_styled_text`：整行改为 `StyledText::new(full).with_highlights(runs)`（color/font_weight/font_style/background_color/underline/strikethrough 全部映射 StyledSeg），父 div `whitespace_normal().line_height(rems(1.25))`，长 URL/traceId/JSON/SQL 自动换行，不再硬裁剪。
   - `wrapped_row_sizes`：用 `window.text_system().shape_text` 按实际字体测量每行换行数，虚拟列表行高 = `max(22, 20 * 行数 + 2)`；换行宽度保守扣除侧栏/序号/服务器列/滚动条，并每次变更（行数/搜索模式/侧栏/全屏/窗口宽度）重算，保留虚拟滚动与搜索定位。
5. **P2 顺手**：左栏空态文案同步为「请先在 CI/CD 配置页面创建部署配置」/「前往配置页面」；`notes` 第 5 节同步。

**验证：**

- `cargo build -p desktop-gpui --offline`：成功。
- `cargo test -p desktop-gpui --offline`：**220 passed, 0 failed, 3 ignored**（含新增分支归一化测试）。
- `cargo test -p supertool-core --lib branch_remote_prefix_tests --offline`：1 passed。
- 全量 `cargo test -p supertool-core --lib --offline`：585 passed；3 个失败均为与本轮改动无关的既有环境用例（`java_home_validation_tests::apple_stub_dir_is_rejected`、`git_basic::branches_for_path_tests::symbolic_ref_lines_are_filtered`、`wireguard_tunnel::tests::af_header_strip_and_prepend`），非 CI/CD 分支/同步改动所在路径。
- 隔离 Xephyr `:1037`（`unset WAYLAND_DISPLAY`，独立 HOME/DB/sshd 15330）实机冒烟，截图在 `qa-notes/H01-cicd-logs/rework/`：
  - `rework-01-logs-light-wrap.png` / `rework-06-logs-dark-wrap.png`：首轮冒烟；**注意：首轮流式长行高度仍被低估，第 181 行续行 `api.example.com/orders IP: 203.0.113.10` 被裁掉，被验收员 T-23-r2 打回（见第 7 节 r3 修复截图）**。
  - `rework-02-logs-scrolled-up.png`：上翻出现「↓ 回到底部」；`rework-03-logs-bottom-clicked.png`：点击后回到底部且按钮消失；`rework-04-search.png` 搜索；`rework-05-stream-reattached.png`：搜索后切回流式查询已自动贴底（最新行可见、无滞留顶部）。
  - `rework-13-branch-dropdown.png`：mall-h5 分支下拉只有 `release-dev`（不再有 `remotes/origin/...`）。
  - `rework-11-rollback-approval-modal.png`：mall-server（审核配置）回滚确认显示「审核确认」+ lock 图标 + 配置审核文案 + amber「确认回滚」。
  - `rework-14-deploy-success.png` + DB：`release-dev` 正常部署新增 `6af80914-65ec-45a1-b898-e64d3245f49d` success。
  - `rework-15-deploy-pull-failure.png` + DB：临时移除 origin `release-dev` 引用模拟 pull 失败，DB 新记录 `9c5a7839-3ed9-4af6-a37f-9ebd0107bca0` 为 **failed**，UI 实时日志/历史均红色失败、无 success/100%（随后已恢复 origin ref）。

**环境状态**：`/tmp/lite-H01-cicd-logs` 已恢复浅色主题与 origin/release-dev 引用；sshd 15330 仍监听；冒烟仅给测试库新增 1 条 success + 1 条 failed h5 记录与远程部署产物，主工作区未改、未 commit/push。


## 7. P1-2 二次返工（增量复验 r2 REJECT 后，2027-01-01 21:20）

- **根因确认**：`wrapped_row_sizes` 首轮用纯文本 `TextRun` + 偏宽公式（876px）估计行数；第 181 行渲染为带 bold/underline 的 `StyledText` runs，实际约 870px 文本区下换成 2 行，但估算为 1 行（22px）且行容器 `overflow_hidden` 把续行裁掉。搜索模式因多扣 58px 行号列被估成 2 行才可见。
- **修复（`desktop-gpui/src/logs_view.rs`）**：
  - 提取 `main_text_wrap_width(viewport_w, sidebar_extra, search_mode)`：逐项扣除 shell 侧栏 232、logs 根 padding 24、输出边框 2、行区 padding 16、行 padding 8、`[节点]` 列上限 160、列 gap 8（搜索再 50+8）、滚动条 14、安全余量 18；1280 窗口流式下界 804px（搜索 746px），保证 `shape_text` 宽度 ≤ 实际文本区。
  - `wrapped_row_sizes(window, lines, wrap_width, keyword)`：对临界长行改用与渲染同源的 `styled_segments_for(..., keyword, light)` 构造 `TextRun`（应用 `seg.bold`→`FontWeight::BOLD`、`seg.italic`→`FontStyle::Italic`，ANSI 18 色/真彩色/关键字 run 同一拆分），再 `shape_text` 计数；极短行保留保守快速路径。行容器移除 `overflow_hidden` 作为兜底，保证内容绝不被裁切。
  - 新增单测 `main_wrap_width_reserves_columns_and_scrollbar_safely`（校验 1280 流式 ≤810、搜索再扣 58、侧栏展开再扣 232、窄窗下限 180）。
- **验证**：
  - `cargo build -p desktop-gpui --offline` 成功；`cargo test -p desktop-gpui --offline`：**221 passed, 0 failed, 3 ignored**。
  - 隔离 Xephyr `:1039`（`unset WAYLAND_DISPLAY`、独立 HOME/DB、sshd 15330）实机：
    - `rework/r3-01-logs-light-wrap-fixed.png`（浅色流式）：第 181 行完整显示两行——`... HTTP_METHOD: GET URL: https://` / 次行 `api.example.com/orders IP: 203.0.113.10`；第 183 行 traceId 跨行完整；token/ANSI/关键字着色保留，行高与内容不重叠。
    - `rework/r3-02-logs-dark-wrap-fixed.png`（深色流式）：同一第 181/183 行完整换行、深色配色保持。
    - `rework/r3-03-logs-dark-scroll-bottom-btn.png`：上翻后右下「↓ 回到底部」按钮正常出现，变量行高虚拟滚动正常。
- 运行环境已恢复浅色主题并停止 app/Xephyr :1039；主工作区未改、未 commit/push。

- **最终增量复验结论：PASS**（2027-01-01，验收员独立隔离 Xephyr :1040 复核 P1-2 浅/深色第 181/183 行完整可读、P1-1 回到底部/搜索切回流式回归通过、着色与 P0-1/P0-2/P2 spot-check 通过；报告 `/tmp/accept-H01-r3/REPORT.md`）。
