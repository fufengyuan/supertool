# G16-docs-final 差距文档与验收证据收口（含外部边界标注）

日期：2027-01-01
工作区：`/home/fufy/workspace/supertool/.parallel-wt/G16-docs-final`（分支 `lite-align/G16-docs-final`，HEAD `a8619535`，未 commit/push）
约束：仅改共享文档与新增本证据文件；**未改任何业务代码**、未改 `Cargo.toml`/`Cargo.lock`/`bridge.rs`/共享 state/`shell.rs`/`main.rs`；未打包/安装 deb、未改 `Cargo.toml` version。

## 1. 本轮改动文件（仅文档）

> 说明：本 worktree 的 `git status` 中其它源码修改为并行 G01–G15 槽位已在基线中的改动（守卫创建 worktree 时的合并状态），G16 未触碰任何业务源码/共享 state/`shell.rs`/`main.rs`/`Cargo.*`；G16 本轮仅编辑下表 4 个共享文档并新增本证据文件。

| 文件 | 改动摘要 |
|---|---|
| `desktop-gpui/REMAINING-GAPS-SWEEP.md` | 标题/基线/安全指纹更新为 G01–G15 收口口径；P1 逐项标注 G 落地完成与验收报告路径（任务 G12、日志 G07、告警 G03、AI 技能 G13、数据库 G14、项目 G10、Git G09；备份后台守护仍保留未实现），修正陈旧描述（告警不再写 `last_status/last_check_at`、日志离线查看/虚拟滚动/grep 已实现、项目任意色/双栏 diff 已实现等）；P2 增加 G16 历史外观近似说明；P3 外部硬边界逐项明确当前本地安全实现/诚实提示；§0 路由计数更新为 9 原生完整 / 13 原生部分 / 3 承接；§4 增加 G16 回归结果；新增 §7 G01–G15 落地与独立验收索引（含 G06 报告缺失如实标注、外部边界汇总）。 |
| `desktop-gpui/FULL-CLICK-AUDIT.md` | 头部基线更新（dev debug、未打包/未 commit）；§2 路由总表 15 行更新对应 G 状态与边界；§3.2/3.3/3.5/3.6/3.8/3.9/3.10/3.11/3.13/3.14/3.16/3.17/3.19/3.20 更新本轮补测项、Nginx 12 子 tab 迁移、边界说明；§4 追加 G11 真值补测与边界；§5 #13 WwwPage 更新为 G15 隔离目录选择器；§6 下拉覆盖页更新；§7 弹窗清单补 Nginx 12 子 tab 表单/离线查看/AI 技能/DB 同步备份等；§8 外部边界更新（Nginx 12 子 tab 与 mock 重载、告警本地校验、SMTP、VPN、磁盘、备份守护、Git 远端等）；§9 验收清单更新 Nginx 与 G 补测重点；§10 追加 §10.1 G01–G15 独立验收记录表（每项报告路径/verdict/备注，G06 缺失报告不编造 verdict）。 |
| `desktop-gpui/LAYOUT-GAP-MATRIX.md` | 最小更新过期行：§2.4 DB 工具条（G14 跨页能力已实现）；§2.8 Git（G09 右键/Graph/Console/高级弹窗/路径校验/双栏 diff 已补齐，首次引导/远端网络仍保留）、日志（G07 离线查看/虚拟滚动/grep 已实现，全屏仍隐侧栏）、审计（G06）；§3 Nginx 行（G15 12 子 tab）；§17 日志剩余项按 G07 更新；§18 任务按 G12 更新；§19 数据库按 G14 更新；§21 设置 AI 技能按 G13 更新；§23 项目按 G10 更新；§24 审计/告警更新（G06 日期闭区间、G03 本地校验不改状态/移除 mock 通知开关）。 |
| `desktop-gpui/MIGRATION-MATRIX.md` | 仅更新 `/nginx` 行：G15 已补齐原版 12 子 tab、空库有 `nginx-empty-add-preset` 入口、重载仅 mock/dry-run、ACME/SSH/SFTP 边界与隔离目录限制、验收报告路径。 |

## 2. 独立验收证据核对（G01–G15）

查看 `/tmp/qa-G*/REPORT.md` 与守卫 QA 日志（`/home/fufy/.mirasim/assistants/overnight-lite-align-20261229/logs/qa-G*.log`）：

- 报告中含明确 `QA_VERDICT: PASS`：G01（192 passed）、G02（196 passed）、G04（197 passed）、G07（desktop 201 / core log_presets 33）、G08（206 passed）、G09（207 passed）、G11（218 passed）、G13（219 passed）、G14（desktop 227 / core DB 22）、G03 第 2 轮为 PASS、G12 第 1 轮 PASS（第 2 轮增量复验）。
- 报告结论明确无阻断项、QA 日志含 `QA_VERDICT: PASS`：G03 第 3 轮（`qa-G03-alert-r3-a7.log`）、G05（`qa-G05-weekly-r1-a3.log`）、G10（`qa-G10-project-r1-a3.log`）、G12 第 2 轮（`qa-G12-todo-r2-a7.log`）、G15（`qa-G15-nginx-tabs-r1-a5.log`）。
- **G06 操作审计：独立验收报告缺失**——`/tmp/qa-G06-audit/` 目录不存在、`/tmp/qa-G06-audit/REPORT.md` 不存在；守卫日志 `qa-G06-audit-r1-a2.log`（1880 B）的 `text` 实际为 G04-notes 验收回执（会话 `pi:aaaa…` 串号），未找到 G06 的独立 verdict 或报告。G06 仅有研发自测证据 `desktop-gpui/qa-notes/G06-audit.md`（`cargo test -p desktop-gpui --offline` 198 passed；日期区间筛选/底部状态栏裁切/浅色对比/脱敏 CSV 导出实机）。**文档中如实写为「未取得独立 verdict，待守卫补派/补录验收」，未编造 PASS。**

## 3. G16 收口自测（隔离环境）

- 工具链环境变量：`CARGO_TARGET_DIR=/home/fufy/workspace/supertool/.parallel-wt/G16-docs-final/target`、`CARGO_BUILD_JOBS=1`（未覆盖）。
- `cargo test -p desktop-gpui --offline`（默认 CST）：**237 passed; 0 failed; 3 ignored**（`EXIT=0`，5.13s；日志 `/tmp/lite-G16-docs-final/cargo-test.log`）。
- `cargo build -p desktop-gpui --offline`：成功（`Finished dev profile`，日志 `/tmp/lite-G16-docs-final/cargo-build.log`）；debug 二进制 `/home/fufy/workspace/supertool/.parallel-wt/G16-docs-final/target/debug/desktop-gpui`：size `1552635240`、mtime `2027-01-01 21:20:03.494612442 +0800`、sha256 `76ef149b869c5af230d465d65cc853595a0b762304301d0f4d12e11402feec59`。
- 文档改动不涉及构建，测试/构建均针对当前 worktree 全部已合并 G 代码通过。

### 3.1 隔离浅色实机启动冒烟（正常入口，无 demo 钩子）

- 隔离环境：`/tmp/lite-G16-docs-final/{home,xdg-config,xdg-data,xdg-cache,data}`；`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-G16-docs-final/data`；`data/lite_settings.json` 设置 `{"theme":"aurora","light_theme":true,"language":"zh-CN"}`；独立 Xephyr `:1031`（1440×900，自测结束已终止释放）；`env -u WAYLAND_DISPLAY DISPLAY=:1031 XDG_SESSION_TYPE=x11 WINIT_UNIX_BACKEND=x11 NO_AT_BRIDGE=1 LIBGL_ALWAYS_SOFTWARE=1`。未触碰生产库/正式版/其他槽位进程/端口。
- 结果：新进程正常启动，日志 `CoreService 就绪，隔离数据目录: /tmp/lite-G16-docs-final/data`，无 panic；`xwininfo` 显示窗口 `SuperTool Lite (GPUI)` `1280x820+82+60`；截图 `/tmp/lite-G16-docs-final/shots/g16-smoke-dashboard.png`（1440×900，116647 B）实见浅色 aurora 综合看板（侧栏/4 KPI/快速操作/最近待办与部署/万年历”，白底深字，无硬编码深色块、无白底白字）。进程与 Xephyr 已清理（`ps` 无残留）。
- 说明：首次启动未设 `LIBGL_ALWAYS_SOFTWARE=1` 时截图仅 296 B（Xvfb/Xephyr 渲染空白），补设后正常渲染；属隔离显示环境参数，不是应用缺陷。

## 4. 安全指纹复核（收口时）

- 生产库 `~/.supertool/supertool.db`：size `684032` 字节、mtime `2026-12-27 23:59:17.877459742 +0800`（未变）。
- 正式版：`dpkg -l super-tool` = `ii super-tool 7.111.11 amd64`（未动，未安装/卸载/重打包）。
- `Cargo.toml` workspace `version = "7.111.11"`、`desktop-gpui/Cargo.toml` `version = "7.111.11"`（未改；本轮无版本号变更）。
- Git：HEAD 仍 `a8619535`；未 commit、未 push、未 merge 到 main、未改写历史；未打包/安装 deb。
- 未触碰用户当前打开的 Lite 进程、未动生产库；自测仅使用隔离目录/Xephyr `:1031`。

## 5. 外部硬边界标注确认（文档中已明确保留，不伪造成功）

- 真实 SMTP 邮件外发 / 真实告警探测：G03 本地配置/字段校验，不改 `last_status/last_check_at`、不探测、测试连接不连 SMTP/不发邮件，真实能力由原版承接。
- 真实 Nginx reload / ACME / SSH/SFTP 上传下载：G15 重载仅 mock/dry-run，ACME/上传下载仅边界提示，Www 目录与日志仅限隔离目录；12 子 tab 表单真实落库。
- 局域网 WebRTC 音视频/远控：`/messages` 承接页，不做假聊天窗口。
- 多用户登录/TOTP/设备配对：单机隔离免登录，远程/TOTP 如实展示后端不可达/需原版。
- WireGuard 真实隧道：仅隔离配置/空态与边界，缺 `lite_vpn_configs` 迁移，真实隧道由原版承接。
- Git 远端 push/pull：G09 未做真实网络验证，失败如实报错、不伪造成功。
- 磁盘清理生产/系统路径：G08 真实删除仅隔离 `/tmp` 自建目录实测，非 `/tmp` 白名单仅持久化与二次确认。
- 图片 `/image` 独立路由由原版承接；DevTools 内图像工具真实实现；二维码图片解析/Bcrypt/`wss://` 明确边界不做假按钮。
- 备份后台定时守护/14 份轮转：Lite 仅保存 `auto_backup_*` 设置与最近状态，不启动后台任务；导出/导入/恢复仅作用 Lite 隔离数据目录，不碰 `~/.supertool/supertool.db`。

## 6. 交付自测结论

- 文档与当前代码/报告一致（陈旧描述已按 G01–G15 实际改动修正；G06 报告缺失如实写明，未伪造完成/PASS）；未改业务代码，`cargo test -p desktop-gpui --offline` 237 passed / 0 failed / 3 ignored 全绿；debug 构建成功并在隔离浅色环境启动正常；安全指纹未变。
