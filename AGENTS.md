# SuperTool — Agent 工作约定

## 项目概览

Tauri 2 桌面运维工具（Rust + Vue 3 + TS），同时支持 Web 端部署（`stool serve`）。

- `core/` — 共享业务逻辑层（Rust lib），Tauri / CLI / WebServer 共用，保证三端行为一致
- `tauri/` — Tauri shell 层，commands 定义在 `tauri/src/commands/`
- `webserver/` — HTTP 服务层（Axum），`stool serve` 子命令启动，单二进制部署（rust_embed 嵌入前端）
- `cli/` — CLI 工具（`stool`），新增 `serve` 子命令启动 Web 服务
- `src/` — Vue 3 前端（vite + tailwind + daisyUI），双模式：Tauri 走 invoke / Web 走 HTTP
- 构建验证三件套：`cargo check --workspace`、`npx vue-tsc --noEmit`、`npm run build`

## Web 端约定（2026-09-11）

- **架构分层**：前端 → `webserver/` (Axum HTTP) → `core/` (业务逻辑) → SQLite。webserver 是薄 HTTP 层，不写业务逻辑。
- **通用 invoke API（目标：与桌面端功能完全一致、不缩水）**：`POST /api/invoke` body=`{cmd, args}`，格式与 Tauri invoke 完全一致。分发**三级链**：`dispatch_generated.rs`（`gen_dispatch_v2.py`：纯 `core.method()` 直通）→ `dispatch_verbatim.rs`（`gen_verbatim.py`：函数体逐字移植 / core 模块直调）→ `dispatch.rs`（手写：带 sink/回调的特殊命令）。三者用哨兵错误串区分未命中。当前覆盖约 398+（含 LAN 37 命令，超 368 因直调 core+手写）。
  - **共享命令层下沉已完成**：`database`（51命令）→ `core/src/commands_database.rs`，`es`（17命令）→ `commands_es.rs`，`cicd`（27命令含 deploy）→ `commands_cicd.rs`，`alert`（13命令）→ `commands_alert.rs`，`git_sync`（5命令）→ `commands_git_sync.rs`，`data_backup`（6命令）→ `commands_data_backup.rs`，`logs`（12命令含流式）→ `commands_logs.rs`，`fetch`（1命令含 SSRF 防护）→ `commands_fetch.rs`，tauri 全部薄壳化，Web/CLI/桌面共用同一份实现。
  - **emit 事件改造成回调 sink**：`ProgressSink`（db compare）/`DeploySink`（cicd）/`AlertNotifySink`（alert）/`LogStreamSink`（logs 流式）。core 拿 sink，webserver 传 WS 闭包广播（events.rs emit_json）、桌面包 app.emit 闭包，事件名/payload 逐字节一致。
  - **审计脚本 `check_dispatch_args.py` 以 core 签名为契约基准**（Web 调 core 而非 tauri 壳；tauri 壳可能带 AppHandle/对话框 GUI 差异）。用 `split_top` 顶层括号切分，避免泛型 `State<...>` 被逗号切开误判。**新增 core 直调命令自动带上 core 签名审计**。
  - **Web 端刻意不开放（安全/GUI 边界）**：加密密钥（get_encryption_key/rotate_encryption_key，多用户风险）、任意路径（read_log_file/read_log_cache_file/git_raw_command/git_get_file_at_revision）、提权安装（install_cli/wireguard_passwordless_*）、GUI 专用（floating_todo 悬浮窗/image_remove_bg/fetch_page_content_js）、**依赖安装（rembg_install，在服务器上跑 pip install，公网可控即 RCE 级风险）**。**终端已收口（2026-09-12）**：`create/read/write/resize/close/is_active` 6 命令直调 core PTY 池——无需 WS，桌面端 xterm 本就是 200ms 轮询拉模式，HTTP 语义等价，前端零改动。
  - 给生成表加命令先跑两个生成器，再核对数据隔离登记（个人数据命令漏登记=隔离失效）。
- **参数 key 铁律**：前端复用同一套 `tauri-api.ts`，invoke 的 args key = tauri 命令签名参数名的 camelCase。dispatch 取参必须用同名 key，写错会静默读 Null（曾致 update_todo/delete_server 等 5 处更新失效）。用 `scripts/` 里的签名交叉校验脚本核对。
- **认证**：JWT（scrypt 密码哈希 + 7 天有效期），中间件校验，注入 `CurrentUser`。用户表 `web_users`（注意：LAN 模块已有 `users` 表，不要重名）。
- **前端双模式**：`src/utils/tauri-api.ts` 内 `isTauri()` 检测环境，Tauri 走 `invoke()`，Web 走 `fetch('/api/invoke')`；`listen` Web 端走 `/ws?token=`（ws.rs 握手校验 JWT），回调口径与 Tauri EventObject 一致（`(e)=>handler(e.payload)` 风格，勿多剥一层）。
- **WS 事件桥（events.rs）**：dispatch 写命令成功后按 `write_events_for(cmd)` 映射广播桌面端同名事件（todos-changed/tags-changed/data-changed{type:cicd}），payload 字符串与 Tauri `app.emit` 逐字一致。**新增桌面端 emit 的命令时要同步该映射表**；进度类事件（deploy-progress 等）属会话级推送，待终端/部署流 WS 实现，勿用全局广播。前端另有裸 `invoke` 的页面在 Web 模式必炸——一律改走 tauri-api 统一层（Dashboard 已修，勿再引入）。
- **单二进制部署**：`rust_embed` 嵌入 `dist/`，`stool serve` 一个可执行文件跑起来。
- **移动端适配**：`md:` 断点切换，桌面端侧边栏，移动端底部 Tab + 抽屉菜单。详见 [docs/web-mobile.md](docs/web-mobile.md)。
- **数据隔离（2026-09-11 实现，非侵入式）**：不动 core 查询，用独立表 `web_ownership(table_name,row_id)->owner_id,is_public` 登记归属。规则：admin 全见全改；普通用户只见 owner=self 或 is_public=1；**无 ownership 记录视为 admin 独占**（含桌面端存量数据）。运维配置（servers/cicd/db/nginx/git/logs/mfa 列表等**不登记**）默认全员共享可见；个人数据（todos/notes/accounting_records/mfa_secrets/weekly_reports/projects）登记。**给 dispatch 加个人数据命令时，必须同步登记进 `dispatch.rs` 的三个表**：`personal_list_table`（列表读过滤）、`personal_create_spec`（新建认领）、`personal_write_id_table`（按 id 改/删校验权限）——漏一个隔离即失效。
- **首用户自动 admin 是硬约束**：`register_handler` 用 `COUNT(*) FROM web_users==0` 判定。曾因 `FROM users`→`web_users` 批量替换误吞 `FROM`（变无 FROM 聚合恒返回 1）导致首用户拿不到 admin；改 SQL 表名后务必肉眼核对这条 COUNT。
- **隔离管理命令**（非 Tauri 命令，dispatch 入口特判）：`web_set_public{table,rowId,isPublic}`（owner/admin 设公开，对应"测试环境配置共享"需求）、`web_transfer_owner{table,rowId,ownerId}`（仅 admin 划转无主数据）。

## 模块约定

### AI 配置助手（2026-09-09 技能化）

- **系统提示词 = 宪法 + 技能段**。宪法（能力边界/凭据/交互录入/风格）永远常驻在 `agent.rs::system_prompt`；功能操作指导一律进技能（`assistant_skills` 表，9 个内置技能 seed 在 `core/src/db/assistant_skills.rs`），运行时 `assistant/skills.rs` 按「用户消息+最近 2 条历史」关键词匹配注入（上限 3 个），模型可用 `load_skill` 工具主动拉取。**别再往 system_prompt 里堆功能细节，加到技能里**；技能文案设置页可编辑、改完即时生效（每轮实时读库）。
- **seed 幂等 + 版本升级铁律**：内置技能 seed 只在缺 id 时插入；已存在且**用户未改动**（`builtinVersion > 0`）的按版本号刷新文案，用户改过的（版本归零）永不覆盖。**改任何内置技能的 prompt 必须递增 `BUILTIN_SKILLS_VERSION`**，否则老用户拿不到更新（技能文案改不动曾是这个原因）。老库迁移把 `createdAt == updatedAt`（从未编辑过）的内置技能标记为可升级。**启停必须走 `assistant_set_skill_enabled` 独立命令**——走 `save_skill` 会把版本清零并被判定为「用户已改动」，从此阻断该技能的所有后续升级。`builtin` 标记由后端以库内现值裁决，前端传值无效。
- **写操作后必须广播数据变更**：`save_cicd_config`/`delete_cicd_config` 成功后 emit `data-changed {type:'cicd'}`——ServerManager/LogAggregator/WeeklyReport/DeployPanel 四处页面靠它刷新；此前该事件从未被发出过（监听全是死代码）。**新增写库命令时应 emit 对应 type 的 data-changed**。
- **助手提案写入的归一化**：CICD 配置级 `servers`/`environments` 是 JSON 字符串列（`Option<String>`），模型提案 fields 给数组时必须先 `normalizeCicdFields()` 序列化再落库，否则 serde 解析失败保存静默报错。助手 `applyProposal` 落库成功后要刷新对应共享数据（cicd → `useSharedCicdData().refresh()`，单例 `_loaded=true` 后 `load()` 永久跳过）。
- 完整设计/根因/修复见 [docs/assistant-skills.md](docs/assistant-skills.md)。

### 局域网发现（lanchat 集成，2026-12-07 修复）

- **发现链路 = UDP 18146 在线宣告 + mDNS `_lanchat._tcp.local.` + TCP 18145 握手**，三条任一断开都表现为「发现不了彼此」。排查顺序：`lsof -nP -iUDP:18146 -iTCP:18145` 看端口 → 日志/调试面板看「UDP 在线监听已启动 / 收到 UDP 在线广播 / 尝试连接设备」三类条目在哪一层为止。
- **UDP 监听必须 `SO_REUSEADDR + SO_REUSEPORT` 双开**（`network.rs::bind_reuse_udp`）：tokio 裸 `UdpSocket::bind` 会**独占端口**，同机第二份 SuperTool / 旧版本残留一跑，后启动者就永远收不到宣告。与 localsend（`tauri/src/commands/localsend.rs`）同一策略，改任一处都要对照另一处。`bind` 失败必须**每 5s 重试**，`recv_from` 出错**绝不 return**（原实现一次错误就静默退出，发现功能永久死亡）。
- **广播必须按网卡真实广播地址发**（`ip | ~mask`，如 192.168.1.255），`255.255.255.255` 只作兜底：/16、/23 网段和隔离型 AP 会丢全局广播。排除 awdl0/llw0/nan0/utun/bridge/vmnet 等接口（它们带 BROADCAST 标志但广播无意义）。周期 8s（对端 75s 判离线，可容忍两次丢包）——**广播周期 × 3 必须 < 离线阈值**，有单测锁定。
- **连上不等于一劳永逸**：原实现只在首次发现时连一次，对端重启或同时开机（对方还没起监听）就永久「在线但连不上」。`start_reconnect_sweeper` 每 20s 对「online 且 last_seen 在 60s 内、但 senders 里没有活连接」的设备重试。
- **单实例是端口独占的前提**：SuperTool 用 `tauri-plugin-single-instance`（main.rs 第一个注册）；原版 lanchat.app 也会抢同一端口，**两边同时开会互相干扰**（先启动者独占且未开 reuse）。
- **panic 必须留痕**（`panic_guard.rs`）：原版 lanchat 是独立进程，线程 panic 直接退出进程、问题立刻可见；集成后与 SuperTool 同进程 + Tauri 的 `catch_unwind` 会把 panic 变成「某个功能悄悄失效」。现在 panic 写 `<数据目录>/lanchat-panic.log`，`panic_guard::record("udp-dead", …)` 还会记录 UDP 监听重建。
- 完整根因与验证见 [docs/lan-discovery-fix.md](docs/lan-discovery-fix.md)。

### 备份 / 恢复（2026-08-31 重写）

- 备份 `.stbackup` = zip（`all-data.json` + `receipts/`）。**导出全走 `SELECT *`（export_table_rows），导入按 `PRAGMA table_info` 动态列映射**（backup.rs）——列名一律加双引号防 SQLite 保留字（group/order/key）；杜绝手写列清单（旧实现漏列导致配置静默丢失）。CICD 五表也走通用引擎，不再有独立 import_cicd_data。
- **服务器密码以密文（`enc:` 前缀或裸 base64）随备份导出**，恢复后无需重新录入；跨机器导入时 `/Users/<源机器用户>/...` 路径自动改写为本机 home（rewrite_home_path）。git_repos 表结构矛盾已修复：统一 `lastOpened`，迁移把 `lastCommit` 改列（core/src/db/mod.rs）。
- **加密密钥可在设置页查看/轮换**（EncryptionKeyCard.vue + settings.rs rotate_encryption_key）：自定义密钥存 `.encryption_key`（32 字节 base64），Electron 旧口令存 `.encryption_secret`（勿混淆，否则 Electron 旧密文解不开）。轮换顺序铁律：prepare(旧钥解密)→commit(new_key 显式密钥重加密写回，单事务)→再 set_custom_key 切换——**先写回后切换**，commit 失败则 active key 未变、旧密文仍可解（重试安全）。新增任何用 encrypt_password 入库的列必须同步加进 `TARGETS`。
- 自动备份：后端 tokio 定时（tauri/src/auto_backup.rs），按 `auto_backup_*` 设置项到点执行 run_auto_backup，保留最近 14 份轮转；读设置用 `get_setting`（前端 set_setting 只存键值，无调度）。
- **跨库/跨版本导入测试**：`stool backup import <file> --mode replace` 到全新 HOME 下验证；api_requests 旧数据 id 为 TEXT 与 INTEGER 主键冲突属历史数据问题，非引擎缺陷。
- 完整设计/根因/修复见 [docs/backup-restore.md](docs/backup-restore.md)。

### SSH 认证（2026-09-01）

- **密钥与密码二选一**。前端 `ServerForm.vue` 有「密码 / SSH 密钥」切换，提交时带 `authType`（**不落库**，读取时由 `sshKeyPath` 是否有值推导）；后端 `logic/server.rs::normalize_server_auth()` 负责互斥：密钥模式清密码、密码模式把 `sshKeyPath` 写 NULL。选了密钥却没填路径会回退密码模式（不能把密码也清掉）。
- **`''` 不等于 NULL**。历史上「未配置密钥」存的是空字符串，会被当成有效路径让 ssh2 去打开空路径报 `Unable to open private key file`。凡是读 `sshKeyPath` 的地方都必须 `.filter(|s| !s.is_empty())`；`db/mod.rs::init_db()` 里有幂等迁移把存量 `''` 清成 NULL。
- **认证统一走 `logic/ssh.rs::authenticate_session()`**（connect / test_connection / 独立会话共用）：密钥路径非空才试密钥，失败且有密码则回退密码。勿再写 `if let Some(key) {...} else if let Some(pw) {...}` 的裸判断。
- `db/servers.rs::update_server` 的 password 是**三态**：`Some("")`=显式清空写 NULL、`Some(pwd)`=新密码、`None`=保留库中旧值（编辑时用户不改密码）。
- 完整根因/修复见 [docs/ssh-auth-fix.md](docs/ssh-auth-fix.md)。

### 日志搜索关键字（2026-09-07）

- 匹配语义统一由 `core/src/logic/log_presets.rs::LogKeywordSpec` 决定，CLI / 桌面端 GUI / MCP **共用同一套行为**：单关键词 → `grep -F` 字面量；含 `|` 或 shell 转义的 `\|`（如 `购卡\|buy-card\|PrepaidCard`）→ 拆多支走 `grep -E`，**每支内仍按字面量转义**（`/ - .` 无需用户转义）；`-E/--regex`（MCP 为 `regex: true`）→ 整串原样 ERE。
- 改关键字解析逻辑只动 `LogKeywordSpec::parse` 与 `escape_ere_literal`，勿在 `build_grep_command` 里散落拼接——现有 `grep` / gz 轮转 `find -exec sh -c` / docker / journalctl `--grep` 四条分支都吃同一个 `spec`。
- **空模式必须短路**：关键字只有分隔符（`|`）时 `spec.is_empty()` 返回 true，直接返回空结果，否则空模式会让 grep 匹配所有行。
- grep 模式统一用 `-e 'pat'` 下发（避免 `-` 开头的关键字被当成选项）；本地 `isMatch` 判定按分支子串命中，regex 模式下 Rust `Regex` 编译失败不拦截下发、退回子串包含。
- **`-l` 语义**：search 是「上下文行数」（`grep -C N`，结果行数约为命中数 × (2N+1)），tail 是「末尾 N 行」。两者不要共用一句 help 描述。
- **时间参数校验**：`--date` 必须是 `YYYY-MM-DD` 且为真实日历日，入口 `log_presets::normalize_search_date()` 校验，非法直接报错。历史缺陷：`date_name_filters` 解析失败返回空串 → 调用方走「无过滤」分支，**静默退化成全量搜索**（用户以为查某天，实际拿到无关全量）。任何"过滤条件构造失败"都绝不能退化为"不过滤"。
- **输出截断必须结构化回传**：`ssh::ExecResult.truncated`（上限 `MAX_COMMAND_OUTPUT`，16MB）。远程命令输出被截断 = 结果不完整，调用方**必须**显式判断并告知用户；`log_search` 返回顶层 `truncated` + 每服务器 `truncated` + `scope`（检索范围）。曾因 1MB 上限截断（`-C` 上下文放大后极易撞顶）导致「带时间参数只搜到 1 条」被误读为「线上只发生过一次」。
- 详见 [docs/log-search-fixes.md](docs/log-search-fixes.md)。
- **检索失败 ≠ 无匹配（2026-09-21 防幻觉）**：`log_search` 在**全部**服务器连接/执行失败时返回 `Err`（不是 `Ok`+空匹配）→ CLI 非 0 退出码、MCP 报错；部分失败时返回 `failedServers`/`failedCount` + `hint`（明示结果不代表全貌）。**任何查询类命令都不得把执行失败伪装成空结果**——AI 会据此断言「线上未发生」。MCP 工具描述与 `logs`/`deploy-troubleshoot` 技能都写了四条判定铁律（有错必须原样报告、部分失败要声明、截断要重查、只有零失败+未截断+0 命中才能说「没有」），并禁止自创参数或用 server_exec 手拼 grep 绕过。详见 [docs/log-search-hallucination-guard.md](docs/log-search-hallucination-guard.md)。

### 打包 / 分发（2026-09-01）

- **CLI 产物在 workspace 根 `target/`，不在 `cli/target/`**：`build.sh` 的 `build_cli()` 会 `cd cli`，但 cargo workspace 产物统一输出到根 `target/`，复制时必须用 `../target/${target}/release`。旧实现遍历 `cli/target/...` 从未命中，叠加 `2>/dev/null || true` 吞错，导致根 `target/release/stool` 长期是某次手工 native(arm64) 残留 —— 被 `tauri.conf.json` 的 resources（`../target/release/stool`）直接打进每个包，**x64 包里装的也是 arm64 CLI**。
- **打包前必须校验 CLI 架构**（`build_cli` 构建后 + app bundle 内嵌 CLI 两道关卡），架构不符即 `exit 1`，绝不把错误产物打进 pkg。
- **架构校验用 bash 原生 `case` 模式匹配**，不要用 `grep -o 'x86_64\|arm64'` —— 精简版 grep 不支持 BRE alternation，会静默失配让校验形同虚设。
- 打 x64 包前先 `./build.sh pre-build x64` 重建 CLI（它会自动纠正历史污染）。
- **Tauri 插件 Rust crate 与 npm 包必须 major/minor 一致**：`tauri build` 会校验并拒绝构建（如 `tauri-plugin-store v2.4.4 : @tauri-apps/plugin-store v2.3.0`）。Rust 侧用宽松范围（`"2"`）会被 `cargo update` 拉到新 minor，而 npm 侧 `~2.3.0` 锁旧版导致错位。**Rust 插件依赖一律用精确版本 `=X.Y.Z` 锁死**，与 package.json 的 npm 端对齐；改任何一侧版本必须同步另一侧。
- 完整过程见 [docs/build-packaging.md](docs/build-packaging.md)。

### CICD 部署

- **部署执行的唯一实现是 `core::commands_cicd::deploy_core`**（GUI / Web / CLI / MCP 共用）。`core/logic/mod.rs` 里曾有一份并行的 `cicd_deploy_inner`（CLI 专用），缺多环境覆盖、无并发队列、`--stream` 是假的，2026-09-18 已删除。**新增部署能力只改 `deploy_core`**。
- **本次部署的参数覆盖统一走 `apply_deploy_overrides`**（分支 + 多环境）。语义：分支非空才覆盖 `deployBranch`；环境按名精确匹配、**匹配不到必须报错**（静默忽略会让用户以为部署到了目标环境）；环境覆盖服务器/部署路径/lib 目录/环境变量/健康检查三项。详见 [docs/cicd-deploy-unify.md](docs/cicd-deploy-unify.md)。
- CLI/MCP 是**阻塞等待**语义（deploy_core 异步立即返回，靠 `DeploySink.notification` 作完成信号）；进度事件走 `DeploySink.progress` 打到 stderr（JSON 模式 stdout 只出最终一个对象，字段形状须与旧版一致）。
- **`deploy_step_logs.id` 实际全为 NULL，读它必须容错**（2026-10-13 修复）：`core/src/db/cicd.rs` 的 INSERT 漏写了 `id` 列，而 SQLite 的 `TEXT PRIMARY KEY` **不隐含 NOT NULL**，于是 288 万行 id 都是 NULL 且无人察觉。后果：`cicd_data.rs::get_all_cicd_data`（**MCP `cicd_list` 的数据源**）用 `row.get::<_, String>("id")` 读并按 `ORDER BY id` 排序 → 第一行就报 `Invalid column type Null at index: 0, name: id`，整个 MCP 工具不可用；**CLI 路径察觉不到**（`stool cicd list` 走另一套查询，不碰本表），只有 MCP/AI 路径会撞上。修复：排序改 `rowid`、id 读 `Option<String>`（与 `db::cicd::get_deploy_step_logs` 既有做法一致 —— 那里的注释早已记录「id 全为 NULL 时按 id 排序等于没排序」）。**新增读本表的代码请沿用 rowid + Option**。
- 配置存储在 `cicd_configs` 表；多环境以 JSON 数组存于 `environments` 列（结构见 `core/src/db/cicd_tables.rs`）
- 新增配置字段必须同时改三处：`CREATE TABLE` / migration 列表（`cicd_tables.rs`）、`CicdConfig` struct + `row_to_cicd_config`（`core/src/db/cicd.rs`）、`add_cicd_config` / `update_cicd_config` 的 INSERT/UPDATE 语句 —— 漏任何一处会导致保存静默丢字段
- 部署核心流程：`core/src/logic/cicd_deploy.rs::execute_deploy`（git 同步 → 构建 → 收集产物 → SFTP 上传 → 重启 → 健康检查）
- **判定是否 Git 仓库禁止看 `path/.git` 是否存在**：部署根可以是仓库子目录（如 `SRC/mall/seller-api`），子目录天然没有 `.git`，用存在性判断会让这类配置**静默跳过分支切换与拉取**、部署到本地旧代码。必须用 `git rev-parse --show-toplevel`（`cicd_deploy.rs::git_repo_root`）；git 子命令在子目录执行是合法的（作用于整个仓库）。`logic/git/git_basic.rs::run_git` 同样改为 `rev-parse --is-inside-work-tree` 兜底。2026-08-29 修复。
- 部署队列：同一 `config_id` 并发部署通过 `DEPLOY_QUEUES`（tokio Mutex）排队，事件 stage=`queue`（waiting/acquired）
- **部署进度事件必须在后端攒批**（`tauri/src/commands/cicd.rs::DeployProgressBatcher`）：构建期 stdout 逐行 `app.emit` 实测峰值 700~10000 事件/秒，macOS 上每次 emit 都要回主线程做一次 webview eval，事件风暴会**卡死整个窗口**（点击无响应，部署结束才恢复）。高频行（status=`building`/`installing`）按 200ms 合并成一个 `stage:"batch"` 事件（单批 200 行，超出丢最旧行并标注省略数，日志文件仍全量）；状态事件与报错行立即发（先冲缓冲保序）。**勿把批量挪回前端** —— 前端 50ms 批量只压 Vue 重渲染，压不住事件投递（曾因此修过一次仍然卡）。详见 [docs/cicd-deploy-ui-freeze.md](docs/cicd-deploy-ui-freeze.md)
- 增量上传：远端 `.deploy_manifest.json` 记录文件 SHA-256；**回滚恢复备份后必须删除 manifest**，否则下次增量部署会误判"未变更"跳过上传（已修复过一次，勿回退）
- 健康检查失败自动回滚：依赖远端 `.deploy_backup.tar.gz`（tar -P 绝对路径打包），回滚后重跑重启脚本

**向导新建（CicdConfigWizard.vue）**：选仓库后 `scanProject(gitRepo.path)` 识别构建工具/多模块；**代码可能不在仓库根目录**（如 `src/xxx` 子模块），此时需用户「选择目录」`pickLocalDir()` 定位实际代码目录（即 `draft.localPath`）再扫描，localPath 随配置一并保存。
**编辑页与新建页一致**：点击已有配置也走同一 `CicdConfigWizard`（`:initial` prefill，`openEditWizard` 统一入口），完成回调共享 `applyWizardPayload`（带 id 即更新）；编辑 prefill 会触发 `gitRepoId` watcher→`scanProject`，需守卫避免扫描覆盖已回填的模块列表。向导已内嵌「高级设置」（多环境/部署保障/工具路径）覆盖旧分组表单全部字段。**坑**：主区显示向导 or 旧分组表单用 `showWizard` **计算属性**（`isNewConfig` → 向导；`!selectedConfigId` → 空态；否则取 `!advancedModeFromWizard`），不要用「boolean+watcher」，否则首屏自动选中时 watcher 时序竞态会把 `wizardMode` 留在 false 导致误渲染旧分组表单。
**单体部署主模块**：`parentBuildPath` 是**主模块目录**（产物 jar 所在目录，常在子目录如商城 `SRC/mall/seller-api`），后端 `single_deploy_root()` 按 `parentBuildPath→buildPath→根目录` 解析「构建+收集」路径，保证在哪构建就在哪收集；填根目录会拿不到 jar。
**单体部署路径铁律**（2026-08-24 修复三层叠加缺陷）：① `DeployConfig.local_path` 优先取 `cicd_config.local_path`（向导「选择目录」的代码实际目录），空才回退 `gitRepo.path`——否则 localPath 指向子目录时部署引擎仍在仓库根构建；**DeployConfig 有两个构造点必须同改**：core/mod.rs 的 execute_deploy 包装（CLI 路径）与 tauri/commands/cicd.rs 的 build_deploy_config（GUI 部署路径）——只改一处会导致 GUI 部署仍用仓库根（f3bd014d 补修）；② npm 单体模式下**旧模块表不参与构建/收集**（`do_build` 逐模块分支有 `!parent_build_mode` 门禁）——复制配置会把源配置的模块行一并复制进 `deploy_modules`，单体配置带着它会被劫持成逐模块构建；③ 前端 `applyWizardPayload` 的 parentBuildPath 兜底填充仅限 maven 场景（npm 留空=localPath 本身；填绝对仓库根会被 `PathBuf::join` 整体替换导致打包原路径）；④ npm 单体无 target 时走 `find_dist_dir`（dist/dist\/build\/h5/build\/dist/unpackage...候选 + package.json outDir）+ `emit_collect_dist` zip 打包兜底——**zip -r 对已存在档案是追加，压缩前必须先删旧包**。⑤ run_npm_build 执行前预检构建目录 package.json：脚本不存在直接报「可用 build* 候选 + 去配置改」，起始日志带实际构建目录。单测在 `cicd_deploy.rs::single_deploy_tests`。**⑥ localPath 改子目录后存量模块行旧路径（含仓库前缀如 SRC/mall/base-api）会 join 双重前缀**——`resolve_module_dir` 统一解析：join 不存在时回退取末段再 join，build_single_module 与 collect_artifacts 多模块分支都必须走它。**⑦ 前端单体「构建目录」与「产物目录」是两个字段（2026-08-26）**：构建目录=parentBuildPath（留空即代码目录，跑 npm 需有 package.json）；产物目录=cicd_configs.outputPath（相对代码目录，如 build/h5），collect_artifacts 单产物 npm 分支优先 outputPath（`root.join(outputPath) 存在`）否则 find_dist_dir——uni-app 产物在 build/h5 时默认会误收 build 目录，必须显式填 outputPath；新字段涉及 cicd_configs 三处同改（cicd_tables 迁移+CREATE、cicd.rs struct+row+INSERT/UPDATE）+ DeployConfig 两构造点。**多模块前端同理**：模块行 buildPath/modulePath=构建目录、outputPath=产物子目录（本来已分离）；模块行未填 outputPath 且属于前端模块（build_tool 为 npm/pnpm/yarn 或 artifact_type=dist）时，collect_artifacts 自动回退 `find_dist_dir(模块目录)`，避免"构建成功但静默无产物"。**⑧ maven 父统一构建「构建目录」与「产物目录」必须分离（2026-08-26 修复）**：CI-Friendly revision 项目（如 mall-server / mall-admin 这类多模块聚合根）定义 `<revision>` 且兄弟模块依赖 reactor——**parentBuildPath 绝不能指向子模块**（会触发单模块构建，effective model 里 `${revision}` 不展开、兄弟依赖解析失败），必须留空（构建根=聚合根 localPath）；产物从配置级 outputPath 收集（如 `mall-server/target`）。collect_artifacts 单产物分支按工具分流：cargo→outputPath|target/release、maven→outputPath|target 收 jar（`collect_from_dir`）、npm→outputPath(is_dir)|find_dist_dir 收 zip。向导 maven 单体同样显示「产物目录」。**⑨ applyWizardPayload 的 parentBuildPath maven 兜底必须用 localPath 而非 repo.path（2026-08-26）**：localPath 可被向导选到代码子目录（聚合根 SRC/mall），repo.path（仓库根）可能无 pom.xml——兜底填它会导致 `no POM in this directory` 直接失败（PathBuf::join 绝对路径整体替换再回绕才碰巧等值）；`run_maven_build` 的 -P profile 必须过滤空串（用户清空 profile 后 Some("") 会拼出 `-P ""`）。**⑩ maven 稳定构建必须覆盖项目级并行与 build cache（2026-08-26）**：mall 这类项目的 `.mvn/maven.config` 带 `-T 1C` + Maven Build Cache 扩展（maven-build-cache-config.xml），CICD 子进程在聚合根跑会触发 `Could not acquire lock(s)`（并行 + cache 扩展写本地仓库锁竞争，IDE 手动构建不踩）。`run_maven_build` 末尾追加 `-T 1` + `-Dmaven.build.cache.enabled=false`（CLI 参数优先级高于 maven.config），求稳不求快。**⑪ lib 分离过滤规则单体与多模块都支持（2026-08-26）**：多模块用模块行 `libFilterRules`；单体（单产物）用配置级 `cicd_configs.libFilterRules`（新列，三处同改 + DeployConfig 两构造点），`collect_from_dir` 单产物 maven 分支把 `config.lib_filter_rules` 传入——lib.zip 内仅打包 `find -name` 匹配的文件（白名单）。向导单体面板（maven）新增「Jar/Lib 分离」开关 + 「lib 过滤规则」输入；finish payload 的 `libSeparate` 不再按 isMultiModule fallback（后端仅 maven 生效，非 maven 传 true 无害）。单测 `collect_maven_single_lib_respects_filter_rules` 校验 zip 内容。**⑫ npm 脚本的模块行回退仅限逐模块构建（2026-08-26）**：`run_npm_build` 开头 `!config.parent_build_mode` 才读首启模块的 buildCommand 推导脚本名——单体/父统一模式下模块行可能是复制残留（前端配置带 `mvn clean package` 的 mall-server 行会把 npm 脚本解析成 "mvn" 报错）；单体构建命令必须走配置级 npmScript/npmCustomScript。**⑬ 前端「产物目录」配置失效必须显式警告（2026-08-26）**：collect_artifacts 前端分支当 outputPath 对应目录不存在时会**静默回退 find_dist_dir**（uni-app 产物实际在 `dist/build/h5`，用户填 `build/h5` 不存在 → 命中 `dist` 父目录打包成 dist.zip 上传，用户以为传了 build 目录）。现在：outputPath 目录不存在 → `collect` stage warning「配置的产物目录 X 不存在，已回退自动扫描」+ info 打出实际收集目录；`collect_artifacts` 增加 `emit` 参数（与 do_build 等一致传 `&emit`）。uni-app h5 产物目录=`dist/build/h5`，勿填 `build/h5`。
**CICD 字段权威来源约定**（2026-08-24 字段清理重构）：① npm 构建脚本权威字段是配置级 `npmScript/npmCustomScript`（向导下拉动态列出 package.json build* 脚本）；模块行 `buildCommand` 仅作向后兼容回退（`run_npm_build` 剥前缀取脚本名），多模块逐模块路径仍原生执行模块行命令；② **deploy_history 表已废弃**——无任何写入路径，历史查询统一走 `deploy_logs`（Dashboard 用新增的 `get_all_deploy_logs` 带 configName JOIN，CLI/MCP 的 `get_deploy_history_by_config` 委托读 deploy_logs 返回 DeployLog）；③ 回滚结果不改原记录 status（保留 failed 等终态供过滤），以 `rolled-back:success|partial at <时间>` 追加到 errorMessage；④ cicd_configs 表的 sshHost/sshPort/sshUser/sshKeyPath/sshPassword 已在 init 时 drop_column_if_exists 清除，勿再引用。⑤ **部署模式（parentBuildMode）只能被显式操作修改**：`scanLocalProject` 由 localPath watcher 隐式触发，其多模块检测仅允许在新建配置（无 id）时设置模式——否则用户每次打开编辑都被悄悄改回单体、parentBuildPath 被污染成绝对路径；手动点「扫描模块」（autoDetectParentBuild）属显式操作可覆盖。⑥ **Maven 模块有效性判据是 SpringBoot 启动类**：`cicd_tools::has_spring_boot_main`（扫 src/main/java 找 @SpringBootApplication）；无启动类的子模块 type='maven-dep'（纯依赖），不进 scanProject 的 moduleNames、前端模块树加「依赖」徽标且不可添加为部署单元。⑦ **向导模块行配置全覆盖（2026-08-26）**：模块行展开区已补全 buildPath/outputPath/buildCommand/artifactName/artifactType（自动|jar|jar-plus-lib|dist）/buildTool/libFilterRules 输入（lib 过滤仅 maven 且启用 libSeparate 时显示）；scan prefill、finish modPayload（新建多模块不丢字段）、applyWizardPayload 新建分支（src 无 id 时从 payload 兜底读取）三处必须同步。存量配置构建目录从 buildPath 迁移：编辑 prefill 时 `parentBuildPath || buildPath` 回填展示。**npm/pnpm/yarn Home 无 UI，由 nodeHome 推导，勿另加输入框**。

详见 [docs/cicd-multi-env-deploy.md](docs/cicd-multi-env-deploy.md)

### AI 配置助手

- 后端在 `tauri/src/assistant/`（llm 双协议 / tools 注册表 / agent 循环 / safety 红线 / knowledge 内置知识库 / context 窗口裁剪 / floating 悬浮窗），模型配置存取在 `core/src/logic/ai_provider.rs`（settings 的 `ai_providers` + `ai_active_model`，apiKey AES 加密、对外只回掩码，`__clear__` 哨兵清除）
- **助手没有任何写库工具**：改动只能由 `propose_config_change` 产出提案 → 前端 `ProposalCard` 逐条确认 → 由 `src/composables/useAssistantChat.ts::applyProposal` 调用各功能页一直在用的既有命令写入。新增工具时不得破坏这条，且必须同步 `tools::registry_exposes_no_dangerous_capabilities` 的精确名 + 关键字双重断言
- **凭据绝不允许进入模型上下文**：所有工具返回值必须过 `safety::deep_redact`（既按字段名抹，也逐个字符串抹形态——`environments`/`servers`/`restartScript` 这类整段 JSON/脚本文本里塞的密钥，键名匹配拦不住）；`read_db_connections` 刻意不 SELECT password 列；需要凭据时由用户在提案卡片里亲手输入
- **文件内容读取只有两个入口**：① `safety::read_text_file_in`（只允许部署日志目录、canonicalize 后前缀校验）——**不要**把已有的 `commands::cicd::read_log_file`（无路径校验）包成工具；② `assistant/source_tools.rs` 的 `read_project_source` / `search_project_source`（**只读本项目根**，路径 canonicalize 前缀校验 + `..` 逃逸拦截 + 64KB/文件数/结果数三重上限 + 复用 paths::is_denied 排除凭据，返回值仍过 deep_redact）。路径元信息检索是另一处例外（`assistant/paths.rs` 的 `find_local_path` / `inspect_local_path` / `detect_local_project`，后者复用向导同一套 `scan_project_impl`）：只返回路径/类型/大小/构建标志，三条硬约束必须保持——遍历仅限搜索根（主目录 + `git_scan_directories` + 应用数据目录，深度/访问数/结果数三重上限、不跟随软链）、`.ssh`/钥匙串/`.aws`/`.supertool` 等凭据位置既不可枚举也不可 stat、任何情况不返回文件内容
- **项目指南内嵌打包**：`assistant/project_knowledge.rs` 编译期 `include_str!` 打包 AGENTS.md + docs/*.md 全文（`../../../` 相对源文件目录），`search_project_guides` / `get_project_guide` 供助手查本项目约定/踩坑/架构；改文档重新构建即生效，不依赖运行时路径
- **交互录入只有两条路**：`request_form`（多字段表单）/ `ask`（单选/多选勾选候选、可自定义输入），系统提示已强引导模型优先用它们而非正文逐条追问；敏感字段值只进前端 `secretVault` 暂存并按字段名自动预填提案凭据槽位，提交后作为普通用户消息回模型继续处理，写库仍走提案确认
- 助手事件（`assistant-event` 的文本/思考增量）与部署进度事件一样必须**后端攒批**（≥120 字或 ≥80ms），逐 token emit 会重演窗口卡死
- 上下文窗口按模型配置（`AiModel.contextWindow`），裁剪在 `context::trim_to_budget`（CJK 1 字≈1 token 的保守估算）；Anthropic 侧要求角色严格交替且首条为 user，`llm::anthropic_messages` 已处理，改消息结构时要同步
- 教学与报错特征都在 `knowledge.rs` 内置（内容源自本文件与 docs 的结论），不读仓库文件；新增踩坑结论要同时补进 knowledge
- **历史会话持久化（2026-09-03）**，2026-09-07 修复加载为空：会话存 `assistant_sessions` 表（id/title/messages JSON/时间戳），core 逻辑在 `core/src/logic/assistant_sessions.rs`，tauri 命令在 `commands/assistant_sessions.rs`（list/get/save/delete，已注册 main.rs）。前端 `src/composables/useAssistantSessions.ts` 是**模块级单例** store（主窗口与悬浮窗共享同一批会话），`useAssistantChat` 通过 `opts.persist` 开关：**主界面（`showSidebar`）persist=true** 才启用保存/恢复/切换；**悬浮窗 persist=false 保持原有「每次独立会话」**，避免两个 webview 共享同一会话 id 互相覆盖。侧边栏 `AssistantSessionSidebar.vue` 在 `AssistantChat` 内部渲染（`showSidebar` prop），与聊天共享同一 `useAssistantChat` 实例。消息序列化在 `serializeEntries`：**丢弃 images（data URI 大且无意义）、textAnchors 归零、streaming 置 false**；敏感字段不落库（凭据只存在于实例级 secretVault，proposal.fields 不含真实凭据）。会话标题取首条用户消息截断 24 字。**坑（已修）**：core 的 `get_assistant_session` 把 messages 反序列化成**数组**下发，前端 `deserializeEntries` 必须同时接受数组与字符串——只按字符串 `JSON.parse` 时数组会被 toString 成 `"[object Object]"` 抛错并被 catch 吞掉，表现为「历史会话加载不出来」且落库会把真实消息覆盖成 `[]`；因此 `saveCurrent` 增加「空消息不落库」兜底，`renameSession` 在会话不存在时直接放弃。`settle()`（done/error）时保存当前会话；`start()` 恢复最近会话继续（满足「接着上次聊」）。
- 详见 [docs/ai-config-assistant.md](docs/ai-config-assistant.md)

**页面边距**：页面级内边距只由 `MainLayout.vue` 的 `<main class="flex-1 overflow-y-auto p-4 lg:p-6">` 提供，**路由页根元素不得再自带 `p-*`/`px-*`/`py-*`**（基准 = 数据库页 `views/db/DBManager.vue`，根元素无 padding）；卡片/面板自身的 padding 不在此限。页面根再叠一层 padding 就是双倍边距——曾有 14 个页面如此（2026-08-29 统一去掉）。

**页面切换动画**：不要在 `MainLayout` 里给 `router-view` 的 `<keep-alive>` 外层包 `<Transition mode="out-in">`——`/git`（`GitRepoList.vue`）等路由页是多根 fragment，`<Transition>` 无法动画非元素根节点，实测切页会卡成空白。要做页面过渡只能逐页在单根容器上加，或先把页面根收敛成单元素。

**侧栏/页签图标配色**：`src/features/navIconColors.ts`（viewId → 主色）是侧栏导航与 `TabBar` 图标的唯一配色来源（图标套 tint 底色块，折叠侧栏后靠颜色+形状识别功能）；新增功能页必须在此登记，未登记只是回退继承文本色不会报错，但会「掉色」成与其他项同色。SvgIcon 是 stroke 图标，勿传 `stroke-width="0"`（会整体不可见）。

**新手引导**（前端）：核心功能页首次进入弹「功能介绍/使用方法/前置条件」，注册表在 `src/features/featureIntro.ts`（新增功能页在此登记三要素，prereqs 可带回跳路由）；MainLayout 监听 route.path 首次弹一次（**sessionStorage `feature_intro_seen_v1` 会话级，重启后继续弹**），页面右下角「?」可随时重看。前置资源选择处空态提供「去添加」跳转（服务器选择器 GroupedServerSelector、CICD 向导 Git 仓库选择已内置）。

**首次启动引导**（2026-08-31）：`src/components/FirstRunWizard.vue` 全屏分步向导（欢迎→配置 AI 模型→完成），仅在**未配置模型**且从未引导过时弹出。触发在 App.vue onMounted：`assistantGetState().configured === false` 且 localStorage 无 `supertool_first_run_seen_v1` → 全屏显示；完成/跳过/跳转均 `emit('done')` → App 写 localStorage 标记。模型表单复用 `src/features/aiModelPresets.ts`（MODEL_PRESETS/formatTokens，与设置页 AiModelSettings 的预设同源）；保存前可「仅测试连接」走后端 `test_ai_model_raw`（commands.rs，**不落库**，直接用前端传的 baseUrl/apiKey/protocol/modelId 发最小请求验通，apiKey 不进日志），与 `test_ai_model`（落库后按 providerId 测）并存——新增模型配置入口若需"保存前测连"务必用 raw 版。

**开发工具**：工具卡片注册表 `src/views/devtools/DevToolRegistry.ts`（DEV_TOOL_REGISTRY 条目：id/name/icon/category/description/offline/keywords）+ `DevTools.vue` 的 `toolComponents` 映射（defineAsyncComponent 懒加载 `./tools/*.vue`），新增工具必须两处都改；页面壳用 `views/devtools/components/ToolPage.vue`（icon/name/description + @back）。Navicat 密码加解密（`tools/NavicatTool.vue`）：Navicat 12+ 为 AES-128-CBC，key=`libcckeylibcckey`、iv=`libcciv libcciv `（Latin1，iv 尾带空格共 16 字节）；加密=明文→CBC→ciphertext-Latin1→hex 大写；解密=hex→Latin1→base64→AES 解密→Latin1。纯前端 crypto-js，本地计算；验证向量 enc("123456")=`833E4ABBC56C89041A9070F043641E3B`。

**局域网自动重连**（2026-08-27）：架构=UDP 广播心跳（49152，5s 一发：255.255.255.255 + 组播 239.255.0.1 + 定向 x.y.z.255）+ 每 5s `check_offline_peers` 超时 30s 判离线（emit `lan-peer-lost`）+ UDP 消息 + TCP 文件（49154）。断线自愈：① 前端 LanUsers `ensureLanRunningAndProbe()`：调 `lan_start_if_stopped`（服务未初始化重新走 auto_start、已初始化停止则 `ensure_running` 重新拉起；`auto_start_lan` 失败后 spawn 每 10s 重试线程直至成功）→ 存在离线节点时静默重播广播；setInterval 12s 周期探测 + window online/offline 事件即时响应 + peerLost 后延迟 1.5s 重扫；头部「自动重连中」徽标（有离线节点时显示）。② 后端 heartbeat 线程连续 5 周期（25s）全路发送失败打 warning「进入自动重连等待」，恢复后打「自动重连成功」（UDP socket 本身可自愈无需重建）。命令 `lan_start_if_stopped`（commands/lan.rs）已注册 main.rs invoke_handler。**2026-09-12 下沉 core**：LanService 迁 `core/src/lan.rs`（tauri 版为准，旧 core/lan_service.rs 是 7-13 死代码已删），命令层 `core/src/commands_lan.rs`，事件走 `Arc<dyn LanEmitter>`；Web 端 dispatch 对 `lan_*` 懒启动 + emitter 桥接 EventBus，**Web 与桌面同 LAN 身份（同库 my_user_id）同网互通**（端到端验证：Web 发现本机桌面节点并互发消息成功）。

**悬浮待办窗**（floating-todo）：后端命令在 `tauri/src/commands/floating_todo.rs`（open/close/toggle/set_pinned，启动时 ensure_floating_todo 自动创建）；**默认小球形态**（FloatingTodoPanel.vue `collapsed` 初始 true，onMounted 用 `applyWindowSize()` 按形态统一窗口尺寸 球56×56/展开340×500，勿在 onMounted 硬编码展开尺寸否则启动闪大窗）；**关闭入口**在球左上角 × 与展开标题栏 ×（调 closeFloatingTodo 销毁窗口），主窗口侧边栏底部「悬浮待办」toggle 可随时重新打开。

**开源 GitHub 仓库**：remote `github` = `git@github.com:fufengyuan/supertool.git`（SSH 用 `~/.ssh/id_ed25519_github`）；**`main` 是唯一分支，直接在 main 上开发并 `git push`（upstream = github/main）**——原 `tauri` 开发分支已于 2026-08-29 合并删除，勿再另开分支绕一圈。已用 filter-branch 重写历史移除 106MB 沙箱文件 `tauri/.sandbox-home`（本地 commit hash 与腾讯工蜂 origin/tauri 不一致，再推腾讯需 force）；master 分支历史仍含该大文件，勿推 GitHub。2026-08-29 又用 `git filter-repo --replace-text/--replace-message/--commit-callback --invert-paths` 全量重写了一次：抹掉内部项目名与真实域名/公网 IP（含 testdata 夹具）、把 3015 个 commit 的 author/committer 统一为 `fufengyuan <fufengyuan@users.noreply.github.com>`、并从历史剔除 `__pycache__`。**此后历史 hash 与任何旧克隆/远端引用都不对应，强推前必须按 subject 比对远端独有提交（filter-repo 改过 hash，`^branch` 式的 SHA 祖先比较会全是假阳性）**；旧 main 上的 3 个 PR merge 提交未随推送保留（内容无损失）。

**开源脱敏（硬性）**：仓库对外开源，代码/注释/测试/docs/testdata/commit message 一律不得出现内部项目真实标识——包括内部项目名、真实仓库布局（`SRC/<业务>/…`）、真实分支名、真实域名、真实公网 IP、真实订单号/traceId。示例统一用通用商城假名：后端 `mall-server`、主模块 `SRC/mall/seller-api`、前端 `SRC/front/mall-h5`、分支 `release-dev`；主机名用保留域 `example.com/.net/.org`、`example.test`；IP 用 RFC 5737 文档段 `203.0.113.x`/`198.51.100.x`/`192.0.2.x`。例外仅作者标识（`fufengyuan`、LICENSE、bundle id）。改 `testdata/*.conf` 夹具后必须 `cargo test -p supertool-core` 全绿（nginx 用例是 parse→generate 语义比对，替换需保持单射）。提交前自查：`git grep -nIE "<内部项目名>|<真实域名>|<真实分支>" -- .` 应为空。

## 提交规范

- 格式 `type(scope): subject`，scope 用中文业务模块名（如 `持续部署`），subject 中文 ≤30 字
- 一次 commit 只覆盖一个模块，跨模块拆多个 commit
