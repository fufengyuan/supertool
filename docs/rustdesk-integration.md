# 局域网远程控制（RustDesk 引擎）

> 状态：**第三阶段完成**（引擎接入 + 桥接层 + 界面 + 编译验证通过）
> 最后更新：2026-12-11

在「消息」页的局域网设备卡片上提供「远程控制」入口，点击后看到对端屏幕并操作鼠标键盘。
**只走局域网**，不需要公网穿透、不需要自建 relay 服务器。

## 一、结构

```
supertool/
  third_party/rustdesk/          RustDesk 源码 fork（AGPL-3.0），独立 workspace crate
    src/tauri_embed.rs           引擎的宿主 API（无 GUI / 无托盘 / 无白板）
    src/sessions.rs              从 flutter.rs 提取的会话管理
    examples/embed_smoke.rs      端到端自检，回归基线
    UPSTREAM.md                  fork 改动清单与 rebase 步骤
  tauri/src/commands/
    rustdesk_bridge.rs           9 个 rd_* 命令 + 帧通道 + 事件转发
  tauri/Cargo.toml               rustdesk = { ..., features = ["tauri-embed"] }
  Cargo.toml (根)                members + [patch.crates-io] + profile
  .cargo/config.toml             macOS sectcreate + git-fetch-with-cli
```

两套第三方集成各有前缀，互不干扰：

| 前缀 | 来源 | 用途 |
|---|---|---|
| `lc_` | lanchat | 局域网聊天，112 个命令 |
| `rd_` | RustDesk | 远程控制，9 个命令 |

## 二、数据隔离

| 数据 | 位置 | 说明 |
|---|---|---|
| SuperTool 主库 | `~/.supertool/supertool.db` | 不受影响 |
| lanchat 库 | `~/.supertool/lanchat.sqlite3` | 不受影响 |
| 远控引擎配置 | `~/Library/Preferences/com.carriez.SuperToolRD/` | 靠 `set_app_name("SuperToolRD")` 隔离 |
| 远控 IPC socket | `/tmp/SuperToolRD-<uid>/ipc` | 同上 |
| 远控日志 | `~/Library/Logs/SuperToolRD/` | 同上 |

**隔离的唯一动作是 `set_app_name`，且必须在 `global_init` 之前调用**——app name 决定
上述三个路径，初始化时解析并缓存。顺序错了就会和本机正版 RustDesk 撞车。

删除 `~/Library/Preferences/com.carriez.SuperToolRD/` 即可把远控配置恢复干净，不影响主库。

## 三、端口

直连端口固定 **29116**（不是 RustDesk 默认的 21118）。

原因：引擎的 `listen_any` 对 unix 调了 `set_reuseport(true)`
（`libs/hbb_common/src/tcp.rs:280-292`），同机两个进程可同时 LISTEN 同一端口，内核按
连接做负载均衡。用户机器上装正版 RustDesk 很常见（本机就有，常驻 21118），共用端口会
表现为「偶发连不上」。

**客户端必须带端口**：lanchat 的 `peer.address` 是裸 IP，引擎见裸 IP 会拼成
`ip:21118`（`src/client.rs:440-443`），连到正版。桥接层的 `qualify_peer_id` 负责补
`:29116`，已带端口的原样保留。

`rd_get_server_info` 返回实际端口与监听状态，前端可显示「远控端口 29116」方便排查。

## 四、帧协议（前端必读）

帧走 `tauri::ipc::Channel<InvokeResponseBody>`，裸字节，不经 JSON：

```text
[display: u32 LE][width: u32 LE][height: u32 LE][rgba: width*height*4]
```

**两个必须遵守的约定：**

1. **字节序是 BGRA**，不是 RGBA。引擎在 macOS 非 flutter 分支产出
   `ImageFormat::ARGB`，libyuv 这个命名在内存里是 B,G,R,A
   （`libs/scrap/src/common/convert.rs:73-74`）。前端直接 `putImageData` 会红蓝互换。
2. **行紧凑，无 padding**（align == 1）。`use_texture_render()` 在 macOS 要求
   `feature = "flutter"`，tauri-embed 下恒 false。

**鼠标坐标是全局桌面坐标，不是单显示器局部坐标。** 这一条容易踩：

- `rd_send_mouse` 的 `x/y` 会原样送到对端（`src/ui_session_interface.rs:1239-1300`
  除滚轮外不做换算），macOS 侧把它们直接当 `CGPoint` 用
  （`libs/enigo/src/macos/macos_impl.rs:566`），即多屏拼接后的桌面坐标。
- 所以前端必须加上当前显示器在桌面里的原点：`rd:displays` 给的
  `{id, x, y, width, height}` 里 `x/y` 就是原点。
- 不加的后果：单屏正常，**连副屏时鼠标落在主屏上**。
- 实现在 `RemoteDesktopCanvas.vue` 的 `toPeerCoords`，由
  `RemoteDesktopSession.vue` 在 `rd:displays` 与 `switchDisplay` 时调
  `setDisplayOrigin` 同步。

**节流**：引擎每解码一帧就回调（1080p 约 8.3MB），桥接层用「最新帧覆盖 + 约 30fps 发送」，
来不及发的帧直接丢弃。**绝不能用 `app.emit` 推帧**——JSON 序列化会让 8MB 帧膨胀数倍，
重演 cicd 部署事件风暴卡死窗口的问题。

前端用法：

```ts
import { Channel, invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

const onFrame = new Channel<ArrayBuffer>()
onFrame.onmessage = (buf) => {
  const dv = new DataView(buf)
  const display = dv.getUint32(0, true)
  const w = dv.getUint32(4, true)
  const h = dv.getUint32(8, true)
  // 注意：这里是 BGRA
  const bgra = new Uint8ClampedArray(buf, 12, w * h * 4)
  // 转 RGBA 后 putImageData，或走 WebGL 的 BGRA 扩展
}

const sessionId = await invoke('rd_start_session', {
  peerId: peer.address,   // 裸 IP 即可，桥接层补端口
  password: '',
  onFrame,
})

const un = await listen('rd:connected', (e) => { /* e.payload.sessionId */ })
```

卸载时 `unlisten()` + `invoke('rd_close_session', { sessionId })`。

## 五、事件

| 事件 | payload | 时机 |
|---|---|---|
| `rd:connected` | `{sessionId, connType}` | 连上对端 |
| `rd:closed` | `{sessionId}` | 会话结束 |
| `rd:message` | `{sessionId, level, text}` | 登录失败、权限提示等。`level == "event"` 时 text 是引擎内部事件 JSON |
| `rd:displays` | `{sessionId, displays:[{id,x,y,width,height}]}` | 对端显示器几何变化 |

**不要**把 `rd:` 事件加进 `webserver/src/events.rs` 的 `write_events_for`。远控是桌面专属
功能（`Channel` 在 Web 模式不存在），Web 端不开放。同理，`rd_*` 命令不要进
`dispatch_generated.rs` / `dispatch_verbatim.rs` / `dispatch.rs`。

## 六、三个「会杀死宿主」的位置（已在 fork 里修掉）

RustDesk 是为「独立进程 + launchagent 自动重启」设计的，多处用 `std::process::exit`。
嵌入后杀的是用户整个 SuperTool。三处已在 `tauri-embed` 下 cfg 中和：

| # | 位置 | 触发 | 修法 |
|---|---|---|---|
| A1 | `src/server.rs:706` | IPC socket bind 失败 | 记录状态后 return，不再 exit |
| A2 | `src/server/input_service.rs:941` | `ctrlc::set_handler` → `exit(0)` | 保留 handler 但去掉 exit（见下） |
| A3 | `src/ipc.rs:928` | 收到 `Data::Close` 消息 | 只释放卡键，不 quit_gui / 不 exit |

PM 独立复验（不是转述研发）：

| 位置 | 改动前 | 改动后实测 |
|---|---|---|
| A1 | 同 app name 第二实例 exit **255** 静默消失 | `ipcOk:false` + `ipcError:"Address already in use (os error 48)"`，**exit 0**，第一实例存活 |
| A2 | Ctrl-C → `exit(0)` 进程死 | SIGINT 后 `exitcode: None`（存活），只释放卡键 |
| A3 | `quit_gui` + `exit(-1)` + 删 socket | 进程存活，socket 保留 |

**A2 的修法与原计划不同，已实证更优**：原计划是「整段加 `cfg(not(tauri-embed))`」，
但实测那样更糟——没有 handler 时 SIGINT 回到默认处置，直接打死进程（实测 exit code **-2**），
还不做卡键清理。这比原问题更严重。

改成：**tauri-embed 下 handler 仍安装，只调 `fix_key_down_timeout_at_exit()`，不再 exit**。
SIGINT 只释放卡键，进程存活，是否退出交给宿主决定。

**改引擎时若不小心把这几个 cfg 去掉，表现是「SuperTool 偶尔无声闪退」。**
排查方式：看 `rd_get_server_info` 的 `ipcOk` / `ipcError`，以及有没有进程往
`/tmp/SuperToolRD-<uid>/ipc` 发过 Close。

## 七、构建

C 依赖（libyuv/libvpx/aom/opus/libvmaf）走自建 shim，**不用完整 vcpkg**
（本机无 cmake，vcpkg bootstrap 装不动；Homebrew 已移除 libyuv）：

```bash
./scripts/build-vcpkg-shim.sh                 # 产物在 vcpkg-shim/installed/arm64-osx/
export VCPKG_ROOT=$PWD/vcpkg-shim
cargo check -p supertool
```

`scripts/build-vcpkg-shim.sh` 支持 `--prefix <dir>`。

## 八、验证

```bash
export VCPKG_ROOT=$PWD/vcpkg-shim

# 1. 三个包的常规构建（CI 覆盖的那三个，不受远控影响）
cargo check -p supertool-core -p supertool-webserver -p stool

# 2. 桌面端（含桥接层类型检查）
cargo check -p supertool

# 3. 桥接层单元测试（qualify_peer_id 的端口补全逻辑）
cargo test -p supertool --bin supertool rustdesk_bridge

# 4. 引擎端到端（出画面 + 键鼠），回归基线
cargo build -p rustdesk --example embed_smoke --features tauri-embed --no-default-features
EMBED_SMOKE_PORT=29116 ./target/debug/examples/embed_smoke host   # 终端 A
EMBED_SMOKE_PORT=29116 ./target/debug/examples/embed_smoke client --mouse   # 终端 B
```

第 4 条的成功判据：`frames > 0`、`first_frame_ms` 几百毫秒、`mouse: VERDICT moved to target`、
退出码 0。前置条件（屏幕录制 / 辅助功能权限）见
`third_party/rustdesk/examples/README.md`。

## 九、已知限制

- **只支持局域网 IPv4/IPv6 直连**，无公网穿透
- **macOS 权限**：被控端需要「屏幕录制」+「辅助功能」。授权记录绑定签名身份，
  **adhoc 签名每次打包身份都变，授权会失效**。见下一节「签名身份」。
- **未签名分发**：`~/Library/Preferences/com.carriez.SuperToolRD/` 是明文配置，暂无敏感信息

### P3 硬化进展（2026-12-11 起，一步一步做）

| 项 | 状态 | 说明 |
|---|---|---|
| 公网 rendezvous 噪声硬化 | 代码已改 + 已进 7.111.1 包，待实机验证 LAN 直连 | `tauri_embed::start_server` 在 `custom-rendezvous-server` 未设置时写 `127.0.0.1`，杜绝后台连 `rs-ny.rustdesk.com` 的无效探测；不碰 LAN 直连（29116 与 direct-server 独立）。不覆盖用户已有配置。 |
| GPU 纹理直传 `RenderKind::Texture` | 未做 | macOS 下 `use_texture_render()` 恒 false（需 `feature=flutter`），接线要深度改 fork；当前 CPU 拷贝实测 1.93ms/帧，收益不足，暂不做。 |
| 裁 webrtc | 未做 | 需给 RD 源码加 cfg 门控，属 fork 增量，风险高，暂不做。 |
| 多会话焦点 `rd_set_cur_session` | 未做 | 单会话场景用不到，多开远控窗口时再补。 |
| Web 端 rd dispatch | 不做 | GUI 专属（`Channel` 在 Web 模式不存在），对齐 AGENTS.md 边界。 |
| 签名/公证/开机自启 | 未做 | 第四阶段；签名公证需 Apple 开发者账号、属对外不可逆操作，须用户确认后再动。 |

### 签名身份（决定权限能不能长期记住）

系统记账看的是「签名身份」，不是文件路径：

| 签名方式 | designated requirement | 重新打包后 | 能进系统设置列表 |
|---|---|---|---|
| adhoc（`--sign -`） | `cdhash H"..."` | 身份变了 | 否，看不到 |
| 本地自签证书 | `identifier "..." and certificate leaf = H"..."` | 身份不变 | 是 |

所以打包默认用**本地自签证书** `SuperTool Local Signing`：

```bash
./install-signing-cert.sh   # 一次性：生成证书、导入 keychain、加入信任
./build.sh pkg native       # 自动用它签名，签不上会直接失败而不是静默降级
```

证书材料在 `~/.supertool/signing/`（**含私钥，不要提交 git，也不要删**），专用
keychain 是 `~/.supertool/SuperToolLocal.keychain-db`。删了证书等于换身份，所有授权
需要重做一次。找不到证书时 `build.sh` 回退 adhoc 并打印警告。

**但有一件事自签证书解决不了**：macOS 15+ 上 `CGRequestScreenCaptureAccess()` 对
屏幕录制这个权限**不允许程序主动弹框**（`Service kTCCServiceScreenCapture does not
allow prompting`）。实测自签证书签的 App 调用它仍返回 `false` 且无弹窗，只是被 TCC
正式登记（`tccutil reset` 能识别）。所以用户必须在系统设置里用 `+` **手动添加**
`/Applications/SuperTool.app`。稳定身份的收益是**添加一次长期有效**，不是「一键开启」。
- **被控端开机即启**：`main.rs` 的 setup 里 `init_engine(true)`。若改为按需开启，换成
  `init_engine(false)` 并由前端调 `rd_start_server`
- **多会话**：引擎支持，桥接层可选加 `rd_set_cur_session` 做键盘焦点路由（当前未暴露）
- **GPU 纹理直传**：未接线，当前走 CPU 拷贝（PixelBuffer）。1080p 每帧 8.3MB，CPU 占用可接受

### 已知缺陷（vendored 依赖，本轮未修）
- **抓屏探测的 `Drop` 没有超时**。`probe_screen_capture` 结束时丢弃 `scrap` 的 capturer，
  而 `libs/scrap/src/quartz/capturer.rs:97` 的 `Drop` 会 `loop { sleep(30ms) }` 等流的
  `Stopped` 回调，**没有任何超时或退出条件**。实测这条回调总会到达（0.18s～1.7s 内返回），
  但理论上「流启动后不再回调」会让 `rd_probe_screen_capture` 永久挂起，表现为用户点了
  「重新检测」后一直转圈。修法在依赖侧：给这个 `loop` 加次数上限或超时，然后 `CFRelease`
  照常执行。不在本次范围，因为改动落在 vendored 代码而非嵌入层。

### 屏幕录制权限：两个问题，别合成一个

| 问题 | 谁答 | 代价 | 会不会弹窗 |
|---|---|---|---|
| 系统记账里有没有授权 | `ServerInfo.screen_capture_authorized` | 微秒级 | 不会 |
| 现在到底能不能抓 | `rd_probe_screen_capture` | 0.18s（成功）/ 1.7s（失败） | 不会 |

`get_server_info` 只答第一个，**刻意不建 capturer**：如果进设置页就自动跑真实探测，
健康机器也会先闪一条红色「授权了但没生效」，而结论本应由用户点「重新检测」才下。

弹窗由 `rd_request_screen_permission` 独占触发。它**不返回状态**，因为引擎的
`is_can_screen_recording(true)` 返回的是请求**之前**的快照
（`src/platform/macos.mm:28-38`：先取 `res`，再 `CGRequestScreenCaptureAccess()`，最后
`return res`），首次必为 false，拿来当结果会让界面永远停在「申请失败」。

## 九点五、界面（第三阶段已实现）

| 文件 | 作用 |
|---|---|
| `src/lanchat/services/remoteDesktop.ts` | 会话封装：`RdSession` 类 + 帧解码 + BGRA→RGBA |
| `src/lanchat/components/RemoteDesktopCanvas.vue` | canvas 渲染 + 缩放 + 鼠标坐标换算（含多屏原点） |
| `src/lanchat/components/RemoteDesktopSession.vue` | 全屏会话视图：顶栏、状态层、键鼠转发、自动重连 |
| `src/lanchat/LanChatApp.vue` | 设备详情页的「远程控制」入口 + 挂载会话 |
| `deliverables/remote-control/` | 设计师产出：`design.md` + `mockup.html`（可交互样稿，含六种异常态） |

**入口位置**：设备通讯录 → 选中一台设备 → 右侧详情面板，在「发起单聊 / 删除设备」下方
单独一行。不并进同一排按钮，因为它会接管对方整个屏幕，是设备级操作里最重的一个。
离线时置灰并在上方写明「设备离线，无法发起远程控制」，不让用户点进去才看到失败。

**六种状态都有对应界面**：连接中 / 对方要密码 / 连不上 / 对方主动断开 /
对方缺屏幕录制权限 / 中途断线自动重连。

**鼠标坐标**：见第四节——全局桌面坐标，必须加显示器原点。

## 十、许可证

RustDesk 是 **AGPL-3.0**。把它编进 SuperTool 后，整个产品必须按 AGPL-3.0 分发，并按
§13 向网络使用者提供完整源码。

- 仓库根 `LICENSE` 已改为 AGPL-3.0（2026-12-11）
- 历史 MIT 版本保留声明于 `LICENSES/MIT.txt`
- `third_party/rustdesk/LICENCE` 保留上游原文
- README.md / README_CN.md 已加「上游 RustDesk (AGPL-3.0)」署名与源码获取方式

**此项已完成**，发布前合规阻塞已消除（2026-12-11）。
