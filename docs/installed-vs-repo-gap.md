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

## 一个提醒

如果你的日常使用依赖 v7.32.2 的某些行为，直接升级可能带来变化。
建议先看 93 个提交里是否有破坏性改动（本次未逐一核对）。