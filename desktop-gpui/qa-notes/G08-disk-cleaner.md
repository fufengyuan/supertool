# G08-disk-cleaner 研发浅色补测与修复证据

功能：磁盘清理页（`desktop-gpui/src/disk_cleaner_view.rs`；原版对照 `src/components/DiskCleaner.vue`）。
工作区：`/home/fufy/workspace/supertool/.parallel-wt/G08-disk-cleaner`（分支 `lite-align/G08-disk-cleaner`）。
改动范围：仅 `desktop-gpui/src/disk_cleaner_view.rs`（本页 helper、扫描/勾选/删除/自定义目录/渲染）与本证据文件；未改 `shell.rs`/`main.rs`/`Cargo.toml`/`Cargo.lock`/`bridge.rs`/`w7_state.rs`/共享文档；未打包 deb、未 commit/push/merge。

## 隔离环境与构建

- 环境变量：`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-G08-disk-cleaner/data`，`HOME=/tmp/lite-G08-disk-cleaner/home`，`XDG_CONFIG_HOME`/`XDG_DATA_HOME`/`XDG_CACHE_HOME` 隔离在 `/tmp/lite-G08-disk-cleaner/xdg-*`。
- 浅色主题：隔离配置 `/tmp/lite-G08-disk-cleaner/data/lite_settings.json` 设置 `"theme":"aurora","light_theme":true`。
- 独立 Xephyr `:1023`（1440×900，自测结束已终止并释放 `:1023`）；未碰生产库 `~/.supertool/supertool.db`、正式版、主工作区或其它槽位进程/显示号。
- 启动钩子：`SUPERTOOL_LITE_P4_DEMO=disk-whitelist`（`shell.rs` 既有 demo，未修改）与 `SUPERTOOL_LITE_P4_DISK_DIR=/tmp/lite-G08-disk-cleaner/scan-root`。
- 文件操作边界：所有被扫描/删除的真实文件仅在 `/tmp/lite-G08-disk-cleaner/scan-root` 自建种子目录：
  - `a.log` 12000 B、`cache.tmp` 5000 B、`notes.md` 3000 B、`cache/old.log` 7000 B、`src/app.log` 4000 B。
  - 自定义白名单添加/移除使用非 `/tmp` 路径字符串 `/home/fufy/lite-G08-custom-demo`（未创建、未扫描、未删除，仅验证白名单持久化到隔离 `data/lite_clean_dirs.json`）；非 `/tmp` 目录真实清理未执行（遵守只在 `/tmp` 自建目录测试约束）。
- 被测二进制：`/home/fufy/workspace/supertool/.parallel-wt/G08-disk-cleaner/target/debug/desktop-gpui`
  - `cargo test -p desktop-gpui --offline`：**206 passed; 0 failed; 3 ignored**（含本页新增 3 个单测）。
  - `cargo build -p desktop-gpui --offline`：成功；最终二进制 mtime 09:26 晚于源码 09:23。
- 截图目录：`/tmp/lite-G08-disk-cleaner/shots/`（最终二进制验证图前缀 `f*.png`；修复前/过程图 `01b~33*.png`）。

## 本轮发现并修复的真实缺陷（均在 `disk_cleaner_view.rs`）

1. **浅色主题多处低对比 / 硬编码亮色前景**
   - 原实现风险标签/占比条/进度文案/已选合计/弹窗警示固定使用深色主题亮色 `#10b981/#f59e0b/#f87171/#5fc8f5` 与通用 `page_header` 的低透明度副标题/eyebrow；在 aurora 白底上发灰。主按钮白字在浅青主色 `#0ea5e9` 上对比不足；危险按钮红字偏亮；风险筛选选中 chip 的 `.ghost()` hover 在浅色下出现主题紫实心块。
   - 修复（仅本页 helper）：`semantic_c()` 浅色映射为高对比 `#047857/#b45309/#b91c1c/#0369a1`（深色保留原值）；`accent_fg_c()`/`muted_fg_c()`（浅色 `#475569`）；`primary_btn()` 按主色亮度/对比度动态选深色 `#0b1220` 前景；`danger_btn()` 浅色深红 `#b91c1c`；本页 header 用 `muted_fg_c()` 重绘 eyebrow/标题/副标题并保留 `disk-eyebrow`/`disk-title`/`disk-subtitle` id；`selected_chip_btn()` 改用 `.secondary()` + 浅主色底，hover 为浅灰（实测像素 `(245,248,252)`，无紫色块）。
   - 实测：`f01-initial.png`、`f02-custom-added.png`、`f04-filter-caution-hover.png`、`f05-filter-caution-unhover.png`、`f08-modal-final.png` 全部浅色卡片/白底深字，无硬编码深色块、无白底白字。

2. **目录与其子文件同时勾选导致「已选合计」重复计数**
   - 复现：种子含 `cache/old.log` 与目录 `cache`，默认勾选后工具栏显示「已选 4 项 · 合计 30.3 KB」，但真实删除目标仅 3 个路径（`a.log`、`cache`、`cache.tmp`），实际释放 24000 B = 23.4 KB。
   - 修复：新增 `effective_selected()` 按路径长度去重（父目录已选则忽略内部子项）；工具栏计数/合计、确认弹窗清单与 `delete_selected()` 统一使用去重结果。
   - 实测：`f01-initial.png` 显示「已选 3 项 · 合计 23.4 KB」；`f08-modal-final.png` 列出 3 条路径且总计 23.4 KB；确认删除后文件系统只剩 `notes.md`、`src/app.log`、`src` 目录，状态栏「已清理 3 项（释放约 23.4 KB）」与实际 24000 B 一致（`f11-after-clean.png`）。

3. **目录风险未聚合子项，危险内容可能被父目录默认勾选连带删除**
   - 复现：修复前 `src` 目录（内含危险 `src/app.log`）按目录名判为「谨慎确认」，修复后递归后聚合为「不建议清理」默认不勾选；避免安全名目录（如 `cache` 内含 `.git/config`）被默认勾选后 `remove_dir_all` 连带删除危险文件。
   - 修复：重写 `walk()` 返回 `(total_size, file_count, worst_risk)`，`merge_risk()` 取最严重子项风险；同时修正嵌套目录 `files` 计数与目录总大小聚合。
   - 实测：`f01-initial.png` 中 `src` 标签为红色「不建议清理」且未勾选；`f02` 同。

4. **目录释放大小误用条目数代替字节数；嵌套目标重复删除**
   - 修复：新增递归 `path_size()` 统计待删目录真实字节；删除目标经 `effective_selected()` 去重（父目录选中时跳过子文件）。
   - 实测：删除 `cache` 目录 + `a.log` + `cache.tmp` 释放 23.4 KB；删除 `src` 目录（含 `app.log`）释放 3.9 KB（4000 B），均与 `du`/文件字节真值一致（`f11-after-clean.png`、`f14-empty-final.png`）。

5. **自定义目录添加成功后输入框未清空**
   - 复现：修复前点击「添加目录」成功后白名单行已持久化，但输入框仍残留 `/home/fufy/lite-G08-custom-demo`（`30-custom-added.png`）。
   - 原因：`add_custom_dir` 内 `self.window.update(...)` 未能把清空写入 `InputState`。修复：`add_custom_dir(&mut self, window, cx)` 直接对当前 `custom_dir_input` 调用 `s.set_value(String::new(), window, cx)`，渲染点击回调传入 `window`。
   - 实测：最终二进制 `f02-custom-added.png` 输入框已回到 placeholder，白名单行显示路径 + 「移除」，隔离 `data/lite_clean_dirs.json` 为 `["/home/fufy/lite-G08-custom-demo"]`；点击「移除」后行消失、`f03-custom-removed.png` 显示「尚未添加自定义目录」、json 变为 `[]`。

6. **未勾选时点击「清理已选…」仍打开空确认弹窗**
   - 修复：点击回调发现全部未勾选时直接提示「请先勾选要清理的文件」且不打开弹窗；`delete_selected` 同样对空目标早退并重置二次确认状态。
   - 实测：`f12-no-selection.png`（清理后 0 勾选状态，底部提示文案，无遮罩）；`f12b/f12c` 勾选 `notes.md` 后正常进入确认。

7. **清理后列表空态仍显示「尚未扫描」；清理摘要被重新扫描状态覆盖**
   - 修复：增加 `has_scanned` 与 `post_clean_note`；扫描完成且空列表显示「扫描完成：目录为空或无可清理条目」，删除后重新扫描状态合并为「已清理 X 项（释放约 Y） · 扫描完成：...」。
   - 实测：`f14-empty-final.png` 显示空态正确文案与「已清理 1 项（释放约 3.9 KB） · 扫描完成：0 个文件，0 个排行项（仅 /tmp 隔离目录）」；`f11-after-clean.png` 同时保留清理摘要与扫描结果。

8. **动态列表 Label 显式唯一 id 加固**
   - `Label::new` 默认以调用点作为 a11y id；为白名单行、结果行风险/文件名/大小/占用、底部状态、弹窗 warning/清单等 Label 补充 `ElementId::Name` 唯一 id，避免多条数据/多个白名单条目在 debug 下出现重复兄弟 id 问题。

## 最终二进制实机逐项结果（`f*.png`）

- **扫描**：启动 hook 自动扫描 `/tmp/lite-G08-disk-cleaner/scan-root`，扫描完成显示「扫描完成：5 个文件，7 个排行项（仅 /tmp 隔离目录）」，行内大小/文件数与种子真值一致（a.log 11.7 KB、cache/old.log 6.8 KB、cache 6.8 KB、cache.tmp 4.9 KB、app.log 3.9 KB、src 3.9 KB、notes.md 2.9 KB），风险标签 安全可清/谨慎确认/不建议清理 颜色清晰，默认仅勾选 Safe（`f01-initial.png`）。
- **筛选**：依次切换「安全可清」「谨慎确认」「不建议清理」「全部」；谨慎确认仅显示 `notes.md`（`f04/f05`），不建议清理显示 `app.log` 与聚合后的 `src`，全部恢复 7 行。
- **勾选**：点击 `notes.md` 复选框选中（已选 4 项 · 合计 26.4 KB，`f06-notes-checked.png`）再点取消（回到 3 项 23.4 KB，`f07-notes-unchecked.png`）。
- **确认弹窗居中/可取消/×/不可逆确认**：点击「清理已选…」打开居中 Modal（遮罩覆盖内容区 x=310..1360，白卡 x=559..1116，内容区与弹窗中心一致；标题/红色不可逆提示/清单/取消/确认/右上× 清晰，`f08-modal-final.png`）。
  - 点「取消」（实际按钮中心 971,576）：弹窗关闭，5 个种子文件全部保留（`f09-cancelled.png`，文件清单校验通过）。
  - 再开弹窗点「×」（1085,400）：弹窗关闭，5 个种子文件全部保留（`f10-x-closed.png`）。
  - 再开弹窗点「确认永久删除」（1046,576）：真实删除 `a.log`、`cache/`（含 `old.log`）、`cache.tmp`； `notes.md`、`src/app.log`、`src/` 保留；列表自动刷新为 3 项并恢复 0 勾选（`f11-after-clean.png`，`find` 真值校验通过）。
- **清理后删除与空态**：勾选 `notes.md` → 确认弹窗（小 Modal 按钮 y557..573，中心 1046,559）→ 真实删除仅剩 `src/app.log` + `src`（`f13-after-notes.png`）；勾选 `src` 目录 → 确认 → 递归删除 `src/app.log` 与 `src`，`scan-root` 变空，状态与空态正确（`f14-empty-final.png`）。
- **自定义目录输入/添加/移除/拒绝**：
  - 输入 `/etc` 点「添加目录」→ 状态「拒绝添加目录: 内置禁区拒绝添加：/etc（系统根目录）」，白名单与 json 不变（`28-custom-reject-etc.png`、最终二进制 `f16-custom-reject.png`）。
  - 输入 `/tmp/lite-G08-disk-cleaner/scan-root` → 状态拒绝「/tmp 下目录默认已允许，无需添加白名单」（`29-custom-reject-tmp.png`）。
  - 输入 `/home/fufy/lite-G08-custom-demo` → 添加成功、输入框清空、显示白名单行「移除」、隔离配置 `lite_clean_dirs.json` 持久化该路径（`f02-custom-added.png`）；点「移除」→ 行消失、状态「已移除白名单目录」、json `[]`（`f03-custom-removed.png`）。
- **扫描路径安全拦截**：路径输入 `/etc` 点「扫描目录」→ 状态「安全拦截：系统根目录禁区 /etc（即使用户添加也拒绝）」，不扫描/不删除，`scan-root` 保持为空（`f15-path-reject.png`）。
- **白名单二级确认边界**：非 `/tmp` 白名单目录真实清理未执行（仅 `/tmp` 自建目录约束）；`needs_non_tmp_second_confirm` / `canonical_delete_target` / 白名单持久化安全过滤由 `w7_state::w7_tests` 既有单测覆盖并通过；本页两段式确认按钮文案保留。

## 自测结果

- `cargo test -p desktop-gpui --offline`：**206 passed / 0 failed / 3 ignored**；本页新增 `disk_cleaner_tests` 3 项均通过（`effective_selected_dedups_nested_paths_and_total`、`merge_risk_promotes_worst_child_risk`、`path_size_recurses_directory_contents`）。
- `cargo build -p desktop-gpui --offline`：成功，debug 二进制路径与 mtime 见上。
- 已停止本槽位 `desktop-gpui` 与 Xephyr `:1023`（`/tmp/.X11-unix` 仅余其他槽位 `X1022` 与 `X0`）；未触碰生产库/正式版/主工作区/其它槽位。
- 仅修改 `desktop-gpui/src/disk_cleaner_view.rs` 并新增本证据文件 `desktop-gpui/qa-notes/G08-disk-cleaner.md`。
