# 备份 / 恢复（2026-08-31 重写）

## 背景与问题

用户跨机器导出的备份导入后"没有任何效果"——配置没还原、密码丢失、路径全是源机器路径。根因：**旧实现用手写列清单 getter 逐表拼接 SQL**，表结构演化后列清单漏列/列名不匹配，导致数据导入失败或静默丢弃；且服务器密码以明文/不可解密形式导出，恢复后无法读取。

## 设计决策（grilling 确认）

- 导入默认策略 = **覆盖导入（replace）**，本地被备份完整覆盖
- 服务器密码以 **密文随备份导出**，恢复后无需重新录入
- 跨机器导入自动做 **路径改写**（`/Users/<源机器用户>/...` → 本机 home）
- 引入 **自动备份调度**（后端定时任务，保留最近 14 份）
- 密钥方案（用户指定）：**直接使用现有加密密钥，支持在设置页查看/修改**，不额外引入加密密码

## 实现要点

### 元数据驱动导出/导入（core/src/logic/backup.rs）

- 导出：`export_table_rows` 全走 `SELECT *` 整表导出，不再手写列清单
- 导入：按 `PRAGMA table_info` 动态列映射，覆盖/合并两种模式，`GENERIC_TABLES` 清单枚举参与表
- **列名一律加双引号**：`log_presets` 有 `group` 保留字列名，裸写 INSERT 报 `near group: syntax error`，加双引号解决
- CICD 五表也走通用引擎，删除独立的 `import_cicd_data`

### 密钥轮换安全顺序（core/src/logic/settings.rs + encryption.rs）

自定义密钥存 `.encryption_key`（32 字节 base64），Electron 旧口令存 `.encryption_secret`（分离，避免自定义密钥 base64 被当 scrypt 口令导致 Electron 旧密文解不开）。

轮换铁律（**先写回后切换**）：

1. `prepare`：用旧密钥解密全部 TARGETS 内容（临时持有明文）
2. `commit(new_key)`：**单事务**内用 new_key 显式重加密写回所有密文列，再 `set_custom_key` 切换 active key
3. 若 commit 失败：active key 未变、旧密文仍可解 → 重试安全；失败路径 `clear_pending_rotation` 清理临时明文

`TARGETS` 覆盖：`servers.password` / `alert_email_config.smtp_password` / `nginx_passwords.pass` + settings JSON。新增任何用 `encrypt_password` 入库的列必须同步加进 `TARGETS`。

### 自动备份（tauri/src/auto_backup.rs）

- 后端 tokio 定时任务，按 `auto_backup_*` 设置项到点执行 `run_auto_backup`
- 保留最近 14 份轮转（`rotate_backups`）
- 读设置用 `get_setting`（前端 `set_setting` 只存键值、无调度）

### git_repos 表结构矛盾修复（core/src/db/mod.rs）

备份导入 git_repos 时发现 schema 冲突：部分迁移用 `lastCommit`、部分用 `lastOpened`。统一为 `lastOpened`，迁移把 `lastCommit` 改列。CLI `cli/src/commands/git.rs` 同步改。

### 验证

- 用真实备份文件端到端导入：1043 条、0 错误、路径改写 8 处
- 全新 roundtrip：导出→导入 762 条、0 错误，含 CICD 32 条 + 密码密文 21 条
- 跨库/跨版本导入：`stool backup import <file> --mode replace` 到全新 HOME 下验证
- `api_requests` 旧数据 id 为 TEXT 与 INTEGER 主键冲突属历史数据问题，非引擎缺陷
- cargo check / vue-tsc / npm run build 全绿，单测通过（nginx/electron 5 个为基线失败）

## 历史遗留

- 旧实现基于手写列 getter，表结构演化后静默漏列丢配置 → 已废弃，勿回退
- 服务器密码旧备份若为明文/不可解密，需重新录入

## merge 导入 db_connections 语义（2026-09-02）

**稳定约定**：settings 键的 `db_connections`（存连接数组）在 **merge** 导入时必须按连接 `id` 做并集合并——备份里 id 不存在的连接追加，本地已有的保留。曾用通用 `INSERT OR IGNORE`，本地已有该键时整键跳过，导致备份新增的连接（如 PostgreSQL）导入后丢失。

- 修复位置：`core/src/logic/backup.rs::import_all_tables` 的 settings 分支。
- replace 模式仍整键 `INSERT OR REPLACE` 覆盖。
- 值可能是 `String`（JSON 数组串）或 `Value::Array`，统一解析。
- 回归测试：`core/tests/test_backup_new_tables.rs::merge_import_merges_db_connections_in_settings`。

## 备份范围与跨机器路径改写（2026-12-31）

### 备份只保留配置与业务数据，排除运行日志/历史表

`BACKUP_EXCLUDED_TABLES`（`core/src/logic/backup.rs`）：`deploy_step_logs` / `deploy_logs` / `deploy_history` / `audit_logs` / `alert_history`。
- 实测某真实库 `deploy_step_logs` 288 万行、近 1GB JSON，占整份备份 99%，恢复后无配置价值。
- 这些表不在 `EXPORT_TABLES` / `GENERIC_TABLES` 中：导出不写、导入忽略。
- 旧备份文件仍带这些键时：导入跳过（不会清空本地该表、也不会插入旧日志）。
- 回归测试：`core/tests/test_backup_scope_and_paths.rs`、`test_backup_new_tables.rs` 覆盖判据测试（白名单引用 `BACKUP_EXCLUDED_TABLES`）。

### 跨机器路径改写（导入时）

把所有「本机路径」列里别的机器的用户 home 前缀换成本机 home：
- 支持 `/Users/<源用户>/...`、`/home/<源用户>/...`；本机同为 Windows 盘符路径时也支持 `X:\Users\<源用户>\...`。本机 home 路径原样保留。
- 字段清单集中在 `GENERIC_TABLES` 的 `pathFields`（导入时统一消费）：`servers.sshKeyPath`、`projects.repoPath/repoPath2`、`gitRepos.path`、`cicdConfigs.localPath/parentBuildPath/buildPath/outputPath/javaHome/mavenHome/nodeHome/npmHome/pnpmHome/yarnHome`、`deployModules.buildPath/modulePath/outputPath`、`chatMessages.filePath`、`fileTransfers.filePath`、`imFiles.storage_path`、`dbConnections.path`、`accountingRecords.attachmentPath/receipt_path`。
- `settings`：普通值单行/多行逐行改写（如 `git_scan_directories` 每行一个目录）；`settings.db_connections` 是 JSON 数组串，解析后改写其中的本机路径字段（如 sqlite 连接的 `path`）。
- **远端服务器路径不改写**：`cicdConfigs.deployPath`、`cicd_configs.environments`、`deployModules.deployPath`、全部 `nginx_*` 列、`logPresets.logPath` 保持原样（它们指向远端服务器，改了反而错）。
- 只做前缀改写，不验证目标目录是否存在：若新机器目录布局不同（如 `~/IdeaProjects` ≠ `~/WebstormProjects`），导入后仍需手工改配置路径。
- 回归测试：`core/tests/test_backup_scope_and_paths.rs::import_rewrites_local_machine_paths_and_keeps_remote_paths`。
