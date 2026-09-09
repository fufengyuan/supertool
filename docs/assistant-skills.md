# AI 助手技能机制（2026-09-09）

## 背景

原系统提示词是一坨硬编码文本（agent.rs::system_prompt ~50 行），知识库（knowledge.rs 17 条 GUIDES）按需检索但功能操作指导常驻 token 开销大、改文案要重新编译。本次改造为「技能机制」。

## 设计（老板确认的三个决策）

1. **加载方式**：自动匹配注入 + 模型可主动加载（双保险）
2. **技能拆分**：9 个功能技能
3. **存储**：SQLite（assistant_skills 表）+ 设置页可编辑

## 架构

```
设置页 AssistantSkillsSettings.vue
    │ CRUD（assistant_list/save/delete/reset_builtin_skills 命令）
    ▼
core/src/db/assistant_skills.rs  ── assistant_skills 表
    │                                seed_builtin_skills()（缺 id 才插，不覆盖用户改动）
    ▼
tauri/src/assistant/skills.rs（运行时）
    ├─ load_enabled_skills()   读启用技能
    ├─ match_skills()          按「用户消息 + 最近 2 条 user 历史」关键词打分，最多注入 3 个
    ├─ build_skills_context()  组装【技能目录】+ 命中技能全文
    └─ load_skill_payload()    load_skill 工具的实现（附关联知识条目正文）
    ▼
agent.rs::system_prompt(route, tool_names, skills_context)
    = 宪法（能力边界/凭据/交互录入/风格，常驻） + 技能段（目录+命中全文）
```

## 关键约定

- **宪法不进技能**：能力边界、凭据规则、交互录入、风格等硬规则永远常驻系统提示词；技能只承载功能操作指导。原「本项目问题排查」段已迁入 `project` 技能。
- **builtin 标记服务端裁决**：`assistant_save_skill` 里 builtin 以库内现值为准，前端不可篡改。
- **seed 幂等**：`INSERT OR IGNORE` 语义（先查再插），用户改过的内置技能文案不被启动时 seed 覆盖；「恢复默认」走 `reset_builtin_skills`（DELETE builtin=1 再重插，用户自建技能不动）。
- **每轮实时读库**：技能文案改完立即生效，无需重启。
- **匹配上限 3 个**：防止提示词膨胀；未命中技能只留目录一行式。

## 9 个内置技能

| id | 名称 | 要点 |
|---|---|---|
| servers | 服务器管理 | 表单收集非凭据字段、SSH 认证二选一 |
| cicd | 部署配置 | 构建/产物目录分离、父统一构建留空、单体主模块、npm 单体 |
| deploy-troubleshoot | 部署排障 | deploy_history → analyze_error → validate 流程 |
| db | 数据库连接 | 字段清单、类型名、凭据走表单 |
| logs | 日志聚合 | 预设字段、serverIds 要真实 id |
| git | Git 仓库 | CICD 前置项、路径先确认 |
| ai-model | 模型配置 | 提供商/协议/上下文窗口/识图 |
| project | 项目自省 | 先指南再源码、只读项目根 |
| general | 通用上手 | get_app_snapshot、CLI 未找到处理次序 |

## 本次同时修复：助手创建的 CICD 配置在页面看不到

三层叠加根因：

1. **共享缓存不刷新**（必然）：`useSharedCicdData` 是模块级单例，`_loaded=true` 后 `load()` 永久跳过；助手 `applyProposal` 保存成功后不刷新 → CICD 两个页面（含重新进入）都看不到，直到重启应用。
2. **data-changed 事件从未被发出**：DeployPanel/ServerManager/LogAggregator/WeeklyReport 都在监听 `data-changed`，但后端无任何 emit——监听是死代码。
3. **serde 解析失败风险**：`CicdConfig.servers/environments` 是 `Option<String>`（JSON 字符串列），模型按「fields 必须是完整值」的引导给数组时 `save_cicd_config` 解析直接报错（保存静默失败）。

修复：

- 前端 `applyProposal`：cicd 分支保存前 `normalizeCicdFields()` 把数组/object 序列化成 JSON 字符串；成功后 `useSharedCicdData().refresh()`；groupName 默认「未分组」（与 GUI 一致，原为「默认」）。
- 后端 `save_cicd_config` / `delete_cicd_config` 成功后 emit `data-changed {type:'cicd'}`——这是全仓库第一处 emit，四个页面的既有监听从死代码变成生效。

## 顺手修复

`tauri/src/tests/database.rs` 既有编译错误（stash 验证与本次改动无关）：ES 下沉后 `DbConnectionConfig`/`execute_sqlite_query` 收敛到 `core::db_pool`，测试补 use。修复前 `cargo test -p supertool` 完全编译不过，16 个错误。

## 测试

- core：assistant_skills 4 个单测（seed 幂等/CRUD/恢复默认/JSON 合法性）
- tauri：skills 3 个（关键词+历史匹配/目录+全文组装）、agent 2 个（宪法断言更新+技能段嵌入）
- 全 workspace 311 个测试通过
