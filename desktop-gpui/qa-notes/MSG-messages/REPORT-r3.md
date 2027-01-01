# MSG-messages 靶向复核报告（第 3 轮：密码弹窗取消修复）

- 结论：**维持 PASS（靶向修复通过，无阻断问题）**
- 对象：worktree `/home/fufy/workspace/supertool-messages`，分支 `lite-align/MSG-messages`（未 commit/push/合并）
- 验收人：ai-pi-5kwrwx（专职独立验收；未改业务代码、未 commit/push、未碰生产库/正式进程）
- 时间窗：限时 10 分钟靶向复核，未重跑全量清单（按研发要求）
- 证据目录：`/home/fufy/workspace/supertool-messages/.tmp/qa-r3/`（`shots/`；因 `/tmp` tmpfs 被其它 QA 证据占满 7.7G/27M，改用磁盘目录，未删任何 `/tmp/qa-*`）
- 版本核对：`target/debug/desktop-gpui` mtime **22:26:33** 新于 `messages_view.rs` **22:20:59**；`messages_remote.rs` 21:30:38 未动；测试二进制 mtime **22:21:51** 新于最新源码。

## 修复代码核对

`desktop-gpui/src/messages_view.rs`：
- `RemoteUi` 新增 `password_prompt_dismissed: bool`（行 89）。
- `pump_remote`：`if shared.take_needs_password() && !remote.password_prompt_dismissed`（892），`if auth_failure && !remote.password_prompt_dismissed`（910）；`waiting_accept` / `remote.closed && !auth_failure` / `remote.connected` 仍强制收起密码框（914-927）。
- 弹窗「取消」置 `show_password=false; password_prompt_dismissed=true`（3062-3066）。
- 工具栏「输入密码」置 `show_password=true; password_prompt_dismissed=false`（2921-2925）。
- `restart_remote_session`（登录并重连/重新连接）重置 `show_password=false; password_prompt_dismissed=false`（1007-1010）。
- 其余逻辑未见改动。

## 隔离 UI 实测（最新 debug 二进制）

环境：严格 `unset WAYLAND_DISPLAY`；独立 Xephyr `:227`（A）/`:228`（B），1600x1000；独立 HOME/XDG/数据目录 `/home/fufy/workspace/supertool-messages/.tmp/qa-r3/{a,b}`；`unshare -Urn` + veth `10.99.0.1/24`；RustDesk 双实例端口 29535/29536，app name `SuperToolQaR3A/R3B`，`RUSTDESK_FORCED_DISPLAY_SERVER=x11`。所有 xdotool 均在同一 shell `export DISPLAY=:227/:228` 下执行，未向真实桌面注入。

1. B「个人资料」AI 切**仅密码**（`b-pw-mode.png`：允许方式=仅密码、验证方式=默认（两种密码都收）、临时密码 `ug7j9m`）；A「设备」页手动远控 `127.0.0.1:29536`（无密码）→ A 弹出「需要远程密码」（`a-modal-before-cancel.png`）。
2. 点击弹窗「取消」（root 962,548）→ **等待 1.8s** 后截图 `a-modal-after-cancel-1.8s.png`：弹窗保持关闭，顶部工具栏（画质/输入密码/重新连接/断开并返回）可见且可操作，页面仅保留 `Password Required:` 状态条，不再被重复 `Password Required:` 自动弹回。**修复生效。**
3. 点击工具栏「输入密码」（root 1183,130）→ 弹窗**手动重开**（`a-modal-reopen.png`）。
4. 在弹窗输入 B 临时密码 `ug7j9m`（`a-modal-typed.png`），点「登录并重连」（root 1017,549）→ A 显示绿色「已连接」并渲染 B 的隔离 Xephyr 真实画面（画面为 B 个人资料页，含仅密码/临时密码，`a-login-frame.png`）。**登录并重连正常出帧。**

说明：按研发要求用「仅密码」模式复现；密码弹窗用**临时密码**路径（同一 Password Required/密码弹窗代码路径，仅凭据来源不同）；未另点永久密码保存，未改相关逻辑。

## 快速回归（ignored 引擎测试独立复跑）

使用最新测试二进制（22:21:51）在隔离 netns + Xephyr :227 运行：
- `rustdesk_wrong_password_then_fresh_session_succeeds` → `wrong-password session rejected=true last_msg="Wrong Password: Do you want to enter again?"`；新会话正确密码 `connected=true last_msg="Successful: Connected, waiting for image..."`；`password mode approve="password" pending_count=0`；**1 passed，0.94s**。
- `rustdesk_click_accept_and_reject_flow` → `approve="click" click_accept_ready=true`；拒绝 → `pending` 清除、`last_msg="Connection Error: Closed manually by the peer"`；接受 → `connected=true last_msg="Successful: Connected, waiting for image..."`；**1 passed，2.08s**。
- 最新二进制/测试二进制均包含上轮 PASS 全部改动（源码 mtime 早于二进制；本轮 UI 画面亦见新主导航/个人资料/允许方式控件正常）。

## 未做/边界

- 未重跑全量 229 项（限时 10 分钟靶向复核；研发已按 `TMPDIR=worktree/.tmp` 跑通 227 + 2 项硬编码 `/tmp` 单独跑通，合计 229/0/6）。
- 未重跑双实例 UI 点击接受/拒绝（按研发允许直接用 ignored 测试回归，已通过）；未重跑 LocalSend/局域网 UI（本轮只改 messages_view 的密码弹窗标记，其它逻辑与上轮 PASS 版本一致）。
- `/tmp` 无空间，证据存于 worktree `.tmp/qa-r3/`，未清理（便于复核）；测试进程已全部结束。
