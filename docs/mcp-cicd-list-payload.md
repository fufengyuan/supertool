# MCP cicd_list 的体积问题（2026-10-13 发现）

> 修复 `deploy_step_logs` 的 NULL id 后暴露的下一个问题。
> **修复前它报错（0 字节），修复后能用了，但用量失控。**

## 实测数据

    MCP tools/call cicd_list  →  893,667 字节
    CLI  stool cicd list      →   74,547 字节
    → 相差 12 倍

返回内容的构成（字符数）：

    cicdConfigs        52,585   （46 个配置）
    deployModules      35,673
    deployLogs        268,951   （2959 条部署日志）
    deployHistory      35,787   （2584 条）
    deployStepLogs    270,951   （1000 条步骤日志）
    ────────────────────────────
    合计              ~664,000 字符

## 两个问题

### 1. 工具描述与行为不符

    tool("cicd_list", "列出全部 CI/CD 部署配置", ...)

描述说"列出配置"，实际返回**配置 + 模块 + 日志 + 历史 + 步骤日志**。
AI 无法预判会收到 66 万字符 —— 既拖慢响应，也可能挤爆上下文。

### 2. 数据源本身是为 "取全部" 设计的

`logic::cicd_data::get_all_cicd_data` 的用途是给 GUI 一次性加载
（Tauri 的初始化路径），**不是为按需查询设计的**。
MCP 直接复用它，于是把整个数据面都拖了过来。

## 建议（未执行，涉及 API 行为需你决定）

    A. 拆分工具：cicd_list（仅配置）与 cicd_logs / cicd_history（按需）
    B. 给 cicd_list 加 limit / 分页参数
    C. 仅改描述：明确写"返回配置与最近部署记录，体积较大"
       —— 最小改动，但没解决体积问题
    D. 维持现状（如果 AI 客户端能处理 66 万字符）

**倾向 A**：MCP 工具的粒度应当匹配用途，
"列配置"和"看日志"是两件事，混在一个工具里会让 AI 难以选择。

## 附：这条不属于「修复」范畴

`cicd_list` 从"完全不可用"变为"可用但笨重"是**净改善**。
本文件记录的是修复后暴露的后续优化点，不是回退理由。
**同类排查（2026-10-13，验证修复范围是否完整）**：

扫描 `~/.supertool/supertool.db` 全部 64 张有主键的表，
检查主键列是否存在 NULL：

    检查 64 张表 → 主键含 NULL 的：**1 张**
    ⚠️ deploy_step_logs  pk=id  NULL 2,888,114 / 2,888,114

→ **不是系统性问题**（并非「所有 TEXT PRIMARY KEY 都漏 NOT NULL」），
  而是这一处的孤立缺陷。
→ 本日的修复覆盖完整，无同类遗漏。

（方法：`PRAGMA table_info` 取主键列 → `SELECT COUNT(*) ... WHERE pk IS NULL`。
  macOS 无 GNU `timeout`，脚本未用它；64 张表全扫约 1 分钟。）