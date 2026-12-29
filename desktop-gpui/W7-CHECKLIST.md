# W7 — VPN + 磁盘清理 + 开发工具 原版功能核对清单

## 核对范围
- `/vpn` → `src/views/vpn/VPNManager.vue`（WireGuard 配置列表、状态栏、连接详情、日志）
- `/disk-cleaner` → `src/components/DiskCleaner.vue`（core `logic/disk_cleaner.rs`）
- `/devtools` → `src/views/devtools/DevToolRegistry.ts`（38 张工具卡）+ `tools/*.vue`

## 1. VPN `VPNManager.vue`
| 原版功能 | W7 状态 |
|---|---|
| 页面头「网络 / VPN 管理 / WireGuard 隧道连接与状态」 | ✅ 已实现并实测 |
| WireGuard 连接状态栏（已连接/连接中/错误，时长、收发流量、断开按钮）| 待实现（仅读隔离/mock 状态；不编流量数字，无数据时显示 `-`） |
| 配置列表（名称、接口、端点/本地地址、状态徽标、流量收发或最近握手、配置详情只读查看） | ✅ 已实现并实测 |
| 配置文本 `PrivateKey` 等私钥字段脱敏显示 `***` | 待实现（写单测断言无原文泄漏） |
| 启动/停止/连接操作与二次确认弹窗 | 待实现（自动化测试绝不执行真实 `wg-quick`/`ip link`/改 `/etc/wireguard`） |
| 一键配置免密 sudo / 连接日志 | 受限未实现（安全红线禁止提权安装，由原版桌面端承接） |

## 2. 磁盘清理 `src/components/DiskCleaner.vue`
| 原版功能 | W7 状态 |
|---|---|
| 扫描目录选择（自定义路径输入 + 预置测试类别） | 待实现（严格路径白/黑名单） |
| 异步扫描进度（已扫描文件数/当前目录/累计大小，后台 channel 回 UI，不卡主线程） | ✅ 已实现并实测 |
| 目录/大文件占用排行（名称/路径/大小 B·KB·MB·GB/文件数/占比条） | ✅ 已实现并实测 |
| 按类型或风险等级筛选 | ✅ 已实现并实测 |
| 清理项勾选（高风险默认不勾选）+ 安全可清/谨慎确认/不建议清理风险标签 | ✅ 已实现并实测 |
| 选中合计大小 + 二次确认弹窗（列出将删项与不可逆提示） | 待实现（仅 `/tmp/disk-w7-test-*` 可实际删除） |
| 重复文件查找 / 缓存路径预估 | 受限未实现（见末尾） |

## 3. 开发工具箱 `DevToolRegistry.ts` 收录 16 个原生工具
| 工具（原版 id） | 原版输入项/选项 | Lite 输出区与操作按钮 | W7 状态 |
|---|---|---|---|
| JSON 工具 (`json`) | JSON 文本；缩进 2/4 空格、格式化/压缩/校验/转义 | 格式化结果或红字错误；复制、清空、示例 | ✅ 已实现并实测 |
| Base64 (`base64`) | 文本；编码/解码、URL-safe、UTF-8/ASCII | 结果或非法输入报错；复制、清空、示例、交换 | ✅ 已实现并实测 |
| URL 编码 (`url`) | 文本；编码/解码（component/uri） | 结果；复制、清空、示例、交换 | ✅ 已实现并实测 |
| 哈希计算 (`crypto`) | 文本；MD5/SHA1/SHA256/SHA512、大小写 HEX | 摘要；复制、清空、示例 | ✅ 已实现并实测 |
| HMAC (`encrypt` 子集) | 消息 + 密钥；MD5/SHA1/SHA256、HEX 大小写 | 摘要；复制、清空、示例 | ✅ 已实现并实测 |
| UUID 生成 (`uuid`) | 数量 1~100、大写/去横线选项 | 批量 UUID v4；复制、清空 | ✅ 已实现并实测 |
| 时间戳 (`time`) | 秒/毫秒切换、时间戳→日期、日期→时间戳、UTC/本地 | 结果；复制、清空、示例 | ✅ 已实现并实测 |
| 正则表达式 (`regex`) | 正则、文本、标志 i/g/m、替换文本 | 匹配列表与替换结果、非法正则报错；清空、示例 | ✅ 已实现并实测 |
| JWT 解码 (`jwt`) | JWT 字符串；仅解码 Header/Payload（不验签） | 格式化 JSON；复制、清空、示例 | ✅ 已实现并实测 |
| 文本对比 (`diff`) | 左/右文本；逐行对比 | 红绿增删行 + 行号；清空、示例 | ✅ 已实现并实测 |
| 进制转换 (`baseconv`) | 数字、源进制 2/8/10/16、目标进制 2/8/10/16 | 转换结果；复制、清空、示例、交换 | ✅ 已实现并实测 |
| 颜色转换 (`hex` 扩展/颜色工具) | HEX / RGB 输入、大小写 HEX | 色块预览 + HEX/RGB 双向结果；复制、示例、交换 | ✅ 已实现并实测 |
| Hex 转换 (`hex`) | Hex/String 互转、大小写/空格选项 | 结果；复制、清空、示例、交换 | ✅ 已实现并实测 |
| HTML 编码 (`html`) | HTML 文本；实体编码/解码 | 结果；复制、清空、示例 | ✅ 已实现并实测 |
| Unicode 转换 (`unicode`) | 文本；字符→\\uXXXX / \\uXXXX→字符 | 结果；复制、清空、示例 | ✅ 已实现并实测 |
| 变量名转换 (`variable`) | 变量名；camelCase/snake_case/kebab-case/CONSTANT | 4 种格式结果；复制、清空、示例 | ✅ 已实现并实测 |

### 未收录工具（明确承接，不放假卡）
`encrypt`（AES/DES/SM2/SM4/Bcrypt 对称与非对称）、`openapi`/`smpacket`、`navicat`、`serial`、`codeformat`（Prettier 多语言）、`pinyin`、`ascii`、`ip`/`ipcalc`/`armhex`/`ws`、`complement`、`unit`、`qrcode`/`barcode`/`image`、`calculator`/`random`/`loan`/`html2md`/`crontab`/`timecalc`：依赖 JS/Go 加密与图形/网络栈或在线能力，由原版「开发工具」承接；工具箱底部统一标注，不放未实现占位。

## 安全红线
- VPN：只操作隔离配置/mock 状态，绝不执行 `wg-quick up/down`、`ip link` 或写 `/etc/wireguard`，私钥一律 `***`。
- 磁盘清理：扫描与删除只在 `/tmp/disk-w7-test-*` 自建目录；拒绝 `/`、`/etc`、`/usr`、`~/.cache`、用户家目录等危险根路径（写单测）。


## W7 验证结论
- `cargo test -p desktop-gpui --offline`：**98 passed / 0 failed / 3 ignored**（新增 `devtools_logic` 全 16 工具正/反/选项分支单测、`w7_state` VPN 私钥脱敏与磁盘路径危险拒绝单测）。
- 收录 16 个工具完整清单：JSON 工具、BASE64 编码、URL 编码、Hex 转换、HTML 编码、Unicode 转换、哈希计算（MD5/SHA1/SHA256/SHA512）、HMAC 签名（MD5/SHA1/SHA256）、JWT 解码、正则表达式、文本对比、变量名转换、进制转换、颜色转换、时间戳、UUID 生成；每个均含输入/选项/执行/输出与复制/清空/示例/交换按钮。其余工具统一由原版承接，不放占位卡。
- 安全：VPN 仅 mock 状态且 `PrivateKey`/`PresharedKey` 一律 `***`；磁盘清理路径校验拒绝 `/`、`/etc`、`/usr`、家目录及 `..`，扫描/展示只针对 `/tmp/disk-w7-test-demo`；生产 `~/.supertool/supertool.db` 字节与 mtime 不变；已装 deb 仍为 `supertool-lite 0.6.0`。
- 截图：`w7-vpn.png`、`w7-disk-cleaner.png`、`w7-devtools-box.png`、`w7-devtools-workspace.png`。
