# 3b1d9376 read_log_cache_file 修复 — 回归验证报告

**日期**：2026-09-15
**验证人**：QA 严过关（Edward）
**对象**：`3b1d9376` fix(core,webserver): read_log_cache_file 路径穿越防护（canonicalize + 组件级前缀）+ Web 管理员门

---

## 智能路由判定

**Send To Engineer（安全面全部修复有效；但引入 1 个功能回归——非规范化基线导致的合法读取拒绝）**

---

## 1. 安全面回归（原 PoC 全量重放）— ✅ 全部关闭

测试环境：release 构建 + 隔离 HOME(`/tmp/st_logs_home`) webserver(:14299)，注册 admin（首用户）+ 普通用户 qauser，预置合法缓存文件/兄弟目录机密/缓存内出向符号链接。

| # | 场景 | 修复前 | 修复后 | 判定 |
|---|---|---|---|---|
| A | 普通用户 → 合法缓存文件 | 返回内容 | `无权执行该操作（仅管理员）：read_log_cache_file` | ✅ 管理员门生效 |
| B | 普通用户 → 穿越路径 | 返回外部内容 | 同上（先过权限门） | ✅ |
| C | admin /etc/hosts（非前缀绝对路径） | 拒绝 | 拒绝 | ✅ |
| D | admin `~/.supertool/../../st_marker.txt`（原 PoC C） | **读到内容** | 拒绝，无泄漏 | ✅ |
| E | admin 绝对路径+`../`（原 PoC D） | **读到内容** | 拒绝 | ✅ |
| F | admin `$HOME/.supertool_evil/secret.txt`（原 PoC E，兄弟目录） | **读到内容** | 拒绝 | ✅ |
| G | admin 缓存内符号链接 → 目录外文件 | （原版会读到） | 拒绝（canonicalize 解析后逃出 allowed_dir） | ✅ 比修复前更紧 |
| H | admin 穿越指向不存在文件 | — | 报「文件不存在」（canonicalize 失败统一口径） | ✅ |

静态核对：`core/src/commands_logs.rs:306-322` canonicalize→`Path::starts_with(Path::new(&allowed))`→read(canonical)；`webserver/src/security.rs` requires_admin + 单测同步（13/13 过，workspace 0 error）。

## 2. 功能面回归 — ❌ 发现 1 个新问题：合法读取在符号链接路径下被误拒

**live 实测**：admin 读取**真实存在于**缓存目录内的合法文件被拒：

```
[PASS] admin /etc/hosts → 拒绝
[PASS] admin ../ 穿越 → 拒绝
[PASS] admin 兄弟目录 → 拒绝
[FAIL] admin 合法缓存文件 ~/.supertool/logs/ok.log → {"success":false,"error":"仅允许读取 ~/.supertool 缓存目录下的日志文件"}
```

**根因（macOS 实证）**：canonicalize 是**单侧**的——目标路径归一化，`allowed` 基线仍是**未归一化**字符串。macOS 上 `/tmp -> private/tmp`（`/var` 同理）：

```
realpath(/tmp/st_logs_home/.supertool) = /private/tmp/st_logs_home/.supertool
allowed 字符串                        = /tmp/st_logs_home/.supertool
→ canonical(/private/tmp/...).starts_with("/tmp/...") = False → 合法文件被误拒
```

工程师的 Linux 环境无该符号链接所以验证通过。**影响面**：任何 HOME/数据目录经符号链接到达的部署（macOS /tmp、/var 下；Linux autofs/`/home/u -> /mnt/...` 类企业环境；docker 挂载路径）合法功能全挂。典型桌面（HOME=/Users/xxx，无符号链接）不受影响——所以桌面端不现症，Web/CI/容器场景现症。

**修复建议**（一行，把基线同样归一化）：

```rust
let allowed_dir = tokio::fs::canonicalize(&allowed).await
    .unwrap_or_else(|_| std::path::PathBuf::from(&allowed));
if !canonical.starts_with(&allowed_dir) { ... }
```

（基线目录不存在时回退原字符串；此时目标 canonicalize 也必然失败，走「文件不存在」，口径一致。）

另建议补一条单测覆盖符号链接基线场景（如 tempdir 里造 symlink 目录），防止再犯。

## 3. 顺带确认项

- `log_tail` 顶层 `"lines"` 字段：工程师确认是 `results.len()`（服务器台数）撞名 `lines` 入参——跨端 IPC 契约字段、前端无消费者，本轮不动，**已记录到下轮清理建议**（改名 serverCount 需三端同步，或直接删）。✅ 采纳其结论。

## 4. 编译/测试

- `cargo check --workspace` → 0 error
- `cargo test -p supertool-webserver` → 13/13（含扩充后的 high_risk_commands_require_admin）
- 版本 7.3.3（hook bump）；工作区干净（仅 .npmrc/deliverables 未跟踪）

---

## 结论

| 维度 | 判定 |
|---|---|
| 安全面（穿越/兄弟目录/符号链接/权限门） | ✅ 原 3 个攻击向量 + 符号链接新向量全部关闭，比修复前更紧 |
| 功能面（合法读取） | ❌ 符号链接基线路径下误拒（单侧 canonicalize），需 1 行补丁 |
| 回归范围 | get_log_presets 等日志链路不受影响 ✅ |

**路由：Send To Engineer**——补 `allowed` 基线 canonicalize（含单测）后我再回归一轮（预计 10 分钟）。当前状态：漏洞已封死，但合法功能在符号链接环境不可用，属低危功能回归，不阻塞安全目标。
