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
