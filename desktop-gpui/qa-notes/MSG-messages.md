# MSG-messages 实现与验证记录（含第二轮 REJECT 返工）

隔离 worktree：`/home/fufy/workspace/supertool-messages`，分支 `lite-align/MSG-messages`，基线 `a8619535`（`feat/gpui-lite`）。
所有构建/测试使用该 worktree 独立的 `CARGO_TARGET_DIR=/home/fufy/workspace/supertool-messages/target`，隔离数据目录 `/tmp/msg-*`；未改动主工作区 `/home/fufy/workspace/supertool`，未 `git commit` / `git push` / 合并主工作区。

## 增量复验（第一轮 REJECT 返工后）

- 专职验收员 `ai-pi-5kwrwx` 增量复验结论 **PASS**（报告 `/tmp/qa-msg-r2/REPORT-r2.md`，截图 `/tmp/qa-msg-r2/shots/`）：允许方式/入站接受拒绝、`delivered`、主导航骨架、LocalSend 流式/取消/残留、密码错重试、改动范围与核心回归均通过；全量测试独立复跑 229 passed / 0 failed / 6 ignored。
- **验收后顺手修复非阻断观察项**：密码弹窗点「取消」后弹窗仍自动重弹（引擎可能重复发 `Password Required:` 或保留错误消息）。
  - `messages_view.rs` 新增 `RemoteUi.password_prompt_dismissed`：点「取消」置位，本次会话不再由 `needs_password` / 上次鉴权错误自动弹回；工具栏「输入密码」可手动重开并清零该标记；`restart_remote_session` 新建会话时重置；「登录并重连」重试路径不变。
  - 自测：隔离 Xephyr `:227` + 独立 HOME/XDG/数据目录 + 独立端口/AppName 启动单实例，设仅密码 + 永久密码后手动连接自身触发密码弹窗，点击「取消」，2.5 秒后确认弹窗已关闭且保持关闭（`r3-cancel-modal-dismissed.png`）。
  - 修复后验证：因 `/tmp` tmpfs 被并行任务 QA 证据占满（7.7G/7.7G），本轮将 `TMPDIR` 指向磁盘目录跑 227 项通过（跳过的 2 项 `disk_cleaner_whitelist...` / `deletion_list...` 因测试硬编码断言位于 `/tmp`），该 2 项单独以默认 `/tmp` 运行均通过；合计仍 229 passed / 0 failed / 6 ignored。最新 debug 二进制已重建（22:26）。

- **靶向复核（取消弹窗修复后）**：专职验收员结论 **维持 PASS（修复有效，无阻断问题）**；报告 `.tmp/qa-r3/REPORT-r3.md`（副本 `qa-notes/MSG-messages/REPORT-r3.md`），截图 `.tmp/qa-r3/shots/`（已复制 `a-modal-after-cancel-1.8s.png` 为 `r3-qa-modal-after-cancel-1.8s.png`）。实测隔离 Xephyr：弹窗点取消后 1.8s 保持关闭、工具栏「输入密码」手动重开、输入临时密码后连接成功并出帧；快速回归两个 RustDesk ignored 测试均 passed。

## 实现范围（仅三项主要功能）

- **局域网聊天** `desktop-gpui/src/messages_lan.rs` + `messages_common.rs`
  - 复用原版 lanchat 线协议（`{"type":"Hello|PeerStatus|ChatMessage|Ack|Ping|Pong","payload":...}` 行协议，`DEFAULT_GROUP_ID="lan-room"`、`inbound_conversation_id` 规则、`PROTOCOL_VERSION=1`）。
  - UDP 18146 广播/离线巡检 + TCP 18145+ 监听（`SO_REUSEADDR+SO_REUSEPORT` 支持同机多实例），SQLite `lanchat.sqlite3`（profile/peers/conversations/messages），单聊/公共频道、消息状态（sending/sent/delivered/failed）、未读、历史、手动 IP:端口连接、改昵称。
- **LocalSend 协议文件互传** `desktop-gpui/src/messages_localsend.rs` + `core/src/logic/localsend*.rs`
  - UDP 组播发现（`224.0.0.167:53317`）+ HTTP 服务端（53317/53318 回退），复用 core 的协议路由/会话逻辑；HTTP 客户端发送（`probe_peer` 先探再发、`.no_proxy()`、rustls）。
  - 发送/接收/设置三段；文件、文件夹、文本（message.txt）、剪贴板（文本/图片）；按 64KB 分块流式上传（真实字节进度）、取消中断请求并通知对端 `/cancel`、接收端取消/断线删除半截临时文件并作废会话；接收落盘 `localsend_received/`；查看文本/打开/定位；别名与 PIN。
- **RustDesk 远程协助** `desktop-gpui/src/messages_remote.rs` + `messages_view.rs`
  - 直接复用 `librustdesk::tauri_embed`（与主工程同一引擎，未捆绑任何外部二进制）：独立 app name `SuperToolRD`（`SUPERTOOL_LITE_RD_APP_NAME` 可覆盖以隔离双实例）、直连端口默认 29116（`SUPERTOOL_LITE_RD_DIRECT_PORT` 仅测试隔离覆盖）、`start_server` 自动打开 `direct-server`。
  - 被控端：一次性临时密码、永久密码保存/清除、验证方式展示、允许方式单选（仅密码 / 仅点击确认 / 两者都行，默认回退「两者都行」）、入站确认请求（接受/拒绝）；发起远控、密码/2FA 弹窗、真实 BGRA 帧渲染（GPUI `RenderImage`）、键盘 `VK_*` 映射、鼠标移动/按键/滚轮、显示器切换、画质档位、断线重连/关闭（关闭放后台线程避免阻塞 UI）。
- **UI 骨架** `desktop-gpui/src/messages_view.rs`
  - 顶部主导航对齐原版 `LanChatApp.vue`：品牌「L / 局域网」+ 带图标与未读 badge 的「消息 / 文件互传 / 设备」tab + 右侧「个人资料」进入设置；不再用页头右侧自造胶囊充当主导航。
  - 消息页双栏（会话列 + 消息区/输入）；设备独立页（频道、发现设备列表、搜索、手动连接、设备详情、手动发起远程控制）；文件互传独立页（发送/接收/设置）；个人资料页（昵称/设备信息、待确认入站、被控端策略控制）。
  - 未迁游戏（斗地主/五子棋/象棋/扫雷）、模型/vision/face_monitor、桌宠及任何相关 tab/依赖/后台任务。
  - 侧栏「消息」接入：`NavId::Messages`、`MIGRATION-MATRIX` 与 MoreHub 入口更新。

## 第二轮验收 REJECT 项修复

1. **被控端允许方式 / 入站确认可达链路（阻断项）**
   - `messages_view.rs::render_settings_page` 新增原版结构的被控端策略控制：允许方式 `Radio` 单选组（仅密码 / 仅点击确认 / 两者都行）、每一项说明文案、`验证方式` 空值回退「默认（两种密码都收）」、当前允许方式中文展示、点击确认通道未就绪提示（`click_accept_ready`）。
   - 永久密码区显示「已设置/未设置」，保存按钮调用 `set_permanent_password` 并清空输入，已设置时可「清除永久密码」；操作状态显示在卡片内。
   - 待确认的入站卡片置于被控端卡片之前并显示计数；有一条请求时高亮提示「请先接受或拒绝，对方正在等待」，每行有真实「接受」「拒绝」按钮，调用 `answer_incoming(conn_id, accept)` 后刷新策略并显示结果（`已接受入站连接` / `已拒绝入站连接`）。
   - `messages_remote.rs::pending_incoming_requests` 在仅密码模式下返回空并清理缓存，避免引擎在空密码/错误密码重试时建立的 CM 通道（`authorized=false`）被误展示为可点击「接受」的入站确认卡片。
   - 实测：Xephyr 隔离双实例 UI，被控端「仅点击确认」→ 发起端无密码连接 → 被控端出现待确认 (1) → 点拒绝 → 待确认 (0) 且发起端显示 `Closed manually by the peer`；再次发起 → 点接受 → 待确认 (0)、状态「已接受入站连接」、发起端绿色「已连接」并渲染被控端隔离 Xephyr 画面。另 `rustdesk_click_accept_and_reject_flow` 引擎级单测覆盖拒绝/接受两条链路（`rustdesk-click-accept-reject.log`）。
2. **消息状态 `delivered` 映射（阻断项）**：`messages_view.rs` 状态匹配增加 `"delivered" => "已送达"`；隔离双实例真实 TCP 聊天收发后气泡显示「已送达」（`r2-chat-sent-delivered.png` / `r2-chat-bidirectional-delivered.png`）。
3. **顶部主导航骨架偏差**：按原版改为「消息 / 文件互传 / 设备」tabs（图标 + 未读 badge，`消息` 未读气泡为真实未读数）+ 右侧「个人资料」入口；设备列表回到独立「设备」页；远程被控端配置回到「个人资料」设置页卡片内；临时密码、永久密码（保存/清除）、验证方式、允许方式单选、入站接受/拒绝均在同页可达。见 `r2-devices-page.png`、`r2-host-click-mode.png`、`r2-host-password-mode-perm-set.png`。
4. **LocalSend 流式进度与取消清理**：`messages_localsend.rs` 上传改用 `futures_util::stream::unfold` 的 64KB 分块 body，真实流式字节回调推进 `SendControl::add_sent`，通知节流改为 80ms→60ms 毫秒级；取消时发 `/api/localsend/v2/cancel`；`ingress` 收到不完整上传时删除落盘临时文件、作废会话并返回错误（`interrupted_upload_cleans_partial_file`、`streaming_upload_progress_and_cancel_are_real` 单测通过）。
5. **RustDesk 密码输错后重试（建议项）**：`remote_submit_password` 与「重新连接」统一走 `restart_remote_session`，先关闭旧会话再 `start_session` 带密码重建；鉴权失败显示在密码弹窗内（「上次鉴权失败：…」），可再次输入正确密码直接连接，不再复用被 reset 的旧会话；等待点击确认提示或对端关闭时自动收起密码弹窗（不挡住等待画面区域）。实测 UI：仅密码模式下发空密码 → 密码弹窗；输错 → 弹窗内显示 `Wrong Password: Do you want to enter again?`；同一弹窗输入正确永久密码点「登录并重连」→ 重建会话连接成功并渲染画面。引擎级 `rustdesk_wrong_password_then_fresh_session_succeeds` 单测通过，且断言仅密码模式下 `pending_count=0`（`rustdesk-wrong-password-retry.log`）。
6. **交付整洁性**：本轮改动只集中 `desktop-gpui/src/messages_*.rs`、必要的 `Cargo.toml`（新增 `futures-util` 用于流式上传）与 `qa-notes/MSG-messages.md` / 证据目录；没有整树回滚、没有覆盖无关文件、没有 `git add -A`、没有 commit/push/merge。worktree 中与本功能无关的既有未提交改动未触碰。

## 验证证据（最新代码）

### 1. 全量单测
```
. ~/.local/share/supertool-build/env.sh
CARGO_TARGET_DIR=/home/fufy/workspace/supertool-messages/target \
  cargo test -p desktop-gpui --offline
```
结果：**`229 passed; 0 failed; 6 ignored`**（`full-tests.log`，其中 6 ignored 含 3 个需要 DISPLAY 的 RustDesk 引擎测试与 3 个既有 ignored 测试）。
消息模块过滤结果见 `messages-tests.log`，覆盖：
- `messages_lan::two_services_exchange_group_message_over_tcp_protocol`：两个隔离实例经 TCP 握手互发消息并收到 Ack，双方 SQLite 落库；
- `messages_localsend::localsend_two_instances_roundtrip_file_bytes`：两实例本机互传 65536 字节文件，接收落盘逐字节一致，`done/success` 且 `sent_bytes=total_bytes=65536`；
- `messages_localsend::interrupted_upload_cleans_partial_file`：上传中途断线删半截文件、不登记接收；
- `messages_localsend::streaming_upload_progress_and_cancel_are_real`：慢速接收端下进度多次中间值推进，取消返回已取消、`cancel` 标记且收到对端 `cancel` 请求；
- `messages_remote` 键映射、帧一次性消费、peer ID 端口补齐；`messages_view` 画面 contain letterbox 坐标映射 / 帧转换校验。

### 2. RustDesk 引擎实测（最新二进制）
本机桌面是 niri Wayland，无可用 portal 屏幕共享能力；自测/复验严格 `unset WAYLAND_DISPLAY`，仅在独立 Xephyr + 独立 HOME/XDG/数据目录 + 固定隔离端口 + `unshare -Urn` 网络命名空间下运行。
- 真实出帧：`Xephyr :221 -screen 1280x800 -ac` + `xclock`，`RUSTDESK_FORCED_DISPLAY_SERVER=x11 DISPLAY=:221`，`SUPERTOOL_LITE_RD_DIRECT_PORT=29316` 跑 `rustdesk_local_session_emits_real_frame --ignored --nocapture`（`rustdesk-frame.log`）：
  `server listening=true port=29316 ipc_ok=true ... temp_pw_len=6`；`FRAME seq=1 display=0 1280x800 bytes=4096000 first8=[0,0,0,255,...]`；`frame nonzero_bytes=1292506 colored_pixels=89502/1024000`；`1 passed`。
- 点击确认接受/拒绝：`DISPLAY=:221`, `SUPERTOOL_LITE_RD_DIRECT_PORT=29416` 跑 `rustdesk_click_accept_and_reject_flow --ignored --nocapture`（`rustdesk-click-accept-reject.log`）：
  `approve="click" click_accept_ready=true`；拒绝后 `pending conn=...` 被清除、`connected=false`；接受后 `connected=true`、`Successful: Connected, waiting for image...`；`1 passed`。
- 错误密码后新会话重试 + 仅密码模式无待确认请求：`SUPERTOOL_LITE_RD_DIRECT_PORT=29417` 跑 `rustdesk_wrong_password_then_fresh_session_succeeds --ignored --nocapture`（`rustdesk-wrong-password-retry.log`）：
  `wrong-password session rejected=true last_msg="Wrong Password: Do you want to enter again?"`；新会话正确密码 `connected=true`；`password mode approve="password" pending_count=0`；`1 passed`。

### 3. 隔离双实例 UI 实测
环境：两个独立 Xephyr（`:223`/`:224`，1440x900）、两个独立 HOME/XDG/`SUPERTOOL_LITE_DATA_DIR`、`unshare -Urn` 内建立 veth 对（10.99.0.1/10.99.0.2 /24）+ 默认路由 + 组播路由；实例 A `SUPERTOOL_LITE_RD_DIRECT_PORT=29423 SUPERTOOL_LITE_RD_APP_NAME=SuperToolLiteUiA`，实例 B `29424/SuperToolLiteUiB`；LAN 18145/18146，LocalSend 53317/53318；强制 `RUSTDESK_FORCED_DISPLAY_SERVER=x11`。所有 UI 操作只在隔离 Xephyr 内用 xdotool，不碰真实 Wayland 桌面、不控制外部设备。
验证并通过的真实交互（对应截图）：
- 设备自动发现：A/B 各自 Devices 页显示对端在线（ID 不同），详情包含地址/端口/能力，手动远程控制卡片完整可见（`r2-devices-page.png`）。
- 局域网真实聊天：B 从设备详情「打开聊天」→ 输入 `hello-r2-msg` Enter → B 气泡显示「已送达」；A 顶部「消息」tab 出现未读 badge `1`（`r2-chat-unread-badge.png`）；A 打开单聊看到消息并回复 `reply-from-a` → B 收到并显示「已送达」（`r2-chat-bidirectional-delivered.png`）。
- LocalSend 文本互传：A 选择附近设备 `anonymous` → 文本 `ls-text-r2-hello` → 进度 `16 B / 16 B (100%) 已完成`（`r2-localsend-text-sent-progress.png`）；B 接收页显示「已接收 1 个 · 文本消息 16 B 来自 10.99.0.1」（`r2-localsend-receive-text.png`），数据落 `/tmp/msg-r2-uib-data/localsend_received`。
- 被控端策略 UI：B Settings 单选切到「仅点击确认」→ 信息栏与状态行更新；可保存/清除永久密码；A Devices 手动输入 `127.0.0.1:29424` 发起远控 → B 出现「有设备请求控制这台电脑（1）」并显示接受/拒绝按钮（`r2-pending-accept-reject.png`）→ 拒绝后 B 计数回 0、显示「已拒绝入站连接」、A 显示 `Closed manually by the peer`（`r2-host-rejected.png`）→ 再次发起并接受 → B 显示「已接受入站连接」、待确认 0（`r2-host-accepted.png`），A 变为绿色「已连接」并渲染 B 的 Xephyr 桌面真实画面（`r2-remote-frame-from-isolated-xephyr.png`）。
- 密码模式与错误重试：B 切「仅密码」并保存永久密码 `retry-ok-1234`（`r2-host-password-mode-perm-set.png`）；A 发起远控（空密码）弹密码框，输入错误密码后显示 `上次鉴权失败：Wrong Password: Do you want to enter again?`（`r2-remote-wrong-password-retry.png`），在同一弹窗重输正确密码点「登录并重连」→ 重建会话连接成功并出帧。

### 4. 截图/日志索引（`desktop-gpui/qa-notes/MSG-messages/`）
`chat-view.png`（新导航+聊天已送达）、`r2-devices-page.png`、`r2-chat-sent-delivered.png`、`r2-chat-unread-badge.png`、`r2-chat-bidirectional-delivered.png`、`r2-localsend-text-sent-progress.png`、`r2-localsend-receive-text.png`、`r2-host-click-mode.png`、`r2-host-password-mode-perm-set.png`、`r2-pending-accept-reject.png`、`r2-host-rejected.png`、`r2-host-accepted.png`、`r2-remote-frame-from-isolated-xephyr.png`、`r2-remote-wrong-password-retry.png`、`full-tests.log`、`messages-tests.log`、`rustdesk-frame.log`、`rustdesk-click-accept-reject.log`、`rustdesk-wrong-password-retry.log`。

## 已知边界 / 未验项（如实）
- RustDesk 2FA 与多显示器切换 UI 已实现并过编译/键映射单测，未做真实 2FA 服务端与多屏硬件验证；跨机键鼠注入按安全约束未对他人机器执行（此前轮次已在隔离环境中验证真实画面及基础输入注入；本轮未改键盘/鼠标发送代码）。
- LocalSend 与真实手机客户端互通未在隔离环境外执行（安全约束）；本轮用两个本地实例 + 字节级 roundtrip/取消残留单测验证协议与字节一致性；剪贴板/PIN/文件夹 UI 入口在本轮未逐个点击（已有单测/接口实现，交互留在后续验收覆盖面）。
- 本机 niri Wayland portal 无屏幕共享能力，默认 Wayland 抓屏不出帧；需 `RUSTDESK_FORCED_DISPLAY_SERVER=x11` 或可用 portal。强制 X11 在 Xwayland 下只抓 Xwayland 窗口（背景黑），原生 Wayland 窗口需 portal。
- `third_party/rustdesk/src/tauri_embed.rs` 仅新增进程级可覆盖直连端口（`set_direct_port`/`direct_port`，默认仍 29116）；`third_party/rustdesk/libs/scrap/build.rs` 增加离线构建环境兜底探测（未改协议/抓屏逻辑）。本轮未再修改第三方引擎文件。
- worktree 中存在与本功能无关的既有未提交改动（来自共享基线/主工作区拷贝），本轮未触碰且未清理；本功能交付物按上列文件核对。
