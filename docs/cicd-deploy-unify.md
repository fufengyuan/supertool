# CICD 部署 CLI 与 GUI 行为统一（2026-09-18）

## 问题

`stool cicd deploy --branch xxx` 与 GUI 部署行为不一致。排查发现根因不是分支逻辑本身写错——**两边的分支覆盖代码字面相同**——而是 CLI 走的是一条**未下沉的并行实现**，整个部署链路都是两份。

## 排查结论

| 维度 | CLI（旧 `logic/mod.rs::cicd_deploy_inner`） | GUI/Web（`commands_cicd::deploy_core`） |
|---|---|---|
| `--branch` 覆盖分支 | ✅ 有 | ✅ 有 |
| **多环境 `environment`** | ❌ **参数都没有** | ✅ 有（覆盖路径/服务器/环境变量/健康检查） |
| 并发部署队列 | ❌ 无（同配置并发会互相覆盖产物） | ✅ 有（`DEPLOY_QUEUES`） |
| 进度事件 | ❌ `--stream` 名不副实（内部 `event_tx` 恒为 `None`） | ✅ 有（`DeploySink`） |
| `requires_approval` | 直接返回，不看 `confirmed` | 检查 `confirmed` |
| `deploy_log.environment` | 恒 `None` | 记录环境名 |
| 返回语义 | 阻塞到部署结束 | 异步立即返回 `deployId` |

`core/commands_cicd.rs` 文件头注释本就写着：「CLI / 测试传 `DeploySink::default()`（全 None）即静默」——**设计意图本就是让 CLI 走 `deploy_core`，只是下沉没做完**。旧路径的 `cicd_deploy_with_events` 已是零调用死代码。

## 修复

1. **CLI 改走 `deploy_core`**（`cli/src/commands/cicd.rs`），MCP 的 `cicd_deploy` 同步改。
2. **补 `--environment` / `-e`**（CLI + MCP 的 schema 都补）。
3. **抽取 `apply_deploy_overrides`**（`core/commands_cicd.rs`）：分支覆盖 + 多环境覆盖收在一个函数里，CLI/GUI/Web/MCP 共用，改一处三端生效。
4. **CLI 保持阻塞语义**：`deploy_core` 异步立即返回，CLI 用 `DeploySink.notification` 回调作为完成信号（`oneshot`）阻塞等待；进度行走 `DeploySink.progress` 打到 **stderr**（JSON 模式下 stdout 必须只有最终一个对象）。`--stream` 从失效变为真正可用。
5. **删除旧实现**：`cicd_deploy` / `cicd_deploy_with_branch` / `cicd_deploy_with_events` / `cicd_deploy_inner` 全部移除（`logic/mod.rs` 减 336 行）。

## 覆盖语义（`apply_deploy_overrides` 铁律）

- **分支**：非空才覆盖 `deployBranch`；空/未传保持配置值（不能把配置值清掉）。
- **环境**：按名从 `environments` 精确匹配，**匹配不到报错**——静默忽略会让用户以为部署到了目标环境、实际用了默认值，属"静默换语义"类缺陷。
- **环境覆盖范围**：服务器列表、部署路径、lib 目录、环境变量、健康检查三项（URL/超时/重试）。
- 未单独指定服务器的环境：沿用配置级服务器，但**部署目录等于配置级 `deployPath` 的节点会切到环境路径**（含 `lib_dir` 同步）。

## 兼容性

CLI 的 JSON 输出字段保持不变（`success`/`cancelled`/`configId`/`configName`/`deployId`/`logFilePath`/`error`）。`logFilePath` 需额外查一次部署日志补齐（完成通知的 payload 不含它），保证依赖该字段的脚本/AI 不被打断。

`--watch` 保留为兼容参数：CLI 现在默认等待完成，指定它只提示一句「已无需指定」。

## 验证

- 新增 6 个测试（`core/commands_cicd.rs::deploy_override_tests`）：分支覆盖/空分支保持/环境路径与服务器同步/环境不存在报错/无 environments 配置报错/分支+环境并用。
- 全 workspace 389 测试通过。
- 实测新 CLI：`--environment`/`-e` 参数解析正常，help 文案准确。

## 顺带修复

`tauri/src/tests/alert.rs` 与 `database.rs` 的既有编译错误（stash 验证与本次无关，属 alert/database 命令下沉遗留）：`build_email`/`build_smtp_transport`/`connect_sqlite` 的导入路径与 `pub(crate)`→`pub` 可见性。修复前 `cargo test -p supertool` 编译不过（8 个错误）。
