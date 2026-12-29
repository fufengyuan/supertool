# SuperTool Lite 二期交付报告（M6–M8 / 0.2.0）

日期：2026-12-28 · 包：`supertool-lite 0.2.0 amd64` · 与正式版 `super-tool 7.111.11` 共存

## 1. 二期功能总览

| 里程碑 | 功能 | 验证 |
|---|---|---|
| M6 | 终端运维深化：SFTP 浏览/上传/下载、回滚搜索高亮跳转、断线重连提示、命令片段（仅填入不回车）、Tab 重命名与 host:port 标识 | 37→39 单测；本地 sshd 真实下载 28 字节；`m6-fix-snippets.png` |
| M7 | 数据库深化：服务端子查询分页（100/500/1000）、按需 COUNT、保守只读保护、表结构浏览、历史/收藏独立库、当前页 CSV 导出（BOM） | 45 单测；10 万行压测；第 50 页截图 |
| M8 | AI 工具确认闭环（白名单只读、用户确认后执行、结果回灌模型）、`MessageScroller` 变高虚拟化长对话、会话历史持久化、0.2.0 打包安装复测 | 51 单测（含两轮 Mock SSE 回灌集成）；`m8-ai-tool-confirmed.png` |

## 2. 测试数字

- `cargo test -p desktop-gpui --offline`：**51 passed / 0 failed / 2 ignored**（2 个 ignored 为 10 万行压测专用脚本）。
- core 相关无回归：`database` 18/18、`todo` 13/13、`ssh` 27/27、`pty_stream` 2/2。
- 新增测试覆盖：服务器脱敏字段断言、工具白名单与确认门控、tool 消息配对防悬挂、Mock SSE 两轮回灌、会话持久化重开、CSV 转义、分页包装、只读拦截绕过样本、片段无 `\r`、SFTP 权限格式化。

## 3. 数据库 10 万行改造前后对比（M7）

| 指标 | 旧方式整表 `LIMIT 100000` | M7 分页（500 行/页 × 10 页） |
|---|---|---|
| 耗时 | 2539 ms | 均值 14 ms / 中位 11 ms |
| RSS 增量 | +199 MB | +5 MB（独立进程纯分页） |
| COUNT(*) | — | 4 ms（按需） |

## 4. AI 工具白名单与安全设计

- **白名单 4 个纯只读工具**：`list_todos`（可选 status 过滤、精简字段）、`list_servers`（严格脱敏，单测断言 `password`/`sshKeyPath`/`privateKey` 等敏感键绝不出现）、`get_overview_stats`（复用 M4 统计逻辑）、`query_database_readonly`（仅已登记 SQLite 连接，复用 M7 只读检查器，强制 LIMIT 50）。
- **确认门控**：模型返回 `ToolCall` 后渲染「待确认（未执行）」卡片 + 「确认执行」「拒绝执行」按钮；**未点击前后台执行次数为 0**（协议请求历史也不含 tool 消息）。非白名单工具直接返回「不支持的工具，已拒绝」。
- **结果回灌**：确认后经 `CoreBridge` 后台执行白名单函数，结果截断 ≤4000 字符，用 `ChatMessage::tool(call_id, name, result)` 回灌协议历史，自动发起下一轮 `stream_completion` 由模型流式总结。
- **拒绝与防悬挂**：拒绝时回灌 `{"rejected": true}` tool 消息并触发模型简短回应；用户下次新发消息时 `build_chat_messages` 会对任何残留 Pending 工具补齐拒绝 tool 消息，确保 OpenAI 协议不出现悬挂 `tool_calls` 导致 API 400（单测覆盖）。
- **防死循环**：每轮用户提问最多 3 次连续工具回灌（`MAX_TOOL_ROUNDS=3`），达上限明确提示并停止自动续调。
- **长对话虚拟化**：采用 gpui-kit 1.1 `MessageScroller`（变高虚拟列表 + tail following + 回到最新按钮），保留思考区/工具卡片/代码块/表格渲染；40ms `StreamThrottle` 合并 delta，不逐 token 重建历史。
- **会话持久化**：`<Lite 数据目录>/lite_ai_sessions.db`（`ai_sessions`/`ai_messages`），支持新建、列表（更新时间倒序、标题取首条用户消息前 20 字）、切换恢复、二次确认删除级联；**自定义端点 API Key 仅存内存，不落库**。

## 5. 0.2.0 打包安装与性能复测

- Release：`cargo build --release -p desktop-gpui`（`/tmp/gpui-m8-release.log`，`BUILD_EXIT=0`），二进制 58 MB。
- deb：`/home/fufy/workspace/supertool/desktop-gpui/dist/SuperTool-Lite-0.2.0-linux-amd64.deb`（13 MB），`dpkg -i` 升级成功，`dpkg -l supertool-lite` 为 `ii 0.2.0`；`super-tool 7.111.11` 仍 `ii`。
- 复测（默认 `/home/fufy/.supertool-lite`，3 次冷启动到窗口 map 中位数）：

| 指标 | 0.1.0 (M5) | 0.2.0 (M8) | 变化 |
|---|---|---|---|
| 启动到窗口 map 中位数 | 383.9 ms | **478.0 ms**（首次冷页缓存 3159ms，后两次 446/478ms） | +94 ms，仍是亚秒级 |
| 稳定空闲 RSS 中位数 | 117.9 MB | **124.0 MB** | +6.1 MB（M6–M8 面板/会话库） |
| 空闲 CPU | 0.1% | 0.1% | 持平 |
| 硬件渲染 | Intel ADL-N Vulkan (`/dev/dri/renderD128`) | 同左 | 非 lavapipe |

- 确认无 panic、不占 14200/49152/49154；测试进程与本地临时 sshd 已关闭。

## 6. 截图索引

- `desktop-gpui/screenshots/m6-fix-snippets.png`：片段仅填入未执行 + Tab 下划线高亮
- `desktop-gpui/screenshots/m7-1-paging-schema.png`、`m7-2-history-csv.png`、`m7-3-page50.png`
- `desktop-gpui/screenshots/m8-ai-tool-pending.png`：待确认工具卡片（确认/拒绝按钮）
- `desktop-gpui/screenshots/m8-ai-tool-confirmed.png`：工具「已执行」+ 真实待办结果回灌 + 模型中文 Markdown 总结
- `desktop-gpui/screenshots/m8-release-0.2.0.png`：0.2.0 release 默认隔离库实跑

## 7. 已知限制与剩余风险

1. **真实系统中文输入法（fcitx5/ibus）候选框定位仍需用户亲自敲字验证**；代码层已保证 preedit 不写入 PTY。
2. **AI 工具仅白名单只读**；不支持写操作/命令执行；真实模型需自行配置且自动化只跑本地 Mock SSE。
3. **MySQL/PG 未连真实例**：仅 SQL 生成与方言路径兼容，SQLite 实跑验证。
4. **CSV 仅导出当前页**；NULL 以 `\N` 表示；带 UTF-8 BOM。
5. **BLOB 启发式识别**（偶数长 ≥8 全 hex 字符串按 BLOB 摘要展示）；10 万行分页已解决一次性 JSON 瓶颈，但超出单页的上限仍需翻页。
6. **长对话清单**：`MessageScroller` 变高虚拟化，数百条消息顺滑；超长（数千条）对话可进一步配合会话分片加载。
7. **平台边界**：无托盘图标、自动更新、单实例锁；Linux Wayland 全局快捷键/置顶取决于合成器策略；不接远控 30fps、lanchat 音视频通话、图片 Canvas、40+ DevTools。

## 8. 给用户的三分钟体验指引

1. 应用菜单搜「SuperTool Lite」或运行 `/usr/bin/supertool-lite`；默认数据目录 `~/.supertool-lite`，「设置」页可二次确认后把生产库只读快照导入 Lite（重启生效，绝不写生产库）。
2. **AI 工具确认**：打开「AI 助手」点「工具确认闭环」，发送 `/agent 查看待办并总结` → 卡片显示「待确认（未执行）」→ 点「确认执行」→ 看到真实待办结果和执行总结；点「拒绝执行」则安全终止。
3. **数据库与收藏**：「数据库」选本地 SQLite 连接 → 表名旁「查询」→ 分页栏翻页/统计总行数/导出当前页 CSV；点「收藏」命名保存常用 SQL，点「历史」回填。
4. **SFTP 与片段**：「服务器」连接本地测试 sshd → 终端页头「SFTP」浏览/下载/上传；「片段」点击只填入命令，按 Enter 才执行。
