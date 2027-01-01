# G04-notes 研发浅色补测与缺陷修复证据

功能：笔记模块（`desktop-gpui/src/notes_view.rs`，原版对照 `src/views/notes/NoteManager.vue`）
工作区：`/home/fufy/workspace/supertool/.parallel-wt/G04-notes`（分支 `lite-align/G04-notes`）
改动范围：仅 `desktop-gpui/src/notes_view.rs`（188 插入 / 39 删除）与本证据文件；未改共享文档/共享 state/shell/main/Cargo；未 commit/push/merge；未打包 deb。

## 隔离环境与构建

- 环境变量：`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-G04-notes/data`，`HOME=/tmp/lite-G04-notes/home`，`XDG_CONFIG_HOME`/`XDG_DATA_HOME`/`XDG_CACHE_HOME` 隔离在 `/tmp/lite-G04-notes/xdg-*`；`unset WAYLAND_DISPLAY`、`XDG_SESSION_TYPE=x11`。
- 独立 Xephyr `:1019`（1440×1000，自测结束已终止并释放显示号），未使用 `:1016/:1017/:1018` 或其它槽位进程/端口，未触碰生产库 `~/.supertool/supertool.db` 与用户已打开的 Lite 进程。
- 浅色主题：`/tmp/lite-G04-notes/data/lite_settings.json` 设置 `"theme": "aurora", "light_theme": true`。
- 启动钩子：`SUPERTOOL_LITE_P4_DEMO=notes`（`shell.rs` 既有 demo，未修改）。
- 被测二进制：`/home/fufy/workspace/supertool/.parallel-wt/G04-notes/target/debug/desktop-gpui`
  - `cargo build -p desktop-gpui --offline` 成功；源码 `notes_view.rs` mtime 07:46，二进制 mtime 07:48（晚于全部源码）。
  - `cargo test -p desktop-gpui --offline`：**197 passed; 0 failed; 3 ignored**（最终代码全绿）。

## 本轮发现并修复的真实缺陷（均在 notes_view.rs）

1. **分组栏控件在分组较多时溢出窗口右侧、创建/重命名按钮不可点（真实交互缺陷）**
   - 复现：浅色实机造 4+ 分组后点「新建分组」，行内输入/创建/取消行被推到 x>1280 裁出窗口，取消按钮点不到；重命名长名分组同样可能超出。
   - 修复：分组 Tab 条（`notes-group-bar`）增加 `.flex_wrap()`（对齐 Fluent 2 可访问性；仅溢出时换行，常规 2–3 分组仍单行）。实测 6 个分组时自动换两行，行内创建行的输入/「创建」/「取消」全部可见可点：`55-create-typed.png`、`56-create-cancel-btn-ok.png`（取消不落库）、`57-group-created-wrap.png`（创建后隔离库多出 NewWrap 且自动切入该分组）。
2. **浅色主题多处低对比 / 白底浅字**
   - 实际截图检查发现：激活分组 Tab（aurora 主色 `#0ea5e9` 上白字 + 浅蓝计数胶囊）对比不足；主按钮（新建笔记/插入/创建/保存）白字在浅青主色上发虚；源码切换按钮「富文本」用 `primary_c()` 浅青小字；置顶星 `#fbbf24` 在白底发淡；卡片日期/预览、空态文字/图标、编辑器 placeholder、引用文字、删除弹窗消息等用 `base_content` 低透明度叠加后在白底发灰；删除确认按钮红字对比偏低；分组行内取消沿用 `.ghost()` 在浅色 hover 会变主题紫实心块。
   - 修复（仅本页 helper，不动共享 `theme.rs`/`ui_style.rs`）：
     - `on_primary_fg()` / `primary_btn()`：按主色亮度与对比度动态选深/白前景（aurora `#0ea5e9` 改深色 `#0b1220`）；激活 Tab 文字与计数胶囊背景同步适配，主按钮文字/图标清晰。
     - `soft_fg(alpha)`：浅色下把低透明度前景映射到 `#5b6b80` / `#475569` 等高对比中性色，同时保持深色主题原样；替换日期、预览、空态、placeholder、引用、删除弹窗消息、搜索/删除图标等处。
     - `accent_fg_c()`：浅色下「富文本」激活态改深色 `#0369a1`；`star_c()`：浅色置顶星改 `#b45309`；`danger_btn()`：浅色错误/删除按钮文字改 `#b91c1c`；错误提示用 `error_fg()`。
     - 分组创建/重命名与删除弹窗的取消按钮 `.ghost()` → `.secondary()`，避免浅色 hover 出现紫色实心块。
     - 错误提示原在页面最底部 11px 小字，改为 header 下方统一样式错误横幅（浅红底 + 深红字，id `notes-error`）。
   - 实测截图：`84-final-seeded-list.png`、`90-final-list.png`、`91-final-rich.png`、`92-final-source.png`、`93-final-link-bar.png`、`94-final-link-preview.png`、`60-delete-modal-fixed.png`、`73-delcheck-modal.png`、`78-card-delete-modal.png`、`102-final-group-rename-row.png`、`105-final-group-delete-modal.png`、`115-empty-final.png`；全部白底卡片深字、无硬编码深色块、无白底白字。
3. **Markdown 富文本预览缺陷：单星号/下划线斜体与 `<u>` 标签直接显示字面量；空标签链接插入后预览不可见**
   - 复现：内容 `*italic*` 在富文本预览显示 `*italic*`；工具栏下划线生成的 `<u>...</u>` 在预览显示 HTML 标签；列表预览同样显示 `<u>`；无选区插入链接生成 `[](url)` 后预览区什么都不显示。
   - 修复：`strip_inline_markdown` 去除 `<u>`/`</u>`、单 `*`/`_` 斜体标记（保留 `snake_case` 词内下划线）；空标签链接 `[](url)` 预览回退显示 URL 文本；`note_preview` 同步剥掉 `<u>`/`</u>`。
   - 实测：`90-final-list.png` 列表预览「斜体强调 与 下划线」；`91-final-rich.png` 富文本预览 H1/列表/引用/斜体/下划线/代码块/链接标签均正常无标记；`92-final-source.png` 源码模式仍保留原始 Markdown；`94-final-link-preview.png` 通过插入链接栏生成 `[](https://lp.test)` 后富文本实时显示 `https://lp.test`。
   - 新增单测：`inline_markdown_strips_italic_underline_and_keeps_snake_case`、`preview_and_date_match_note_manager` 增补 `<u>` 断言。
4. **加载态/空态/错误态缺失**
   - 原 `loaded` 字段未被渲染使用，首次加载前直接显示空态文案。
   - 新增 `loading` 状态与/「加载中…」（id `notes-loading` / `notes-loading-text`，列表与编辑区提示同步）；加载失败且无数据时显示「加载失败，请重试」+ 顶部错误横幅；空态文案与图标对比度按 `soft_fg` 提升。
   - 实测：独立空库（`/tmp/lite-G04-notes/empty-data`）启动进入笔记页，列表空态「点击『新建笔记』开始记录」与右侧空态提示正常（`83-retry.png`、`115-empty-final.png`）；分组筛选空态 `37-qa-group-empty.png` 正常。说明：隔离 SQLite 本机查询耗时低于首帧，`加载中…` 状态代码已接入但无法在截图中稳定抓取（未人为加延迟）；错误分支为同渲染路径，未构造外部故障。

## 浅色实机功能补测结果（多轮，含最终二进制复测）

隔离库种子（最终版 `/tmp/lite-G04-notes/data`）：3 个分组（工作 / 空分组 / 这是一个很长的分组名称）、6 篇笔记（含置顶、多分组、未分组、长内容/过期日期；最终自测另新建 PersistNote 保留为 7 篇）。

- **新建笔记**：点击「新建笔记」立即 `addNote` 空笔记并进入编辑区（无伪造弹窗，与原版一致）；在当前分组筛选下新建时 `groupId` 落为当前分组（实测 QA Group 下新建 Migration Note → `groupId=0d8da484-...`）；全部/未分组下 `groupId=NULL`。`26-new-note.png`、`38-qa-group-note-created.png`、`112-persist-saved.png`。
- **编辑/保存**：标题输入 + 源码模式输入 Markdown，500ms 防抖后隔离库 `title/content/updatedAt` 真实更新；切换富文本/源码来回不丢内容；撤销/重做、置顶（`pinned 0→1→0`）、移动分组（下拉选 Beta→`g-beta-1`，再选回 WorkRenamed→`g-work-0001`，`62-dropdown-open-fixed.png`、`63-dropdown-reopen.png`）均落库。`91-final-rich.png`、`92-final-source.png`、`112-persist-saved.png`。
- **重进回显**：综合看板 → 笔记往返后，列表 6 篇/3 分组（含 PersistNote 的会话 7 篇）重新加载；`PersistNote` 标题与正文 `persist body` 由库回显，点击卡片可再次进入富文本预览；`111-reenter-final.png`、`113-persist-reentry.png`、`114-persist-reselect.png`。
- **删除确认弹窗（居中白卡）**：工具栏删除与卡片删除图标均打开居中 Modal（`notes-delete-modal`），标题/警告图标/文案/取消/删除清晰；卡片删除的 `stop_propagation` 生效（点 Migration Note 卡片垃圾桶不切换当前选中的 Meeting G04）。取消不落库（`78-card-delete-modal.png` → `80/81-card-delete-canceled.png`，库中 Migration Note 保留）；确认后隔离库真实删除（DelCheck/LinkPreview 均从 `notes` 删除，`96-final-link-deleted.png`、`105~107-final-group-delete-*.png`）。
- **分组创建/重命名/删除**：行内创建（Enter / 按钮 / Esc / 取消按钮）均实测；重命名行内输入+Enter/保存生效（`工作`→`WorkRenamed`，库 `note_groups.name` 更新，`21/22`；最终版 `FinalGroup`→`FinalRenamed`，`104-final-group-renamed.png`）；删除分组确认弹窗取消不删、确认删除且组内笔记迁移为未分组（`38/39/40`：Migration Note 保留且 `groupId=NULL`，分组过滤回到全部；最终版删除 FinalRenamed 后库剩 3 个分组，`107-final-group-deleted.png`）。
- **插入链接栏**：富文本工具栏链接图标打开链接栏（链接图标高亮、输入框自动聚焦），输入 URL 后「插入」按钮启用（深字浅青主按钮可读），Enter 应用后写库 `[](https://lp.test)` 并关闭栏；Esc 关闭且不改内容；空输入时「插入」禁用。`93-final-link-bar.png`、`94-final-link-preview.png`、`64~67`、`70`（Esc 实测）。
- **移动分组下拉（标准 Select，非 chips）**：展开列出 未分组 + 全部分组（长名截断），鼠标点选与键盘 Esc/点击外部取消均正常；点在遮罩外关闭不误改分组；选未分组/分组真实更新 `notes.groupId`。`62-dropdown-open-fixed.png`、`70-dropdown-esc.png`、`71-dropdown-outside-click.png`、`10-move-dropdown-open.png`、`11/12`。
- **搜索输入框**：输入 `G04` 命中 1 篇（会议纪要），`zzz` 显示 0 篇 + 「没有匹配的笔记」空态，点击输入框右侧清除 X 清空并恢复 6 篇；副标题计数随结果变化。`108-search-g04-final.png`、`109-search-zzz-final.png`、`110-search-cleared-final.png`、`23/24b/25`。
- **空态**：空库列表「点击『新建笔记』开始记录」、右侧「选择左侧笔记开始编辑，或点击『新建笔记』」；分组无笔记「该分组下暂无笔记」。`83-retry.png`、`115-empty-final.png`、`37-qa-group-empty.png`。
- **弹窗/下拉可打开可选中可取消**：删除笔记/删除分组 Modal、分组创建/重命名行内控件、链接栏、移动分组 Select 均逐项验证；弹窗遮罩仅覆盖内容区、富文本为 Markdown 渲染预览（非 contenteditable）、hover 显隐等为 REMAINING-GAPS-SWEEP §2 P2 已记录历史近似，本轮未改动语义。

## 落库一致性抽查（隔离 SQLite，Python sqlite3）

- 最终种子库：`notes` 6 行、`note_groups` 3 行；`pinned` 1/0、`groupId` 指向真实分组/`NULL`、时间为 RFC3339 UTC。
- 新建/保存：`PersistNote` 行 `title='PersistNote', content='persist body', groupId='g-work-0001'`；`LinkPreview` 行 `content='[](https://lp.test)'` 后确认删除。
- 删除：DEL 确认后 `DelCheck`、`LinkPreview` 均查询为空；取消后行仍在。
- 分组：删除 FinalRenamed 后 `note_groups` 只剩 `工作/空分组/这是一个很长的分组名称`；删除含笔记分组时笔记保留且 `groupId` 置 `NULL`（Migration Note）。
- 搜索/筛选结果与 SQL 数据一致（`G04` 命中 `会议纪要` 1 篇、`zzz` 0 篇、全部 6/7 篇）。

## 证据文件

- 截图与临时脚本：`/tmp/lite-G04-notes/shots/`（如 `90-final-list.png`、`91-final-rich.png`、`92-final-source.png`、`93-final-link-bar.png`、`94-final-link-preview.png`、`95-final-delete-modal.png`、`104-final-group-renamed.png`、`105-final-group-delete-modal.png`、`108-search-g04-final.png`、`109-search-zzz-final.png`、`113-persist-reentry.png`、`115-empty-final.png`、`53~57` 多分组换行创建、`70/71` 下拉取消、`78/81` 卡片删除取消等）。
- 控制脚本 `/tmp/lite-G04-notes/ctl.py`（仅用于本次隔离自测，未纳入仓库）。

## 清理

- 已停止本槽位启动的 `desktop-gpui` 与 Xephyr `:1019`（`display :1019 released`）；未触碰其它槽位/显示号/生产库/正式版。
- 未修改共享文档与共享代码文件；证据仅写入本文件。
