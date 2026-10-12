# 安装版与仓库的版本差距（2026-10-13 实测）

> 实测发现：**日常使用的 stool 比仓库落后 93 个提交。**

## 数据

    安装版  /usr/local/bin/stool   SuperTool CLI v7.32.2   21.2 MB   Oct 8 10:25
    仓库    7.60.2                82.6 MB（dev 构建）      Oct 13 03:13

    差异提交数：93（28 fix · 26 feat · 20 docs · 6 test · 6 docs）

功能对照（抽一项可验证的）：

    安装版 audit list --help  →  无 --actor-name
    dev 版 audit list --help  →  有 --actor-name（2026-10-13 新增）

## 影响

1. **10 月 8 日以来的 28 个修复都没生效** —— 包括本日新增的三个
   （审计操作者身份、MCP cicd_list 崩溃、测试编译失败）。
2. 26 个新功能（图像处理、部署分组管理等）同样未生效。
3. 我在会话中做的 MCP 实测，用的是 dev 构建（target/debug/stool），
   **与你日常使用的不一致** —— 这一点必须说明。

## 安装方式（未执行，涉及改动系统）

    ./build.sh pkg native      # package.json: build:pkg
    ./build.sh pkg arm64
    ./build.sh pkg x64
    详见 docs/build-packaging.md

**未擅自执行的原因**：这会替换 /usr/local/bin/stool（系统级安装），
属于影响你日常工具的操作，应由你决定时机（可能有意暂缓更新）。

## 破坏性改动核对（已做，结论：无）

方法：取 10/8 之前的最后一个提交（22403f5a）作为基准，
对比新旧版的 CLI 命令集合与数据库 schema。

    命令变体数    旧 140  →  新 145
    消失的命令    **0**（无删除）
    新增的命令    AcmeCheck / Issue / Renew / Sync / Targets（nginx+ACME 新能力）

    cli/src/types.rs 的净变化   +53 / −1
    （那 1 行删除经核对是本次会话改的注释，不是命令定义）

    数据库 DDL   无 DROP / ALTER / DELETE FROM
    （db/mod.rs 与 cicd_tables.rs 的改动均为新增表/列）

**结论：升级只增不减，无需数据迁移。**

顺带确认：新增的 5 个命令都是 nginx 相关，
与 v7.32.2 的既有用法无冲突。

## 仍需你决定

虽然核对无破坏性，但替换 /usr/local/bin/stool 属于影响你日常工具的
系统级操作，仍应由你决定时机（例如：是否需要先备份当前二进制）。