# dispatch 重生成（logs 直通过期条目移除）— 回归验证报告

**日期**：2026-09-15
**验证人**：QA 严过关（Edward）
**对象**：`2d2f97cd` fix(webserver): 重生成 dispatch 移除 logs 过期直通条目
**环境**：release 构建 + 临时 sshd(127.0.0.1:2222) + 隔离 HOME webserver(127.0.0.1:14299) —— **本次完成了上次跳过的 live 实测**

---

## 智能路由判定

**Send To Engineer（发现 1 个高危安全漏洞，阻塞性）**

`2d2f97cd` 本身的修复目标（移除过期直通臂、补 alert 6 条 + read_log_cache_file、死臂清除）全部验证有效；但新增的 Web 可达命令 **`read_log_cache_file` 存在路径穿越导致的任意文件读漏洞（live PoC 实锤）**，且该命令**不在 admin-only 白名单**——任何登录用户可读服务器上任意文件（以服务进程权限）。上线前必须修。

---

## 1. 编译/测试（清单①）— ✅

- `cargo test -p supertool-webserver` → **13/13 过**
- `cargo check --workspace` → **0 error**

## 2. alert 6 条移植正确性（清单②）— ✅

逐一对照 `core/src/commands_alert.rs` 签名（L148/238/260/264/286/290）：

| 命令 | core 签名 | verbatim 实现 | 与旧 generated JSON 形态一致性 |
|---|---|---|---|
| get_email_config | `Result<Option<AlertEmailConfig>,String>` | `to_value(get_email_config_core(core))` | ✅ 同为 to_value 包装，None→null 不变 |
| get_alert_services | `Result<Vec<AlertService>,String>` | 同上 | ✅ 数组形态不变 |
| delete_alert_service | `(core, id:String)` | `arg_str(args,"id")` + to_value(()) | ✅ 参数 key=id 同；`()`→null 同 |
| get_alert_resources | `Result<Vec<AlertResource>,String>` | 同 services | ✅ |
| delete_alert_resource | `(core, id:String)` | 同 delete_service | ✅ |
| get_alert_history | `Result<Vec<AlertHistory>,String>` | 同 services | ✅ |

关键佐证：6 个 `*_core` 全部是**直委托**同一 facade 方法（`core.get_alert_services().await` 等，见 commands_alert.rs），返回类型与旧 generated 直调 facade 完全相同 → 前端 JSON 形态构造性一致。前端 tauri-api.ts 调用名与参数（`delete_alert_service {id}` 等）逐一匹配。

**live 实测**（登录态）：get_alert_services/resources/history 返回 `[]` 数组、get_email_config 返回 null、delete 不存在 id 返回 success+null —— 形态与旧门面版一致。

## 3. read_log_cache_file 安全审查（清单③）— ❌ **发现高危漏洞**

**位置**：`core/src/commands_logs.rs:306-324`

```rust
let home = std::env::var("HOME").unwrap_or_default();
let allowed = format!("{}/.supertool", home);
let expanded = shellexpand::tilde(&path).to_string();
if !expanded.starts_with(&allowed) {          // ← 仅字符串前缀检查，路径未归一化
    return Err("仅允许读取 ~/.supertool 缓存目录下的日志文件".to_string());
}
let content = tokio::fs::read(&expanded).await...
```

**缺陷**：`starts_with` 是对**未解析路径**的纯字符串前缀匹配，`..` 分量由 OS 在 read 时才解析。两个绕过面：
1. `..` 穿越：前缀形似但在 read 时逃出允许目录
2. 前缀无尾分隔符：`$HOME/.supertool_evil/...` 也满足 `starts_with("$HOME/.supertool")`

**live PoC（全部实锤，服务 HOME=/tmp/st_logs_home，普通登录用户调用）**：

| # | 攻击输入 | 结果 |
|---|---|---|
| A | `/etc/hosts`（非前缀绝对路径） | ✅ 被拒（对照正常） |
| B | `~/.supertool/logs/ok.log`（合法文件） | ✅ 正常读取（功能正常） |
| C | `~/.supertool/../../st_marker.txt` | ❌ **读到缓存目录外文件内容** |
| D | `/tmp/st_logs_home/.supertool/../../st_marker.txt`（绝对+`..`） | ❌ 同上 |
| E | `$HOME/.supertool_evil/secret.txt`（兄弟目录） | ❌ 读到 |

**风险**：Web 部署下任何登录用户（命令**不在** `requires_admin` 白名单，见 webserver/src/security.rs L84-118 只有 read_log_file/find_log_matches）可以服务进程权限读宿主任意可读文件（如 `~/.supertool/../../../etc/passwd`、其它用户目录下服务账号可读的敏感文件）。

**修复建议**（给工程师）：
```rust
let expanded = shellexpand::tilde(&path).to_string();
let canonical = tokio::fs::canonicalize(&expanded).await
    .map_err(|_| "文件不存在".to_string())?;
let allowed_dir = PathBuf::from(&allowed);
// Path::starts_with 是按组件比较，天然防兄弟目录前缀
if !canonical.starts_with(&allowed_dir) {
    return Err("仅允许读取 ~/.supertool 缓存目录下的日志文件".to_string());
}
let content = tokio::fs::read(&canonical).await...
```
要点：**先 canonicalize（解析 `..` 与符号链接）再做组件级 starts_with**（同项目既有模式：IM 文件/记账小票的防御即 canonicalize+starts_with）。同时建议把 `read_log_cache_file` 加入 `webserver/src/security.rs` 的 `requires_admin` 表（它等同 read_log_file 的敏感级别），或至少在修复确认后再评估。

## 4. live 实测（清单④）— ✅（本次未跳过）

起服方式：`stool serve --port 14299`（webserver 有 stool 子命令入口）；另起临时 sshd(127.0.0.1:2222, pubkey) 作为真 SSH 目标，写 /tmp/st_live_log/test.log 三行日志，建预设指向它。

| 实测 | 结果 |
|---|---|
| 注册/登录 → add_server(key auth) → add_log_preset | ✅ 全部成功 |
| `log_tail {presetId, lines:100}` | ✅ `{"presetId","lines","results":[{serverId,serverName,lines:[3行真实日志],error:null}]}` —— 真 SSH tail 回数据，路由修复生效 |
| `logs_load_more {streamId,presetId,currentCount:1,batchSize:500}` | ✅ `{"lines","results":[{serverId,serverName,lines:[...]}]}` —— **与 LogAggregator.vue L2736-2750 消费结构 `result.results[].lines` 完全匹配** |
| `log_search {presetId, keyword:"ERROR", lines:100}` | ✅ `{presetId,keyword,matches:[{matchCount:1,truncated:false,lines:[...]}]}` 无回归 |

注：log_tail 响应里顶层 `"lines":1` 字段语义与入参 lines(100) 不同（疑似 tail 页数/分页元数据），不影响 results[].lines 主结构；前端当前无 logTail 视图消费者（流式查询走 logs_start_stream，在手写层可达），如团队在意可让工程师确认该字段语义。

## 5. 死臂清除回归（清单⑤）— ✅

13 条移除命令 + read_log_cache_file 全量路由核查：**每条在 generated/verbatim/handwritten 三层中恰好出现一次**，无孤儿命令、无重复臂：
- logs 5 条（log_tail/get_log_presets/add/update/delete_log_preset）→ verbatim（此 commit 前已在 verbatim，之前被 generated 旧臂拦截，移除后正确路由）
- alert 6 条 → 本 commit 补入 verbatim
- get_app_path / export_csv → verbatim（既有等价实现）
- `cancel_deploy` / `rollback` / `test_email_config` / `save_email_config` → 死臂已从 verbatim 清除（grep=0），手写 dispatch.rs 实现仍在（grep=1），前端调用名匹配（tauri-api.ts L1768-1769/L2336-2337）

## 6. vue-tsc + build（清单⑥）— ✅

- `npx vue-tsc --noEmit` → **exit 0**（无错误）
- `npm run build` → 构建成功（仅既有 INEFFECTIVE_DYNAMIC_IMPORT/PLUGIN_TIMINGS 警告）
- 版本 7.3.2（hook bump，符合预期）；工作区仅 `.npmrc`/`deliverables/` 未跟踪，无业务代码改动

---

## 结论

| 项 | 判定 |
|---|---|
| 修复目标（移除 13 条过期臂 + alert 6 条移植 + 死臂清除 + 生成器增强） | ✅ 全部验证有效 |
| Web 日志链路（log_tail/load_more/log_search） | ✅ live 实测通过，结构与前端消费匹配 |
| **read_log_cache_file 安全** | ❌ **路径穿越任意文件读（高危）+ 未列入 admin 白名单** |

**路由：Send To Engineer** —— 修 `core/src/commands_logs.rs:306-324`（canonicalize + 组件级 starts_with，建议同时加白名单），修完我做回归。在修复合入前**不建议 Web 服务暴露公网**。

测试环境已全部清理（webserver/sshd/临时文件）；未 commit、未改业务代码。
