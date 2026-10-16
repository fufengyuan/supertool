# 死代码盘点（2026-10-16）

> 由 `scripts/dead_export_check.py` 扫出：**导出了、但全项目没有任何调用点的函数**。
>
> 扫描器自带双向探针自检（已知死代码必须被抓、已知活代码含 `obj.x()` 形式必须不被抓），
> 自检失败时 `exit 2` 报"结果不可信"。

## 为什么这类东西值得单独盘点

真实缺陷（同日浏览器实测）：`appStore` 里有一套 `restoreState` / `saveState`，
**有名字、有类型、有注释、有导出、tsc/lint 全不报错** —— 但没有任何调用点。
结果是侧栏折叠「刷新即丢」，用户以为"设置没保存住"。

**死代码最危险的形态不是占地方，而是看起来可用。**

## 本轮已删除的（有明确危害）

| 位置 | 删除内容 | 删除理由 |
| :--- | :--- | :--- |
| `stores/appStore.ts` | `initTheme` / `toggleTheme` / `isDark` / `setDark` | 已被 `useTheme()`+`settingsStore`（`cupcake`/`sunset`）取代；而 `setDark` 写的是 `data-theme='dark'` —— **当前主题体系里没有这个主题名**，任何人误调一次都会让主题静默回落 |

## 待决策的候选（未删除）

扫描共报 24 个。**没有用户可见危害、也没有替代实现，所以没有擅自删除** ——
删公开 API 面属于产品决策，应逐项确认。

### A. 疑似"被遗弃的整块功能"（值得优先确认）

| 位置 | 函数 | 观察 |
| :--- | :--- | :--- |
| `views/nginx/utils/nginxParser.ts` | `parseNginxConfig` / `serializeNginxConfig` / `summarizeServerBlock` / `summarizeUpstream` | 该模块**只有 1 个消费方**（`ServerBlockCard.vue`），它只导入 7 个符号、不含这 4 个；且**无任何测试覆盖**。文件头注释描述的正是"解析/序列化 nginx 配置"这条能力 —— 看起来是**为某个未落地的功能写的**（配置文本 ↔ 结构化树的导入导出）。 |

### B. 疑似 API 面/工具库（大概率是有意公开，不建议动）

| 位置 | 函数 |
| :--- | :--- |
| `utils/imageOps.ts` | `clampStrokeSize` / `formatToExt` / `hitTestOverlay` / `rotationFromPoints` |
| `utils/helpers.ts` | `wrapIpc` |
| `utils/msg-crypto.ts` | `hasCryptoSession` |
| `utils/userRole.ts` | `getCurrentRole` |
| `views/devtools/toolUtils.ts` | `readFileAsText` |
| `views/devtools/DevToolRegistry.ts` | `getToolById` / `getToolsByCategory` |
| `services/logger.ts` | `clearLogs` / `debug` / `getLogCount` |
| `services/database.ts` | `migrateFromLocalStorage` |

### C. 疑似框架约定（勿动）

| 位置 | 函数 | 说明 |
| :--- | :--- | :--- |
| `composables/useFavoriteFolders.ts` | `useFavoriteFolders` | composable 工厂，可能供未来页面用 |
| `composables/useServers.ts` | `useServers` | 同上 |
| `composables/useMenuUsage.ts` | `useMenuUsage` | 同上 |
| `composables/useAttachmentProcessor.ts` | `filesFromClipboard` | 可能只在某个 `.vue` 事件里间接用 |
| `composables/useImageEditor.ts` | `decodeToAsset` | 同上 |
| `composables/useMarkdownRenderer.ts` | `clearMarkdownCache` | 缓存管理 API，可能设计上供调用方使用 |

## 判据演进（前 3 版都不准 —— 记下来供后人）

| 版本 | 判据 | 结果 |
| :--- | :--- | :--- |
| 1 | `export function X` 且「本文件之外无提及」 | 报 84 个。**误报**：`tauri-api.ts` 底部的工厂函数在同文件内被使用 |
| 2 | 「全项目出现次数 − 1 ≤ 0」 | 报 20 个。**仍误**：函数在导出面里还出现一次，扣 1 抵不掉 → 真死代码被漏 |
| 3 | 只数调用形态 `X(` | 报 29 个。**探针失败**：`appStore.restoreState()` 被判成死代码 —— 负向后视写成 `(?<![\w.$])`，**把带对象前缀的调用一并排除了** |
| 4 | 后视只排除标识符字符 `(?<![\w])` + 跳过声明/import 位置 | ✅ 双向探针通过 |

**共同教训**：判据写窄了漏报、写宽了误报，唯一可靠的验证方式是
**拿已知案例双向各跑一次**（已知死的必须被抓、已知活的必须不被抓）。
## 追加（同日第二轮）：`.vue` 里的本地死函数

`dead_export_check.py` 只看 `export function`，**看不见 `.vue` `<script setup>`
里的本地函数** —— 而 Vue 的本地函数是给模板用的，不一定 export。
这是扫描器的盲区，补一条记录。

### 已确认的一处

| 位置 | 函数 | 状态 |
| :--- | :--- | :--- |
| `views/cicd/CiCdConfig.vue:343` | `openInFileManager(path)` | 剥注释后**全文件只有 2 处引用**：它自己的声明 + 体内 `getTauriAPI().openInFileManager(path)`。模板里 0 次、无裸调用、**也没有以回调引用形式传给 `addEventListener`** —— 确为死代码。 |

它内部是 `.catch(() => {})`，看着像上一个已修缺陷（悬浮球静默失败）的同型 ——
**但因为没人调用，那个静默 catch 永远不会执行**，所以**不是用户可见缺陷**，
只登记、不改。

### ⚠️ 我的通用判据在这一轮失效了（重要，别重用这版）

我试着把判据推广到「`.vue` 里定义但从未使用的本地函数」，**报出 367 个**。
抽查即证伪：

| 候选 | 真相 |
| :--- | :--- |
| `App.vue → onDoubleClick` | `document.addEventListener('dblclick', onDoubleClick)` —— **以引用传递** |
| `App.vue → onCmdK` | `addEventListener('keydown', onCmdK)` + `removeEventListener` 同上 |

**盲区：函数作为回调引用传递时没有 `()`，我的判据只认「裸调用」和「模板出现名字」。**
367 个里绝大多数是这一类。因此：

    · 该通用判据**不可信，未纳入脚本**；
    · 对 `openInFileManager` 的结论改用**定向人工核实**得出
      （剥注释后枚举全部引用逐个看，而不是套判据）；
    · 若要自动化，必须先处理「引用式传递」：
      `addEventListener(x, FN)` / `:handler="FN"` / `setTimeout(FN, …)` 等形态。

这与本文件前面记的是同一课：**判据必须先拿已知案例探一次**——
这次是"已知活代码（onDoubleClick）必须不被报出"这一向没过。
