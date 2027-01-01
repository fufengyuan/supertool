# G13-settings-ai-skills 研发补测记录

隔离环境：`/tmp/lite-G13-settings-ai-skills`（`data/`、`home/`、`xdg-*`），隔离库 `data/supertool.db`，`data/lite_settings.json` 设为 `{"theme":"aurora","light_theme":true}`（浅色极光）。
独立 Xephyr `:1028`（1440×900），自测运行必须 `unset WAYLAND_DISPLAY`、`XDG_SESSION_TYPE=x11`、`DISPLAY=:1028`，否则 GPUI 会连宿主 Wayland。
二进制：`/home/fufy/workspace/supertool/.parallel-wt/G13-settings-ai-skills/target/debug/desktop-gpui`，通过 `SUPERTOOL_LITE_P4_DEMO=settings-ai` 直达「设置 → AI 模型」。
未触碰生产库 `~/.supertool/supertool.db`、正式版、其他槽位显示号/进程/端口，未打包/安装 deb，未 commit/push/merge。

## 实现内容（`desktop-gpui/src/settings_view.rs`）
- 在「设置 → AI 模型」页末尾新增「助手技能」卡（对齐 `AssistantSkillsSettings.vue`，位置对齐 `AiModelSettings.vue` 末尾）：
  - 列表读取 core `assistant_list_skills` 真实数据：名称、ID、描述（空则回退 prompt，折叠空白截断）、触发关键词、内置/自定义徽标、启用/已停用状态、启停 Switch、编辑/删除按钮；加载中与空态提示（空态文案同原版）。
  - 新增/编辑居中 Modal：全字段（名称*、ID 留空自动生成/内置禁用、描述、触发关键词、提示词全文* 多行 Textarea、关联工具、关联知识条目 id、启用 Switch），prefill 全字段重置回填（含 Textarea 专用 pending 队列，避免跨弹窗串值）；本地校验名称/提示词非空；保存调用 `assistant_save_skill` 真实落库并刷新，错误在弹窗内显示。
  - 删除确认居中弹窗（内置技能提示可用「恢复默认」找回；取消/×不删）。
  - 恢复默认确认居中弹窗：提示仅影响内置技能、用户自建不受影响；确认调用 `assistant_reset_builtin_skills` 并用返回列表即时刷新。
  - 启停 toggle **只调用** `assistant_set_skill_enabled`（独立命令），绝不调用 `save_skill`。
- 修复实机发现的问题：设置页原把 `render_modals` 放在带 `overflow_y_scrollbar` 的根容器里，技能列表变高后弹窗按整页滚动内容居中，导致弹窗落在视口外（底部按钮不可见）。已将滚动内容包入内层 `settings-scroll`，弹窗仍相对设置页内容区绝对定位但改为相对视口居中（截图 06 验证居中、取消/× 均在屏内）；同时惠及设置页既有弹窗。

## core 行为核对（只读核对，未改 core）
- `core/src/db/assistant_skills.rs::set_skill_enabled` 仅 `UPDATE assistant_skills SET enabled = ?2, updatedAt = ?3 WHERE id = ?1`，不改 `builtinVersion`。
- 既有单测 `toggling_enabled_does_not_block_future_upgrades` 断言启停后 `builtinVersion == BUILTIN_SKILLS_VERSION` 且后续版本升级仍可刷新文案、保留停用状态；`assistant_skills_ops::assistant_set_skill_enabled` 直接封装该方法。
- 本 UI 的 `toggle_skill` 只调用 `core.assistant_set_skill_enabled(&id, enabled)`（代码中技能保存路径在 `save_skill_form`，两者完全分离）。

## 隔离实机 + 隔离库逐项验证（截图在 `/tmp/lite-G13-settings-ai-skills/shots/`）
- **列表真实数据**：进入设置 AI Tab，9 条内置技能从库中加载并展示（截图 05/06）；随后新增自定义行显示「自定义」徽标（13/16）。
- **新增技能全字段落库**：新增 `id=qa-g13-skill`，填 name/description/keywords `qa-g13, QATest`/prompt 两行/关联工具 `List_CICD_Configs, Get_CICD_Config`/guideIds `cicd-build-vs-output-dir, guide-two`，启用开关关闭后保存。直接查库：
  - `name=QA-G13-Skill`, `description=QA-G13 description`, `keywords=["qa-g13","QATest"]`, `tools=["list_cicd_configs","get_cicd_config"]`（按原版转小写）, `guideIds=["cicd-build-vs-output-dir","guide-two"]`, `prompt="QA-G13 prompt line1\nline2"`（多行真实换行）, `enabled=0`, `builtin=0`, `sortOrder=500`, `builtinVersion=0`；总行数 9→10；保存后弹窗关闭并即时刷新。
- **编辑 prefill 不串值 + 更新**：点编辑该技能，弹窗完整回填全部字段（含多行 prompt、小写 tools、guideIds、启用关闭，截图 14）。改名 `QA-G13-Edited`、关键词 `qa-g13, QATest`、启用打开后保存：
  - 同 `id` 更新（行数仍 10），`createdAt` 保持不变，`name=QA-G13-Edited`, `keywords=["qa-g13","QATest"]`, `enabled=1`, `updatedAt` 刷新。
  - 另：编辑内置 `logs` 后取消/点 ×，弹窗关闭且库内 `logs` 的 `updatedAt`/`prompt`/`builtinVersion` 均未变（截图 21/23/24），确认取消/× 不落库。
  - 编辑内置技能时 ID 输入框禁用（灰色，截图 21）。
  - 关闭编辑后重新点「新增技能」，全字段为空仅占位符（无上次编辑残留，截图 26）。
- **校验**：空表单保存显示「名称不能为空」且不关闭（截图 27）；只填名称保存显示「提示词全文不能为空」且不关闭（截图 32）；取消后行数不变。
- **启停独立命令语义**：对内置 `servers` 点开关停用 → 库 `enabled=0, builtinVersion=2`（刷新后行显示开关关 + 「已停用」徽标，截图 12）；再启用 → `enabled=1, builtinVersion=2`。`builtinVersion` 未被清零，仍可随版本升级。
- **恢复默认（仅内置，自建不受影响）**：先把内置 `logs` 编辑为 `description=TEMP-EDIT-G13`（库 `builtinVersion=0`）并停用（`enabled=0`），点「恢复默认」先取消 → 库仍 `TEMP-EDIT-G13 / version=0 / enabled=0`；再确认恢复 → `logs` 恢复内置默认文案（`配置日志预设：多机 tail、关键词过滤、分组`）、`builtinVersion=2`、`enabled=1`；自建 `qa-g13-skill` 仍在且字段未变（总行数 10）。截图 35/36。
- **删除确认**：对内置 `logs` 点删除，弹窗提示含「内置技能删除后可用「恢复默认」找回」，取消后仍在（截图 39）；对自建 `qa-g13-skill` 点删除 → 取消后仍在；再点删除确认 → 库中该行消失，总行数 10→9（截图 40）。
- **空态 + 从空恢复**：清空隔离库 `assistant_skills` 后点 AI Tab 刷新，显示「还没有技能，点「恢复默认」找回内置技能。」（截图 49）；点「恢复默认」确认后 9 条内置全部回填（`builtin=1, builtinVersion=2, enabled=1`，截图 51）。
- **重进回显**：新增并保存 `qa-g13-persist`（`description=Persist desc`, `keywords=["persist","QA"]`, `prompt=persist prompt`），停用该行（库 `enabled=0`），杀掉进程后用同隔离数据目录重启，再进 AI Tab 滚动到底：该行仍显示「自定义」+「已停用」徽标、开关关闭、描述/关键词一致（截图 46/47）。
- **浅色检查**：所有弹窗/行/徽标/按钮在 `theme=aurora` 下白底深字，无硬编码深色块；内置徽标浅主色底主色字、自定义徽标浅灰底、已停用徽标浅灰底深字、删除按钮危险红可读。
- 备注：xdotool 直接注入中文 keysym 在本环境未生效，故测试输入用 ASCII 文本；中文渲染/回填通过内置技能真实中文数据验证，输入控件统一使用 `InputState`/`TextareaState`（与原版 AI 表单同组件），非本功能逻辑缺陷。

## 自测结果
- `cargo test -p desktop-gpui --offline`：**219 passed / 0 failed / 3 ignored**（含新增 `skill_helpers_match_original_list_semantics`、`skill_summary_truncates_and_falls_back_to_prompt`）。
- `cargo build -p desktop-gpui --offline`：成功，`target/debug/desktop-gpui`（mtime 晚于源码）。
- 已停止本槽位启动的 desktop-gpui 与 Xephyr `:1028`，释放显示号。

## 改动文件
- `desktop-gpui/src/settings_view.rs`（技能管理 UI + 弹窗视口居中修复 + 2 个辅助函数单测）
- `desktop-gpui/qa-notes/G13-settings-ai-skills.md`（本证据文件）
- 未改 core、bridge/ai_state、共享 state、shell/main/Cargo、共享文档；未 commit/push/merge；未打包 deb。
