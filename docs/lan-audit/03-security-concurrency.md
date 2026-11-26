# 局域网 IM 功能 — 安全与并发审查报告

- 审查范围：`core/src/lan.rs`(2561)、`core/src/commands_lan.rs`(1041)、`core/src/commands_im.rs`(693)、`tauri/src/commands/lan.rs`(314)、`webserver/src/im_download.rs`(81)
- 方式：**只读静态审查**，未修改任何源码。所有结论附 `文件:行号`。
- 审查日期：2026-11-26
- 结论标记：**已确认**=代码证据充分；**待验证**=需运行/环境确认。

---

## 0. 结论速览

| # | 问题 | 可利用面 | 等级 |
|---|---|---|---|
| H1 | `lan_save_temp_file` 文件名零校验 → 任意路径任意内容写盘（可覆盖） | Web 任意登录用户 / 本机 IPC | **高危** |
| H2 | 无鉴权的 TCP 49154 收文件 + `lan_set_receive_path` 任意目录 → 任意位置任意内容写盘 | 同网段任意主机 / 经 Web 链式 | **高危** |
| H3 | `lan_load_local_file_as_base64` / `lan_read_image_file` / `lan_upload_avatar` 读任意路径 → 任意文件读取（含 `supertool.db`、SSH 私钥） | Web 任意登录用户 | **高危** |
| H4 | `lan_open_file` / `lan_open_file_folder` 让 Web 请求在**服务器宿主**上 `open` 任意路径 | Web 任意登录用户 | **高危** |
| H5 | UDP 线程内 `&c[..100]` 字节切片越界 panic → **LAN 接收线程永久死亡且 `is_running` 仍为 true** | 同网段任意主机（1 个 UDP 包） | **高危** |
| H6 | 收文件循环不按 `file_size` 截断 → 单连接无限写盘（盘满） | 同网段任意主机 | **高危** |
| M1 | peer 身份完全无认证：可伪造/顶替任意 `userId`（冒充他人、改写通讯录地址） | 同网段 | 中危 |
| M2 | 消息无签名、不校验 `to` 字段、无重放保护 | 同网段 | 中危 |
| M3 | `lan_get_logs` / `lan_get_message_history` 不区分登录用户 → 多用户 Web 部署下跨用户内容泄露 | Web | 中危 |
| M4 | 无 `busy_timeout` + 独立 `Connection` + `let _ =` 吞错 → "database is locked" 造成静默消息丢失 | 并发场景 | 中危 |
| M5 | TCP `FILE` 头里的 `file_id` 未校验归属 → 改写他人 `chat_messages` 行 | 同网段 | 中危 |
| M6 | `stop()`→`start()` 线程/socket 泄漏，且 `stop_flag` 被重置 → 旧线程复活、49154 二次绑定失败 | 反复启停 | 中危 |
| M7 | 全局 `LAN_SERVICE` 锁在 TCP connect / 网络 I/O 期间持有 → 所有 LAN 命令串行阻塞（UI 假死） | 并发 | 中危 |
| L1 | `msg_history` / `file_transfers` 无上限，永不淘汰 | 长时间运行 | 低-中 |
| L2 | 大量 `lock().unwrap()`：任一线程持锁 panic → 互斥量中毒级联全挂 | 放大 H5 | 低-中 |
| L3 | `messageId` 缺失时（`broadcast_message` 等）前端补 UUID 且不打 `_local` → 兜底刷新出**重复气泡** | 残留 | 中低 |
| L4 | Web 端 `std::fs::read` 整文件进内存（注释称"流式"）、`im_download` 100MB/请求 | DoS | 中低 |
| L5 | IM 分片：乱序无校验、`UPLOAD_CHUNKS` 放弃上传后永久驻留内存 | 长跑 | 低-中 |
| L6 | IM 并发 complete 竞态（check-then-act 无事务）→ 重复文件消息 | 并发 | 低-中 |

> 关键背景（用于判定"可利用面"）：`webserver/src/dispatch.rs:1786-1832` 把 `lan_send_file` / `lan_save_temp_file` / `lan_load_local_file_as_base64` / `lan_open_file` / `lan_open_file_folder` / `lan_read_image_file` 全部注册进 Web dispatch；而 `webserver/src/security.rs:91` 的 `requires_admin` 名单中**没有任何 `lan_*` 或 `im_*` 命令**（已用脚本抽取确认 35 条全量名单，`lan_*`/`im_*` 交集为空）。即：**任一已登录的普通 Web 用户**即可调用上述命令，操作的是**运行 webserver 的那台机器的文件系统**。项目自身注释也确认 Web 是公网入口（`webserver/src/security.rs:160-163` 明确"运行 webserver 的那台机器"；`:235` 提到 cloudflared 隧道与本服务同机）。
>
> 对照要求中的护栏范式：`core/src/lan.rs`、`core/src/commands_lan.rs` 中 `validate_delete_path` / `validate_clean_dir` / `validate_path` 出现次数 **均为 0**（grep 计数 0/0）。而 `core/src/logic/nginx.rs:38` 与 `core/src/logic/disk_cleaner.rs` 已有成熟护栏（非空、绝对路径、层级≥2、无 `..`，归一化后校验）。LAN 文件面**完全没有**同等级护栏。

---

## 1. 高危问题

### H1 — `lan_save_temp_file`：文件名零校验，任意路径写入任意内容（可覆盖已有文件）

**证据**
- `core/src/lan.rs:2368-2379`：
  - `2372`: `let file_path = temp_dir.join(file_name);` —— `file_name` 来自调用方，**未取 `file_name()`、未拒绝 `..`、未做 canonicalize 前缀校验**。
  - `2376`: `fs::write(&file_path, decoded)` —— 内容为调用方给的 base64，`fs::write` 会**截断覆盖**已存在文件。
- 暴露链：`core/src/commands_lan.rs:622-636` → `tauri/src/commands/lan.rs:201-207`（桌面 IPC）→ `webserver/src/dispatch.rs:1781-1785`（`arg_str(&args,"fileName")` 原样透传）。

**攻击/触发路径**
```
POST /invoke  {"cmd":"lan_save_temp_file",
               "args":{"base64Data":"<任意字节 base64>",
                       "fileName":"../../../../Users/victim/.ssh/authorized_keys"}}
```
`temp_dir` = `~/.supertool/lan_temp`（`core/src/logic/data_dir.rs:49-51`），`join` 后 `..` 逐级上跳至家目录/根。父目录只需**已存在**（`~/.ssh`、`~/Library/LaunchAgents` 天然存在）。写入即成功。

**影响**
- 远程（Web 登录用户）→ 在**服务器宿主**任意可写位置写任意内容 → 覆盖 SSH `authorized_keys`、`~/.zshrc`、LaunchAgents/cron → **远程代码执行**（下一次登录/shell 启动即触发）。
- 桌面端虽需本机 IPC，但任何能触达 Tauri IPC 的渲染层/恶意页面同样可写。
- 亦可用于覆盖应用自身数据（如 `supertool.db`）导致数据破坏。

**同类缺陷（无护栏的兄弟接口）**：`lan_set_receive_path`（`core/src/commands_lan.rs:554-559` → `core/src/lan.rs:1936-1939` 仅 `create_dir_all` 后写入，**路径零校验**），与 H2 组合即任意落盘目录。

---

### H2 — 未鉴权 TCP 收文件 + 可任意指定落盘目录 ⇒ 任意位置任意内容写盘

**证据**
- 监听：`core/src/lan.rs:511-512` `TcpListener::bind(format!("0.0.0.0:{}", tcp_port_val))` —— **绑定全部网卡**，无任何来源校验。
- 握手形同虚设：`core/src/lan.rs:1180-1192` 只读一行 `LAN-SEND <id>` 记日志（`:1208-1214` 打印 "handshake verified"），**从不校验**该 id 是否可信；缺失握手也仅记为 `"unknown"` 并继续（`:1189-1191`）。
- 落盘目录可被远端指定：`core/src/lan.rs:502`（`receive_path` 快照）+ `1329` `PathBuf::from(receive_path).join(&file_name)`；而 `receive_path` 由 `lan_set_receive_path`（`core/src/lan.rs:1936`）设置，**无任何校验**，且从 Web 可达（`webserver/src/dispatch.rs:1762-1765`）。
- 文件名本身**已做** `file_name()` 净化（`core/src/lan.rs:1323-1326`），所以穿越不发生在文件名上——**但发生在目录上**。

**攻击/触发路径**
1. `POST /invoke {"cmd":"lan_set_receive_path","args":{"path":"/Users/victim/.ssh"}}`（或 `~/.config/autostart`、`/Library/LaunchDaemons`）。
2. 直连宿主 `49154`（与 Web 同主机，可达）：
   ```
   LAN-SEND attacker
   FILE authorized_keys 512 fid-1\n<512 字节攻击者公钥>
   ```
3. `handle_tcp_connection` 直接 `fs::File::create(save_path)` 写入（`:1352`），重名时还会自动加序号（`:1330-1350`），因此**不覆盖也能落盘**。

**影响**
- 无密码、无配对、无用户确认，**同网段任意主机**即可往受害者磁盘写文件；叠加 Web 的 `lan_set_receive_path` 后，**远程**登录用户也能指定落盘目录 → 任意文件写 → RCE。
- 落盘后 `file_name` 会被写进 DB 并由前端展示，用户点"打开"即触发 H4。

**修复方向（不改代码）**：收文件改为「先落沙箱临时目录 → 通知用户确认 → 再移动到用户确认的目录」；`set_receive_path` 只接受用户通过原生目录对话框选择的结果（用一次性 token 绑定，而非可任意 POST 的字符串）；`receive_path` 落盘前 canonicalize 并校验在允许根内。

---

### H3 — 任意文件读取（base64 回传），含数据库与凭据

**证据**
- `core/src/lan.rs:2382-2385` `load_file_as_base64`：`fs::read(file_path)` 直接读**任意绝对路径**，无前缀限制、无扩展名限制、无大小上限。
- `core/src/commands_lan.rs:638-649` 暴露；`webserver/src/dispatch.rs:1786-1789` 注册到 Web。
- `core/src/commands_lan.rs:956-997` `lan_read_image_file`：同样 `fs::read(&file_path)`（`:978`），仅根据扩展名猜 MIME，**不校验是否真是图片**；`:994` 把整个文件 base64 拼进 `url` 字段返回。
- `core/src/commands_lan.rs:478-528` `lan_upload_avatar`：`fs::copy(&source_path, &dest_path)`（`:513`）把**任意可读文件**复制到 `~/.supertool/avatars/`，并回报 `fullPath`（`:525`）；配合 `lan_read_image_file` 可二次取回。

**攻击/触发路径**
```
POST /invoke {"cmd":"lan_load_local_file_as_base64","args":{"filePath":"/Users/victim/.supertool/supertool.db"}}
POST /invoke {"cmd":"lan_load_local_file_as_base64","args":{"filePath":"/Users/victim/.ssh/id_rsa"}}
```
返回体即 base64 明文内容。

**影响**
- 读走 `~/.supertool/supertool.db`（含全部服务器/DB/CICD 配置）、SSH 私钥、`~/.aws/credentials`、浏览器 Cookie 库等 → **凭据全面泄露**。
- 注意 `supertool.db` 内的密码字段虽是 AES-256-GCM 密文，但密钥同在本机可读路径下，构成"库+钥同取"。
- 无大小上限：读大文件（如数 GB 日志）会造成内存尖峰（与 L4 同源）。

---

### H4 — Web 请求可在宿主执行 `open` / `xdg-open` 任意路径

**证据**
- `core/src/commands_lan.rs:651-662` `lan_open_file`：`Command::new("open").arg(&file_path).spawn()`（macOS）/ `xdg-open`，**无路径校验、无扩展名白名单、无用户确认**。
- `core/src/commands_lan.rs:664-682` `lan_open_file_folder`：同上，对 `parent()` 目录执行。
- 桌面端另有**一份重复实现**（未走 core）：`tauri/src/commands/lan.rs:215-243`，逻辑等价。
- Web 注册：`webserver/src/dispatch.rs:1790-1797`。

**攻击/触发路径**
```
POST /invoke {"cmd":"lan_open_file","args":{"filePath":"/Users/victim/Downloads/invoice.pdf"}}
```
或指向 `.app` / `.command` / `.terminal` / `.workflow` / `.scpt` / `.url`。

**影响**
1. **打开恶意文件**：配合 H2/H1 先把攻击者文件写到磁盘（或投递到 `~/Downloads`），再让宿主"以用户身份"打开 → 绕过"文件已下载需用户双击"的最后一道人工确认。
2. **记事本炸弹 / 应用轰炸**：脚本化循环调用 `lan_open_file` 打开大量/巨大文件或反复启动 GUI 应用，造成宿主无响应（DoS）。
3. `lan_open_file_folder` 可对任意目录弹 Finder，泄露目录结构存在性。

---

### H5 — 字节切片越界 panic 杀死 UDP 接收线程，且状态仍"运行中"→ **永久静默离线**

**证据（两个可达 panic 点，同在 UDP 接收线程内）**
- `core/src/lan.rs:844`：
  ```rust
  .map(|c| if c.len() > 100 { &c[..100] } else { c })
  ```
  `c` 是 `&str`，`c.len()` 是**字节数**，`&c[..100]` 在第 100 字节**不是字符边界**时 panic（`byte index 100 is not a char boundary`）。只要消息内容含 ≥34 个中文字符（3 字节/字，第 34 字跨越字节 99–101）就必然命中。
- `core/src/lan.rs:346`：
  ```rust
  "[UDP RECV] JSON parse failed from {} (len={}): {}", addr.ip(), len, &text[..len.min(100)]
  ```
  该分支只在 JSON 解析失败时走；攻击者发一个**合法 UTF-8 但非 JSON**、且第 100 字节落在多字节字符中间的数据包即 panic。
- 调用链：`core/src/lan.rs:321-341` —— 两处都在 `thread::spawn` 出来的 UDP 接收线程闭包内（`:279`），**无 `catch_unwind`**。

**为什么后果是"永久离线"而非"崩一次"**
- panic 只终止该线程（`Cargo.toml` 未设 `panic = "abort"`，release profile 见 `Cargo.toml:77-88`，仅设 `strip`/`lto`/`codegen-units`/`opt-level`），进程存活。
- `is_running` 是独立的 `AtomicBool`（`core/src/lan.rs:119`），**不会**因线程死亡而复位；`start()` 的守卫（`:177-180`）与 `ensure_running()`（`:569-574`）都只看 `is_running` → 认为"仍在运行"，**永不重启接收线程**。
- 结果：UI 显示在线、心跳线程仍在向外广播、能发消息，但**再也收不到任何对端消息/文件**，直到用户手动重启应用。这正是任务描述中"panic 会杀死整个 LAN 线程 → 之后永久离线"的具体形态。

**影响**：单个伪造 UDP 包即造成**持续性拒绝服务**（且表现为"对方不回我"的疑难杂症，排查成本高）。

**同类脆弱点（同一线程/相邻路径）**
- `core/src/lan.rs:1178` `stream.try_clone().unwrap()` —— fd 耗尽时 panic（仅杀该连接线程）。
- 大量 `lock().unwrap()`（见 L2）：任一持锁线程 panic → 互斥量中毒 → 其余线程在同一 `unwrap()` 上连环 panic。

---

### H6 — 收文件循环不按声明大小截断 ⇒ 单连接无限写盘

**证据**
- 声明大小上限检查：`core/src/lan.rs:1287` `const MAX_FILE_SIZE: u64 = 500*1024*1024;` + `:1315-1322` 超限即 return —— **只校验头里的 `file_size` 字段**。
- 实际写入循环：`core/src/lan.rs:1363-1413`，唯一退出条件是 `Ok(0)` 或读写错误；**`received` 累加（`:1372`）后从不与 `file_size` 比较、也不 break**。
- 也没有 socket 读超时（全文件无 `set_read_timeout`，grep 仅命中 `set_nonblocking`（`:223`，那是 UDP socket））。

**攻击/触发路径**
```
LAN-SEND x
FILE big.bin 1 fid-2\n<持续灌 10GB 数据>
```
头里声明 1 字节（通过 500MB 检查），随后不限量发送，受害机一路写到磁盘满。

**影响**：同网段任意主机一个连接即可打满受害者磁盘（影响整个操作系统，不止本应用）；且没有读超时 → 慢速发送的僵尸连接可长期占用线程（配合 M6 的"每连接一线程"放大为线程耗尽）。

---

## 2. 未授权接入 —— 直接回答任务问题 1

**有没有消息签名 / 配对校验 / 共享密钥？**
**没有。** 已 grep 确认 `core/src/lan.rs`、`core/src/commands_lan.rs` 中 `hmac` / `Hmac` / `signature` / `shared_secret` / `preshared` / `pairing` **零命中**。身份唯一的"来源"就是数据包里自称的 `userId`。

**能否伪造 peer 身份、冒充别人发消息？——能，已确认。**
- peer 注册：`core/src/lan.rs:650-677`。`peer_id` 直接取 `data["userId"]`（`:609`）；`name` 取 `data["userName"]`（`:619-623`，缺省回落到 `peer_id`）；`address` 取**真实 UDP 源 IP**（`:670`）。随后 `peers_map.insert(peer_id, peer)`（`:677`）——**同名 id 会被无条件覆盖**。
- 冒充两种形态：
  1. **顶替**：攻击者用受害者通讯录中已存在好友的 `userId` 发心跳 → 该项被覆盖为攻击者 IP（`:670`）→ 受害者此后发给"张三"的消息**全部投递到攻击者**。
  2. **伪装新身份**：任取 `userName:"张三"`，受害者通讯录新增一个"张三"（前端仅按 id 区分，`peer_id` 由攻击者自选）。
- 收到的消息内容不做任何来源校验：`core/src/lan.rs:793-852` 直接把 `msg.from` / `msg.fromName` 落库并 emit 给前端（`:850`）→ 前端按 `data.from === props.peer.id` 匹配（`src/views/LAN/ChatPanel.vue:670`），因此**只要 `from` 写成好友 id，气泡就显示为该好友发来**。
- 无重放保护：`messageId` 未做已见集合校验，`:794-795` 直接 push；DB 层是 `INSERT OR REPLACE`（`core/src/db/lan.rs:237-241`），同一 id 重放会**覆盖**既有行（造成内容被替换而非去重）。
- 不校验 `to`：`:793-852` 全程未比较 `msg.to` 与 `my_user_id`，任何 peer 可向本机注入"发给别人"的消息（同样落库、同样弹气泡）。

**`lan_send_message` 的 target 是否可任意指定（能否向任意 IP 发送）？——不能直接指定 IP，但目标被 peer 表间接劫持。**
- 证据：`core/src/lan.rs:1633-1634` `let peer = peers.get(peer_id).ok_or("Peer not found")?;` —— 目标必须已存在于 `peers` 表；UDP 发送用 `format!("{}:{}", peer.address, peer.message_port)`（`:1693`），TCP 用 `peer.address` + **硬编码** `FILE_TRANSFER_PORT`（`:1723`）。
- 因此**不能**用任意 `peer_id` 拼出任意 IP。但 `peers` 表的地址来自数据包的**源 IP**（`:670`），而 peer 身份可伪造（上条）——攻击者先以目标 `userId` 广播心跳，受害者随后调 `lan_send_message` 时目标就是攻击者 IP。**结论：IP 由报文来源决定、身份由报文自称决定，两者都可被局域网内攻击者操控。**

---

## 3. 路径穿越与任意文件读写 —— 直接回答任务问题 2

| 命令 | 路径校验 | 结论 |
|---|---|---|
| `lan_send_file` | `file_path` 任意（`core/src/lan.rs:1945-1962`，仅 `fs::metadata` 判存在）；`peer` 受 peers 表约束 | **任意本地文件外发**：Web 用户可把宿主任意可读文件（私钥、db）发给 LAN 内任一已发现 peer（`core/src/commands_lan.rs:584-610`）。`resume_offset` 未校验 ≤ 文件大小（`:2181-2185`），可无意义 seek |
| `lan_save_temp_file` | **无**（`core/src/lan.rs:2372`） | **H1 任意写** |
| `lan_load_local_file_as_base64` | **无**（`core/src/lan.rs:2383`） | **H3 任意读** |
| `lan_open_file` / `lan_open_file_folder` | **无**（`core/src/commands_lan.rs:651-682`；`tauri/src/commands/lan.rs:215-243` 重复实现） | **H4 任意打开** |
| `lan_upload_avatar` | 源路径**无**（`core/src/commands_lan.rs:495-513`）；目标名由时间戳+扩展名生成，扩展名来自源文件名 | 任意读+复制到 avatars（H3 变体）；扩展名未过滤（`..`/超长可写入文件名，影响有限） |
| `lan_get_avatar_path` | 仅拼接、不读盘（`core/src/commands_lan.rs:530-552`），`avatar:` 后内容可含 `../` | 路径**泄露**（返回任意拼接结果）；配合 H3 直接读 |
| `lan_read_image_file` | **无**（`core/src/commands_lan.rs:978`） | **H3 任意读**；且不校验是否图片、无大小上限 |
| 接收落盘（TCP） | 文件名**有**防护：`PathBuf::from(raw_file_name).file_name()`（`core/src/lan.rs:1323-1326`），`..` 与分隔符被剥掉 | 文件名安全；**但目录不安全**（H2） |
| `lan_set_receive_path` | **无**（`core/src/lan.rs:1936-1939`） | H2 的放大器 |

**是否有 `validate_delete_path` / `validate_clean_dir` 同等级护栏？——完全没有。**
二者在 `core/src/logic/nginx.rs:38-73` 与 `core/src/logic/disk_cleaner.rs` 中已实现（空/非绝对/层级<2/含 `..` 四道校验，且注释明确"归一化之后校验"）。LAN 面 grep 计数为 0。**建议把 LAN 所有"调用方给路径"的入口收敛到同一套 `validate_*`（或新增 `validate_under(dir, candidate)`），并加"拒绝理由来自护栏"的断言测试**（参考 CLAUDE.md 第 18 条：只断言失败会在无护栏环境假通过）。

**`lan_open_file` 能否让远端请求触发本机打开任意路径？——能，见 H4。** 且**没有**"仅允许打开本次会话收到的文件"这类绑定：收文件后前端把 `filePath` 存进消息体（`core/src/lan.rs:1451-1462`），点击即调 `lan_open_file`，路径完全来自参数。

---

## 4. 反序列化与长度 —— 直接回答任务问题 3

- **UDP 接收缓冲**固定 64KB（`core/src/lan.rs:280` `let mut buf = [0u8; 65536]`），`recv_from` 不会越界；`serde_json::from_str` 解析失败走 else 分支（`:342-348`，该分支自身有 panic 风险，见 H5）。
- **反序列化点**：
  - `:322` `serde_json::from_str::<Value>`（容错，无 unwrap）。
  - `:794` `serde_json::from_value::<LanMessage>`（`if let Ok`，容错）。
- **结论：没有"反序列化 unwrap 直接崩"**。真正的 panic 来自**后续的字节切片**（H5），比反序列化更隐蔽。
- **缺失的长度约束**：
  - 入站 `message` 无内容上限（单包受 64KB 限制，但**无累积/频率限制**）→ 每条都进 DB + `message_history`（`:795`，无上限）→ 可刷爆磁盘与内存。
  - 出站有上限：`send_message` 限 4096 字节（`:1623-1631`），TCP `MESSAGE` 入口限 4096（`:1224-1227`）——**收发两侧上限不对称**，与 H6 同因。
  - `avatar_update` 的 `avatarData` 无上限（受 64KB 包限制），写入 `~/.supertool/avatars/`（`:880-881`）；文件名为 `peer_<from_id>.<avatar_ext>`（`:876`），**`from_id` 与 `avatar_ext` 均来自报文且未净化**——虽因中间目录 `peer_..` 不存在通常落盘失败（`fs::write` 不建父目录），但属"靠运气挡住的穿越"，应显式净化（`file_name()` + 白名单扩展名）。**待验证**：若攻击者能先创建同名目录则可能逃逸。
- **`panic` 放大为全局故障的机制**：`Cargo.toml` 未设 `panic="abort"`，线程级 panic 不杀进程；但 `is_running` 不复位（H5）与互斥量中毒（L2）把局部 panic 放大为"永久离线"或"全线 panic"。

---

## 5. 敏感信息 —— 直接回答任务问题 4

- **`lan_get_logs` 泄露内容与路径**（`core/src/commands_lan.rs:898-917`）：
  - 日志里含**每条消息的明文正文**：`core/src/lan.rs:825-833` `"Message from {}: {}"`；TCP 路径同样（`:1277`）。
  - 含对端 IP（`:312-318`）、文件绝对落盘路径（`:1422-1426` `"File saved: {}"`）、头像绝对路径（`:893-897`）、`TCP FILE received: ... from ...`。
  - 该命令在 Web **不做 admin 门禁**（`requires_admin` 无 `lan_get_logs`）→ 任一登录用户可拉取最近 500 条（`MAX_LOG_ENTRIES`，`:99`、`:1541-1552`）中的全部聊天内容与宿主路径。
- **`lan_get_message_history` 无用户隔离**（`core/src/commands_lan.rs:826-861` → `core/src/db/lan.rs:214-215` `SELECT * FROM chat_messages ORDER BY createdAt DESC`，**无 WHERE**）：
  - 单用户桌面场景可接受（"device 级"协作）；但 Web 是多用户（`web_users` + 角色，`webserver/src/ownership.rs:1-9` 明确"普通用户仅可见自己"），此命令把**全库消息**返回给任意登录用户，绕过 ownership 模型。
  - `lan_get_messages_between`（`core/src/db/lan.rs:294-307`）允许传**任意两个 user id**，同样无调用者绑定。
  - 同类：`lan_get_file_transfer_history`（`core/src/commands_lan.rs:863-896`）返回全部传输记录含 `filePath`。
- **密码/密钥打印**：LAN 与 IM 代码中**未发现**打印密码、密钥、token 的日志（无 password/privateKey/secret 字段参与日志格式化）。风险主要是**消息正文 + 宿主路径**，而非凭据本身。但 H3 让凭据可被直接读走，危害更大。
- **路径泄露**：`lan_read_image_file` 把 `file_path` 原文写 info 日志（`core/src/commands_lan.rs:986`）；`lan_send_file` 日志打印 `file_path`（`core/src/commands_lan.rs:591-595` 与 `core/src/lan.rs:2094`）。
- **IM 侧**：`im_get_file_core` 把 `storagePath`（服务器绝对路径）返回给前端（`core/src/commands_im.rs:606-618`），且 `webserver/src/im_download.rs:40-45` 正是依赖该字段；普通用户可见宿主路径 → 低危信息泄露。`im_download.rs` 的错误响应把 `std::fs::read` 的 io 错误原文回给客户端（`:52`），暴露路径存在性。

---

## 6. 并发问题 —— 直接回答任务问题 5

### M7 — 全局 LAN 锁在网络 I/O 期间持有（锁粒度错误，非死锁）
- `core/src/commands_lan.rs:151-162` `with_lan()`：**持有全局 `LAN_SERVICE` 的 `Mutex`** 期间执行闭包。
- 闭包内部执行阻塞网络操作：
  - `lan_send_message` → `send_message` → 小消息走 UDP（快）；**>800 字节走 `send_message_tcp`**（`core/src/lan.rs:1668-1677`），其中 `TcpStream::connect(&addr)`（`:1724`）**没有超时参数**（对比发文件路径用了 `connect_timeout`，`:2160-2166`）→ 对端离线时可阻塞数十秒（macOS 默认 SYN 重试）。
  - `lan_send_file` 在锁内做 `fs::metadata` 并可 spawn 失败（`:1960`）。
- 影响：期间**所有** LAN IPC（含 `lan_get_status` 这类只读）全部排队 → UI 假死；Web 侧多个请求串行化（叠加 L4 的 async 内阻塞）。
- 升级为死锁的路径：**待验证**。`emit_event`（`:580-584`）在持有 `emitter` 锁的情况下调用 `em.emit(...)`；若某个 emitter 实现（Tauri 同步监听/EventBus 回调）在回调里再次调用 `lan_*`，则形成 `LAN_SERVICE → emitter → LAN_SERVICE` 自我死锁。桌面端 `app.emit` 与 Web 的 `emit_json` 目前看是"投递"语义（`tauri/src/commands/lan.rs:10-15`、`webserver/src/dispatch.rs:419-445`），因此**当前应不致锁死，但契约很脆**。

### 锁顺序
已核查的主要顺序为 `LAN_SERVICE → peers → (db_conn | log | udp_socket)`：
- `core/src/lan.rs:652`（peers）→ `:680`（db_conn）→ `:712`（log，经 `add_log_static`）。
- `:1518`（peers）→ `:1522`（log）→ `:1524`（db_conn）→ `:1535`（emitter）。
- `:1957`（peers，**一直持有到函数结束**）→ `:2004`（db_conn）→ `:2066/2068`（tcp_port）→ `:2072`（udp_socket）→ `:2090`（emitter）。
- `:1015`（transfers，作用域内释放）→ `:1021`（db_conn）。
- `:1380`（transfers）→ `:1386`（db_conn）。

`refresh_discovery`（`:1908` udp → `:1913/1914` avatar/status）与 `broadcast_*`（peers → udp）方向相反，但**没有形成闭环**（无"udp → peers"路径）。**结论：当前未发现确定性 AB-BA 死锁；风险集中在 `send_file`/`send_message` 把锁持有跨过 I/O（M7）与 emitter 重入（待验证）。**

### `Mutex` 是否在 `.await` 期间被持有
core 无 `async fn`，**不存在**跨 `.await` 持锁。但 Web 侧在 `async` handler 里**同步**执行 core：全仓库 grep `spawn_blocking` / `block_in_place` **零命中**（`webserver/src`）→ `im_send_file_chunk_core` 的 `fs::write`（`core/src/commands_im.rs:386-396`）、`im_download_handler` 的 `std::fs::read`（`webserver/src/im_download.rs:47`）、`im_send_file_complete_core` 的 `sha256_file` 全量读盘（`core/src/commands_im.rs:405-419`、`:451`）都**阻塞 tokio worker 线程** → 并发请求下 worker 饥饿。

### 同一 session 并发写 DB
- LAN 服务**自建** `rusqlite::Connection`（`core/src/commands_lan.rs:218-219`、`:36-37`），与 `CoreService` 的连接**互不相干**；DB 为 WAL（`core/src/db/mod.rs:1163`）但**全仓库无 `busy_timeout`**（grep 仅命中 target/ 下 bindgen 声明）。
- 因此并发写会直接返回 `SQLITE_BUSY`，而几乎所有写点都写成 `let _ = ...`：
  - `core/src/lan.rs:822`、`:1037`、`:1069`、`:1147`、`:1258`、`:2005`、`:2033`、`:2117`、`:2252`。
- **后果：锁冲突时消息/传输记录"静默丢失"**（无日志、无重试、UI 上消息可能发出去但历史里没有）。这是任务问的"同一 session 并发写 DB 是否 OK"的答案：**不 OK**。

### L2 — `lock().unwrap()` 的中毒级联
实测计数：`core/src/lan.rs` 中 `unwrap()` **73 处**，其中 `lock().unwrap()` **68 处**（`grep -c`）。任一线程在持锁时 panic → 该互斥量**永久中毒** → 后续所有 `lock().unwrap()` 全线 panic → **LAN 功能整体不可用**。典型可中毒路径：`:884` 在 `fs::write`（`:881`）成功后取 `peers.lock()`；`:1303`、`:1380`、`:1430`、`:2244` 均在文件 I/O 附近取锁。

---

### M5 — TCP `FILE` 头的 `file_id` 未校验归属 ⇒ 可改写他人消息行
- `core/src/lan.rs:1290` `let file_id = parts[3];` —— 直接取报文头部第三段，**不校验是否属于某个 `file_start` 已登记的传输**（`:1302-1309` 只是"查得到就用、查不到就填 `unknown`"，并不拒绝）。
- 随后被用于两条**无条件 UPDATE**：
  - `:1459-1462` `UPDATE chat_messages SET content = ?1 WHERE id = ?2`，`?2` 即该 `file_id`。
  - `:1442-1449` `lan::update_file_transfer(..., file_id, "completed", 100, ...)`。
- 攻击：先通过 `lan_get_messages_between`（Web 可达）或旁路获知消息 id，再发一个 `FILE x 1 <该消息id>\n<payload>`，即可把**任意既有消息的 content 覆盖成攻击者构造的 JSON**（配合前端 `normalizeMessage` 解析该 JSON 后展示文件名/路径）。
- 同族问题：`:1381`、`:1431` 的 `tf.get_mut(file_id)` 同样按报文 id 找内存记录。
- **影响**：消息内容篡改 + 借 `filePath` 字段把任意路径塞进受害者 UI（点击后触发 H4）。属"认证缺失"在 DB 层的延伸。



## 7. 资源泄漏 —— 直接回答任务问题 6

### M6 — `stop()` / `start()` 循环泄漏线程与 socket，且重启后文件传输可能永久失效
- `stop()` 只做三件事（`core/src/lan.rs:550-561`）：置标志、`udp_socket.take()` 后 `connect("127.0.0.1:1")` 以唤醒、清 peers。
  - **TCP listener 从不关闭**：`listener` 是 `start()` 里 move 进线程的局部变量（`:511`），`stop()` 无从触达；`for stream in listener.incoming()`（`:523`）只在 `tcp_stop` 为真时 break，而阻塞在 `incoming()` 时根本轮不到检查 → **accept 线程及其 49154 端口占用永久残留**。
  - 于是 `stop()` 后再 `start()`：新线程 `TcpListener::bind("0.0.0.0:49154")` **失败**（`Address already in use`），只写一条日志然后 `return`（`:513-521`）→ **文件收发从此静默不可用**，而 `is_running` 仍为 true、`ensure_running()`（`:569-574`）不会修复。
- **`stop_flag` 被复用导致旧线程复活**：`stop()` 置 `true`（`:552`），`start()` 立刻置 `false`（`:241`）。旧 UDP 接收线程若尚未观察到 `true`，会继续 `while !stop.load()` 循环；而旧 socket 已被 drop（`:555-557`）→ 该线程在 `recv_from` 上**永久错误 + 100ms sleep** 反复（`:363-366`），成为纯耗 CPU 的僵尸线程。心跳线程同理（旧线程 `hb_stop` 是同一个 Arc）。
- 累计效应：每启停一次增加 3 个僵尸线程 + 1 个无法回收的 listener，多次后线程数与 fd 单调增长。

### 其他异常路径不释放
- **每连接一线程无上限**（`core/src/lan.rs:536`）：`incoming()` 来一个 spawn 一个；无并发上限、无读超时 → 慢速/半开连接可耗尽线程（与 H6 组合为廉价 DoS）。
- **`message_history` 无上限**（`:795` push，`get_message_history` 只读，`:2337-2340`）：与 `log_buffer` 的 `MAX_LOG_ENTRIES=500`（`:99`、`:1550-1552`）形成对比 —— **日志有上限、消息历史没有**。长时间运行内存单调增长。
- **`file_transfers` HashMap 只增不删**（`:1015-1018` 插入、`:1983-1986` 插入；全文件无 `remove`）→ 每个文件一条记录常驻内存。
- **IM 侧**：`UPLOAD_CHUNKS` / `UPLOAD_RECEIVERS`（`core/src/commands_im.rs:22-26`）在 `start` 时插入（`:333-334`），仅在 `complete`（`:493-494`）或 `cancel`（`:552-553`）时移除。**用户放弃上传（关页面/断网）→ 条目永久驻留**；每个 fileId 还带一个 `HashSet`，长时间运行内存泄漏。且这两个 map **无并发上限**，任何人可刷 `im_send_file_start` 制造海量条目。

---

## 8. 消息重复/丢失 —— 直接回答任务问题 7

### 已修复的部分（确认历史修复仍在，无需重复）
- 发送侧返回服务端 `messageId`：`core/src/commands_lan.rs:569-582`（注释明确"否则发出后回显两条"）→ `core/src/lan.rs:1638` 用 `uuid::Uuid::new_v4()` 生成。
- 前端用该 id 作为乐观消息 id，缺失时标 `_local`（`src/views/LAN/ChatPanel.vue:467-480`）。
- 兜底刷新按 id 去重 + `_local` 就地升级：`src/views/LAN/chatMerge.ts:64-105`（`mergeLatestMessages`），有测试 `src/views/LAN/__tests__/chatMerge.test.ts`。
- DB 层 `INSERT OR REPLACE`（`core/src/db/lan.rs:237-241`）保证同 id 不变两行。

### 残留问题（同类缺陷未覆盖的路径）
1. **未带 `messageId` 的入站消息会产生重复气泡 —— 已确认代码路径存在。**
   - 服务端：`core/src/lan.rs:803-806` 在缺失 `messageId` 时用 `format!("msg-{}", Utc::now().timestamp_millis())` 作为落库 id。
   - 前端实时监听：`src/views/LAN/ChatPanel.vue:671-673`
     ```ts
     const msgId = data.messageId || data.id
     ... id: msgId || crypto.randomUUID(),
     ```
     即 id 缺失时前端用 **UUID**，且该分支**不设置 `_local: true`**。
   - 兜底刷新：`refreshLatestMessages` → `mergeLatestMessages`，DB 行 id 是 `msg-<毫秒>`，不在 `knownIds` 中；而"就地升级"只匹配 `m._local === true` 的条目（`chatMerge.ts:81`）→ 这条 UUID 消息**不被认领** → 作为新行 `push`（`chatMerge.ts:99-101`）→ **同一句话两条气泡**。
   - 触发源就在本仓库：`broadcast_message`（`core/src/lan.rs:2530-2543`）**完全不生成 `messageId`**；`broadcast_collab_message`（`:2494-2527`）同样不带；`handle_udp_message` 的 `assign_task` 分支缺参时也回落到时间戳 id（`:1111-1117`，该分支前端有独立处理，风险较低）。
2. **毫秒时间戳 id 会碰撞**：`:805` 与 `:1116`。同一毫秒内两条无 id 消息 → 同 id → `INSERT OR REPLACE` 使**前一条被覆盖丢失**，UI 也只显示一条。属"重复/丢失"的另一个方向。
3. **发送侧乐观插入后不等待对端到达**：`send_message` 先落库（`core/src/lan.rs:1646-1665`，status=`sent`）再 UDP 发送（`:1696`）。UDP **无 ACK、无重传**，丢包后发送方 UI 显示已发、对端永不可见，且 `lan_get_messages_between` 的记录只是"我以为发了"。属**消息丢失**（非重复）。
4. **TCP 大消息无确认**：`send_message_tcp`（`:1713-1753`）写完即 `Ok(true)`，无对端 ack；接收侧只在解析成功后落库（`:1241-1259`），半包/断开则静默丢弃。
5. **去重只在接收侧与 DB 层做，发送侧不做**：若用户手动"重发"（`ChatPanel.vue:601` 的 retry 路径），会因为 `send_message` 每次生成**新** `msg-<uuid>`（`core/src/lan.rs:1638`）而产生真正的两条不同 id 的消息 —— 这是设计语义（重发=新消息），但 UI 未标记"重发"，用户会误以为是重复气泡。

**唯一 id 生成可靠性小结**：出站文本/文件 id 用 UUID（`:1638`、`:1966`、`:2450`）**可靠**；入站回落的时间戳 id（`:805`、`:1116`）**不可靠**（碰撞 + 前端不认领）。

---

## 9. IM（`commands_im.rs` / `im_download.rs`）专项

- **权限模型基本正确**（相对 LAN 是明显更好的一侧）：
  - `require_member` 校验会话成员（`core/src/commands_im.rs:48-60`），所有按会话读/写都过它（`:131, 240`）。
  - 上传/完成/取消均校验 `rec.uploader_id == me_id`（`:359, 433, 545`）。
  - 下载权限：uploader 或会话成员（`:563-604`），`webserver/src/im_download.rs:24` 复用。
  - 文件名净化两处到位：`file_name()` 去目录（`:302-305`、`:665-668`）、`safe_ext` 只留 ASCII 字母数字（`:261-276`）。
- **问题**：
  - **L4**：`webserver/src/im_download.rs:47` `std::fs::read(&storage_path)` 把整文件读进内存（上限 100MB/请求，`core/src/commands_im.rs:17`），注释却写"流式吐字节"（`:3`）→ 并发下载即可打爆内存；且在 async handler 内同步读 → worker 阻塞。`Content-Length` 未设置、无 `nosniff`。
  - **L5**：分片按"到达即 append"落盘（`core/src/commands_im.rs:386-396`），`index` 仅用于去重集合、**不参与偏移计算** → 乱序/重传顺序不同即产生**错误文件内容**；好在 `complete` 会用 size+sha256 兜底拒绝（`:441-454`），但半成品文件留在磁盘成为孤儿（`:549` 仅 cancel 时删）。
  - **L5**：磁盘写入不受声明大小约束 —— 声明 1MB 也可以反复发不同 index 各 2MB，`set` 只拦重复 index，不拦总量 → 直到 `complete` 才因 size 不符失败，此时磁盘已被写满（同 H6 的结构性问题）。
  - **L6**：`im_send_file_complete_core` 是 check-then-act（`:436` 查状态 → `:465` 改状态 → `:480-484` 插消息），**无事务/无 CAS** → 两次并发 complete 可都通过检查，插入两条 `type=file` 消息（重复气泡的另一来源）。同理 `im_send_file_cancel_core` 与 complete 竞态会互相打架（`:549` 删文件 vs `:451` 正在校验）。
  - `im_get_file_core` 返回 `storagePath`（`:616`）→ 宿主路径泄露给普通用户（低危）。

---

## 10. 验证方法（可本地执行的命令/测试）

> 全部验证请用**隔离数据目录**（`HOME=/tmp/lan-audit-home`），避免污染真实 `~/.supertool`（CLAUDE.md 第 23 条：清理/写文件类函数测试必须可注入目录）。

### V0 确认护栏缺失（静态、零风险）
```bash
cd /Users/fufengyuan/WebstormProjects/supertool
grep -c "validate_delete_path\|validate_clean_dir\|validate_path" core/src/lan.rs core/src/commands_lan.rs
# 期望：0 与 0 → 与 nginx.rs:38 / disk_cleaner 的护栏形成对照
grep -rn "busy_timeout" --include=*.rs core/src | grep -v target   # 期望空
grep -rn "spawn_blocking\|block_in_place" webserver/src            # 期望空
```

### V1 验证 H1（任意写）—— 单元测试（建议新增，当前会失败）
```rust
// core/tests/lan_path_guard.rs（建议路径；当前应 FAIL，证明缺护栏）
#[test]
fn save_temp_file_rejects_traversal() {
    let svc = /* 构造 LanService，data_dir 指向 tempdir */;
    let r = svc.save_temp_file("aGVsbG8=", "../../escape.txt");
    assert!(r.is_err(), "必须拒绝 ../ 文件名");
    assert!(format!("{}", r.unwrap_err()).contains("拒绝"), "失败理由必须出自护栏");
}
```
手工验证（隔离 HOME + 桌面端 dev 构建）：
1. `HOME=/tmp/lan-audit-home pnpm tauri dev`
2. 触发 `lan_save_temp_file({base64Data:"aGVsbG8=", fileName:"../escaped.txt"})`
3. `ls /tmp/lan-audit-home/escaped.txt` —— **存在即证明可逃出 `lan_temp`**。

### V2 验证 H2（未鉴权 TCP 写盘）
```bash
# 隔离实例运行中，先（若走 Web）POST: {"cmd":"lan_set_receive_path","args":{"path":"/tmp/lan-audit-home/target"}}
python3 - <<'EOF'
import socket
s = socket.create_connection(("127.0.0.1", 49154), timeout=5)
payload = b"A"*1024
s.sendall(b"LAN-SEND attacker\n")
s.sendall(b"FILE pwned.txt %d fid-test\n" % len(payload))
s.sendall(payload); s.close()
EOF
ls -l /tmp/lan-audit-home/target/pwned.txt   # 存在即证明无需任何认证即可落盘
```
验证 H6：把 `FILE` 头声明 `1` 字节，然后循环灌 200MB，`du -h` 观察落盘远超声明值。

### V3 验证 H3（任意读）
```bash
curl -s -X POST http://127.0.0.1:PORT/invoke \
  -H 'Authorization: Bearer <普通用户 JWT>' -H 'Content-Type: application/json' \
  -d '{"cmd":"lan_load_local_file_as_base64","args":{"filePath":"/etc/hosts"}}' | head -c 200
# 返回 base64（"MTI3"开头）即证明普通用户可读宿主任意文件
```
把路径换成 `<data_dir>/supertool.db`、`$HOME/.ssh/id_rsa` 复现凭据泄露。

### V4 验证 H5（一个 UDP 包打掉接收线程）
```bash
python3 - <<'EOF'
import socket, json
m = {"type":"message","from":"attacker","fromName":"x","to":"me",
     "content":"中"*40,             # 120 字节，第 100 字节落在字符内部
     "timestamp":0,"messageId":"m-1"}
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
s.sendto(json.dumps(m, ensure_ascii=False).encode(), ("255.255.255.255", 49152))
EOF
```
判定：
1. 应用 stderr / 日志出现 `byte index 100 is not a char boundary` panic 栈。
2. `lan_get_status` 仍返回 `running: true`（关键：**未自愈**）。
3. 之后再从另一台机器发正常消息 —— **收不到**，证明接收线程已死且不会重启。
   对照实验：把内容换成 `"a"*40`（纯 ASCII）则无 panic，证明是字节切片而非内容问题。
   另一 panic 点（`:346`）用「合法 UTF-8 但非 JSON、第 100 字节在多字节字符中」的裸包触发。

### V5 验证 M1（身份伪造 / 冒充）
```bash
# 1) 先看受害者 peer 列表（Web 或桌面）
curl -s -X POST .../invoke -d '{"cmd":"lan_get_peers","args":{}}'
# 2) 用好友的 userId 广播心跳，观察列表中该好友的 address 被改写为攻击者 IP
python3 - <<'EOF'
import socket, json
hb = {"type":"heartbeat","userId":"<受害者好友的真实 userId>","userName":"张三",
      "avatar":"😀","status":"online","version":"4.0.0","messagePort":49152}
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
s.sendto(json.dumps(hb, ensure_ascii=False).encode(), ("255.255.255.255", 49152))
EOF
```
判定：`lan_get_peers` 中该 `id` 的 `address` 变成攻击机 IP（`core/src/lan.rs:677` 的无条件 `insert` 覆盖）。随后受害者给"张三"发消息会投递到攻击机。
冒充发消息：同样用 UDP 发 `type:"message"` 且 `from` = 好友 id，受害者对话框中该气泡显示为好友；再补一轮「同一 `type:"message"` 但 `to` 填别人 id」验证 `to` 未校验。

### V6 验证 M4（静默丢失）
```bash
# 并发压库：一边 lan_send_message 高频，一边 im_send_chunk / 别的高频写，观察
ls -l "$HOME/.supertool/supertool.db-wal"
# 抓 "database is locked"：写点用 let _ = 吞掉，需临时把 log 级别调到 debug 或加 strace
# 更直接：对比发送返回 Ok 的条数 vs SELECT COUNT(*) FROM chat_messages 的增量
```

### V7 验证 M6（重启后 49154 不可用）
1. 启动服务 → `lsof -nP -iUDP:49152 -iTCP:49154` 记录 PID/线程。
2. `lan_stop` 后再 `lan_start`。
3. 再查 `lsof`：旧 listener 仍在；日志出现 `TCP listen failed: Address already in use`（`core/src/lan.rs:515-520`）。
4. 此时从另一台机器发文件 → 永不成功，但 `lan_get_status.running == true`。

### V8 验证 L3（残留重复气泡）
1. 让对端调用**不带 messageId** 的路径（`lan_broadcast_message`，`core/src/lan.rs:2530-2543`）。
2. 打开对话框，等 1 个 `LATEST_POLL_MS`（4s，`src/views/LAN/ChatPanel.vue:663`）触发 `refreshLatestMessages`。
3. 观察同一句出现两条（一条 `crypto.randomUUID()` id、一条 `msg-<毫秒>` id）。
4. 单测固化（推荐）：给 `chatMerge.test.ts` 加用例——"传入一条 id 不同、未标 `_local`、内容相同的消息" → 期望 `added === 0`（当前实现会 `added === 1`，即现有测试**未覆盖**该输入，属"只测正例"的等价缺陷，见 CLAUDE.md 第 20 条）。

### V9 回归基线
```bash
cargo check --workspace
cargo test --workspace --no-fail-fast   # 含 core/tests 与 doc-tests（CLAUDE.md 第 1 条）
```

---

## 11. 修复方向（只给方向，不含代码）

**路径与文件（H1–H4，最高优先）**
1. 把 LAN/IM 所有"调用方给路径"的入口收敛到**一个**校验函数，放到被多条路径共同经过的最内层（参照 CLAUDE.md 第 19 条"护栏下移到汇聚点"）。规则至少：非空、绝对路径、无 `..`、**canonicalize 后必须仍在允许根内**（`~/.supertool/...`），并区分"只读允许根"与"只写允许根"。
2. `lan_save_temp_file` 改为**只用 `file_name()` 的最终段**，目标目录固定 `lan_temp`；若调用方需要子目录，用"相对路径 + 归一化 + 前缀校验"，禁止 `..`。
3. 收文件改为**两段式**：先落 `received_files/.pending/<随机名>`（服务端生成名，不用对端名）→ 前端弹确认（文件来自谁、多大）→ 用户确认后再移动到用户选定目录并恢复原始名（原始名仅用于展示）。这同时消掉 H2 与"无确认自动落盘"。
4. `lan_set_receive_path` 只接受**原生目录选择器产生的一次性 token**，不接受任意字符串路径；直接拒绝从 Web dispatch 注册该命令（或限定 admin）。
5. `lan_open_file` / `lan_open_file_folder`：限定只能打开"本应用记录在案的接收文件"（按 fileId 查 DB 得到路径，而非接受任意 `filePath`）；扩展名/大小白名单；打开前二次确认；**Web 侧不要注册该命令**（打开宿主 GUI 无远程语义）。
6. `lan_load_local_file_as_base64` / `lan_read_image_file` / `lan_upload_avatar`：入参改为 `fileId`（查库得路径）而非裸路径；只允许 `received_files`/`avatars`/`im_received` 根内；加大小上限（如 20MB）并流式/分块读取。**Web 侧同样不应暴露任意读。**
7. `lan_send_file`：入参改 `fileId`；否则至少校验路径在允许根内，且 `resume_offset <= file_size`。
8. 给 `lan_*`/`im_*` 在 `webserver/src/security.rs::requires_admin` 划一条明确边界：**凡触及宿主文件系统/宿主 GUI 的一律 admin-only 或直接不注册**（注意 CLAUDE.md 第 24 条：先确认是否"故意不可达"，并加**反向断言测试**锁住"永久不可达"）。

**收包与线程稳定性（H5、H6、M6）**
9. 消除字节切片 panic：预览一律走 `chars().take(n)` 或 `char_indices` 安全截断（`core/src/lan.rs:844`、`:346` 两处，`:1276` 已是正确写法，可直接对齐）。
10. 接收线程加"监护"：把 `handle_udp_message` 包在 `catch_unwind` 内（或改为 worker + 结果通道），panic 后**重建线程**；`is_running` 改为反映"接收线程存活"而非一次性置位，使 `ensure_running()` 真正能自愈；再加心跳式健康检查（如 N 秒无 recv 则重建）。
11. 收文件循环按 `file_size` 截断：写满即停止并校验 `received == file_size`，不足则标记失败并删除半成品。设置 `set_read_timeout`（如 30s）与总时长上限。
12. TCP accept：连接数上限 + 每连接超时 + 读超时；`stop()` 必须能关闭 listener（用可中断的 accept 方式，如存 `Arc<TcpListener>` 或在 stop 时主动 connect 唤醒）。
13. `stop_flag` 改为**每次 start 新建一个**（`Arc<AtomicBool>` 替换而非复用），或版本号/epoch 机制，杜绝旧线程复活；stop 时 join 线程（有界等待）。

**身份与消息（M1、M2、M3、L3）**
14. 引入配对/共享密钥（首次配对时交换，之后心跳与消息带 HMAC）；至少做到：心跳与消息携带 `userId + 时间戳 + nonce + HMAC(shared_secret)`，接收侧校验并拒绝重放（nonce 缓存 + 时间窗）。这直接消掉冒充与重放。
15. 覆盖 peer 前做校验：同一 `userId` 若来源 IP 变化且未通过签名校验，**不覆盖已有可信 peer**，改为标记"疑似冒充"并提示用户。`userId` 与 `userName` 全量净化（长度/控制字符）。
16. 入站消息校验 `to == my_user_id`（或广播白名单），并维护"已见 messageId"集合（有界 LRU）做幂等。
17. 唯一 id 统一收敛：**删除**所有 `msg-{timestamp_millis}` 回落（`:805`、`:1116`），一律 `msg-{uuid}`；服务端在 `broadcast_message` / `broadcast_collab_message` 也生成 `messageId` 并回传。
18. 前端：实时监听路径在 id 缺失时也打 `_local: true`（或干脆丢弃并要求服务端补 id），使 `mergeLatestMessages` 的"就地升级"生效；`chatMerge.test.ts` 补"id 不同但内容相同且未标 `_local`"的用例。
19. `lan_get_logs` / `lan_get_message_history` / `lan_get_messages_between`：按调用者身份过滤（Web 传 `user.id` 并在 core 校验），或整体 admin-only；日志里的消息正文改为长度受限且仅 debug 级别记录，脱敏路径。

**并发与数据库（M4、M7、L2、L4、L5、L6）**
20. 连接统一：LAN 服务不要自建 `Connection`，复用 `CoreService` 的连接（或在打开时 `PRAGMA busy_timeout=5000`）；所有 `let _ = insert/update` 改为记录日志 + 计数，关键写入返回错误给 UI 而不是静默丢弃。
21. 缩小锁粒度：`with_lan()` 不要包住网络 I/O。发送类命令改为"锁内取快照（peer 地址/端口/昵称/udp Arc）→ 释放锁 → 执行网络操作"。`send_message_tcp` 必须用 `connect_timeout` + 读写超时（对齐 `do_send_file` 的 `:2160`）。
22. `emit` 不在持锁时调用：`emit_event` 先 `clone()` 出 `Arc<dyn LanEmitter>` 再释放锁，再 emit（消除潜在重入死锁）。
23. 有界集合：`message_history`、`file_transfers` 加容量上限/LRU/定期清理；`UPLOAD_CHUNKS`、`UPLOAD_RECEIVERS` 加 TTL 清理（如 30 分钟未完成自动回收并删半成品文件）。
24. Web 侧：`im_download_handler` 改真流式（`tokio::fs::File` + `ReaderStream` / `Body::from_stream`），并设置 `Content-Length`；所有 core 同步调用（`sha256_file`、分片 `fs::write`、读文件）改 `spawn_blocking`。
25. IM 分片写入按 `index * IM_CHUNK_SIZE` 做 `seek + write`（或用临时目录按 index 存分片、complete 时按序合并），并限制"已接收总字节 ≤ 声明 file_size"；`complete`/`cancel` 用事务或状态 CAS 消除竞态。

---

## 12. 待验证清单
1. `emitter` 回调若同步重入 `lan_*`，会否因 `emit_event` 持锁（`core/src/lan.rs:580-584`）形成自我死锁 —— 取决于 Tauri `app.emit` / 本仓 `EventBus.emit_json` 是否同步派发到会回调 LAN 的监听器。
2. `avatar_update` 的 `from_id` / `avatar_ext` 穿越（`core/src/lan.rs:876-881`）：当前因中间目录 `peer_..` 不存在而失败，若存在预创建同名目录则可能逃逸 —— 需构造实验确认。
3. H5 的 panic 是否在 debug 构建下被 Tauri 的 panic hook 吞掉/仅记日志（release 行为以实测为准）。
4. `im_download` 在真实并发下的 tokio worker 饥饿程度（需压测，Web 侧 `MAX_REQUEST_BODY_BYTES` 只限请求体，不限响应内存）。
