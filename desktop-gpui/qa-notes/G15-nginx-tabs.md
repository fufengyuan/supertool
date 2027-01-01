# G15 — Nginx 原版 12 子 tab 迁移（Lite 隔离实机证据）

## 改动范围
- `desktop-gpui/src/nginx_view.rs`
  - 补齐原版 12 个 Nginx 页内子 tab 与对应页面：Server、Upstream、HTTP、Stream、Cert、模板、基本设置、额外参数、黑白名单、密码文件、静态站点、日志。
  - 通用表单弹窗系统（`Text` / `Textarea` / `Select` 下拉 / `Checkbox` + 条件字段 `visible_if`），全部走标准 Input / Select / Dropdown、居中 Modal、底部右对齐按钮；保存/编辑/删除真实调用 `CoreService` 的 Nginx CRUD 方法落库。
  - 子表弹窗：Upstream 节点管理、Server Location 管理。
  - 静态站点：表单落库；行内「选择目录」打开**应用内隔离目录选择器**，只能浏览/新建 `core.app_dir()` 下的子目录（`path_within_root` + canonicalize 防逃逸），确认后仅在页面显示「最近选择的隔离目录」并明确**未上传服务器**，不伪造上传成功；表单里的目标 webroot 路径仍手工填写并正常落库。
  - 日志：登记日志路径落库；「查看」仅读取隔离目录内本地文件最后 200 行（`tail_lines`），弹出明确不建立 SSH / 不执行远端 tail 的边界提示；隔离日志卡片列出 `app_dir()/nginx-logs` 下文件。
  - ACME 签发/续签、Www 上传替代动作、日志下载等仅弹边界说明，不连接真实 ACME / SSH / SFTP。
  - 保留既有：预设列表、查看生成配置、等宽+行号编辑器、预检测试（core parser；无 nginx 二进制时如实提示）、重载确认弹窗与本地记录；重载确认文案明确「不执行真实 nginx -s reload 或 systemctl reload nginx」。
  - 修复 debug a11y 重复节点崩溃：表单字段 Label、表单行、日志 tail 行均加唯一 `ElementId`。
- `core/src/logic/nginx_generator.rs`
  - 新增 `append_preset_params`：在 http 块（含 decomposed 路径）输出 preset 级额外参数（`server_id/location_id/upstream_id` 均为空），`position=1` 前置、`0` 追加；`template_value` 指向模板 id 时展开模板内容。`append_http_block` 与 `append_http_block_decomposed` 两处接入。
  - 新增单测 `preset_level_extra_params_and_template_are_emitted_in_http_block`。

## 隔离环境
- worktree：`/home/fufy/workspace/supertool/.parallel-wt/G15-nginx-tabs`（分支 `lite-align/G15-nginx-tabs`）
- `CARGO_TARGET_DIR=/home/fufy/workspace/supertool/.parallel-wt/G15-nginx-tabs/target`，`CARGO_BUILD_JOBS=1`
- 数据：`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-G15-nginx-tabs/data`（DB：`/tmp/lite-G15-nginx-tabs/data/supertool.db`）
- HOME/XDG：`/tmp/lite-G15-nginx-tabs/{home,xdg-config,xdg-data,xdg-cache}`
- 显示：Xephyr `:1030`（1440×900），`XDG_SESSION_TYPE=x11`，浅色主题 `aurora`（`{"theme":"aurora","light_theme":true}`）
- demo 入口：`SUPERTOOL_LITE_ALIGN2_DEMO=w5-nginx`
- 未触碰生产库 / 其他槽位进程 / 端口；测试结束已停止本槽位 app 与 Xephyr `:1030`。

## 构建与测试
- `CARGO_TARGET_DIR=... CARGO_BUILD_JOBS=1 cargo build -p desktop-gpui --offline`：成功（`target/debug/desktop-gpui` 生成于源码修改之后）。
- `cargo test -p desktop-gpui --offline`：**233 passed, 0 failed, 3 ignored**（含新增：12 tab 顺序、隔离路径防逃逸、tail 行、策略/代理本地化、摘要截断）。
- `cargo test -p supertool-core --offline --lib nginx`：**121 passed, 0 failed**（含 generator 新单测与 stream/upstream/parser 回归）。
- 说明：全量 `cargo test -p supertool-core --offline --lib` 结果为 584 passed / 3 failed；失败项为与本次无关的既有环境类测试：`logic::cicd_deploy::java_home_validation_tests::apple_stub_dir_is_rejected`、`logic::git::git_basic::branches_for_path_tests::symbolic_ref_lines_are_filtered`、`logic::wireguard_tunnel::tests::af_header_strip_and_prepend`。Nginx 域测试全部通过。

## 实机验证证据（截图位于 `/tmp/lite-G15-nginx-tabs/shots/`）
1. **12 子 tab 加载**：`tabs-montage.png` 逐一点击 12 个 tab 均正常渲染、激活态高亮；空态与工具栏正常；浅色 aurora 下无硬编码深色块（仅标准半透明 Modal 遮罩）。
2. **Server CRUD**：`04-server-form.png`（居中弹窗、标准输入、底部右对齐取消/保存）、`06-server-filled.png`、`07-server-saved.png`；DB `nginx_servers` 落库：`presetId=qa-preset-1`, `listen=8080`, `serverName=qa-g15.example.test`, `descr=G15 isolated server`, `enabled=1`, `ssl=0`, `proxyType=0`。
3. **Upstream + 下拉 + 节点子表**：`08-upstream-form.png`、`09-upstream-strategy-open.png`（下拉选择 `ip_hash`，非手敲枚举）、`10-upstream-saved.png`、`11-nodes-modal.png`、`12-node-form.png`、`13-node-saved.png`；DB `nginx_upstreams`：`name=backend-qa`, `strategy=ip_hash`；`nginx_upstream_servers`：`address=10.0.0.5`, `port=9000`, `weight=1`, `maxFails=3`, `failTimeout=10s`, `enabled=1`。
4. **Static（Www）**：`15-www-form.png`、`16b-www-now.png` 新增落库 `nginx_www_dirs`：`name=qa-www`, `dir=/var/www/qa-g15`；`17-www-picker.png` / `18c-www-selected.png` 打开应用内选择器，只列出隔离 `app_dir` 下的 `www-site`，可进入/新建子目录并确认；确认仅显示本地选择提示（不修改服务器 webroot、不伪造上传）。隔离目录内存在手工种的 `www-site/index.html`。
5. **模板 + 编辑回显**：`19-template-form.png`、`20-template-saved.png`；`31-template-edit-prefill.png` 编辑弹窗正确回填名称与 Textarea 内容；修改保存后 DB 同一 id 更新为 `add_header X-QA-G15 yes; add_header X-Edit yes;`（`createdAt` 保持不变，`nginx_templates` 仍 1 行）。
6. **额外参数下拉 + 生成配置联动**：`21-param-form.png`、`22-param-dd-crop.png` 下拉选择模板 `qa-tpl`；保存后 DB `nginx_params`：`presetId=qa-preset-1`, `serverId/locationId/upstreamId=''`, `position=0`, `templateValue=2e19bdff-a886-4059-bfda-bd9d0df7487f`；`23-param-saved.png` 可见生成配置 http 块内出现上游节点行、Server 块、`add_header X-QA-G15 yes;`（以及后续编辑后的 `add_header X-Edit yes;`），关闭括号位置正确。
7. **Cert**：`24-cert-form.png` 手动模式只显示 PEM/Key 路径（条件字段隐藏 ACME 凭证）；保存落库 `nginx_certs`：`name=qa-cert`, `certType=0`, `pem=/etc/nginx/ssl/qa.pem`, `key=/etc/nginx/ssl/qa.key`；`30-template-tab.png` 等可见 Cert 行回显。
8. **日志（Log）**：`28-logs-tab.png` 显示隔离日志卡片（`app_dir/nginx-logs/qa-access.log`）及「不建立 SSH 连接、不执行远端 tail/下载」说明；`29-log-tail.png` 点击「查看」弹出本地 tail 内容（`line1 access 127.0.0.1 GET / 200` / `line2 .../api 200`），标题与提示明确仅读取 Lite 隔离目录本地文件，无崩溃。
9. **预检 + 重载确认**：`25-preflight.png`（页面底部预检输出在 `27-after-reload-scroll.png`）：`core 解析通过：1 个 server 块`；`本机无 nginx 二进制，已使用 core 自带解析校验（未测 /etc/nginx/nginx.conf）`。`26-reload-modal.png` 居中弹窗文案明确「Lite 隔离版仅记录 mock/dry-run，绝不执行真实 nginx -s reload 或 systemctl reload nginx；请通过原版 SuperTool 执行真实发布」，确认按钮为「确认（仅 mock）」，确认后仅本地状态更新，未调用任何真实重载/系统命令。
10. **重启回显持久化**：杀进程后以同一隔离数据目录重启（`32-restart-reload.png`）：默认 Server tab 从 DB 回显 `qa-g15.example.test / 8080` 行，生成配置自动重建并包含 upstream/节点、server 与模板参数内容（含编辑后的 `add_header X-Edit yes;`），证明真实落库与重进回显。

## 隔离库最终记录（抽查）
- `nginx_servers` 1、`nginx_upstreams` 1、`nginx_upstream_servers` 1、`nginx_templates` 1、`nginx_params` 1、`nginx_certs` 1、`nginx_www_dirs` 1。
- `nginx_http_params / nginx_streams / nginx_basic_settings / nginx_deny_allows / nginx_passwords / nginx_logs` 在本次抽查中为 0：这些页面已通过 tab 加载验证，表单与保存共用已实机验证的通用 FormState/validate/build_save_op/apply_save_op 路径（对应 CRUD 调用在代码中逐一接入），未逐页重复填表；QA 可按验收清单逐页复核。

## 边界与诚实说明
- 不执行真实 `nginx -s reload` / `systemctl reload nginx`；不连接真实 SSH/SFTP；不真实调用 ACME 签发；不伪造上传/下载成功。
- Www 目录选择器与日志查看均限制在 `core.app_dir()` 隔离目录内（前缀 + canonicalize 防逃逸），越界路径被拒绝并单测覆盖。
- 生成配置读写仍为本地文件/隔离目录，预检在无 nginx 二进制时如实降级为 core parser。
