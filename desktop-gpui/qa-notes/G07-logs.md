# G07-logs 日志聚合：浅色补测 + 离线查看与虚拟滚动

隔离环境：`/tmp/lite-G07-logs`（`data/`、`home/`、`xdg-config/`、`xdg-data/`、`xdg-cache/`），`data/lite_settings.json` 为 `theme=aurora, light_theme=true`；Xephyr `:1022`（1440×900）；本地隔离 sshd `127.0.0.1:15320`（仅密钥登录、内部 sftp）；未触碰生产库 `~/.supertool/supertool.db`、正式版进程、主工作区文件，未打包 deb。
测试二进制：`/home/fufy/workspace/supertool/.parallel-wt/G07-logs/target/debug/desktop-gpui`（最终构建于本轮修复后）。
种子数据：服务器分组「生产」；节点 `srv-g07-a` 节点A、`srv-g07-b` 节点B（均指向 15320，`client_rsa`）、`srv-g07-bad` 不可达节点（15399）；预设 `G07实时日志`（a+b，`/tmp/lite-G07-logs/remote/app.log`，maxLines 5000）、`G07关键字过滤`、`G07连接失败`（bad）；远端文件 `app.log` 1200 行（ERROR 100/500/900，上下文 INFO 101/501/901，WARN 150/750）、`small.log`、`archive.log.gz` 80 行、`sub/nested.log`。

## A 浅色补测（theme=aurora）

### A1 预设 CRUD 真实落库与回显
- 新增 Modal（居中白色卡片，全部字段：名称/类型/服务器分组勾选树/路径/关键字/行数/上下文/描述；类型为标准 Dropdown，服务器为标准 Checkbox 树）：创建 `G07-NewPreset`（journalctl、keywords `ERROR,WARN`、勾选节点A+B、maxLines 1500）→ 点保存，隔离库 `log_presets` 真实新增行，字段一致；取消/× 关闭不落库。
- 编辑：编辑刚建行 → 改名为 `G07-EditPreset`、类型改回 `file`、路径 `/var/log/app.log` → 保存后仍为同一 id，未新增行；重开表单字段回显正确。
- 删除：删除确认居中弹窗，点取消保留 4 条；确认删除后剩 3 条；重启应用并重进日志页，左侧按分组回显 3 条持久化预设（新增/编辑/删除均真实落库）。
- 左侧预设栏分组标题、服务器数量、选中态在浅色下文字/底色对比正常。

### A2 模式、筛选与操作
- 搜索/实时流模式切换：`流式查询` ↔ `日志搜索` 正常；流式模式两节点返回 2400 行，状态显示 `视口渲染 30 行`，滚轮上滑/回底正常。
- 搜索模式：关键词 `ERROR` 返回匹配结果与 `匹配行上下各 10 行` 上下文（解析行号/内容正确）；范围 Dropdown 展开显示 `当前日志` / `最近N天` / `指定日期`，选 `最近N天` 后显示天数输入与 `按天统计` 勾选，可正常搜索；级别 Dropdown 展开 `全部级别/ERROR/WARN/INFO/DEBUG`，选 `ERROR` 后回显并参与过滤；节点筛选 Dropdown 展开 `全部节点(2)/节点A/节点B`，选节点A后回显并只保留节点A日志；预设列表可点选切换预设。
- 无匹配态：搜索 `ZZZ_G07_NO_MATCH`（最近1天按天统计）→ 居中「未找到匹配结果」+ 状态 `0 个匹配 / 0 行`，浅色文字对比正常，非空白假死。
- 连接失败显式报错（绝不伪装空结果）：选中 `G07连接失败` 后搜索 → 红色提示「搜索未成功…」+ 状态 `日志搜索失败：1 台服务器全部连接或执行失败… 明细: 不可达节点 (127.0.0.1:15399): TCP 连接失败: Connection refused (os error 111)`；流式模式同样红色错误提示并显示失败原因。流式错误事件已把 payload 的 `serverId` 映射为服务器名再展示。
- 执行/停止/继续/清空/全屏：停止后显示 `终止` 切为 `继续`（有日志时）与状态「已终止日志流」；继续可重新接收流；清空后状态「已清空当前日志缓冲（未触碰任何系统/日志文件）」、列表为空；全屏隐藏左侧导航并显示「退出全屏」，退出恢复布局。均已实机点击验证。
- 浅色对比修复：新增 `theme_tone_for(light, hex)` / `tone_c()`，仅浅色模式把 PRIMARY/DANGER/SUCCESS/WARNING 等高亮色映射为高对比深色，深色模式保持原值；替换该页 `color(0x...)` 调用（含删除确认 `⚠` 最后残留硬编码）。实机弹窗/下拉/错误态无白底白字、无硬编码深色块。

### A3 自测发现并修复的真实问题
1. **离线查看页脚一直显示「视口渲染 0 行」**：VirtualList 的可见范围回调在绘制帧内更新字段后调用 `cx.notify()`/`window.refresh()` 不生效（绘制中 dirty 被忽略）。修复：回调改用 `window.on_next_frame(move |_, cx| cx.notify(entity_id))`，下一帧重绘后正确显示（实测 1200 行默认视口 `视口渲染 30 行`，消失的重绘循环风险；仅在 range 变化时调度一次）。
2. **窗口缩小后弹窗溢出裁切**：1000×700 实测证据查看器固定 `1180×720` 超出视口，标题栏/关闭按钮/页脚被裁。修复：预设表单改为 `w(relative(0.94)).max_w(px(680.))` + `max_h(relative(0.94))`；历史文件选择器 `w(relative(0.95)).max_w(px(1000.)).h(relative(0.90)).max_h(px(620.))`；离线查看器 `w(relative(0.96)).max_w(px(1180.)).h(relative(0.94)).max_h(px(720.))`。1000×700 实测查看器完整居中、标题/关闭/页脚可见，视口渲染数由 30 降至 25，范围随 resize 正确更新。
3. 流式错误条服务器名使用裸 serverId 的问题：按 `self.servers` 映射显示名称。

## B 实现

### B1 离线查看
- 入口：状态条右侧「离线查看」按钮（仅 `file` 类型预设显示）→ 居中 Modal 选择「实时日志 / 历史日志」，展示当前预设与节点数。
- 实时日志：按预设路径对各节点调用 `core.sftp_download_to_local`，并行下载到 `$HOME/.supertool/logs/`（隔离 HOME = `/tmp/lite-G07-logs/home`，实测生成 `节点A_20270101-092847_0_app.log`、`节点B_..._app.log`）；全部失败显式弹出错误页（实测 `srv-g07-bad`：`所有节点下载失败` + 具体错误），不伪装空结果。
- 历史日志：通过 `core.sftp_list_dir` 打开远程目录选择器（目录优先/文件列表、上一级/路径输入/前往、多选 Checkbox、`.gz` 标记、大小/时间、已选 chips、取消/下载并查看(N)）；进入 `archive.log.gz` 后自动用 `supertool_core::commands_cicd::gunzip_local_file_core` 解压，并通过 `.decompressed` 路径读取；实测选择 `app.log` + `archive.log.gz` 生成 4 个会话（节点A/B 各 2 个），提示「已加载 4 个文件」。
- 查看器：顶部多节点会话 tabs（服务器名·文件名，含行数/⏳/⚠），可切换节点（实测节点A ↔ 节点B）；大文件全文按需虚拟渲染；顶部关键词搜索（高亮、匹配数/位置、▲/▼ 跳转）、行号跳转（1-based 校验后 `scroll_to_item(Center)` 锚点居中）、复制全部；页脚显示服务器·文件、本地缓存路径、状态、行数/匹配数/视口渲染行数。实测跳转第 1000 行、搜索 `ERROR` 得 6 个匹配并定位/高亮第 100 行、上/下匹配切换正常。
- 复制完整日志：复用 `supertool_core::commands_logs::read_log_cache_file_core` 读取缓存（内含路径包含校验），`app.write_to_clipboard` 写入；实测剪贴板内容与远端 `app.log` 逐字节一致（56583 字节，python 读取对比 `equal=True`）。缓存读写均复用该 core helper；本地文件名 `sanitize_cache_part` 替换路径分隔符/控制字符且 `..` 归一为 `log`，单测覆盖隔离 HOME 与穿越字符场景。

### B2 虚拟滚动
- 主结果列表（流式/搜索）与离线大文件列表均改用 `v_virtual_list` + `Scrollbar::vertical().viewport_from_layout()`，每种列表单行固定行高（主 22px / 离线 20px），`fixed_row_sizes` 精确匹配，不因高度估计造成触底回弹。
- 仅渲染可见 range（实测 1200 行离线文件仅渲染 30 行，流式 2400/4800 行仅约 30 行）；滚轮、resize（30→25）、跳行 `scroll_to_item(Center)`、搜索匹配定位、上/下匹配、会话切换后重置滚动与锚点均实机验证。流式自动跟随仅在滚动条处于底部（`-off >= max - 8`）时发生，用户上滑阅读不会被新行拉回底部。
- 单测覆盖：1000 行离线搜索/跳转/固定行高尺寸、缓存路径隔离与穿越字符清洗、远端文件排序与 `.gz` 识别/拒绝 `.`/`..`、浅色 tone 映射、主结果虚拟列表行数/尺寸等（`logs_view::tests` 10 passed）。

### B3 grep 输出解析（core 最小修复）
- 修改 `core/src/logic/log_presets.rs`（parsing 实际所在模块）：`parse_grep_output(output, spec, numbered)` 按日志类型区分——file/docker/custom 走带行号解析，journalctl 走无行号解析（保留完整时间戳内容、仅保留匹配行、跳过 `-- Logs begin...`/`-- No entries --`，合成 1-based 行号）。
- 带行号解析改为前向扫描首个真正分隔符，支持 `NUM:content`、`NUM-content`、`FILE:NUM:content`、GNU 多文件上下文 `FILE-NUM-CONTENT`；通过 `looks_like_timestamp_prefix` 排除月份/ISO 日期/HH:MM 样式前缀，避免将 `HH:MM:SS ...` 上下文行误判为行号；ANSI 转义剥离。
- 新增/更新单测覆盖上下文行、时间戳行、`HH:MM:SS - ...` 不误判、多文件形式、journalctl 无行号保留时间戳。相关 core 单测：`cargo test -p supertool-core --offline --lib log_presets` → **33 passed / 0 failed**。

## 自测结果
- `cargo test -p desktop-gpui --offline`：**201 passed / 0 failed / 3 ignored**（最终修复后全绿）。
- `cargo build -p desktop-gpui --offline`：成功，debug 二进制 `target/debug/desktop-gpui` 已更新（晚于源码 mtime）。
- `cargo test -p supertool-core --offline --lib log_presets`：**33 passed / 0 failed**（含本轮新增 parse_grep_output 用例）。
- 截图证据目录（隔离环境临时目录，未入仓库）：`/tmp/lite-G07-logs/shots/`，关键证据：`01-logs-page.png`、`02/07/10/18/19/20/21/22` 预设 CRUD、`25/27` 流式、`31/34/35` 搜索/失败、`37/38/40/42/46/49/50/52` 离线入口/查看/跳转/搜索/切换/全失败/历史选择、`65/66/67` 级别/节点筛选、`70/71/73` 虚拟视口/resize、`75/77/78` 搜索范围/无匹配。

## 改动文件
- `desktop-gpui/src/logs_view.rs`（浅色语义色；预设下拉/Modal 修正；离线查看入口/选择器/多节点查看器/复制/搜索/跳转；虚拟滚动；本页相关单测）。
- `core/src/logic/log_presets.rs`（grep/journalctl 解析修复 + 单测；未改其它 core 模块）。
- `desktop-gpui/qa-notes/G07-logs.md`（本证据文件）。
- 未新增/修改共享文档、`shell.rs`/`main.rs`/`Cargo.toml`/`Cargo.lock`/`bridge.rs`/共享 state；未 commit/push/merge；未打包 deb。
