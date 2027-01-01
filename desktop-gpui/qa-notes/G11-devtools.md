# G11-devtools 研发补测与修复记录

功能：DevTools 未覆盖工具计算正确性逐项核对与修复
隔离环境：`/tmp/lite-G11-devtools/{data,home,xdg-config,xdg-data,xdg-cache,shots}`，`theme=aurora`（浅色），独立 Xephyr `:1026`（1440×900），`SUPERTOOL_LITE_DATA_DIR=/tmp/lite-G11-devtools/data`、`HOME=/tmp/lite-G11-devtools/home`，未触碰生产库 `~/.supertool/supertool.db`、正式版/主工作区/其它功能进程。测试二进制为 worktree `target/debug/desktop-gpui`（最终 `cargo build` 11:32 生成，晚于最终源码改动）。

## 1. 加密/密钥/OpenAPI/国密报文（真值对照）

真值工具：`openssl 3.5.10`（legacy provider 用于 DES/3DES/RC4）、Node `crypto-js`/`sm-crypto`/`jsencrypt`、Python `hashlib/hmac`。Rust 侧单测固定向量见 `devtools_extra::extra_tests::crypto_openapi_smpacket_truth`、`legacy_des_and_rabbit_vectors`、`sm2_roundtrip_and_wire_compat`、`rsa_keygen_and_roundtrip`、`navicat_and_openapi_vectors`。

- AES-128-ECB("Hello World", key=000102..0f) = `7dac0ef1c64ed14497730815a8ac4e84`（openssl enc 一致）；解密还原。
- AES-128-CBC("Hello World", key/iv 0001..0f/1011..1f) = `837b064e9869328b99eeece694813aae`；AES-256-ECB = `f2dcf99e1f76190cea379a3bdd855712`（均 openssl 一致）。
- SM4-ECB = `4a06f7f1ea2d1868a017a6730d277694`，SM4-CBC = `2b30dd6f3247427df2fce0ec3fb37c10`（openssl/sm-crypto 一致）；SM4-CBC 解密 PKCS7 还原。
- RC4("Plaintext","Key") = `bbf316e8d940af0ad3`（已知向量一致，解密还原）。
- DES-ECB = `fece28f58618b10a8ff120c76f8eff9a086f9a1d74c94d4e`；3DES-ECB = `3bfd3355a8582f5eb2c7b637b28072252e24eeb85aef49ae`；DES-CBC = `422164cc47a76a228eb1a4d301f6c10b`、3DES-CBC = `3567234a5afdf7f76e51385a7c6a31cf`（CBC 真值来自 openssl `-des-cbc`/`-des-ede3-cbc`），加解密往返通过。
- Rabbit：与 crypto-js OpenSSL 风格带盐 base64 双向互通（`U2FsdGVkX18BAgMEBQYHCC4hci3orbpSFQR6rA==` → `hello rabbit`）；明文/hex/base64 往返通过。
- SM2：密钥生成返回 130 位 `04` 公钥 + 64 位私钥；与 `sm-crypto` 双向交叉解密通过（含默认 C1C3C4、`c1c2c3`/`no04` 选项与固定向量）。
- RSA 2048：`openssl pkey -pubin -in pub.pem -noout -text` 校验 SPKI 通过，`openssl rsa -in priv.pem -check` 输出 `RSA key ok`；pub 头为 `-----BEGIN PUBLIC KEY-----`（已修原 PKCS#1 头，JSEncrypt 兼容），priv 为 PKCS#1；与 openssl/JSEncrypt 加解密互通、中文/hex/base64 往返通过。公钥缺失时明确报 `RSA 公钥解析失败：请粘贴 PEM 格式公钥…`。
- OpenAPI：签名待签名串 `buyCount=2&faceValue=10&outTradeNo=VQ1&partnerId=C1740965852`，MD5 `31e060b2b1af3b4c8af1cdb7556bd02d`（`hashlib.md5` 一致）；验签样例（data 重序列化+跳过空 msg）本地 `5ec7672be49908188ccf69a65615abee` 返回 `✅ 验签通过`，错误 sign 返回 `❌ 验签失败`；AES-ECB 字段加密 `13800000000` → `/T7IcquR2VtRpr1T0G52WA==`（CryptoJS 一致），解密还原，错密钥报错。
- 国密报文：Web SM4 PKCS7 `{"a":1}` + key `0123456789abcdef` → `b530431ba319d61616353194c688691f`（sm-crypto 一致），解密还原；凭据报文样本解密（secret+signkey）得 `{"orderNo":"202609070001","amt":1}` 且验签 `✅ 验签通过`（SM3 `32EF151D…FFE54`，`sm-crypto` 一致）；仅 secret 时跳过验签并明文提示；无 sign 报文算签 `32EF151D…`；加密生成含 UUID/time_stamp/sign 的完整报文，再解密验签通过；长 secret 按前 32 位截断（原版 normalizeSecret 语义）。
- 所有生成密钥在界面 `input_b` 回显，可复制/随后直接加解密使用。

## 2. 哈希/HMAC/文件哈希

- MD5/SHA1/SHA224/SHA256/SHA384/SHA512/SM3/Keccak512/RIPEMD160 对 `"abc"` 与 openssl/python hashlib 真值逐项一致（含大小写算法参数归一化与 HEX 大写选项）；完整 9 条向量固定在 `devtools_logic::devtools_tests::truth_hashes_hmac_url_entities_unicode_base_convert_color_diff`。
- HMAC "Hi There"/key：MD5 `eb01ff92…4725`、SHA1 `37dc8976…12d7`、SHA224 `521219…e73e`、SHA256 `e75865ac…3cf6`、SHA384 `fd6a2f…a49a`、SHA512 `227a38aa…011a`（Python `hmac` 一致）；界面下拉 4 算法 + 大写选项均映射真实实现。
- 文件哈希入口（`apply_file_picked` 的 `crypto-file`）：真实 `std::fs::read(path)` 读取原始字节，调用与文本同源的 `hash_bytes_tool` 输出 MD5/SHA1/SHA256/SHA512/SM3；文件选择器实机已验证能打开隔离 HOME、列出并选中文件（截图 `25-filepicker.png`/`26-filepicker-selected.png`），不存在 mock 哈希。

## 3. 编码/时间/序列化/文本

- Base64：标准/URL-safe（去填充）编解码、非法输入报错；实机 `Hello SuperTool W7` → `SGVsbG8gU3VwZXJUb29sIFc3`；交换输入/输出后反解还原；文件→Base64 实机选择 `/tmp/lite-G11-devtools/home/pick_me.txt` → `RmlsZSBHMTEgYnl0ZXMK`（与 `base64` 命令一致，15 字节）；Base64→文件实机保存 `/tmp/lite-G11-devtools/home/Downloads/hello_g11.txt`（18 字节，内容 `Hello SuperTool W7` 精确）；Base64 解码为文件在输出区追加保存路径与字节数。
- URL：Component/URI/Form 三策略（原版下拉一致），`https://example.com/a b?q=中文&x=1` 编码与解码往返、Form 空格→`+`、`%` 后缺位/非法十六进制报错。
- Unicode：UTF-16 代理对（`中文ABC😀` → `\u4e2d\u6587ABC\ud83d\ude00`，解码还原）、`\u{1F600}`、孤立代理拒绝；HTML 实体按码点编解码（十进制/十六进制）；CSS 实体 `\4E2D\1F600` 编解码。
- Hex：UTF-8 字节往返、大写选项、非法 hex 报错；JWT 解码 header/payload 并明确“未验证签名”。
- HTML：转义 `&lt;/&gt;/&amp;/&quot;/&#39;`；解码支持有名实体（`&amp;`/`&nbsp;`/`&lt;`）、十进制/十六进制数字实体（`&#128512;`/`&#x4e2d;`）真实还原中文/emoji。
- 时间戳：本地时区一致性（`1700000000` ↔ 本地时间，日期→时间戳按本地解释，已修原 UTC 偏移导致的反向不一致）；秒/毫秒往返、非法格式报错。
- 时间计算：日期加减 days/months/years（含月末/闰日夹取）、日期间隔（天数/周/月/年/小时/分钟=原版公式）、工作日跳过周末与向前/向后（2026-01-01 +3 → 2026-01-06 周二；周末起算 +1 → 2026-01-05 周一）。
- Crontab：字段校验、描述与下次执行；支持周日 `7`（原版 `0 0 * * 7` 应有效，已修报错）、`dom` 与 `dow` 同时限定时按 AND 语义（`0 0 1 * 1` → 2027/02/01、2027/03/01）、`*/5`/`0 */2`/`0 9 * * 1-5`/年度描述正确；非法值如 `8`/`60`/字段不足报错。
- JSON/代码格式化：JSON 2/4 空格与压缩、错误输入报错；JS/TS/HTML/CSS 等格式化与带字符串/注释感知的压缩（不再误改字符串引号/空格，`function a(){var s="a  b";return s;}`）；SQL 格式化/压缩；YAML 对齐；Markdown 标题/空行规范；备注：JSON 输出键序以 serde_json 当前实现为准（语义等价）。
- 序列化：PHP serialize 使用 UTF-8 字节长度（中文 `s:6:"张三"`），与 PHP 真实串互相解析；PHP Array/JSON 往返；XML 数组子标签正确单数化（`tags→tag`）且不再把 `status` 误截为 `statu`；XML 解析对缺结束标签/多余结束标签真实报错；YAML 往返；Properties 嵌套数组展开为 `m[0][0]=1…` 并可反向还原（原 `[object Object]` 垃圾已修）。
- 正则：匹配/忽略大小写/多行、替换 `$1` 分组（`a12 b34` → `a[12] b[34]`）、非法正则报错。
- 文本处理：大小写/命名/中文标点互转/去重/排序/逆序排序/行反转/按长度排序/随机打乱（内容保留）/去空行（不再 trim 保留行）/行号增删/反转/合并/逗号分行/词去重/统计（含字节数、中文字符）；Sentence case 对齐原版（`User name`）。
- 变量名：camel/Pascal/snake/kebab/CONSTANT/Sentence 与原版单词拆分一致。
- 拼音：`pinyin-pro` 词库多音字（重庆银行→chóng qìng yín háng、长城→cháng chéng、音乐→yīn yuè）、带声调/无声调/首字母、空格/逗号/横线/无分隔与自定义分隔符、`strip_tone`、混合 ASCII。
- ASCII：字符/十进制/十六进制/八进制/二进制表与整串汇总，`A`→`0x41`；diff：LCS 行级对齐（插入/删除计数与行号正确，不再按位置硬配对，超大输入保护）。

## 4. 图像/二维码/条码

- 二维码：qrcodegenn 真实生成 L/M/Q/H 四档，页面下拉 L/M/Q/H 默认 M，尺寸输入 100~1000（对齐原版 `min=100 max=1000 step=50`，超出范围明确报错）；实机切换 H 再执行预览由 25×25 变为 29×29 模块；保存 PNG 实机落盘 `/tmp/lite-G11-devtools/home/Downloads/qrcode.png`（256×256，真实 PNG 头），用 `jsQR` 解码得 `https://example.com`。外部批量校验 L/M/Q/H × 尺寸 100/128/256/512 全部 jsQR 解码成功；64px 在 Q/H 下过密难解码，故 UI 最小尺寸限制 100 与原版一致、不放行不可靠小尺寸。
- 条码：9 种格式全部生成并保存 PNG（真实 PNG、像素行与 bits 精确对应）；与 `jsbarcode` 对照：CODE39/EAN13/EAN8/UPC-A/ITF14/MSI/Pharmacode/Codabar 位串逐位一致（ITF14 校验权重修复后 1234567890123 → 校验位 1 与 jsbarcode 一致）；CODE128 使用标准 Code128B 子集编码 `123456`（121 模块；JsBarcode 默认对纯数字自动选 C 子集所以长度不同，内容等价，码表与 JsBarcode 常量一致）。实机切换下拉到 ITF14，示例自动填 13 位 `1234567890123`，执行显示 `12345678901231`（155 模块），保存 `/tmp/lite-G11-devtools/home/Downloads/barcode.png`（342×144），导出行位串与 jsbarcode ITF14 真值逐位一致；其它格式保存文件均通过图像解码与像素校验。保存目录统一为系统下载目录/`~/Downloads`（隔离 HOME 下即 `home/Downloads`，自动创建），路径与尺寸回显在输出和状态栏。
- 图像处理：实机/单测生成 40×20 源图，`20x10,png,80/jpg,70/webp,80/bmp,80/gif,80` 均真实输出 `<stem>_lite.<ext>` 文件，`image::open` 读出 20×10 且格式头对应；仅格式 `jpg,50` 保留尺寸可用；非法路径/尺寸（`badx10`、0/超 8192）/非法质量（101）/不支持格式（tiff）明确报错，不再静默忽略错误选项。

## 5. 计算/其他

- 计算器：优先级、括号、幂、`%` 同时支持后缀百分比（`50%`→0.5、`200*10%`→20）和取模（`10%3`→1）；阶乘、三角、对数/ln、abs/floor/ceil/round、sqrt/cbrt、min/max、pow、square/cube/inv/pi()/e()，与 JS/数学真值一致；非法表达式/未知函数报错。
- 进制：2~64 任意互转（含 0-9、A-Z、a-z、+、/ 字母表对齐原版 `BASE64_CHARS`）、负数、大整数 `9007199254740993` 不丢精度；`255→64` = `3/`、`3/→10` = `255`；非法源进制/数字/范围报错（界面源进制非法不再静默回退 10）。
- 颜色：#RGB/#RRGGBB/rgb/rgba/hsl/hsla 解析与 hex/rgb/hsl 输出（`#0ea5e9` → `#0EA5E9 · rgb(14,165,233) · hsl(199,89%,48%)`、`hsl(0,100%,50%)`→`#FF0000` 等），越界报错。
- 单位：因子与原版精确表达式一致（长度/面积/体积/质量/温度/压强/功率/能量/密度/力/时间/速度/数据/角度）；`m/s>km/h`、`ms>kmh`→3.6，`lb>oz`→16，`C>F` 100→212，`K>C` 0→-273.15，`GB>MiB`→953.6743164，`GiB>MB`→1073.741824，`deg>rad` 180→3.141592654；支持常见符号别名（m/s、km/h、°C 等），跨类别/未知单位/非数值报错。
- 原码/反码/补码：8/16/32/64 位全部覆盖；-1(8)=补码 11111111/0xFF；-128(8) 原/反码明确“不可表示”补码 10000000；16 位 32767=0111111111111111/0x7FFF；64 位 -1=0xFFFFFFFFFFFFFFFF/无符号 18446744073709551615；溢出/非整数/非法位宽报错。
- 房贷提前还款：`simulate_loan` 与 `src/views/devtools/tools/loanCalcLogic.ts` 用 Node TS 直接对照，默认 100 万/4.2%/30 年/已还 12 期：剩余总利息 `718786.73`、等额本息 shorten 计划总利息 `615480.48`、剩余 317 个月/结清 329 期、逐年还本/利息/提前还款逐项一致；等额本金 reduce+shorten 组合：基准剩余利息 `590391.67`、计划 `528691.87`、剩余 337 个月一致；输出中“按计划剩余还款总额”=剩余本金+计划剩余利息（自洽）。
- 随机/UUID：字符集 U/L/D/S 与自定义附加字符、排除混淆 `0O1lI|`、不重复、分隔符与长度/数量校验（默认 ULD 对齐原版）；UUID v4 格式（version=4、variant=8/9/a/b）批量/大写/去横线/数量 1~100 校验。
- IP：CIDR 掩码/反掩码/网络/广播/首末可用/主机数（/24 254、/30 2、/31 2、/32 1）、无前缀按原版有类默认 /8 /16 /24、分类与进制/二进制输出，非法 IP/CIDR 报错。
- ARM/HEX：修复 MOV 立即数操作码误用 BIC 的缺陷（`MOV R0,#0` → 真值 `E3A00000`，原 `E3C00000` 错误）；解码恢复立即数数据指令（E3A00000→MOV R0,#0）；支持旋转立即数（0x100 编码/解码往返）、ADD/SUB 立即数、条件后缀（MOVEQ）、B/BL、NOP（MOV R0,R0 `E1A00000`）。

## 6. 真实硬边界（不伪造）

- 二维码图片解析：页面只提供生成/预览/保存 PNG，明确无解析按钮与说明“二维码图片解析（需视觉解码库）不做假按钮”。
- Bcrypt：算法下拉无 Bcrypt 选项；直接调用返回“不支持”错误，不伪造结果。
- `wss://`：`ws_tool` 返回 `暂不支持 wss://（TLS WebSocket）；请使用 ws:// 或通过本地反向代理`；非法地址/空输入报错。`ws://` 真实 TCP 握手实现保留。
- 需要外网的 IP/URL 查询：IP 查询/HTML URL 抓取走真实 HTTP，失败如实报错；不从本地伪造成功。代码格式化非 prettier 全量（既有边界）。

## 7. 本轮修复的真实缺陷汇总

1. HMAC 仅支持 MD5/SHA1/SHA256 → 补齐 SHA224/SHA384/SHA512 并大小写不敏感。
2. URL 只有 component 策略 → 按原版补齐 component/uri/form 三策略与 Form 解码 `+→空格`。
3. HTML 解码只处理少量实体 → 真实有名/十进制/十六进制实体解码（含 `&nbsp;`/emoji）。
4. Unicode 编码非 BMP 未输出 UTF-16 代理对 → 改为代理对并支持 `\u{...}`、拒绝孤立代理；补齐 HTML/CSS 实体编解码且按码点处理 emoji。
5. diff 按行位置硬配对 → LCS 行级 diff（带插入/删除计数与保护）。
6. 变量名拆分粗糙/缺 Sentence case → 重写单词拆分并对齐原版 Sentence case。
7. 进制转换仅支持小范围 → 重写 BigUint 任意精度 2~64、负数、原版 Base64 字母表、严格校验。
8. 颜色仅 hex/rgb → 支持 #RGB/rgba/hsla 与 hsl 输出。
9. 时间戳日期→时间戳按 UTC、与时间戳→日期本地时区不一致 → 统一本地时区。
10. 国密报文 16 字节 secret 解包 panic → 修正 `[u8;16]`；解密无签名 key 时不再强制验签，跳过并提示；加密/验签/无 sign/空值异常路径修复。
11. 密钥归一化按字节截断 32 → 改为按字符取 32（对齐原版 slice）。
12. OpenAPI 验签/AES 分支与签名算法复核通过（无静默假成功）。
13. RSA 公钥输出 PKCS#1 → 修正为 SPKI `PUBLIC KEY`（JSEncrypt 兼容，仍可 openssl 校验）。
14. PHP serialize 字符串长度用字符数而非 UTF-8 字节 → 改为字节长度；反序列化按字节边界推进。
15. Properties 嵌套数组输出 `[object Object]` → 递归展开 `a[0][1]`。
16. XML 数组子标签去复数误伤 `status` → 改为安全单数映射。
17. JS/代码压缩破坏字符串/引号/空格 → 字符串与注释感知压缩。
18. 文本去空行误 trim 保留行、随机打乱未打散 → 修复并补逆序排序。
19. 计算器 `%` 仅后缀百分比 → 兼容取模；补 square/cube/inv/pi/e。
20. 房贷提前还款年末时点/相对年份与 reduce/shorten 重算错误 → 重写并与原版 TS 公式逐项数值一致；剩余还款总额公式修正为剩余本金+计划利息。
21. ITF14 校验位权重顺序错误 → 修正 3/1 权重，与 jsbarcode 一致。
22. ARM MOV 操作码错为 BIC、立即数解码不可达 → 修复 MOV=0xD、立即数解码、旋转立即数、条件后缀、NOP。
23. Crontab 周日=7 被拒、dom+dow 语义/描述年度错误 → 支持 7、AND 匹配、重写描述。
24. 单位换算缺少符号别名（m/s、km/h 等）→ 增加别名并保留显示原文；图像处理非法尺寸/质量/格式被静默忽略 → 明确报错。
25. 二维码尺寸范围与解码可靠性：最小 64 时高容错小尺寸易失败，界面改为原版 100~1000 并校验越界。
26. Base64→文件保存未回显结果/下载目录依赖不明确 → 统一 `download_dir_path()`（系统 Downloads 否则 `~/Downloads` 自动创建），保存后追加路径与字节数到输出；`qrcode.png`/`barcode.png`/图像 `*_lite.<ext>` 真实写入隔离路径。
27. 下拉选项补齐/对齐：URL 三策略、Unicode 6 操作、拼音分隔符、二维码 L/M/Q/H、条码 9 格式、进制目标 2/8/10/16/32/64、原码位宽 8/16/32/64、加密 13 算法（无 Bcrypt）、OpenAPI 4 分支、国密报文 5 分支、时间戳/时间计算方向等；相关顺序/默认值（QR 默认 M）由 `devtools_view::view_tests` 锁定。
28. 示例按钮按当前模式/下拉填充可用样例（二维码/条码 EAN8/ITF14/Pharmacode/Codabar/CODE39、时间戳两方向、时间计算三模式、序列化双向、加解密 CBC IV/DES/3DES/Rabbit、OpenAPI 四分支、国密五分支、Base64 编解码、Hex 两方向），避免切换后点示例立即报错。
29. 输出错误/成功色改为主题语义色（`ui_style::error_c()/primary_c()`），不再硬编码亮红/亮青；页面在 aurora 浅色下无硬编码深色块。

## 8. 实机（隔离浅色 theme=aurora）验证证据

截图目录（临时隔离环境）：`/tmp/lite-G11-devtools/shots/`，关键项：
- `03-devtools.png`：DevTools 宫格门户浅色无深色块（40 工具、分类/卡片正常）。
- `04-search-qr.png` → `05-qr-tool.png`：搜索 `qrcode` 并进入二维码工具，标准下拉/输入框/按钮完整。
- `10-qr-generated.png`：填充示例+执行生成 25×25 预览；`11-qr-ecc-menu.png` 下拉展开 L/M/Q/H；`12-qr-ecc-H.png` 选 H；`14-qr-saved2.png` 执行后 29×29，保存路径与尺寸回显。
- `/tmp/lite-G11-devtools/home/Downloads/qrcode.png`：真实存在 1682 字节，jsQR 解码为 `https://example.com`。
- `17-barcode-menu.png` 条码格式下拉 9 项；`18-barcode-itf14-selected.png` 键盘选 ITF14；`19-barcode-saved.png` 示例自动填充 13 位、输出校验位 1、保存 `/tmp/lite-G11-devtools/home/Downloads/barcode.png`（1041 字节，342×144）；行位与 jsBarcode ITF14 真值 155 位逐位一致（`/tmp/g11_check_saved_bc.js` 输出 `match true`）。
- `22-base64-run.png` 示例编码输出 `SGVsbG8gU3VwZXJUb29sIFc3`；`23-base64-swap.png` 交换输入/输出成功（状态“已交换输入与输出”）；清空后重新输入；`24-base64-file-saved.png` Base64→文件保存 `/tmp/lite-G11-devtools/home/Downloads/hello_g11.txt`（18 字节，`cat` 精确 `Hello SuperTool W7`）。
- `25-filepicker.png`/`26-filepicker-selected.png`/`27-base64-file-encoded.png`：文件选择器居中弹窗（隔离 HOME → Downloads/pick_me.txt），选中并确认后真实读取 15 字节并输出 `RmlsZSBHMTEgYnl0ZXMK`（与 `base64` 命令一致）。
- 示例/复制/交换/清空按钮均保留；交换、清空、按模式填充示例已实机点验；复制按钮未改逻辑（沿用既有 clipboard 写入）。
- 首页/工具页/下拉层均为 aurora 浅色；下拉当前项紫色高亮为既有 gpui-kit 全局 token 现象（G06 已记录），非本模块硬编码深色块。

## 9. 测试与构建结果

- `cargo test -p desktop-gpui --offline devtools`：**17 passed / 0 failed**（`devtools_logic` 5、`devtools_extra` 11、`devtools_view::view_tests` 1；含全部真值向量、密钥/SM2/RSA 往返、序列化/格式化/文本/拼音、计算/随机/UUID/IP/时间/Cron/单位/补码/ASCII、二维码/条码/图像真实文件）。
- `cargo test -p desktop-gpui --offline`：**218 passed / 0 failed / 3 ignored**（全绿）。
- `cargo build -p desktop-gpui --offline`：成功，二进制 `target/debug/desktop-gpui`。
- 自测结束已停止本槽位启动的 `desktop-gpui` 与 Xephyr `:1026`；未触碰其它槽位/显示号/生产库/主工作区/deb。

## 10. 改动文件

- `desktop-gpui/src/devtools_logic.rs`：哈希/HMAC/实体/URL/Unicode/进制/颜色/时间戳/diff/变量名修复与单测。
- `desktop-gpui/src/devtools_extra.rs`：加密/密钥/OpenAPI/国密报文/单位/补码/IP/ARM/时间/Cron/序列化/格式化/文本/计算/贷款/条码/二维码/图像/边界修复与真值单测；移除临时探针，保留正式回归测试。
- `desktop-gpui/src/devtools_view.rs`：下拉/选项/示例/尺寸校验/保存路径回显/语义色与视图选项测试。
- `desktop-gpui/qa-notes/G11-devtools.md`（本文件）。
- 未改共享文档、共享 state、shell/main/Cargo/bridge；未 commit/push/merge；未打包 deb。
