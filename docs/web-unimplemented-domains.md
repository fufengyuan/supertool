# Web 端未实现的功能域（审计 2026-10-14）

> 起因：浏览器逐页走查发现设置页「数据与维护」在 Web 端挂满内部错误
> （`读取密钥失败: Web 端暂未实现命令: get_encryption_key`）。
> 追查后发现那不是个例，而是**成片的架构现状**。
>
> 本文件记录事实与影响，供产品决策。

## 一、事实

Web 端（`webserver/src/dispatch*.rs`）注册 **413 个命令**；
前端 `getTauriAPI()` 实际调用面覆盖更广。

按功能域统计 web 注册数：

| 功能域 | web 注册命令数 | 结论 |
| :--- | ---: | :--- |
| 看板 Kanban | 0 | 未实现 |
| 磁盘清理 | 0 | 未实现 |
| TOTP 二次验证 | 0 | 未实现 |
| 审计日志 | 1 | ✅ **已实现**（2026-10-14）——写入 + 查询 + admin 门禁 |
| 磁盘清理 | 7 | ✅ **已实现**（2026-10-14）——7 命令接入；删除护栏在 core 汇聚点，Web 自动受保护 |
| 日志预设 | 0 | 未实现 |
| AI 助手 | 0 | 未实现 |
| API 调试器 | 0 | 未实现 |
| 图片背景移除 / AI 图像 | 0 | 未实现 |
| 悬浮窗（floating） | 0 | 未实现 |
| MFA 密钥 | 0 | 未实现 |

逐命令比对后，**「前端会调用、web 未注册」的命令约 84 个**
（另有约 35 个是事件监听 API `on*` / `lanOn*`，不走 `/api/invoke`，不计入）。

## 一·补（2026-10-15 订正 —— **上面的表格已过期**）

> 本文件上面那节是 2026-10-14 的快照。之后一天内 Web 侧补了大量命令，
> 表里多行已不成立（且"磁盘清理"出现了两次、结论还相反）。
> 保留原表作为历史记录，但**决策请以本节为准**。

    当时声称：Web 注册 413 个命令，未注册约 84 个
    现在实测：Web 注册 473 个命令

按域重新统计（脚本口径：三个 dispatch 文件里的 arm，剥注释）：

| 功能域 | 现在 | 状态 |
| :--- | ---: | :--- |
| 磁盘清理 | 9 | ✅ 已实现（`delete_items` / `find_duplicates` / `clean_temp_dir` …） |
| TOTP / MFA | 6 | ✅ 已实现（含 `mfa_parse_uri`，含凭据加密） |
| 日志预设 | 4 | ✅ 已实现 |
| AI 助手（技能） | 9 | ✅ 已实现（`assistant_*`；另 8 个 `ai_*` 属模型配置，已单列） |
| **看板 Kanban** | **0** | ❌ **仍未实现**（三端皆无 → 见下方"待决策"） |
| **API 调试器** | **0** | ❌ **仍未实现**（且桌面端也是坏的） |
| 悬浮窗 floating | 0 | ❌ 未实现（架构边界：需原生窗口） |

**当前真正待产品决策的只剩 3 项**（此前文档列的 6+ 项多数已落地）：
看板、API 调试器、悬浮窗。其余"未注册"命令要么已补，
要么属**架构边界**（桌面原生能力，Web 结构性不可达，已加友好守卫）。

### 怎么复现这个统计

    python3 scripts/web_commands_lock.py          # 总数（应为 473/472 量级）
    python3 scripts/web_command_gaps.py           # 剩余缺口与归属
    HOME=/tmp/x stool guide                       # 或直接看 CLI 侧

### 一·补 2（2026-10-15 权限审计 —— 结论：整体健康，一处已修）

对"命令可达但缺访问控制"做了系统审计（`webserver/src/security.rs::requires_admin`，
现覆盖 **35** 个命令）。**逐个核过的高风险面**：

| 面 | 状态 | 说明 |
| :--- | :--- | :--- |
| DB 写路径 | ✅ 闭合 | `db_connect` / `db_execute_write` / `db_delete_table_row` / `db_execute_structure_sync` / `db_execute_data_sync` / `db_redis_exec` / `db_backup_*` 全部 admin-only。**这是关键**：`CONNECTION_POOL` 是进程级全局、按 id 取连接不校验建立者，若不门禁 `db_connect`，管理员连过一次后任何用户都能凭 id 执行任意 SQL |
| Git 写远程 | ✅ 闭合 | `git_push` / `git_force_push` / `git_push_tags` / `git_delete_remote_branch` / `git_raw_command` / `git_sync_*`；只读的 `git_pull` / `git_fetch` / `git_merge`（仅本地）刻意不拦 |
| 服务器执行 | ✅ 闭合 | `exec_ssh_commands_independent` 挂 `ssh_guard::ensure_commands_safe`（core 汇聚点，Tauri/Web 共用）；危险命令整批拒绝 |
| 宿主文件删除 | ✅ 已修 | `delete_items` 已 admin-only（本轮修，见提交 `58100efd`）。**注意**：只读的 `scan_*`/`get_disk_info`/`get_cache_paths`，以及作用在**用户自己远程机**上的 `delete_sftp_file`/`clean_nginx_www_dir`（已有路径护栏）刻意不拦 |
| AI 模型配置 | ✅ 无泄露 | `list_ai_providers` 经 `to_public()` 只输出 `apiKeyMasked`（**掩码**），不返回明文 —— 曾疑为泄露点，核实为良性 |
| 全局配置写入 | ⚪ 一致放行 | `save_basic_settings` / `set_setting` / `save_email_config` / `save_ai_provider` / `set_db_connections` / `save_cicd_config` **一视同仁地不门禁**。这是既有的统一设计（登录用户可改全局配置），非 AI 专属问题；改配置后要执行仍需过对应写路径的门禁（如 `set_db_connections` 之后仍需 `db_connect`，而它 admin-only）→ 不构成提权 |

**没发现新的权限缺陷。** 结论：该面可以不再重复扫。

## 二、影响：三种严重度，不要再混为一谈

实测（隔离库 + 真实浏览器）：

### ① 页面级损坏 —— 会把内部命令名甩给用户

- **设置 → 数据与维护**（已修，`b8233071`）
  整 Tab 桌面独占，Web 端已改为不渲染。

### ② 静默降级 —— 页面能用，某块功能默默失效

实测 `/servers`：页面正常列出服务器，**无任何可见错误**，
但 `getServerGroups` 未注册 → 分组功能失效（`loadGroups` 的 catch 只写 console）。

实测 `/audit`、`/backup`：页面渲染出来，但列表为空 / 提示加载失败。

**这一类比崩溃更隐蔽**：用户看到的是"空数据"，会以为是"本来就没有"。

### ③ 无影响 —— 懒加载，不触发就不报错

实测 `/assistant`：页面正常，因为命令只在交互时才调用。

## 三、已经做的收敛

- `b8233071` 设置页「数据与维护」改为桌面端独占（4 层防护：
  Tab 按钮 / Tab 内容 / `ALL_TABS` 白名单 / `onMounted` 回落）。
  沿用「账号管理」Tab 的既有范式。
- `fdfe09c0` + `9e0232a4` 修掉 4 个组件绕过统一 IPC 通道的问题，
  并加源码断言防止再犯（那批问题让 `/kanban`、`/disk-cleaner` 直接抛
  `TypeError: Cannot read properties of undefined`）。

## 四、未做的（需产品决策，不擅自扩大范围）

**没有**把上述 11 个功能域逐个隐藏。原因：

1. 每个域的隐藏范围不同 —— 有的整个 Tab（如 TOTP 卡片在「远程访问」Tab 内，
   隐藏会牵动该 Tab 的布局）；有的只是若干按钮（如 `/servers` 的「管理分组」），
   判断"哪些入口该藏"需要产品意图，不是技术判断。
2. 也可能正确的方向是**实现**而非隐藏 —— 例如 TOTP 在 Web 端恰恰最有价值
   （公网登录的二次验证），把它藏起来反而是倒退。
3. 一次改 11 个域会让 diff 无法审阅，且难以回滚。

**建议的推进方式**：先决定每个域的归属（实现 / 隐藏 / 保持现状），
再按域分批改，每批配一条测试。

## 五、复现方法

```bash
# 隔离库启动 Web 端
rm -rf /tmp/w && mkdir -p /tmp/w/.supertool
HOME=/tmp/w ./target/release/stool serve --host 127.0.0.1 --port 1430
# 初始密码在启动日志里

# 逐页走查（浏览器 console 收集错误）
#   SPA router 依次 push 23 个主路由，记录 console.error
# 关键页面：/settings?tab=data  /disk-cleaner  /kanban  /servers  /audit  /backup
```

对照命令是否注册：

```bash
grep -c '"get_server_groups"' webserver/src/dispatch*.rs   # → 0
```

---

## 补记（2026-10-14 晚）：审计日志已从本清单移出

| 层 | 内容 |
| :-- | :-- |
| **写入** | `invoke_handler` 唯一调用点埋点，按动词前缀判定变更类命令（`is_audited_command`），落 `audit_logs`（`web_user` / 操作者 / 来源 IP / 结果） |
| **查询** | 注册 `audit_list`（core 的 `list_audit` 早已存在，Web 只需薄分支） |
| **访问控制** | `audit_list` 加入 `requires_admin` —— 审计含操作轨迹 + 来源 IP + 是否走公网隧道，属敏感信息 |

### 实测（隔离库 + 真实浏览器）

    写入：add_todo → audit_logs 出现 {actor: admin, result: success}
    读回：audit_list → 页面显示 93 条记录、渲染真实行
    门禁：普通用户 audit_list → 「无权执行该操作（仅管理员）」
          同时 get_all_todos 仍可用（未误伤）

### 顺带修掉的一个**跨层契约**缺陷

页面显示「0 条记录」而 API 直连返回 93 条 —— 根因是
`AuditView.vue` 按 `{success, data}` 信封解析，而 `tauriCall`
的契约是**返回已解包的 data**：

    entries.value = res?.success ? (res.data ?? []) : []   // ← 恒为 []

`res?.success` 恒为 `undefined` 且**不报任何错**（`?.` 与三元都安全求值），
vue-tsc 也看不出（返回类型是 `any`）。已加源码级断言
（`auditListContract.test.ts`）锁住两侧契约。

### 剩余（仍在清单内的域）

看板、磁盘清理、TOTP、日志预设、AI 助手、API 调试器 —— 均属**桌面端独占**
（依赖本机文件系统 / 隐藏 WebView / 本机进程），是架构边界而非缺陷。

---

## 附：命令级精确盘点（2026-10-14 复核）

上文按"功能域"粗略归类过，其中**磁盘清理被误标为"桌面独占"** ——
实测它在 Web 是坏的（`get_disk_info` / `get_cache_paths` 等 7 个命令均报
「Web 端暂未实现命令」）。该功能确实依赖本机文件系统，
但"依赖本机"与"无法在 Web 提供"是两件事（Web 版就跑在某台主机上，
磁盘清理针对那台主机同样成立）。

### 判据修正

早先我用「不在 web **且** 不在 tauri」判定"缺失" ——
这会把**桌面有、Web 无**的全部漏掉（磁盘清理就是这样被漏掉的）。
正确判据是**只看 Web 是否能调用**。

### 复核结果

    前端调用命令          534
    Web 已注册            418
    ★ Web 缺、桌面有      104   ← Web 功能缺口（多数只是没接薄分支）
    两端都无               32   ← 真缺失 / 死代码

104 个按**调用方是否真实存在**再分：

| 类别 | 数量 | 说明 |
| :-- | :-- | :-- |
| 有真实页面调用 | **26** | 见下表，是真正影响用户的 |
| 仅 API 声明（无页面调用） | 78 | 死声明；或方法名映射未覆盖 |

### 26 个有真实调用方、Web 缺失的命令

| 命令 | 调用方 | 现状 |
| :-- | :-- | :-- |
| `kanban_*` × 16 | `components/kanban/` | **已摘入口**（整组后端三端皆无） |
| `get_disk_info` / `get_cache_paths` / `get_home_dir` / `scan_directory` / `scan_by_category` / `find_duplicates` / `delete_items` | `components/DiskCleaner.vue` | 待办：可接薄分支（core 已有实现） |
| `clean_temp_dir` | `views/image/ImageProcessor.vue` | 待办 |
| `update_frequent_menu` | `stores/appStore.ts` | **可接受**：被 `catch {}` 静默包裹，仅"常用菜单"不持久化 |

### 结论（修正）

- **磁盘清理**：不是架构边界，是**可补的缺口**（core 侧已实现，只需 Web dispatch 接分支 + 确认删除护栏生效）。
- **看板**：需完整领域模型（16 命令 + 表结构），属产品决策。
- **`update_frequent_menu`**：静默降级，可不动。
- **TOTP / 日志预设 / AI 助手**：复核后**未发现** Web 缺失（早先的判断过于笼统）。

---

## 再补记：磁盘清理也已实现（同日）

实测其 7 个命令（`get_disk_info` / `get_cache_paths` / `get_home_dir` /
`scan_directory` / `scan_by_category` / `find_duplicates` / `delete_items`）
在 Web 全部报错后接入。实现复用 core 的 `disk_cleaner`（Tauri 同源）。

**删除护栏的双向验证**（隔离库 + Web 路径）：

- 8 条危险路径（空串 / `/` / `//` / `/etc` / `/usr` / `/var` / 含 `..` / 相对路径）
  全部被拒，理由含「拒绝删除」且逐条指明规则；
- 安全路径真实删除（父目录不受影响）。

配套新增 `GUARD_ENABLED` 常量（`core/src/logic/nginx.rs`）：
**专为验证护栏测试而存在** —— 翻成 `false` 后
`delete_guard_tests`(6) / `sftp_delete_guard_tests` / `disk_cleaner_web_tests`(3)
必须全部失败（本轮实测过）。它也是自我保护的：误提交 `false` 会立即被 CI 发现。

---

## 最终分类（2026-10-14 收尾，逐个读过实现）

盘点脚本 `scripts/web_command_gaps.py` 的可复用输出。
判据：**只看 Web 能否调用**（不看桌面有没有）。

    前端调用命令 534；Web 已注册 418 → 463（本会话补齐 45 个）
    剩余 42 个（唯一命令）/ 43 处（调用点），全部已分类，
    无「可补但没补」的遗留项：
        20 架构边界（有实现证据）
        16 看板（三端全无，待产品决策）
         5 接口调试器（三端全无，待产品决策）
         1 死代码（export_word_report）

    ⚠️ 两个口径别混用：脚本按文件累加调用点，同一命令被多个文件调用
    会重复计入。写结论时用**唯一命令数**。

### ✅ 本会话已补齐（45 个）

| 域 | 命令 |
| :-- | :-- |
| 审计 | `audit_list` |
| 备份 | `get_data_dir`、`export_all_data`（并修 `pathStr` 强制问题） |
| 磁盘清理 | `get_disk_info`、`get_cache_paths`、`get_home_dir`、`scan_directory`、`scan_by_category`、`find_duplicates`、`delete_items` |
| Nginx | ACME `detect_acme_sh`/`issue_nginx_cert`/`renew_nginx_cert`、WWW 目录 4 个、日志 3 个、`get_nginx_preset_targets` 等 |
| Git | `get_git_branches`、`get_git_commits`、`get_file_tree`、`read_file_content`、`git_raw_command`（+admin 门禁）、`scan_local_repos`、`validate_repo_path`、`git_get_file_at_revision` |
| 部署预检 | `check_java`、`check_maven`、`check_node` |
| AI 配置 | `list_ai_providers`、`save_ai_provider`、`delete_ai_provider` |
| MFA | `mfa_parse_uri` |
| 其它 | `sftp_get_downloads_dir`、`clean_temp_dir`、`wireguard_passwordless_install/uninstall`（+admin 门禁）、`find_log_matches`、`scan_project`、`update_todo_completion_based_on_subtasks` |

### ⛔ 架构边界（有证据，**不该补**）

不是"没接根线"，而是**实现本身依赖只有桌面才有的设施**：

| 命令 | 证据 |
| :-- | :-- |
| `install_cli` / `check_cli_version` | `app: AppHandle` + `bundled_cli_path(&app)` —— 读的是**安装包内嵌资源** |
| `sync_user_skills` | `AppHandle` + `resource_dir` |
| `fetch_page_content_js` | `AppHandle` + **隐藏 WebView**（CLAUDE.md 有整节） |
| `assistant_*`（4） | `AppHandle` 做**流式事件推送** |
| `close/set/toggle_floating_todo` | **原生浮窗**（`WebviewWindow`） |
| `update_frequent_menu` | 构建 **Tauri 原生菜单栏**（`Menu`/`MenuItem`）——浏览器无菜单栏 |
| `notification_test` | Tauri **系统托盘**通知 |
| `open_in_file_manager` | `open`/`xdg-open` 打开**服务端主机的桌面**（浏览器用户看不到） |
| `lan_start` / `lan_start_if_stopped` / `broadcast_task_*` | **本机 UDP 组播**（端口 49152）发现同物理局域网设备；服务端组播发现的是机房设备，与浏览器用户无关 |
| `ai_lama_inpaint` / `rembg_install` / `remove_bg_cancel` | AppHandle + 服务端 pip/模型安装 + 桌面进程内任务表 |

> 反例提醒：本会话我**两次**把"看起来是架构边界"的域误判过 ——
> 审计与磁盘清理都只是缺薄分支。所以上表每一行都**读过实现**取证据，
> 不靠命令名猜。

### ❓ 需要产品决策（三端全无，共 20 个）

| 功能 | 命令数 | 现状 |
| :-- | :-- | :-- |
| **看板** | 15 | 前端有完整 UI；后端三端皆无。入口已从「更多功能」摘除，组件保留 |
| **接口调试器** | 5 | 同上：UI 完整（方法选择/已保存接口/cURL 导入），**桌面与 Web 都不能用**。另在 `loadRequests` 发现 1 处潜伏的信封解析 bug（补后端时须一并改） |

两者都是「补一套后端（含建表，须按 CLAUDE.md 第 2/4 条登记备份与主键兜底）」
或「摘掉入口」的取舍，**不由实现方单方面决定**。

### 🗑 死代码（已确认）

`export_word_report` —— 后端从未存在；
`WeeklyReport.vue` 已注释说明「改用前端生成 HTML 包装的 .doc」，
调用链（`useTodoSync` → `useTodos` 转发）**无任何真实消费方**。
