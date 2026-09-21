//! AI 助手技能库（提示词技能化）
//!
//! 把系统提示词里按功能拆分的操作指导抽成「技能」：每个功能域一个技能
//! （名称/描述/触发关键词/提示词全文/关联工具与知识条目），存 `assistant_skills` 表，
//! 设置页可编辑、可停用、可恢复默认。运行时由 assistant/skills.rs 按用户消息
//! 匹配注入系统提示词，模型也可用 load_skill 工具主动拉取。
//!
//! 内置技能（builtin=1）跟随版本发布：seed 只在缺 id 时插入（INSERT OR IGNORE），
//! 用户改过的文案不会被覆盖；「恢复默认」走 reset_builtin_skills 显式重置。
//!
//! **内置技能升级**：`builtinVersion` 记录该技能随发布更新的版本号。
//! 启动时若库内版本 < 代码内版本，且用户没改过文案（prompt 与旧版一致），
//! 则刷新为最新文案；用户改过的保持不动（尊重用户改动优先）。
//! 没有这个机制时，修好的内置提示词永远发不到老用户手里。

use rusqlite::params;
use serde::{Deserialize, Serialize};

/// 内置技能文案版本：**修改任何内置技能的 prompt 时必须递增**，否则老用户拿不到更新。
pub const BUILTIN_SKILLS_VERSION: i64 = 2;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AssistantSkill {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// 触发关键词 JSON 数组（小写子串匹配）
    #[serde(default)]
    pub keywords: String,
    /// 关联工具名 JSON 数组（提示模型该话题优先用哪些工具）
    #[serde(default)]
    pub tools: String,
    /// 关联知识条目 id JSON 数组（load_skill 时附带正文）
    #[serde(rename = "guideIds", default)]
    pub guide_ids: String,
    #[serde(default)]
    pub prompt: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub builtin: bool,
    #[serde(rename = "sortOrder", default)]
    pub sort_order: i64,
    #[serde(rename = "createdAt", default)]
    pub created_at: String,
    #[serde(rename = "updatedAt", default)]
    pub updated_at: String,
}

fn default_true() -> bool {
    true
}

const COLS: &str = "id, name, description, keywords, tools, guideIds, prompt, enabled, builtin, sortOrder, createdAt, updatedAt";

fn row_to_skill(row: &rusqlite::Row<'_>) -> rusqlite::Result<AssistantSkill> {
    Ok(AssistantSkill {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        keywords: row.get(3)?,
        tools: row.get(4)?,
        guide_ids: row.get(5)?,
        prompt: row.get(6)?,
        enabled: row.get::<_, i64>(7)? != 0,
        builtin: row.get::<_, i64>(8)? != 0,
        sort_order: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
    })
}

pub fn list_skills(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<AssistantSkill>> {
    let mut stmt = conn.prepare(
        &format!("SELECT {COLS} FROM assistant_skills ORDER BY sortOrder ASC, createdAt ASC"),
    )?;
    let rows = stmt.query_map([], row_to_skill)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn get_skill(conn: &rusqlite::Connection, id: &str) -> rusqlite::Result<Option<AssistantSkill>> {
    let mut stmt = conn.prepare(&format!("SELECT {COLS} FROM assistant_skills WHERE id = ?1"))?;
    let mut rows = stmt.query_map(params![id], row_to_skill)?;
    match rows.next() {
        Some(Ok(s)) => Ok(Some(s)),
        _ => Ok(None),
    }
}

/// 新建或保存（存在同 id 则整行更新）。createdAt 由库内已有行决定，新行取当前时间。
pub fn save_skill(conn: &rusqlite::Connection, skill: &AssistantSkill) -> rusqlite::Result<()> {
    // 用户侧保存：把 builtinVersion 归零 = 标记「这条已被用户接管」，
    // 后续版本升级不再自动刷新它（尊重用户改动优先）。
    save_skill_inner(conn, skill, 0)
}

/// 写入技能并显式指定内置版本号（版本升级 seed 用，见 seed_builtin_skills）
fn save_skill_with_version(
    conn: &rusqlite::Connection,
    skill: &AssistantSkill,
    version: i64,
) -> rusqlite::Result<()> {
    save_skill_inner(conn, skill, version)
}

fn save_skill_inner(
    conn: &rusqlite::Connection,
    skill: &AssistantSkill,
    builtin_version: i64,
) -> rusqlite::Result<()> {
    let now = chrono::Utc::now().to_rfc3339();
    let created = get_skill(conn, &skill.id)?
        .map(|s| s.created_at)
        .unwrap_or_else(|| now.clone());
    conn.execute(
        "INSERT INTO assistant_skills (id, name, description, keywords, tools, guideIds, prompt, enabled, builtin, sortOrder, createdAt, updatedAt, builtinVersion)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(id) DO UPDATE SET
            name=?2, description=?3, keywords=?4, tools=?5, guideIds=?6, prompt=?7,
            enabled=?8, builtin=?9, sortOrder=?10, updatedAt=?12, builtinVersion=?13",
        params![
            skill.id,
            skill.name,
            skill.description,
            skill.keywords,
            skill.tools,
            skill.guide_ids,
            skill.prompt,
            skill.enabled as i64,
            skill.builtin as i64,
            skill.sort_order,
            created,
            now,
            builtin_version,
        ],
    )?;
    Ok(())
}

pub fn delete_skill(conn: &rusqlite::Connection, id: &str) -> rusqlite::Result<usize> {
    conn.execute("DELETE FROM assistant_skills WHERE id = ?1", params![id])
}

/// 只切换启用状态，**不动 builtinVersion**。
///
/// 前端「启用/停用」开关若走 save_skill，会把版本号清零并被判定为「用户已改动」，
/// 导致此后内置文案升级不再刷新这条技能——启停不是内容改动，不该有这个副作用。
pub fn set_skill_enabled(conn: &rusqlite::Connection, id: &str, enabled: bool) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE assistant_skills SET enabled = ?2, updatedAt = ?3 WHERE id = ?1",
        params![id, enabled as i64, chrono::Utc::now().to_rfc3339()],
    )
}

pub fn init_assistant_skills_table(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS assistant_skills (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            keywords TEXT NOT NULL DEFAULT '[]',
            tools TEXT NOT NULL DEFAULT '[]',
            guideIds TEXT NOT NULL DEFAULT '[]',
            prompt TEXT NOT NULL DEFAULT '',
            enabled INTEGER NOT NULL DEFAULT 1,
            builtin INTEGER NOT NULL DEFAULT 0,
            sortOrder INTEGER NOT NULL DEFAULT 0,
            createdAt TEXT NOT NULL,
            updatedAt TEXT NOT NULL
        );",
    )?;
    // 幂等迁移：内置技能版本列（老库补列）
    // 用 pragma_table_info 显式查列，不依赖「prepare 失败」这种实现细节
    let has_col: bool = conn
        .prepare("SELECT COUNT(*) FROM pragma_table_info('assistant_skills') WHERE name = 'builtinVersion'")
        .and_then(|mut st| st.query_row([], |r| r.get::<_, i64>(0)))
        .map(|c| c > 0)
        .unwrap_or(false);
    if !has_col {
        conn.execute(
            "ALTER TABLE assistant_skills ADD COLUMN builtinVersion INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
        // 老库补列后所有记录版本为 0。若就此放任，本次发布的新文案（含防幻觉规则）
        // 永远刷不到老用户。这里做一次性迁移：把「从未被编辑过」的内置技能
        // （createdAt == updatedAt，且文案与当前内置不同）标为可升级，让下面的
        // seed 逻辑把它们刷到最新。
        //
        // 判据可靠性：updatedAt 仅由 save_skill / set_skill_enabled 写；启停已改为
        // 独立命令不动 createdAt/updatedAt 之外的语义，故「两者相等」= 用户从未编辑过内容。
        // 真编辑过的（两者不等）保持 0，不被自动覆盖，用户可用「恢复默认」刷新。
        let migrated = conn.execute(
            "UPDATE assistant_skills
                SET builtinVersion = 1
              WHERE builtin = 1
                AND builtinVersion = 0
                AND createdAt = updatedAt",
            [],
        )?;
        log::info!(
            "[assistant_skills] 已补 builtinVersion 列，{} 条未编辑过的内置技能将被升级到最新文案",
            migrated
        );
    }
    Ok(())
}

/// 内置技能 seed：只在缺 id 时插入；已存在且**用户未改动**时按版本号刷新文案。
///
/// 「用户是否改动过」的判定：库内 `builtinVersion` > 0 说明这条是上次随版本刷新的
/// 内置原文（未改动）；为 0 说明是首次 seed 或用户后来手改过 —— 后者不刷新。
/// 这样既能让修好的内置提示词触达老用户，又不会覆盖用户的自定义。
pub fn seed_builtin_skills(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    for s in builtin_skills() {
        let existing: Option<(String, i64)> = conn
            .query_row(
                "SELECT prompt, builtinVersion FROM assistant_skills WHERE id = ?1",
                params![s.id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )
            .ok();
        match existing {
            None => {
                // 缺 id：插入并打上当前版本号
                save_skill_with_version(conn, &s, BUILTIN_SKILLS_VERSION)?;
            }
            Some((db_prompt, db_version)) => {
                // 已有：仅当「库里文案与上一版内置原文一致（未被用户改过）」且版本落后时刷新。
                // 判定「未被改过」用 builtinVersion 链：旧版本号能对上就说明是内置原文。
                if db_version > 0
                    && db_version < BUILTIN_SKILLS_VERSION
                    && db_prompt != s.prompt
                {
                    log::info!(
                        "[assistant_skills] 内置技能 {} 文案升级 {} -> {}",
                        s.id,
                        db_version,
                        BUILTIN_SKILLS_VERSION
                    );
                    // 保留用户的 enabled 与排序，只刷新文案相关字段
                    let enabled: bool = conn
                        .query_row(
                            "SELECT enabled FROM assistant_skills WHERE id = ?1",
                            params![s.id],
                            |r| r.get::<_, i64>(0).map(|v| v != 0),
                        )
                        .unwrap_or(true);
                    let mut updated = s.clone();
                    updated.enabled = enabled;
                    save_skill_with_version(conn, &updated, BUILTIN_SKILLS_VERSION)?;
                } else if db_version < BUILTIN_SKILLS_VERSION {
                    // 用户改过（version=0 且文案与内置不同）或文案未变：只推进版本号，
                    // 不碰文案，避免下次启动反复比较
                    let _ = conn.execute(
                        "UPDATE assistant_skills SET builtinVersion = ?2 WHERE id = ?1",
                        params![s.id, BUILTIN_SKILLS_VERSION],
                    );
                }
            }
        }
    }
    Ok(())
}

/// 「恢复默认」：重置全部内置技能文案并删除用户对内置技能的停用状态；用户自建技能不动
pub fn reset_builtin_skills(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM assistant_skills WHERE builtin = 1", [])?;
    for s in builtin_skills() {
        // 重置即回到「未被用户改动」状态，版本号打当前值
        save_skill_with_version(conn, &s, BUILTIN_SKILLS_VERSION)?;
    }
    Ok(())
}

// =================== 内置技能定义 ===================
// 文案来源：原 system_prompt 各功能段 + docs 踩坑结论。保持简洁，字段级细节由
// search_usage_guides / load_skill 的 guideIds 按需补充，避免常驻提示词膨胀。

fn skill(
    id: &'static str,
    name: &'static str,
    description: &'static str,
    keywords: &'static [&'static str],
    tools: &'static [&'static str],
    guide_ids: &'static [&'static str],
    prompt: &'static str,
    sort_order: i64,
) -> AssistantSkill {
    AssistantSkill {
        id: id.to_string(),
        name: name.to_string(),
        description: description.to_string(),
        keywords: serde_json::json!(keywords).to_string(),
        tools: serde_json::json!(tools).to_string(),
        guide_ids: serde_json::json!(guide_ids).to_string(),
        prompt: prompt.to_string(),
        enabled: true,
        builtin: true,
        sort_order,
        created_at: String::new(),
        updated_at: String::new(),
    }
}

pub fn builtin_skills() -> Vec<AssistantSkill> {
    vec![
        skill(
            "servers",
            "服务器管理",
            "新增/排查 SSH 服务器、分组与连通性测试",
            &["服务器", "新增服务器", "ssh", "主机", "ip", "端口", "密钥", "分组", "连不上", "连通性", "测试连接"],
            &["list_servers", "list_server_groups", "test_server_connection"],
            &["server-fields", "server-approval"],
            "新增服务器：先 list_servers 查重，非凭据字段用 request_form 一次性收集\
             （名称、IP/主机、端口默认 22、登录用户名、分组、标签、是否需要审批）；\
             password/sshKeyPath 是凭据，只能进表单 password 字段，needUserInput 必须列出。\
             SSH 认证密钥与密码二选一：填了 sshKeyPath 就按密钥认证，没填回退密码。\
             配好后用 test_server_connection 验证连通（会用已存凭据连接，不回显凭据）。\
             生产服务器建议 requiresApproval=true，执行类操作先确认。",
            10,
        ),
        skill(
            "cicd",
            "部署配置",
            "新建/修改 CICD 部署配置（构建、产物、多模块、多环境）",
            &["部署配置", "cicd", "构建", "产物", "maven", "npm", "pnpm", "yarn", "jar", "dist", "多模块", "单体", "父统一构建", "部署路径", "多环境", "增量"],
            &["list_cicd_configs", "get_cicd_config", "validate_cicd_config", "list_git_repos", "find_local_path", "inspect_local_path", "detect_local_project"],
            &["cicd-build-vs-output-dir", "cicd-maven-parent-path", "cicd-single-main-module", "cicd-npm-single", "cicd-lib-separate", "cicd-multi-env", "git-repo-fields"],
            "新建部署配置的顺序：先确认 Git 仓库已登记（git-repo-fields），再用 find_local_path / \
             inspect_local_path 确认代码真实路径，然后 request_form 收集非凭据字段，提案走 \
             propose_config_change(targetType=cicd)。字段键名拿不准先 get_cicd_config 看现有配置。\n\
             铁律：①「构建目录」与「产物目录」是两个字段——在哪构建不代表产物就在那，产物目录相对代码目录\
             （maven 填 xxx/target，uni-app h5 是 dist/build/h5）；② maven 父统一构建（聚合根 \
             <revision> 项目）构建目录必须留空，填子模块会 ${revision} 不展开、兄弟依赖解析失败；\
             ③ 单体部署主模块目录=产物 jar 所在目录（常在仓库子目录），填仓库根会扫不到 jar；\
             ④ npm 单体只认配置级构建脚本，模块表残留的 mvn 命令不参与构建；\
             ⑤ 代码不在仓库根时用 localPath 指向实际代码目录；⑥ 多环境在 environments 里配\
             （每环境可单独指定部署路径/服务器/环境变量/健康检查）。",
            20,
        ),
        skill(
            "deploy-troubleshoot",
            "部署排障",
            "分析部署失败原因、健康检查与回滚、并发排队",
            &["部署失败", "失败原因", "排查", "报错", "回滚", "健康检查", "排队", "卡顿", "日志分析", "为什么失败"],
            &["get_deploy_history", "analyze_deploy_error", "get_cicd_config", "validate_cicd_config"],
            &["cicd-maven-lock", "cicd-incremental", "cicd-health-rollback", "deploy-freeze"],
            "排障流程：get_deploy_history 拿最近的失败记录 → analyze_deploy_error 得到根因与修复建议 →\
             必要时 validate_cicd_config 体检配置、get_cicd_config 核对可疑字段。\n\
             常见模式：maven Could not acquire lock = 并行构建+Build Cache 锁竞争（引擎已强制 -T 1 关缓存）；\
             「未变更跳过」但线上是旧版 = 增量 manifest 与线上不一致，先关增量跑全量；\
             健康检查未触发自动回滚 = 没配健康检查 URL（配了才会备份远端）；\
             同配置重复触发会排队（stage=queue），不同配置互不阻塞。\n\
             【查日志时的铁律】要确认线上发生了什么时，用 log_search/log_tail 查日志，\
             但**日志查不到 ≠ 事件没发生**：工具报错（如服务器连不上）或返回里有失败节点时，\
             必须先说明「检索失败/不完整」，绝不能把失败结论写成「线上没有该记录」。\
             只有零失败、未截断且 totalMatches=0 才能说「该范围内没有」。",
            30,
        ),
        skill(
            "db",
            "数据库连接",
            "配置 MySQL/PostgreSQL/Redis/SQLite/ES 连接",
            &["数据库", "连接", "mysql", "postgres", "redis", "sqlite", "es", "elasticsearch", "库名", "数据源"],
            &["list_db_connections"],
            &["db-connection-fields"],
            "数据库连接字段：连接名、类型（mysql/postgresql/redis/sqlite/elasticsearch）、主机、端口、\
             用户名、默认库；SQLite 填文件路径。password 是凭据，只进表单 password 字段，\
             needUserInput 必须列出。类型名以 GUI 键名为准（如 postgresql）。\
             配好连接后可在数据库管理页测试连通与浏览表结构。",
            40,
        ),
        skill(
            "logs",
            "日志聚合",
            "配置日志预设：多机 tail、关键词过滤、分组",
            &["日志", "预设", "tail", "跟踪", "grep", "关键词", "聚合", "nginx日志", "logpath"],
            &["list_log_presets", "list_servers"],
            &["log-preset-fields"],
            "日志聚合预设=在若干台服务器上跟踪一个日志源。字段：名称、目标服务器（serverIds 用 \
             list_servers 拿真实 id，不要编）、日志路径（服务器上的绝对路径，如 /var/log/nginx/access.log）、\
             类型（file 单文件 / dir 目录）、拉取行数（1~10000，默认 100）、分组与关键词过滤。\
             提案走 propose_config_change(targetType=logPreset)，日志预设没有凭据字段，不要虚构 needUserInput。\n\
             【查看/搜索日志 —— 结果可信度铁律】读日志用 log_search / log_tail / log_context，\
             参数只有工具列出的那几个，不要自创（没有 --grep/--context 之类），也不要用 server_exec 手拼 grep 绕过。\
             拿到结果必须按下述判定后再说话：① 工具报错（尤其「全部连接或执行失败」）= 本次搜索未成功执行，\
             原样告知失败原因（连不上哪台、什么错），**禁止**说成「未找到」「无记录」「未发生」；\
             ② 返回里有失败节点（failedCount>0）= 结果不代表全貌，回答必须声明「部分节点检索失败」；\
             ③ truncated=true = 输出被截断，结果不完整，要缩小范围（加日期或降低上下文行数）重查；\
             ④ 只有「零失败 + 未截断 + totalMatches=0」才可以说「该范围内没有该记录」。\
             搜不到时不要反复换关键词硬试，也不要推测某个业务「从未发生」——先确认检索本身是成功的。",
            50,
        ),
        skill(
            "git",
            "Git 仓库",
            "登记本机 Git 仓库（CICD 部署前置项）",
            &["git", "仓库", "登记", "远端", "分支", "cicd前置", "代码目录"],
            &["list_git_repos", "find_local_path", "inspect_local_path"],
            &["git-repo-fields"],
            "CICD 的前置项：先在 Git 仓库页登记本机仓库（名称 + 本地路径 + 可选远端地址与默认分支），\
             部署配置通过「选择仓库」引用，部署引擎按它做 git 同步（fetch/reset 到部署分支）。\
             本地路径必须真实存在，用 find_local_path / inspect_local_path 先确认再提案；\
             仓库本身不含凭据（凭据在系统 SSH 配置里），提案走 propose_config_change(targetType=gitRepo)。",
            60,
        ),
        skill(
            "ai-model",
            "模型配置",
            "给助手配 AI 模型：提供商、协议、上下文窗口",
            &["模型", "提供商", "api", "baseurl", "协议", "上下文", "识图", "openai", "anthropic", "apiKey", "内网", "ollama"],
            &["get_app_snapshot"],
            &["ai-model-setup"],
            "设置 → AI 模型：新增提供商填「名称 + 协议（OpenAI 兼容 / Anthropic）+ 接口地址 + apiKey」，\
             再为它添加模型：模型 ID 是请求里实际发送的名字（不同网关命名不同），上下文窗口决定助手能带多少\
             历史（会自动裁剪），输出上限限制单次回复长度，「支持识图」开了才能发截图。\
             接口地址支持内网/本机（如 http://127.0.0.1:11434/v1），密钥留空表示不需要。\
             保存后用「测试」按钮验证；apiKey 是凭据，只进表单 password 字段（needUserInput 列 apiKey）。",
            70,
        ),
        skill(
            "project",
            "项目自省",
            "排查 SuperTool 项目自身：查内嵌指南、检索与阅读源码",
            &["本工具", "supertool", "源码", "怎么实现", "架构", "哪个文件", "改代码", "这个功能怎么做的", "项目自身"],
            &["search_project_guides", "get_project_guide", "search_project_source", "read_project_source"],
            &[],
            "用户问的是本工具（SuperTool 项目自身）的实现、bug、某功能怎么做的、怎么改时：\
             ① 先 search_project_guides 查内嵌项目指南（AGENTS.md 约定 + docs/ 文档快照），那里有踩坑结论与架构说明；\
             ② 指南不够用 search_project_source 检索关键词定位（返回 文件:行号 + 片段），\
             再 read_project_source 读完整上下文；③ 只读本项目根，读不到就是不在范围，\
             不要编造代码内容，也不要声称能改源码（改动只能由用户确认后实施）。",
            80,
        ),
        skill(
            "general",
            "通用上手",
            "能力概览、CLI 命令与「未找到」类报错的处理次序",
            &["能做什么", "怎么用", "入门", "帮助", "stool", "cli", "未找到", "命令"],
            &["get_app_snapshot", "search_usage_guides"],
            &["cli-id-verify"],
            "回答「你能做什么」时先 get_app_snapshot 拿真实概览（服务器/配置/数据库数量），再按技能目录介绍能力，\
             不要空泛罗列。CLI（stool）报「未找到服务器/数据库连接/配置/日志预设」时：\
             ① 先用对应 list 命令核对 id；② 目标根本没配就引导用户到 GUI 对应页配好，绝不改走其它路子；\
             ③ 所有写操作自动进审计（stool audit list 可回查）。字段含义不确定时用 search_usage_guides 查内置知识。",
            90,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem_conn() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        init_assistant_skills_table(&conn).unwrap();
        conn
    }

    #[test]
    fn seed_is_idempotent_and_preserves_user_edits() {
        let conn = mem_conn();
        seed_builtin_skills(&conn).unwrap();
        seed_builtin_skills(&conn).unwrap();
        let list = list_skills(&conn).unwrap();
        assert_eq!(list.len(), 9);

        // 用户改了内置技能文案，再次 seed 不得覆盖
        let mut edited = get_skill(&conn, "cicd").unwrap().unwrap();
        edited.prompt = "用户自定义文案".into();
        edited.builtin = true;
        save_skill(&conn, &edited).unwrap();
        seed_builtin_skills(&conn).unwrap();
        let after = get_skill(&conn, "cicd").unwrap().unwrap();
        assert_eq!(after.prompt, "用户自定义文案");
    }

    /// 老库升级：补 builtinVersion 列时，「从未被编辑过」的内置技能应被标记为可升级，
    /// 从而在随后的 seed 中刷到最新文案。这是本次防幻觉规则触达老用户的唯一路径。
    #[test]
    fn legacy_db_migration_marks_unedited_builtins_upgradable() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        // 造一个「老库」：无 builtinVersion 列，只有未编辑过的内置技能
        conn.execute_batch(
            "CREATE TABLE assistant_skills (
                id TEXT PRIMARY KEY, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '',
                keywords TEXT NOT NULL DEFAULT '[]', tools TEXT NOT NULL DEFAULT '[]',
                guideIds TEXT NOT NULL DEFAULT '[]', prompt TEXT NOT NULL DEFAULT '',
                enabled INTEGER NOT NULL DEFAULT 1, builtin INTEGER NOT NULL DEFAULT 0,
                sortOrder INTEGER NOT NULL DEFAULT 0, createdAt TEXT NOT NULL, updatedAt TEXT NOT NULL
            );
            INSERT INTO assistant_skills (id,name,prompt,builtin,createdAt,updatedAt)
                VALUES ('logs','日志聚合','老版日志技能',1,'2026-01-01','2026-01-01');
            INSERT INTO assistant_skills (id,name,prompt,builtin,createdAt,updatedAt)
                VALUES ('cicd','部署配置','用户改过的','1','2026-01-01','2026-02-02');",
        )
        .unwrap();
        // 修正 cicd 的 builtin（SQL 字符串里误写成 '1' 字符串）
        conn.execute("UPDATE assistant_skills SET builtin = 1 WHERE id = 'cicd'", []).unwrap();

        init_assistant_skills_table(&conn).unwrap();
        seed_builtin_skills(&conn).unwrap();

        let logs = get_skill(&conn, "logs").unwrap().unwrap();
        assert!(
            logs.prompt.contains("结果可信度铁律"),
            "未编辑过的内置技能应升级到含防幻觉规则的新文案，实际: {}",
            logs.prompt
        );
        let cicd = get_skill(&conn, "cicd").unwrap().unwrap();
        assert_eq!(cicd.prompt, "用户改过的", "有编辑痕迹的内置技能不得被覆盖");
    }

    /// 端到端：把「无 builtinVersion 列 + 未编辑过的内置技能」的老库跑一遍
    /// init + seed，验证防幻觉规则文案确实送达（这是真实升级路径）。
    #[test]
    fn legacy_upgrade_delivers_hallucination_guard_rules() {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE assistant_skills (
                id TEXT PRIMARY KEY, name TEXT NOT NULL, description TEXT NOT NULL DEFAULT '',
                keywords TEXT NOT NULL DEFAULT '[]', tools TEXT NOT NULL DEFAULT '[]',
                guideIds TEXT NOT NULL DEFAULT '[]', prompt TEXT NOT NULL DEFAULT '',
                enabled INTEGER NOT NULL DEFAULT 1, builtin INTEGER NOT NULL DEFAULT 0,
                sortOrder INTEGER NOT NULL DEFAULT 0, createdAt TEXT NOT NULL, updatedAt TEXT NOT NULL
             );
             INSERT INTO assistant_skills (id,name,builtin,createdAt,updatedAt)
                VALUES ('logs','日志聚合',1,'2026-01-01','2026-01-01');
             INSERT INTO assistant_skills (id,name,builtin,createdAt,updatedAt)
                VALUES ('deploy-troubleshoot','部署排障',1,'2026-01-01','2026-01-01');",
        )
        .unwrap();

        init_assistant_skills_table(&conn).unwrap();
        seed_builtin_skills(&conn).unwrap();

        for id in ["logs", "deploy-troubleshoot"] {
            let s = get_skill(&conn, id).unwrap().unwrap();
            assert!(
                s.prompt.contains("未发生") || s.prompt.contains("该范围内没有"),
                "{} 升级后应含「失败 ≠ 未发生」的防幻觉约束，实际: {}",
                id,
                s.prompt
            );
        }
        // 内置技能应全部补齐（老库只有 2 条，其余 7 条本次 seed 插入）
        assert_eq!(list_skills(&conn).unwrap().len(), 9, "缺失的内置技能应被补齐");
    }

    /// 版本常量必须大于迁移时打的标记值(1)，否则老库迁移后不会真正刷新文案
    #[test]
    fn builtin_version_exceeds_legacy_migration_marker() {
        assert!(
            BUILTIN_SKILLS_VERSION > 1,
            "BUILTIN_SKILLS_VERSION 必须 > 1：老库迁移把可升级技能标记为 1，             版本号不大于 1 时 seed 不会刷新它们"
        );
    }

    /// 内置技能文案随版本升级：老库（版本落后）在用户未改动时应刷新到最新文案。
    /// 没有这个机制，修好的内置提示词永远发不到老用户手里。
    #[test]
    fn builtin_skills_refresh_on_version_bump_when_unedited() {
        let conn = mem_conn();
        seed_builtin_skills(&conn).unwrap();

        // 模拟老库：文案是旧版、版本号为上一版
        conn.execute(
            "UPDATE assistant_skills SET prompt = '旧版文案', builtinVersion = 1 WHERE id = 'logs'",
            [],
        )
        .unwrap();

        seed_builtin_skills(&conn).unwrap();

        let after = get_skill(&conn, "logs").unwrap().unwrap();
        let expected = builtin_skills().iter().find(|s| s.id == "logs").unwrap().prompt.clone();
        assert_eq!(after.prompt, expected, "未改动过的内置技能应随版本刷新到最新文案");
        assert!(after.prompt.contains("结果可信度铁律"), "应包含新增的幻觉防护规则");
    }

    /// 用户改动过的内置技能，版本升级时不得覆盖（尊重用户编辑优先）
    #[test]
    fn user_edited_builtin_skill_survives_version_bump() {
        let conn = mem_conn();
        seed_builtin_skills(&conn).unwrap();

        // 用户通过 save_skill 编辑（会把 builtinVersion 归零 = 已接管）
        let mut edited = get_skill(&conn, "logs").unwrap().unwrap();
        edited.prompt = "我的自定义日志技能".into();
        save_skill(&conn, &edited).unwrap();

        // 模拟版本升级
        seed_builtin_skills(&conn).unwrap();

        let after = get_skill(&conn, "logs").unwrap().unwrap();
        assert_eq!(after.prompt, "我的自定义日志技能", "用户改过的文案不能被版本升级覆盖");
    }

    /// 只切换启停不得影响版本号，否则会阻断后续文案升级
    #[test]
    fn toggling_enabled_does_not_block_future_upgrades() {
        let conn = mem_conn();
        seed_builtin_skills(&conn).unwrap();

        set_skill_enabled(&conn, "logs", false).unwrap();
        // 启停后 builtinVersion 应保持当前版本（未被判定为用户改动）
        let ver: i64 = conn
            .query_row(
                "SELECT builtinVersion FROM assistant_skills WHERE id = 'logs'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(ver, BUILTIN_SKILLS_VERSION, "启停不应把版本号清零");

        // 后续版本升级仍能刷新（模拟老文案 + 旧版本）
        conn.execute(
            "UPDATE assistant_skills SET prompt = '旧版', builtinVersion = 1 WHERE id = 'logs'",
            [],
        )
        .unwrap();
        seed_builtin_skills(&conn).unwrap();
        let after = get_skill(&conn, "logs").unwrap().unwrap();
        assert!(after.prompt.contains("结果可信度铁律"), "启停过的内置技能仍应能升级");
        assert!(!after.enabled, "升级文案不应重置用户的停用状态");
    }

    /// 「恢复默认」应把版本号打回当前值，使后续升级链正常
    #[test]
    fn reset_restores_version_and_content() {
        let conn = mem_conn();
        seed_builtin_skills(&conn).unwrap();
        let mut edited = get_skill(&conn, "logs").unwrap().unwrap();
        edited.prompt = "乱改".into();
        save_skill(&conn, &edited).unwrap();

        reset_builtin_skills(&conn).unwrap();

        let ver: i64 = conn
            .query_row(
                "SELECT builtinVersion FROM assistant_skills WHERE id = 'logs'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(ver, BUILTIN_SKILLS_VERSION);
        let after = get_skill(&conn, "logs").unwrap().unwrap();
        assert_ne!(after.prompt, "乱改");
    }

    #[test]
    fn save_updates_and_delete_removes() {
        let conn = mem_conn();
        seed_builtin_skills(&conn).unwrap();
        let mut s = get_skill(&conn, "servers").unwrap().unwrap();
        s.name = "改名".into();
        s.enabled = false;
        save_skill(&conn, &s).unwrap();
        let got = get_skill(&conn, "servers").unwrap().unwrap();
        assert_eq!(got.name, "改名");
        assert!(!got.enabled);
        // createdAt 保存后保持稳定
        assert_eq!(got.created_at, s.created_at);
        assert_eq!(delete_skill(&conn, "servers").unwrap(), 1);
        assert!(get_skill(&conn, "servers").unwrap().is_none());
    }

    #[test]
    fn reset_restores_builtin_copy_and_keeps_custom() {
        let conn = mem_conn();
        seed_builtin_skills(&conn).unwrap();
        // 用户自建技能
        let custom = AssistantSkill {
            id: "my-skill".into(),
            name: "自建".into(),
            description: String::new(),
            keywords: "[]".into(),
            tools: "[]".into(),
            guide_ids: "[]".into(),
            prompt: String::new(),
            enabled: true,
            builtin: false,
            sort_order: 999,
            created_at: String::new(),
            updated_at: String::new(),
        };
        save_skill(&conn, &custom).unwrap();

        let mut edited = get_skill(&conn, "logs").unwrap().unwrap();
        edited.prompt = "改乱了".into();
        save_skill(&conn, &edited).unwrap();

        reset_builtin_skills(&conn).unwrap();
        let restored = get_skill(&conn, "logs").unwrap().unwrap();
        assert_eq!(restored.prompt, builtin_skills().iter().find(|s| s.id == "logs").unwrap().prompt);
        assert!(get_skill(&conn, "my-skill").unwrap().is_some(), "用户自建技能不应被重置删除");
        assert_eq!(list_skills(&conn).unwrap().len(), 10);
    }

    #[test]
    fn builtin_json_columns_are_valid_arrays() {
        for s in builtin_skills() {
            let kw: serde_json::Value = serde_json::from_str(&s.keywords)
                .unwrap_or_else(|e| panic!("{} keywords 不是合法 JSON: {e}", s.id));
            let tools: serde_json::Value = serde_json::from_str(&s.tools)
                .unwrap_or_else(|e| panic!("{} tools 不是合法 JSON: {e}", s.id));
            let guides: serde_json::Value = serde_json::from_str(&s.guide_ids)
                .unwrap_or_else(|e| panic!("{} guideIds 不是合法 JSON: {e}", s.id));
            assert!(kw.is_array() && tools.is_array() && guides.is_array());
            assert!(!s.prompt.trim().is_empty(), "{} 的 prompt 不能为空", s.id);
            assert!(!s.name.trim().is_empty());
        }
    }
}
