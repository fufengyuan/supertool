# Nginx 功能对齐核查报告（vs nginxWebUI）

> 核查对象：`/Users/fufengyuan/WebstormProjects/nginxWebUI`（Java + Solon，参考端）
> 被核查方：supertool（Rust + Tauri + Vue3）
> 核查日期：2026-10-12
> 方法：5 个领域并行核查，每个结论均带 `file:line` 或实际执行的 grep 证据；5 份报告交叉验证

## 一句话结论

**部分对齐，不是完整复刻。** 配置管理内核（数据模型 / 指令生成 / CRUD）对齐度约 85–90%，
但**控制闭环与运维面**存在结构性差异。另有 4 项 P0「已实现但行为错误」缺陷，风险高于未实现的功能。

## 架构级分歧（决定所有差异的性质）

| | nginxWebUI | supertool |
|---|---|---|
| 定位 | **本机 nginx 管理器** | **远程 SSH 配置下发器** |
| 控制方式 | `nginxExe -c/-p` 直接控制本机进程 | SSH 远程写入 + `nginx -t` + reload |
| 启停/重载 | 有（`ConfController.java:320,358-390`） | **无**（本地进程调用 0 处） |
| 二进制路径/命令 | 可配置（`BasicController`） | **硬编码** |
| SSH 调用 | 0 处（`find src -iname "*ssh*"` 为空） | `core/src/logic/nginx.rs` 35 处 |

结论：两者不是同一类工具，因此多数差异属"设计取向不同"，而非单纯"漏做"。

## 分领域评级

| 领域 | 对齐度 | 要点 |
|---|---|---|
| A. 数据模型 | ~90% | 12/17 实体一一对应；**Cert 缺 24 字段**（全套 ACME + 6 家 DNS 凭据） |
| B. 配置生成 | ~88% | 主要指令均支持；**default 值被静默吞掉**导致部分配置无法复现 |
| C. 解析能力 | 反超 | nginxWebUI **无** conf 反向解析，supertool 有完整递归下降解析器（2098 行） |
| D. 功能面 | 4 FULL / 11 PARTIAL / 4 MISSING | 详见下表 |
| E. 前端 UI | ~65% | 10 个 tab 覆盖核心 CRUD；整屏缺 6 项 |

## P0 缺陷（已实现但行为不正确 / 不可配置）

> **修复状态：4 项全部已修复**（2026-10-12，`core/src/logic/nginx.rs`，+177/-34）
> 验证：`cargo check --workspace` 零错误；`nginx_integration` 16 项 + `nginx_md5_verify` 1 项全通过。

| # | 问题 | 证据 | 后果 | 状态 |
|---|---|---|---|---|
| 1 | 部署前不清空 conf.d | 参考端 `ConfService.java:1004-1005` 整目录删除；supertool 仅 `mkdir -p`（`core/src/logic/nginx.rs:314-320`） | 已删除的 server/upstream 作为陈旧文件**永久残留** | ✅ 已修：整目录删除重建 |
| 2 | `nginx -t` 失败时子文件不回滚 | `core/src/logic/nginx.rs:364-372` 只还原主配置 | conf.d 内坏文件留在原地，nginx 无法正常 reload | ✅ 已修：主配置 + conf.d 一并还原 |
| 3 | nginx 路径/命令硬编码 | `reloadCmd\|testCmd\|nginxExe` 全项目 **0 命中**；重载固定 `systemctl reload nginx \|\| nginx -s reload`（`nginx.rs:242,383,412`） | Docker / 自定义 prefix / Windows **直接失效** | ✅ 已修：basic_settings 保留键 |
| 4 | upstream default 值被吞 | `core/src/logic/nginx_generator.rs:601` 抑制 `max_fails=3` 等 | 此类配置**无法复现** | ✅ 已修：`*_explicit` 标记 |

### P0-4 修复实证（重要）

该缺陷**曾被长期掩盖**：13 项既有集成测试只校验「生成结果可解析回同结构」，
不校验「生成文本是否忠实于输入」，而抑制阈值 `!= 3` 恰好命中测试数据里的值。

实测证据（`testdata/nginx.conf:43` → `testdata/nginx_generated.conf:28`）：

```
输入：server 10.0.0.1:8080 weight=5 max_fails=3 fail_timeout=30s;
输出：server 10.0.0.1:8080 weight=5 fail_timeout=30s ;     ← max_fails=3 静默消失
```

修复方式：新增 4 个 `*_explicit` 列（`weightExplicit`/`maxFailsExplicit`/
`failTimeoutExplicit`/`maxConnsExplicit`），区分「用户未填写」与「用户显式填了默认值」。
输出条件改为 `explicit || 值 != 默认值`。旧库该列为 NULL → false，**退回旧行为**，向后兼容。

新增 3 项回归测试，并已验证其有效性——临时还原旧逻辑时其中 2 项会失败：

| 测试 | 断言 |
|---|---|
| `test_p04_explicit_default_max_fails_is_emitted` | 显式 `max_fails=3` 必须输出 |
| `test_p04_non_explicit_default_max_fails_is_suppressed` | 未显式且等于默认值时不输出（保持简洁） |
| `test_p04_round_trip_preserves_explicit_default` | 解析 → 生成 往返不丢失 |

### 修复实现说明

**P0-1 conf.d 清空（含安全网）**
按用户决策采用与参考端一致的**整目录清空重建**。由于这是破坏性操作（会连带删除非本工具生成的文件，
且 supertool 是向远程服务器写入、目标机 conf.d 可能含用户手工配置），增加安全网：
清空前先 `cp -a conf.d conf.d.bak.<ts>`，回滚时可整体还原。

```sh
if [ -d 'conf.d' ]; then cp -a 'conf.d' 'conf.d.bak.<ts>' || exit 1; rm -rf 'conf.d' || exit 1; fi; mkdir -p 'conf.d'
```

**P0-2 回滚覆盖子文件**
`nginx -t` 失败、以及子文件写入失败两条路径，均改为「还原主配置 + 用备份目录覆盖 conf.d」：

```sh
cp '<backup>' '<config>' ; if [ -d '<conf.d.bak>' ]; then rm -rf '<conf.d>'; cp -a '<conf.d.bak>' '<conf.d>'; fi
```

**P0-3 nginx 命令配置化**
新增 `NginxCmdConfig`，从 `nginx_basic_settings` 读取保留键（名称大小写/分隔符不敏感）：

| 保留键 | 作用 | 默认值（未配置时） |
|---|---|---|
| `nginx_exe`（或 `nginx_binary`/`nginx_bin`） | nginx 二进制路径 | `nginx` |
| `nginx_reload_cmd`（或 `reload_cmd`） | reload 命令 | `systemctl reload nginx 2>&1 \|\| nginx -s reload 2>&1` |

部署链路只持有 `config_path` 而无 `preset_id`，故通过 `preset_id_by_config_path()` 按路径反查 preset
再取配置；查不到 preset 时回退默认值，保证向后兼容。已接入 4 处调用点：
`test_nginx_config`、`test_nginx_config_content`、`deploy_nginx_config`、
`deploy_nginx_config_decomposed`、`rollback_nginx_config`。

## B 领域配置保真修复（第二批）

### B-1 IPv6 upstream 节点未加方括号 → 生成非法 nginx 配置 ✅ 已修

**这不是保真问题，是生成非法配置**：`split_addr_port` 会剥掉 `[]`，生成器再拼 `${address}:${port}`，
产出 `server 2001:db8::1:8080`——在 nginx 中是歧义 IP 字面量，`nginx -t` 必失败，
**部署链路会因此回滚**。

```
输入：server [2001:db8::1]:8080 weight=5;
输出：server 2001:db8::1:8080 weight=5 ;     ← nginx 非法
```

修复：新增 `format_upstream_node()`，含 ≥2 个冒号即判定为 IPv6 并包裹 `[]`
（已是 `[..]` 形态则不重复包裹）。参考端同样处理（`ConfService.java:887-889`）。

### B-2 upstream 策略硬编码白名单 → 非白名单策略被丢弃 ✅ 已修

生成器与解析器都只认 5 个硬编码值，其他策略被静默丢弃：
`least_time header`、`hash $request_uri consistent`、`random two least_conn` 等。
参考端把 tactics 作为自由字符串原样输出（`ConfService.java:139-143`）。

修复：生成端改为「非空即原样输出（去尾分号）」；解析端完整保留带参数的策略文本，
并新增 `hash` 指令识别。

### B-3 输出 `include mime.types;` 但不提供该文件 ✅ 已修

生成器无条件输出 `include mime.types;`（`nginx_generator.rs:239,431`），
但部署链路从不铺设该文件。参考端会解压 `conf.zip` 把 8 个基础设施文件
铺到 nginx 目录（`ConfService.java:1019-1021`）。

**排查中发现更深一层问题**：`include mime.types;` 这类相对路径，
nginx 是按 **prefix** 解析的（编译时 `--prefix`，默认 `/usr/local/nginx`），
**不是按 `-c` 所在目录**。而 supertool 跑的是裸 `nginx -t -c <path>`，未传 `-p`；
参考端则始终带 `-p nginxDir`（`ConfController.java:186,244,337`）规避。
因此自编译安装 / Docker / 自定义 prefix 场景下，相对 include 会指向错误位置。

**修复（两部分）**：
1. 新增 `core/src/logic/nginx_aux.rs`：用 `include_str!` **内嵌** 8 个辅助文件
   （mime.types / fastcgi_params / scgi_params / uwsgi_params / fastcgi.conf / koi-* / win-utf，
   共 36KB）。内嵌而非随包分发，保持 CLI 独立可执行。
   部署时以 **「不存在才写」** 铺设（`[ -f X ] || ...`），避免覆盖用户/发行版自定义内容
   （很多发行版的 mime.types 含本地扩充条目）。单个文件失败不中断部署。
2. `NginxCmdConfig` 新增 `prefix` 字段（保留键 `nginx_prefix` / `nginx_dir`），
   配置后 `nginx -t` 自动带 `-p '<prefix>'`。

**验证**：8 个文件的 shell 命令已实测——已存在时跳过（用户内容保留）、
缺失时正确写入（字节数与源文件一致）。

### B-4 测试基建掩盖真实能力：`insert_parsed_to_db` 丢弃 server 的 paramJson ✅ 已修

**这是测试盲区，不是生产缺陷**——但它曾让我误判生成器丢指令，值得单独记录。

`core/tests/nginx_integration.rs` 的 `insert_parsed_to_db` 把 server 的 `paramJson`
**硬编码为 `""`**，而生产 import 路径（`core/src/logic/nginx.rs:1381`）会存入 `extra_params`。
后果：`ssl_ciphers`、`client_max_body_size`、`if` 块等「server 级未识别指令」
在往返测试中被静默丢弃，测试却全绿——**掩盖了生成器其实完全支持这类指令的事实**。

排查过程（避免误判为代码 bug）：
1. 先做 10 组 testdata 指令级 diff 扫描 → 报告大量"丢失"，但噪声极大
   （`proxy_set_header` 重排、`root`→`alias` 归一化都是合法重写），**不足以作为证据**
2. 缩小到确定性线索：`ssl_ciphers` 在输入有、生成无
3. 隔离验证：单独跑「解析 → 落库 → 生成」，`ssl_ciphers` **完整保留** → 排除代码 bug
4. 对比测试 helper 与生产 import 路径 → 定位到硬编码 `""`

修复后，8 个 `_generated.conf` 共找回 21 行此前不可见的指令
（`ssl_ciphers`、`return 301` 等）。

**教训**：批量文本 diff 只能用来**生成假设**，不能当作结论；
每条差异都必须走隔离验证，否则会把合法重写误报为丢失，也会漏掉真正的缺陷。

### 新增回归测试（均已验证有效性）

| 测试 | 覆盖 | 有效性验证 |
|---|---|---|
| `test_ipv6_upstream_node_is_bracketed` | IPv6 方括号 + 反向断言不出现未包裹形态 | 还原修复后立即失败 ✓ |
| `test_upstream_strategy_free_text_is_preserved` | 4 种策略文本原样保留（含带参数形态） | — |
| `test_server_extra_params_survive_round_trip` | server 级指令经 paramJson 往返不丢 | 还原 harness 缺陷后立即失败 ✓ |
| `test_p04_*`（3 项） | upstream 显式默认值不被吞 | 还原修复后 2 项失败 ✓ |

## 字段级缺口（参考端有、supertool 无）

### ⚠️ 2026-10-12 复核：原报告 7 项中，5 项不是真实缺口

原数据模型报告按「字段是否存在」机械比对，未评估字段是否真的做事。逐项实证后：

| 原报告项 | 复核结论 | 证据 |
|---|---|---|
| Param.templateId | **非缺口** | 能力已具备：存于 param_json（`nginx_generator.rs:585,861,1175` 解析），UI 在 `ServerPage.vue:474,512` |
| Param.templateName | **非缺口** | 前端 `getTemplateName(templateId)` 派生 |
| Http.unit | **非缺口** | 参考端 `HttpService.java:53` 在保存时把 unit 拼到 value 尾部；supertool 直接存完整值（`65s`/`100m`），结果等价 |
| Template.def | **非缺口（参考端死字段）** | 全项目除自身 getter/setter 外零引用 |
| Password.pathStr | **非缺口（参考端死字段）** | 全项目除自身 getter/setter 外零引用 |

**教训**：字段级比对只能找「结构差异」，不能判断「功能差异」；
死字段 / 派生字段 / 存储形态差异都会被误报为缺口。

### 真实缺口及处置

| 项 | 结论 | 处置 |
|---|---|---|
| UpstreamServer.status（3 值互斥） | supertool 用 2 个独立布尔，UI 可勾出语义矛盾的 `backup+down`；参考端是 none/backup/down 互斥 select | ✅ 已修：前端改为互斥 select，批量粘贴时 backup 优先（`UpstreamPage.vue` + 4 项单测） |
| UpstreamServer.monitorStatus | 运行时健康状态，参考端每 30s telnet 探测回写 | ✅ 已修：新增列 + `check_nginx_upstream_health()`（复用既有 `check_tcp_port`，回写 -1/0/1） |
| Upstream.monitor（告警开关） | 参考端探测失败后按此开关发邮件 | ⬜ 探测能力已就绪，邮件告警待接（supertool 已有 alert 邮件基建，`get/save_email_config`） |

**重要修正**：`monitor` 不是「从零实现」。参考端实质是 `TelnetUtils.isRunning` 探测 + 邮件，
supertool 的 `alert.rs`（628 行）已有同类原语 `check_tcp_port`、`alert_services` 表、
邮件配置与历史——只需把既有能力接到 nginx upstream 上。

### Cert 24 字段（ACME）——唯一的大块缺口

原报告仍然成立：`encryption/makeTime/endTime/autoRenew/dnsType` + 6 家 DNS 服务商凭据
（ali/tencent/cf/gd/hw/aws/dp/ipv64）。supertool 证书仍是惰性 pem/key 文本，
无 ACME 签发、续签、到期检查 schema。属独立功能新增，未在本轮处理。

| 实体 | 缺失字段 |
|---|---|
| **Cert** | **24 个**：`encryption/makeTime/endTime/autoRenew/dnsType/dpId/dpKey/tencentSecretId/tencentSecretKey/aliKey/aliSecret/cfEmail/cfKey/cfToken/cfAccountId/cfZoneId/gdKey/gdSecret/hwUsername/hwPassword/hwDomainName/awsAccessKeyId/awsSecretAccessKey` |
| UpstreamServer | `status`（3 值 `none/down/backup` 塌缩为 2 布尔，**丢失 none 态**）、`monitorStatus`；`failTimeout` Integer→String |
| Upstream | `monitor` |
| Http | `unit` |
| Template | `def` |
| Param | `templateId`、`templateName` |
| Password | `pathStr`（派生字段） |
| Stream | `name`/`value`（扁平 KV 被替换为完整 proxy 对象，结构不同） |

无对应实体：`Remote`(15 字段，多节点联邦)、`Www`、`Log`、`Group`、`OperateLog`。
supertool 反超：`NginxPreset` + `NginxConfigVersion`（预设隔离 + checksum 版本管理）。

## 功能面矩阵（D 领域）

**FULL（4）**：Stream、DenyAllow、Param/BasicApi、Bak 备份+Export
> 注：备份是对齐的——`core/src/logic/backup.rs:115,310` 覆盖全部 14 张 nginx 表，Tauri 侧有 `auto_backup.rs`。形态不同（整库 JSON vs 单文件 compare/replace），**不是缺失**。

**MISSING（4）**：
- 多节点/集群管理（`RemoteController` 全域，grep 0 命中）— 最大架构空洞
- ACME / Let's Encrypt 签发 + 续签（`acme|certbot|autoRenew` grep 0 命中）
- www 静态站 / webroot 上传解压管理
- SSO / OAuth 登录

**PARTIAL（11）**：Cert（仅 CRUD）、Template（无结构化子参数）、Upstream（无健康监控）、
Log（未绑定 nginx 日志）、Monitor（走 SSH shell 拼接，无 sysinfo）、Basic（通用 KV，无二进制路径配置）、
RBAC（仅扁平 role，无 AdminGroup/Credit 资源级 ACL）、Token API（用 CLI/MCP 替代 HTTP）、
NginxUtils（有 test/reload，无 start/stop/版本/路径探测）、About/Update（仅检查无自动升级）、
Stream/DenyAllow/Param 见 FULL。

## 易误判项澄清

- **配置文件反向解析**：nginxWebUI **没有**这功能（只做文本 diff），supertool 的解析器是**净增能力**。
- **备份/恢复**：对齐，非缺失（见上）。
- **端口复用 reusePort**：参考端全树 **0 命中**，本身不存在，无需对齐。
- **专业版功能**：README 对照表中「节点及分组统一管理 / 节点配置文件统一同步 / 节点信息数据采集 /
  节点状态统计 / 缓存配置 / nginx 日志采集·查看·统计 / 流量统计」标注**开源版 ×**，
  参考开源版本身也不含，**不应计入复刻缺口**。

## 净增能力（复刻之外）

1. 配置差异对比 + **发布审批门禁**（开启后 CLI/AI 无法部署，须走 GUI）
2. 完整 nginx.conf 反向解析器
3. checksum 版本历史与回滚
4. 整库备份/恢复

## 建议行动

**目标 = 日常 90% 配置管理** → 当前基本达标，只需修 P0 四项（1/2/3/4）。

**目标 = 替代 nginxWebUI 的生产运维面板** → 除 P0 外补：
多节点集群管理 → ACME 自动签发续签（需先补 24 字段 schema）→ 节点健康监控 →
www 静态站 / SSO / 配置化 nginx 二进制路径。

**优先级核心判断**：P0 四项属"已实现但行为不正确"，风险高于任何未实现功能，应先行。

## 核查证据基座（缺失断言对应的实际 grep）

```bash
# 均在 /Users/fufengyuan/WebstormProjects/supertool 执行
grep -rlin "acme\|certbot\|autoRenew\|auto_renew" --include=*.rs --include=*.vue --include=*.ts . | grep -v node_modules | wc -l   # → 0
grep -rn "monitorStatus\|monitor_status" core/src tauri/src src                                                                    # → 无输出
grep -rlin "reloadCmd\|testCmd\|nginxExe" --include=*.rs --include=*.vue . | grep -v node_modules | wc -l                          # → 0
grep -rn "nginx -s stop\|systemctl start nginx" core/src cli/src tauri/src                                                         # → 无输出
grep -rn "which nginx\|detect_nginx\|nginx_path" core/src --include=*.rs                                                          # → 无输出
grep -rlin "sso\|ldap" --include=*.rs --include=*.vue --include=*.ts . | grep -v node_modules                                     # → 全为误报(crossorigin/locale)
# 参考端：端口复用不存在
grep -rn "端口复用\|reusePort\|reuseport" /Users/fufengyuan/WebstormProjects/nginxWebUI                                              # → 无输出
```
