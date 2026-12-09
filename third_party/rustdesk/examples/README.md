# embed_smoke：headless 引擎端到端自检

一条命令证明「脱离 sciter/Flutter 的 RustDesk 引擎能连上对端、解码出真实画面、并接受鼠标输入」。第二阶段把它当回归基线用：改动引擎后重跑，帧数为 0 或鼠标不动就是回归。

## 它验证什么

| 检查项 | 判据 |
|---|---|
| 直连握手 | 客户端 `connected=true` |
| 画面解码 | `frames` > 0，且首帧 PNG 非全黑 |
| 分辨率 | `resolution` 与对端实际屏幕一致 |
| 帧布局 | `frame_bytes` == 宽 × 高 × 4（见下方「已知断言」） |
| 鼠标注入 | `--mouse` 时指针精确落到目标点（±3 px） |
| 端口归属 | 日志打印端口持有者 PID，且与 `host: pid` 一致 |

## 跑之前

必须齐备，缺一个都会失败：

1. **C 依赖 shim**：`VCPKG_ROOT` 指向 shim 前缀（含 `installed/` 的那一层）。没有就先跑 `scripts/build-vcpkg-shim.sh`，见 [vcpkg-shim-README.md](../scripts/vcpkg-shim-README.md)。
2. **屏幕录制权限**：被控端要抓屏。没授权时 `frames=0`，且不会有报错，只是永远等画面。检查方式：`screencapture -x /tmp/t.png` 产出的图非全黑。
3. **辅助功能权限**：`--mouse` 要注入键鼠。没授权时指针不动但连接正常。
4. **空闲端口**：29116。**不要用 21118**，本机安装的 RustDesk 常驻占用，而引擎开了 `SO_REUSEPORT`，两个进程能同时 bind 同一端口，内核随机分流，可能连到正版、验证出「正版的屏幕」。

## 用法

```bash
export VCPKG_ROOT=<shim 前缀>
export CARGO_NET_OFFLINE=true
cargo build --example embed_smoke --features tauri-embed --no-default-features

# 终端 A：被控端。打印 ID / 密码 / 端口 / pid，然后阻塞
./target/debug/examples/embed_smoke host

# 终端 B：主控端。--mouse 会移动并还原指针
./target/debug/examples/embed_smoke client --mouse --png /tmp/first.png
```

环境变量：

| 变量 | 作用 | 默认 |
|---|---|---|
| `EMBED_SMOKE_APP_SUFFIX` | 追加到 app name 后缀，让第二个实例独立（独立配置目录与 IPC socket） | 空 |

端口不可配置：引擎在 `tauri_embed::start_server` 里把 `direct-access-port` 钉死为 `EMBED_DIRECT_PORT`（29116），改端口请改那个常量。

客户端参数：`--png <path>` 首帧落盘位置；`--secs <n>` 最长等待秒数；`--mouse` 附加鼠标验证。

## 怎么判断成功

- 退出码 0 = 全部通过；非 0 = 失败，日志末行有 `VERDICT:`
- `frames` 必须 > 0，`first_frame_ms` 通常几百毫秒
- `png=<path>` 且文件存在，肉眼看到的是桌面内容而不是纯色
- `--mouse` 时必须有 `mouse: VERDICT moved to target`

```
/client: port 29116 is held by pid 65948 embed_smo    <- 归属证据
frames=36
first_frame_ms=Some(466)
resolution=Some((1920, 1080))
mouse: VERDICT moved to target
VERDICT: frames received
```

## 端口自检为什么不 bind 探测

`hbb_common::tcp::listen_any` 在 unix 上调了 `set_reuseport(true)`。于是 `bind` 永远不会失败，探测也就永远「通过」。自检改为问操作系统「谁在 LISTEN」，再比对 PID：`host` 侧拒绝启动（避免和别人的进程分流），`client` 侧打印持有者（日志即证据）。实现见 `listeners` / `require_port_free` / `require_port_listening`。

## 屏幕录制权限探测：`embed_screen_permission`

黑屏排查专用。它回答两个**不同**的问题，合并判断会误诊：

```bash
cargo build --example embed_screen_permission --features tauri-embed --no-default-features

./target/debug/examples/embed_screen_permission            # 只报告，绝不弹窗
./target/debug/examples/embed_screen_permission --request   # 触发系统授权框
./target/debug/examples/embed_screen_permission --info      # 附带完整 ServerInfo JSON
```

| 字段 | 含义 | 判据 |
|---|---|---|
| `authorized` | TCC 数据库里的记账结果（`CGPreflightScreenCaptureAccess`） | 用户拨了开关就为真，**不代表能抓** |
| `ok` | 真去 `create_capturer` 并 `CGDisplayStreamStart` | 空串 detail 即成功 |
| `detail` | 探测失败原因 | 成功时为空 |

四种组合各有名字，日志直接打 `state=`：

| authorized | ok | `state=` | 怎么办 |
|---|---|---|---|
| true | true | `OK: ...` | 正常 |
| false | false | `NOT AUTHORIZED` | 去系统设置打开开关 |
| true | false | `AUTHORIZED BUT STREAM FAILED` | **签名问题**，不是开关问题：adhoc 签名的 CDHash 每次打包都变，旧授权对不上 |
| false | true | `STREAM OPENED WITHOUT GRANT` | 不该出现，报 bug |

`ok=true` 只表示流**启动**成功，`test_create_capturer` 在 `start` 返回成功时就返回，不等任何一帧。所以「流开了」不等于「画面在流动」。

本机实测（macOS 15）：

```
# 终端启动：身份继承终端，终端已被授权
authorized = true   ok = true    detail = ""
state      = OK: authorized and the display stream opened

# 作为独立 .app 启动：自己的 bundle id，TCC 无记录
authorized = false  ok = false   detail = "Failed to create capturer"
state      = NOT AUTHORIZED: user must enable in System Settings
```

第二种就是现场黑屏的形态。`tccutil reset ScreenCapture <bundle-id>` 之后再运行同样得到 `authorized=false`（需把 app 装到 `/Applications` 并 `lsregister` 注册过，否则 `tccutil` 报 `-10814` 找不到 bundle）。

### 探测会不会弹系统框

**不会。** 这是设计师提的最高优先级疑问，实测结论如下。

日志证据（`/usr/bin/log show --predicate 'subsystem == "com.apple.TCC"'`）显示探测确实会走一次 `preflight=no` 的 `TCCAccessRequest`，但系统当场拒绝：

```
Notifying for access kTCCServiceScreenCapture for target PID[...], responsiblePath: /private/tmp/NegProbe.app
Service kTCCServiceScreenCapture does not allow prompting; returning denied.
```

`kTCCServiceScreenCapture` 在 macOS 15 上**不允许走弹窗路径**，`does not allow prompting` 是 TCC 自己打的日志。所以「探测 → 弹窗」这条因果不成立，无论跑几次都一样。

行为证据（同一 bundle 两种跑法，各 10 秒逐秒采样）：

| 跑法 | 窗口数变化 | `UserNotificationCenter` | 系统设置被拉起 | 前台是否被抢 |
|---|---|---|---|---|
| 只探测 | 0 | 未出现 | 否 | 否 |
| `--request` | 0 | 未出现 | 否 | 否 |

两种跑法都不弹。`--request` 期望「弹一下」也没弹，因为当前二进制是 adhoc 签名、没有稳定身份，TCC 不给它弹窗资格（会写一条 denied 记录）。所以前端那个「点按钮后一律转红、让用户自己去设置里开」的设计是正确的：**代码无法替用户把开关打开**。

真正会拉起系统设置的只有 `open "x-apple.systempreferences:...Privacy_ScreenCapture"`，那是显式命令，不带任何授权语义。

## 已知断言（第二阶段要盯的）

- **行对齐 `align` 必须为 1**。`on_rgba` 直接克隆 `rgba.raw`，假定紧凑布局。macOS 上 `get_dst_align_rgba()` 只在 `use_texture_render()` 为真时返回 64，而它要求 `cfg!(feature = "flutter")`，所以 tauri-embed 下恒为 1。开纹理渲染后这里会斜切，`write_png` 的长度断言会先报错。
- **通道顺序是 BGRA**，不是 RGBA。引擎在 macOS 非 flutter 分支用 `ImageFormat::ARGB`，libyuv 的 `ARGB` 在小端内存里是 B,G,R,A。前端按 RGBA 直接 `putImageData` 会红蓝互换。
- **主线程 runloop 必须跑**。macOS 的键鼠注入经 `Queue::main()`，只 `sleep` 的主线程会静默丢弃所有输入。headless 宿主需显式 `CFRunLoopRun()`。
- **`get_server_info()` 是轻量的，`probe_screen_capture()` 不是**。前者只读一次授权记录（微秒级），后者真建 capturer：实测有权限 180 ms、无权限 1.7 s（`test_create_capturer` 以 300 ms 间隔重试到 1.5 s 上限）。两者不能互换——进设置页用前者，用户点「重新检测」才用后者。另外在 Tauri 里同步命令由 wry 在主线程执行，两个都走了 `async` + `spawn_blocking`。
- **探测不会弹窗**。见上文实测：`kTCCServiceScreenCapture` 拒绝弹窗路径，TCC 日志明写 `does not allow prompting; returning denied`。所以把探测做成自动触发也不会骚扰用户，但它仍不该自动跑——理由是会提前替用户下「授权了但没生效」的结论。
- **抓屏探测的 `Drop` 没有超时**。探测结束时丢弃 `scrap` 的 capturer，其 `Drop` 等流的 `Stopped` 回调、不设上限（`libs/scrap/src/quartz/capturer.rs:97`）。实测这条回调总会到达，但理论上流启动后不再回调就会永久阻塞。属于 vendored 依赖缺陷，没有在这里包一层掩盖。

## 边界

只测引擎链路，不碰 `src/`、不改 `server.rs`、不动网络协议。两个进程各用独立 app name，配置写在 `~/Library/Preferences/com.carriez.RDSmoke*`，跑完可以整目录删掉。
