pub fn print_guide() {
    println!(
        "\n  SuperTool CLI v{} 使用指南\n",
        env!("CARGO_PKG_VERSION")
    );
    println!("  📦 JSON 结构化输出：全局 --json 或各命令 -j（envelope: {{\"ok\":true,\"data\":...}}）");
    println!("  🤖 AI 接入：stool mcp serve 启动 MCP server（Claude Code/Cursor 直接调用）");
    println!("  📜 操作审计：写操作自动落库（参数脱敏），stool audit list 可查\n");
    // ★ 退出码是给脚本/AI 的**机器可读失败信号**，此前 guide 完全没提。
    //   AI 只能靠解析 stderr 文本来判断失败类型 —— 而文案会变、
    //   且不同错误的重试价值完全不同。这里把契约写明。
    println!("  ⚙️  退出码（供脚本/CI 判断，JSON 模式下 error.code 同值）：");
    println!("     0 成功   1 业务错误   2 参数错误(含 --expect-name 名称不符)   3 需 GUI 审批   4 连接失败(可重试)   5 高危命令拦截");
    println!("     · 4 与 1 的区别很关键：**连接层失败重试可能就好**，业务错误重试也没用；");
    println!("     · 3 表示该操作被审批门禁拦下，需要用户到 GUI 确认后重试；");
    println!("     · 5 是危险命令黑名单拦截，不要重试，改由用户确认执行（错误里会给出替代写法）。\n");
    // ★ 审批资源的 CLI 可见性（2026-11-10 用户明确要求）：
    //   开关的目的是「只允许 GUI 操作」；列表里还展示 id 只会让 AI 白跑一轮被拒。
    println!("  🔒 审批资源（服务器 / 数据库连接 / CICD 配置勾选「需审批」后）：");
    println!("     · 不出现在任何 list 输出（隐藏数量打到 stderr），也不能按 id 操作（exit 3）；");
    println!("     · 只能到 GUI 操作；**日志查询不受影响**：stool log 仍可查（含绑定这些服务器的预设）。\n");
    // ★ 这两条是 2026-10 真实翻车换来的：AI 用 head 截断输出后断言
    //   「列表里没有该条目」，于是拿错 id 去部署 —— 观察不完整被当成了结论。
    println!("  🚫 反模式（踩过的坑，别再犯）：");
    println!("     · 截断输出（| head / | tail）不能用来断言「没有 / 不存在」：先全量或 --out 落盘再数条数；");
    println!("     · 输出里的总数（共 N 条）必须与你数到的条数对上，对不上就是没看全，不能下否定结论；");
    println!("     · 结论标注证据类型：数据看到 / 日志看到 / 代码读到 / 我推测 —— 四者不可混写成事实。\n");
    println!("  任务管理:");
    println!("    stool todo add '任务' [-p high] [-d 2025-01-31] [-t 标签]");
    println!("    stool todo list [-j] [-l 10]       stool todo search '关键词' [-j]");
    println!("    stool todo complete <id>            stool todo stats [-j]");
    println!("  服务器管理:");
    println!("    stool server list [-j]              stool server exec <id> 'cmd'");
    println!("    stool server health <id> [-j]       stool server diagnose <id> [-j]");
    println!("    stool server read <id> <path>       stool server ls <id> [--path /dir]");
    println!("    stool server download <id> <remote> stool server mkdir <id> <path>");
    println!("    stool server upload <id> <local> <remote>  (目录自动递归上传)");
    println!("    stool server java-ps <id> [-j]");
    println!("  CI/CD 部署:");
    println!("    stool cicd list [-j] [--filter 关键词] [--group 分组] [--verbose] [--out 文件]");
    println!("    stool cicd status <id> [-j]             ← 核对 localPath / 仓库 / 目标服务器");
    println!("    stool cicd deploy <id> [--expect-name 名称] [--stream] [-b 分支] [-e 环境]");
    println!("    stool cicd rollback <id> <ver>          stool cicd history <id> [--status success]");
    println!("    · 要 id 先用 --filter 精确缩到一条（别用 grep|head 组合）；");
    println!("    · deploy 请带 --expect-name 断言名称：不符即 exit 2、一条部署记录都不建，并列出相近条目；");
    println!("    · deploy 会在发起前回显 id/名称/本地路径/仓库/分支/目标服务器 —— 逐项核对再放行；");
    println!("    · list -j 不要用 head 截：JSON 半截会 parse 失败，需要可校验副本用 --out 落盘。");
    println!("  数据库:");
    println!("    stool db list [-j]                  stool db query -d <id> 'SQL' [-j]");
    println!("    stool db redis -d <id> keys '*'     stool db redis -d <id> ttl <key>");
    println!("  Git 管理:");
    println!("    stool git list [-j]                 stool git status --path <repo> [-j]");
    println!("    stool git log --path <repo>         stool git branches --path <repo>");
    println!("    stool git pull --path <repo>        stool git push --path <repo>");
    println!("  日志管理:");
    println!("    stool log list [-j]                 stool log search <id> 'keyword'");
    println!("    stool log search <id> 'kw' --days 7 --summary     最近 7 天：只看每天命中行数（大窗口首选，不会截断）");
    println!("    stool log search <id> 'kw' --days 7 --match-only  最近 7 天：只要命中行，不要上下文");
    println!("    · -l 是「命中行前后各几行上下文」，不是条数；--days 上限 365，超了直接报错；");
    println!("    · 大窗口别用默认 -l 50：会撞 1MB 单命令输出上限被截断，结果不完整。");
    println!("    stool log search <id> 'kw' --date 2026-08-06   历史轮转日志");
    println!("    stool log search <id> 'kw' --days 7            最近 7 天");
    println!("    stool log search <id> '购卡|PrepaidCard'        多关键词 OR");
    println!("    stool log search <id> 'ERROR.*timeout' -E      正则匹配");
    println!("    stool log tail <id> [-l 100]");
    println!("  MFA 管理:");
    println!("    stool mfa list [-j]                 stool mfa add '名称' <secret>");
    println!("    stool mfa code <id|序号>            stool mfa parse-uri <otpauth://...>");
    println!("  笔记管理:");
    println!("    stool note list [-j]                stool note add '标题' [--content 内容]");
    println!("    stool note update <id> [--title x]  stool note delete <id>");
    println!("    stool note groups [-j]              stool note add-group '名称'");
    println!("  记账管理:");
    println!(
        "    stool accounting list [-j]          stool accounting add <金额> --type 支出 --category 服务器"
    );
    println!("    stool accounting stats [-j]         stool accounting trend [-j]");
    println!("    stool accounting categories [-j]    stool accounting budgets [-j]");
    println!("  周报管理:");
    println!("    stool weekly list [-j]              stool weekly show <id>");
    println!("    stool weekly save '标题' --content '内容'");
    println!("  Nginx 管理:");
    println!("    stool nginx list [-j]               stool nginx add '名称'");
    println!(
        "    stool nginx fetch <server_id> <path> stool nginx deploy <server_id> <path> <content>"
    );
    println!("    stool nginx versions <preset_id>");
    println!("  数据备份:");
    println!(
        "    stool backup export [--output path]  stool backup import <file> [--mode merge|replace]"
    );
    println!("    stool backup export-csv");
    println!("  操作审计:");
    println!("    stool audit list [-j]               stool audit list --actor ai [--result failed]");
    println!("  MCP 接入:");
    println!("    stool mcp serve [--name stool]      stool mcp list-tools");
    println!("\n  直连 supertool-core 共享库，零 UDS/HTTP 依赖，完全独立运行");
}
