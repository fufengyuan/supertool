# 测试探针审计（2026-10-16）

> 本文档回答一个问题：**本会话新增/修改的测试，真的能发现它们声称能发现的问题吗？**
>
> 背景：本会话在写 `nginx_generator` 的一个测试时踩到 —— 断言写成
> `!result.contains("  65;")`（2 空格），而实际输出是 `"    65;"`（3 空格，
> 2 空格缩进 + value 自带的 1 空格）→ **断言永不触发，撤掉护栏也照样绿**。
> 由此意识到"测试通过"本身需要被验证。

## 一、结论

对 **12 个关键测试**逐个做「注入回归 → 看是否变红」的探针验证：

| 测试 | 注入的回归 | 结果 |
| :--- | :--- | :--- |
| `globalShellI18n` | Modal 关闭按钮还原硬编码 | ✅ 咬 |
| `sidebarI18n` | label 还原硬编码 | ✅ 咬 |
| `timestampZero` | 还原 `!x.value` falsy 守卫 | ✅ 咬 |
| `destructiveSqlConfirm` | 去掉 `confirmed` 凭证 | ✅ 咬 |
| `alertFormValidation` | 还原未 trim 取值 | ✅ 咬 |
| `serverFormValidation` | payload 还原未 trim | ✅ 咬 |
| `subtaskCompletionType` | 对象直接当布尔 | ✅ 咬 |
| `searchFailureState` | 重命名 `searchFailed` 声明 | ✅ 咬 |
| `executedStatusHonesty` | 失败也写 `executedSql` | ✅ 咬 |
| `sha3IsActuallyKeccak` | 键名还原为 `SHA3` | ✅ 咬 |
| `asymmetricCipherFormatControl` | 还原 `v-if` 隐藏条件 | ✅ 咬 |
| `errorCategoryUnsupported` | `remote` 判据挪到 `network` 之后 | ✅ 咬（2 条）|

**全部会咬** —— 没有"永远绿"的测试。

## 二、最重要的一条经验：**"探针不咬"先怀疑扰动，不是先怀疑代码**

第一轮探针有 4 个报"未咬"，其中 **3 个是假的**：

| 测试 | 我第一版的扰动 | 为什么不算回归 |
| :--- | :--- | :--- |
| `alertFormValidation` | `if (!name)` → `if (false)` | **保留了文案与 `return`**，而断言查的是"文案存在 + 位置在前" |
| `serverFormValidation` | 同上 | 同上 |
| `searchFailureState` | 把 `searchFailed` 重命名 —— 但只改了**第 1 处** | 被断言的是 `const searchFailed = ref(false)` 那句，没被改到 |

改用**真实回归形态**（还原 trim 取值 / payload 用原值 / 精确重命名被断言的那句）后，
三个全部立即变红。

⚠️ 一个 2 空格 vs 3 空格的断言、一个"改错了一处"的扰动，
都会让探针**静默失效**——而失效的样子和"测试没过"完全一样。

## 三、对既有测试的抽查（"扫描型"测试的有效性）

这类测试的形状是「扫描全仓库 → 断言 `offenders` 为空」，
天然有"扫描器失效 → 空集合 → 断言通过"的风险。抽查 4 个最像的：

| 测试 | 是否有「扫描范围有效」检查 | 判定 |
| :--- | :--- | :--- |
| `pluginDialog` | ✅ `files.length > 50` | 已覆盖 |
| `ipcChannel` | ✅ `files.length > 50`，且注释记录了它**曾抓到一次真实空转** | 已覆盖 |
| `useNginxConfig.loadServers` | —（不是扫描型，是行为测试：降级为 `[]`）| 不适用 |
| `editorHistory` | —（行为测试：清空画布后 `strokes.length === 0`）| 不适用 |

**结论：项目在这方面实践是好的**，两个扫描型测试都带了"扫描范围有效"断言，
`ipcChannel` 的注释里还留了它抓到空转的记录。

### 我的筛查判据本身也不准（记下来供后人）

我用的判据是「有 `toEqual([])` 且**没有** `toBeGreaterThan(0)`」，
结果把 `pluginDialog` / `ipcChannel` **误报**成缺检查 ——
因为它们写的是 `toBeGreaterThan(50)`，不是 `(0)`。

**教训同上**：判据写窄了会漏报、写宽了会误报；
两者的共同解法都是**先拿已知案例探一次**。

## 四、可复用的探针做法

```text
1. 备份目标源码（cp x x.pbak）—— ⚠️ 不要用 git checkout 撤销，
   本会话实测它会连**尚未提交**的修复一起回滚掉
2. 注入"真实回归形态"（还原成缺陷代码，而不是把条件改成 false）
3. npx vitest run <该测试>  → 必须看到 failed > 0
4. 从备份恢复，重跑确认回到绿
```

第 2 步的"真实回归形态"是关键：**把 `if (!x)` 改成 `if (false)` 不算回归**，
因为断言的往往是"这段文案/这段代码是否存在"，而不是运行时行为。
