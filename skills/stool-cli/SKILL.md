---
name: stool-cli
category: devops
description: SuperTool `stool` CLI — AI Agent 专属运维工具箱。直连 supertool-core，零网络依赖。覆盖服务器/CI-CD/数据库/日志/Git/MFA/笔记/记账/周报/Nginx/备份/审计。命令用法请用 `stool --help` 自助发现，勿凭记忆。
trigger: 使用 stool 命令、排查 CLI 报错、AI 运维操作
---

# SuperTool `stool` CLI

> AI Agent 专属运维工具 —— 直连 `supertool-core` 共享库，零 UDS/HTTP 依赖。
>
> **命令用法一律以 `stool --help` 为准，本文件不列命令清单。**

## ⚠️ 第一原则：命令用 help 发现，不要猜

CLI 有三个层次的自助帮助，**永远比本文档新**：

```bash
stool --help                    # 所有模块 + 一句话说明
stool <模块> --help             # 该模块的子命令列表
stool <模块> <子命令> --help    # 具体参数、默认值、可选值
stool guide                     # 常用命令速查（含 JSON 契约与实战示例）
```

**标准动作**：
1. 不确定某模块能做什么 → `stool <模块> --help`
2. 不确定某命令要什么参数 → `stool <模块> <子命令> --help`
3. 报「未知参数」→ 立刻回看该命令的 `--help`，**不要试错凑参数**

## 功能范围

| 模块 | 能做什么 |
|---|---|
| `server` | SSH 执行命令、文件读写/上传下载、健康检查、Java 进程管理、批量脚本 |
| `cicd` | 部署（流式/轮询）、回滚、取消、历史、步骤日志、模块列表、构建工具检测 |
| `db` | SQL 查询、库/表/结构/数据浏览、Redis 全类型操作 |
| `log` | 日志搜索（含历史轮转 `--date`/`--days`）、tail、上下文定位、预设管理 |
| `git` | 状态、日志、分支、拉取推送、提交、切换 |
| `mfa` | 密钥管理、TOTP 验证码（单个/批量）、otpauth URI 解析 |
| `note` / `accounting` / `weekly` / `todo` / `project` / `subtask` | 笔记、记账、周报、任务与项目管理 |
| `nginx` | 配置版本管理、拉取、测试、部署 |
| `backup` | 全量数据导出/导入、CSV 导出 |
| `audit` | 查询写操作审计记录（参数已脱敏） |
| `mcp` | 启动 MCP server，供 Claude Code / Cursor 直接调用 |
| `serve` | 启动 Web 服务（浏览器访问，支持移动端） |

## JSON 输出契约（AI 解析用）

全局 `--json` 或各命令 `-j` 输出统一 envelope：

```json
{"ok": true,  "data": <结果>}
{"ok": false, "error": {"code": 1, "message": "..."}}
```

- 成功 → **stdout**；失败 → **stderr**（分离，可分别读取）
- `--json` 可放在命令任意位置，与 `-j` 等价

**exit code**：`0`成功 · `1`业务错误 · `2`参数错误 · `3`需审批/未授权 · `4`连接失败 · `5`高危命令拦截

**遇到 `exit 3`**：说明该操作被审批护栏拦截，**应提示用户到 GUI 对应页面操作，不要绕过**。

## 工作流经验（help 里没有的部分）

### 日志排查：用 traceId 还原调用链
Java 日志常带 `[traceId]` 前缀，一次请求内所有日志共享同一 traceId。

1. `stool log list -j` 找到目标环境预设（序号即可，CLI 自动转 UUID）
2. 用业务标识（tradeNo/orderNo）搜到入口日志，提取 traceId
3. 用 traceId 搜全链路，**`-l` 设大（200+）**避免遗漏
4. `grep -v "Preparing\|Parameters\|<=="` 过滤 MyBatis SQL 噪音
5. `grep -i` 聚焦 ERROR/关键状态行

关键词支持 `|` 多选与 `-E` 正则，详见 `stool log search --help`。

### 部署 → 验证 → 回滚
`cicd deploy --stream` 阻塞到完成，`--watch` 轮询最长 10 分钟。部署后配 `server health` + `log search` 验证。

### 排查顺序（重要）
`log search` 默认只搜最近 `maxLines` 行（预设配置），**历史日志搜不到时**用 `--date` 或 `--days`，或增大 `-l`。

## ⚠️ 关键陷阱

1. **报错先核对 id** — 带 id 的命令若 id 写错或目标未在 GUI 配置，统一报「未找到 X」并提示用 `stool X list` 核对。**正确动作：先 list 核对，目标确实没配就去 GUI 对应页面配好，不要改走别的路子。**
2. **写操作自动审计** — 用 `stool audit list` 可回查（参数已脱敏）。
3. **UUID 不可截断** — list 输出完整 36 位 UUID，传参必须完整。
4. **审批护栏只覆盖三类模块** — `server`（写操作）/ `db`（非只读 SQL 与 redis 写）/ `cicd`（deploy/rollback/cancel）。只读操作放行。`log` 无审批。`nginx` 有独立的模块级开关。
5. **高危命令拦截** — `rm -rf`、`kill -9`、`shutdown`、`curl|sh` 等被拦；`server rm` 额外拦截系统目录（`/`、`/etc`、`/usr`、`/bin`、`/boot`、`/sys`、`/proc`）。
6. **TOTP 用 Base32** — secret 必须是合法 Base32（添加时校验），HMAC key 用解码后的原始字节。
7. **CLI 无状态** — 数据库/Redis 每条命令独立连接 → 执行 → 断开，不传冗余连接参数，用 `-d <id>` 引用 GUI 里配好的连接。
8. **离线日志复制** — 大日志列表是虚拟滚动，浏览器选中只能拿可视区；用工具栏「复制全部」。

## 架构

```
stool CLI (clap) ──▶ supertool-core ──▶ SQLite / SSH / MySQL / Redis
Tauri GUI (Vue3) ──▶ supertool-core        （同一份业务逻辑）
```

- `core/` 是**唯一业务逻辑来源**，CLI 与 GUI 平级共用
- CLI 直连 core，无 UDS/HTTP/网络依赖，独立运行

## 给 AI 的接入方式

`stool mcp serve` 启动 MCP server（stdio，每行一条 JSON-RPC），Claude Code / Cursor 可直接调用 stool 能力，无需 shell。

工具清单支持自助发现：`stool mcp list-tools`（输出完整 JSON Schema，便于调试接入）。

## 版本与构建

版本号在 `package.json` + `cli/`+`core/`+`tauri/` 的 `Cargo.toml` 四处统一，Git hook 自动 bump（`fix:`→patch、`feat:`→minor）。

```bash
cargo build --release -p stool      # 仅 CLI → target/release/stool
pnpm build:app                      # CLI + Tauri
```

> CLI 自动分发：pkg 安装走 postinstall 复制到 `/usr/local/bin/stool`；dmg 安装/升级时 App 启动检测版本差异并提示一键更新，同时同步 skills 到用户技能目录。

## 源码结构

```
cli/src/
├── main.rs        # clap 入口 + 命令分发
├── types.rs       # clap 类型定义（所有命令变体）
├── runtime.rs     # CliRuntime — DB 连接 + CoreService
├── output.rs      # 格式化输出
├── utils.rs       # shell_quote / is_dangerous_command / format_size
├── guide.rs       # `stool guide` 的内容
└── commands/      # 每个模块一个文件
```

**新增/修改 CLI 命令时**：改 `types.rs`（clap 定义）+ `commands/<模块>.rs`（实现）+ 必要时 `guide.rs`。命令的 doc comment 会直接成为 `--help` 文案，**写好它比写文档有用**。
