# SuperTool Web 端 13 页面移动端（<768px）适配盘点

> 只读调研，不改代码。基线：`npx vue-tsc --noEmit` 退出码 0，**0 错误**（2026-09-12 实测）。
> 断点约定 `md`(768px)。布局壳已就绪：`MainLayout.vue:157-190` 已有底部 5 Tab（`md:hidden`）+ 「更多」抽屉 + `pb-20` 让位。**问题全在页面内部**。

## 1. 总览表

| 页面 | 主组件路径 | 风险 | 主要问题 | 建议改造 |
|---|---|---|---|---|
| 首页 | `src/views/dashboard/Dashboard.vue` | 低 | 仅 `grid-cols-2`(L16) 与 `grid-cols-1 lg:grid-cols-2`(L148) | L16 改 `grid-cols-1 md:grid-cols-2 lg:grid-cols-4` 或保留 2 列（卡片小可接受） |
| 任务 | `src/views/todo/TodoList.vue` | 低-中 | 工具栏 L24 `flex` 横排（搜索+2 select+按钮）；L227-260 表单 `min-w-[120px]`×5 | 工具栏 L24 加 `flex-wrap`；表单容器改 `grid-cols-1 md:grid-cols-2` |
| 服务器 | `src/views/server/ServerManager.vue` | 中 | L68 `<table class="w-full text-xs">` **无 `overflow-x-auto` 包裹**；L33 搜索 `min-w-[220px]` | L68 表格外层加 `overflow-x-auto`；或移动端切卡片视图（已有 `viewMode==='card'` 分支，把默认值按断点切 card） |
| CI/CD | `src/views/cicd/CiCdConfig.vue` | **高** | L21 左栏 `w-[300px] min-w-[260px]` 挤压主区；L126 弹窗 `w-[360px]` | 左栏改 `max-md:hidden` + 移动端抽屉；或 `max-md:w-[52px]` 复用既有折叠态 |
| 日志 | `src/views/logs/LogAggregator.vue` | **高** | L5 左栏 `w-[220px]` 固定；L386 `w-[1500px]`、L558 `w-[1100px]` 全屏/文件弹窗；L74-160 工具栏大量横向按钮 | L5 改 `max-md:hidden`（复用 `isFullscreen` 隐藏逻辑）；L386/558 已有 `max-w-[96vw]` 兜底，加 `!w-full` |
| Nginx | `src/views/nginx/NginxManager.vue` | **高** | L5 左栏 `w-80`(=320px) 固定，占满 375px 屏 | L5 改 `max-md:hidden`；或改上下堆叠 `flex-col md:flex-row` |
| 数据库 | `src/views/db/DBManager.vue` | **高** | L73 连接树 `w-72 min-w-[260px]`；L71 `flex` 横排把主区压到 0 | L73 改 `max-md:hidden` + 抽屉；`DataGrid.vue:57` `min-w-full w-max`（靠 LPR 主区 `overflow-hidden` 兜） |
| 开发工具 | `src/views/devtools/DevTools.vue` | 低 | L52 网格已 `grid-cols-2 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5`，**已适配** | 无需改；`max-w-[1240px]` 有 `mx-auto` 不溢出 |
| 笔记 | `src/views/notes/NoteManager.vue` | 中-高 | L89 卡片列表 `w-72 min-w-[220px]`；L11 头部搜索 `w-44` + 按钮同行 | L89 改 `max-md:hidden` 或 `max-md:w-full`；头部 L11 加 `flex-wrap` |
| Git | `src/views/git/GitRepoList.vue` | 低 | L6 `max-w-[1200px] mx-auto` 安全；L93 `min-w-[160px]` 卡片内元数据 | 卡片（L81-100）`flex items-center` 加 `max-md:flex-col max-md:items-start` |
| MFA | `src/views/mfa/MfaManager.vue` | 低-中 | 弹窗 L110/196/220 均 `w-[90%] max-w-*` **安全**；L132/L145 弹窗内 `grid-cols-2/3` | L132 加 `max-md:grid-cols-1`；L145 改 `grid-cols-1 max-md:grid-cols-1 sm:grid-cols-3` |
| VPN | `src/views/vpn/VPNManager.vue` | **高** | L39 配置列表 `w-[420px] shrink-0`，375px 屏直接溢出 | L39 改 `w-full md:w-[420px]`；父容器 L38 改 `flex-col md:flex-row` |
| 记账 | `src/views/accounting/AccountingBook.vue` | **中-高** | **已做大量 `max-sm:`(15 处)**；但 L224 表格 `min-w-[1400px]`、L321/512/555/586/619 弹窗 `w-[720px]/w-[560px]` 仅 `max-sm:!w-[95vw]` 兜底 | 表格 L224 `min-w-[1400px]` 已在外层 overflow 容器内（L132 同款）；弹窗兜底已生效，**风险最低**，只需验收 |

> 注：`GitManager.vue`（Git 选中仓库后的详情）问题更重：L30 `320px`、L74 `220px`、L157 `280px` 三个固定栏横排，移动端几乎不可用，但**它不属于 13 个主菜单一级页面**，列为 Phase 2。

## 2. 高风险页面溢出明细（文件:行号）

### 2.1 日志 `src/views/logs/LogAggregator.vue` — 高
- `L5`：`<div v-show="!isFullscreen" class="w-[220px] flex flex-col gap-3 overflow-y-auto">` — 固定 220px 侧栏，无响应式前缀。
- `L386`：`class="modal-box max-w-[96vw] w-[1500px] h-[92vh] p-0 ..."` — 离线日志全屏弹窗固定 1500px（`max-w-[96vw]` 可兜底但 `w-` 优先）。
- `L558`：`class="modal-box max-w-[96vw] w-[1100px] h-[80vh] ..."` — 文件选择弹窗固定 1100px。
- `L601`：`<table class="table table-xs table-zebra w-full">` 表头 `L606 w-[100px]`、`L607 w-[160px]` 固定列宽。
- `L74-160`：查询模式切换 + 新增预设 + 搜索框 + 上下文行数 + 搜索按钮同行横向排布，`whitespace-nowrap`（L95）加剧溢出。
- `L303`：`class="bg-base-100 p-5 rounded-2xl w-[680px] max-h-[80vh] ..."` 预设编辑弹窗固定 680px。
- `L444`：`w-[700px] max-w-[90%]`（有兜底，低风险）。

### 2.2 数据库 `src/views/db/DBManager.vue` — 高
- `L71`：`<div class="flex flex-1 overflow-hidden min-w-0">` — 左右分栏容器，无断点切换。
- `L73`：`<aside class="w-72 min-w-[260px] max-w-[500px] border-r ...">` — 连接树固定 288px，手机上主工作区被压到近乎 0。
- `L197`：Tab 栏 `overflow-x-auto` 已有，但每 tab `L201 min-w-[100px] max-w-[200px]`。
- 子组件 `src/views/db/DataGrid.vue:57`：`<table class="border-collapse w-max min-w-full">` 超宽，依赖父容器 `overflow-hidden`（`DBManager.vue:2`），移动端会**裁剪不可滚**。

### 2.3 CI/CD `src/views/cicd/CiCdConfig.vue` — 高
- `L21`：`sidebarCollapsed ? 'w-[52px] min-w-[52px]' : 'w-[300px] min-w-[260px] max-w-[360px]'` — 展开态固定 300px，375px 屏主区仅剩 75px。
- `L126`：`class="bg-base-200 border ... rounded-xl p-6 w-[360px] max-w-[90vw] ..."` — 分组弹窗 360px（`max-w-[90vw]` 兜底，中风险）。

### 2.4 Nginx `src/views/nginx/NginxManager.vue` — 高
- `L3`：`<div class="flex gap-4">` — 左右分栏。
- `L5`：`<div class="w-80 shrink-0">` — 预设列表固定 320px，直接占满 375px 屏。
- `L127`：Tab 导航 `overflow-x-auto` 已有（安全）。

### 2.5 VPN `src/views/vpn/VPNManager.vue` — 高
- `L38`：`<div class="flex flex-1 overflow-hidden gap-4 mx-5 mb-5 mt-3 min-h-0">` — 配置列表 + 日志左右并排。
- `L39`：`<div class="w-[420px] shrink-0 flex flex-col bg-base-100 rounded-box overflow-hidden">` — 固定 420px，375px 屏**必然横向溢出**。
- `L101`：弹窗 `max-w-[600px]`（`modal-box` 自带 `max-w-[90vw]` 兜底，低风险）。

### 2.6 笔记（次高）`src/views/notes/NoteManager.vue`
- `L89`：`<aside class="w-72 min-w-[220px] max-w-[320px] shrink-0 border-r ...">` — 卡片列表固定 288px。
- `L11`：头部搜索 `class="input input-sm w-44 lg:w-56 ..."` + `L31` 新建按钮同行，无 `flex-wrap`。
- `L66`：`max-w-[96px]`、`L157 max-w-[70px]`（truncate 安全）。

### 2.7 记账（中，已部分适配）`src/views/accounting/AccountingBook.vue`
- `L224`：`<table ... class="w-full border-collapse text-sm min-w-[1400px]">` — 1400px 超宽表。
- `L132`：`<div class="w-full overflow-x-auto" ref="trendChartRef">` + `L133 min-w-[500px]` SVG 趋势图（**已有滚动容器，安全**）。
- `L28`：`grid grid-cols-7 gap-3 shrink-0 max-lg:grid-cols-3 max-sm:grid-cols-2` — **已响应式**。
- 弹窗 `L321 w-[720px]`、`L512/555/586/619 w-[560px]` 均带 `max-sm:!w-[95vw]`（**已适配**）。

## 3. 优先级排序（风险 × 访问频率）

底部 Tab 已固定 5 个高频入口（首页/任务/服务器/笔记/记账），按此加权：

| 序 | 页面 | 理由 | 改造量 |
|---|---|---|---|
| P0 | **笔记** `NoteManager.vue` | 在底部 Tab 内，`L89 w-72` 直接废掉正文区 | 1 处（侧栏折叠） |
| P0 | **记账** `AccountingBook.vue` | 在底部 Tab 内，表格 1400px；**但已适配大半**，仅验收 + 补表格外层滚动 | 小 |
| P0 | **服务器** `ServerManager.vue` | 在底部 Tab 内，`L68` 表格无滚动包裹 | 1 处 |
| P1 | **数据库** `DBManager.vue` | 桌面主功能，左侧树 288px 压死主区 | 2 处（树 + DataGrid） |
| P1 | **日志** `LogAggregator.vue` | 桌面主功能，弹窗 1100/1500px + 工具栏 | 3-4 处 |
| P1 | **首页** `Dashboard.vue` | 底部 Tab，但只有 `grid-cols-2` 轻微问题 | 小 |
| P2 | **CI/CD** `CiCdConfig.vue` | 侧栏 300px，可用既有 `sidebarCollapsed` 折叠态接管 | 1 处 |
| P2 | **Nginx** `NginxManager.vue` | 左栏 320px | 1 处 |
| P2 | **VPN** `VPNManager.vue` | `w-[420px]` 硬溢出 | 1 处（改 `flex-col`） |
| P3 | 任务 `TodoList.vue` | 工具栏换行即可，无固定宽度 | 小 |
| P3 | Git `GitRepoList.vue` | 列表页 `max-w-1200 mx-auto` 安全 | 小 |
| P3 | MFA `MfaManager.vue` | 弹窗已 `w-[90%]` | 小 |
| P3 | 开发工具 `DevTools.vue` | **已完全适配** | 0 |

## 4. 通用改造模板

1. **固定侧栏 → 移动端隐藏 + 抽屉**：`w-72` → `max-md:hidden md:w-72`，配合一个 `md:hidden` 汉堡按钮开 `drawer`（`MainLayout.vue:181-190` 已有可复用抽屉实现）。
2. **超宽表格 → 外层滚动**：`<table>` 外包 `<div class="w-full overflow-x-auto">`；`DBManager.vue:2` 的 `overflow-hidden` 需同时改 `overflow-hidden md:overflow-hidden`，移动端放开为 `overflow-auto`。
3. **多列 grid → 阶梯降列**：`grid-cols-3` → `grid-cols-1 md:grid-cols-3`；参考 `DevTools.vue:52` 的成熟写法 `grid-cols-2 sm:grid-cols-3 lg:grid-cols-4 xl:grid-cols-5`。
4. **固定像素宽 → 百分比**：`w-[420px]` → `w-full md:w-[420px]`；`w-[1500px]` → `w-[96vw] md:w-[1500px]`。
5. **唯一已适配基线**：`DevTools.vue`（全响应式）与 `AccountingBook.vue`（`max-sm:` 15 处）可作参考实现。

## 5. 补充验证（第二轮独立扫描新增证据）

### 5.1 基线复核
`npx vue-tsc --noEmit` 二次实测：**无输出、退出码 0、耗时 8s**，与首次一致，基线干净。

### 5.2 新增/修正的溢出证据
- **Nginx `NginxManager.vue:127`**：tab 导航 `overflow-x-auto nginx-tabs` 确已存在，但 `L5` 的 `w-80 shrink-0` 才是根因，与上述判断一致，确认为高风险。
- **笔记 `NoteManager.vue:35`**：`class="shrink-0 flex items-center gap-1.5 px-4 py-2 border-b border-base-content/10 bg-base-100 overflow-x-auto"` — 分组标签栏已自带横向滚动，**风险降级为低**，仅 `L89` 侧栏需处理。
- **记账 `AccountingBook.vue:224` 表格归属修正**：经逐一核对，`L132` 的 `overflow-x-auto` 容器内是趋势图 SVG（`L133 min-w-[500px]`），**并未包住 L224 的 `<table min-w-[1400px]`**。故该项应从「已安全」上调为**需补滚动容器**；这是本轮最重要的修正。
- **记账弹窗断点缺口**：`L321/512/555/586/619` 用的是 `max-sm:!w-[95vw]`（`max-sm` = <640px）。在 **641–767px 区间兜底不生效**，弹窗仍为 `w-[720px]`/`w-[560px]`，会溢出。建议统一改为 `w-[95vw] md:w-[720px]` 形式。项目内同类写法（`L212 max-sm:w-full`）存在同一缺口。
- **服务器 `ServerManager.vue:68`**：确认 `<table class="w-full text-xs">` 的父级 `L67` 为 `class="bg-base-100 border border-base-content/10 rounded-xl overflow-hidden"` —— `overflow-hidden` 会**裁剪而非滚动**，移动端列被直接切掉。同类问题见 `DBManager.vue:2`。
- **VPN `VPNManager.vue:39`**：`w-[420px] shrink-0`，`shrink-0` 使其不可压缩，父容器 `L38` 为 `flex ... min-h-0`，确认为**必然横向溢出**，与高风险判定一致。
- **MFA `MfaManager.vue:110/196/220`**：均为 `w-[90%] max-w-[...]`，安全；需处理的是弹窗内 `L132 grid-cols-2` 与 `L145 grid-cols-3`。

### 5.3 全局量化统计（13 个主组件）

| 指标 | 计数 | 说明 |
|---|---|---|
| `max-md:` 出现 | **0** | 移动端专用样式完全未使用 |
| `md:` / `sm:` / `lg:` 出现 | 6 处（仅 Dashboard 2、DevTools 2、NoteManager 2） | 响应式几乎只靠 `lg:`/`sm:` |
| `overflow-x-auto` | 6 处 | 其中 3 处用于 tab 栏，非表格保护 |
| `min-w-[Npx]` / `w-[Npx]` | 88 处 | AccountingBook 占 38 处、LogAggregator 占 20 处 |
| `grid-cols-N`(N≥2) | 8 处 | |

**根因单一**：全部高风险页均为「固定像素侧栏（`w-72`/`w-80`/`w-[300px]`/`w-[420px]`）+ `flex` 横排」结构，缺 `max-md:` 前缀；另一类根因是「`overflow-hidden` 包裹超宽表格」导致裁剪而非可滚动。

## 6. 结论

13 页中 **6 页高风险**（日志/数据库/CI-CD/Nginx/VPN + 笔记）、5 页中低、1 页（DevTools）已适配。**根因高度单一**：所有高风险页都是「固定像素侧栏 + `flex` 横排」两栏结构，缺 `max-md:` 前缀。全局仅 0 处 `max-md:`、4 处 `md:` 前缀 —— 响应式几乎全靠 `lg:`/`sm:`。改造量小（多数 1-2 行 class），无逻辑改动，`vue-tsc` 基线干净，可安全并行。

**两处需特别注意的实现陷阱**（详见 §5.2）：
1. `overflow-hidden` 包裹表格（`ServerManager.vue:67`、`DBManager.vue:2`）= 裁剪而非滚动，必须换成 `overflow-x-auto`。
2. `max-sm:!w-[95vw]` 兜底在 641–767px 区间失效（`AccountingBook.vue:321/512/555/586/619`），需改 `w-[95vw] md:w-*` 形式。

**验证建议**：本次为纯静态扫描，未在真实窄屏渲染。P0 三项改造后应做 375 / 414 / 768px 三档实机回归；另需单独评估 `MainLayout.vue` 底部 Tab 的安全区适配（`env(safe-area-inset-bottom)`）。
