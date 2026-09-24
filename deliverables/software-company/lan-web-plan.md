# Web 端接入 LAN 可行性调研报告

结论先行：**能做，但有一个必须先修的硬伤** —— core 版 `LanService` 的 emitter 注入是空操作（`set_emitter` 为 no-op），当前即使从 core 启动也收不到任何 UI 事件。修掉这一处（让它真正写回 `self.emitter`），core 版即可独立支撑 LAN 全部能力。

---

## A. 双轨对比

### A.1 结构一致性（几乎逐行镜像）

`core/src/lan_service.rs`（2371 行）与 `tauri/src/lan.rs`（2534 行）是**同一份逻辑的双副本**：

- 结构体字段几乎相同，仅差异在事件出口：
  - **core**：`emitter: Arc<dyn LanEmitter>`（`lan_service.rs:122`），注入点 `new()` 默认 `NoopEmitter`（:165）。
  - **tauri**：`app_handle: Mutex<Option<tauri::AppHandle>>`（`lan.rs:123`），运行时经 `set_app_handle`（:554）真正注入。
- 公开方法一一对应：`send_message`(:1428)、`send_file`(:1752)、`get_all_peers`(:1568)、`get_logs`(:1602)、`get_user_info`(:1619)、`set_nickname/avatar/status`(:1630/1637/1706)、`refresh_discovery`(:1714)、`get/set_receive_path`(:1739/1743)、`get_file_transfer_history`(:2135)、`get_message_history`(:2142)、`assign_task`(:2195)、4 个 `broadcast_*`(:2204/2209/2217/2226)、`broadcast_message`(:2335) 等，全部存在且实现完整。

### A.2 能力差异清单

| 能力 | core | tauri | 说明 |
|---|---|---|---|
| 聊天收发 / 任务广播 / 发现 / 心跳 / peer 管理 | ✅ 完整 | ✅ | 一致 |
| send_file 收发 / 进度 / 存储 | ✅ 完整 | ✅ | 见 A.4 |
| 头像逻辑 | ✅ 完整 | ✅ | 均落 `resolve_data_dir()/avatars`（core:542/707/778） |
| 截图 | ✅ | ✅ | 均调 `screencapture/scrot` 系统命令（core:2147） |
| **事件注入** | ❌ **no-op** | ✅ | **唯一硬伤**，见 A.3 |
| 文件/对话框打开（`lan_open_file`、`lan_open_file_folder`、`lan_show_open_dialog_for_dirs`） | 依赖缺失 | ✅ | 走 tauri 私有 path/plugin-dialog，Web 端无法等价实现 |

**结论：core 功能完整，唯缺事件出口实装 + 3 个 UI 打开类命令。**

### A.3 LanEmitter trait（`core/src/lan_emitter.rs`）

```rust
pub trait LanEmitter: Send + Sync {            // :8
    fn emit(&self, event: &str, payload: Value); // :9
}
pub struct CallbackEmitter<F: Fn(&str, Value) + Send + Sync + 'static> { .. } // :13
```

trait 极简，单方法泛化。已有 `CallbackEmitter`（闭包版）和 `NoopEmitter`（`lan_service.rs:2368`）实现。

**硬伤细节**：core 的 `LanService::new` **不接受** emitter 参数（:129），默认塞 `NoopEmitter`；而 `set_emitter`（:418）是**空实现**，注释明写 "Runtime emitter replacement not supported yet"。内部 `emit()` 全部走 `self.emitter`（`emit_event`:425）或线程内 clone 的 `self.emitter.clone()` 参数（:388/443/1015/1347/1950）。**核心 emit 调用点都在，只差一个真正写回 `self.emitter` 的 setter/构造函数参数**。事件名 core 全部覆盖：
- `lan-peer-discovered`/`lan-message-received`/`lan-file-transfer-started`/`lan-peer-lost`（:603/689/925/1368）
- 动态映射块（:993）：`lan-task-assigned/updated/status-changed/comment-added/collaboration-started/ended`
- 文件：`lan-file-transfer-progress/completed/received/error`（core:1234/1310/1325/1927）

与 tauri 版事件名**逐一对应**（如 `tauri/lan.rs:830/1066/1140/1515` 等相同字符串），前端监听口径一致。

### A.4 send_file 逻辑

core 接收路径：`start()` 建 `received_files_dir()`（:181），TCP 监听 `0.0.0.0`、文件端口 49154（发现口 49152，:94-95），`save_path = receive_path.join(file_name)` 带序号去重（:1166-1179），进度/完成持久化 DB。**唯一缺失的 tauri 附加依赖是"接收后打开文件/文件夹/弹目录选择框"**（对应命令层 `lan_open_file`/`lan_open_file_folder`/`lan_show_open_dialog_for_dirs`），Web 端无原生对话框，需前端降级或隐藏。

### A.5 结论

**core 足以独立支撑 LAN 全部核心能力**（收发消息、传文件、任务广播、发现、历史、头像）。前置条件是修复 `set_emitter`/构造注入（A.3 硬伤）。不能搬过来的是 3 个依赖原生对话框的命令，Web 端可直接跳过。

---

## B. Web 接入方案

### B.1 运行前提

- **端口**：UDP 49152（广播发现）、TCP 49154（文件传输），均为高位端口，**无需 root**。
- **绑定**：`socket2` 设 `SO_REUSEADDR + SO_BROADCAST`，绑 `0.0.0.0`（core:186-193）。服务器进程内可直接跑，Linux 绑定 <1024 才需权限，此处不需要。
- **进程**：LAN 逻辑是同步 `std::thread`（core 内 `thread::spawn`），在 tokio webserver 里用 `std::thread::spawn` 包裹即可，不占 async runtime。

### B.2 单例语义（关键确认）

LAN 是**"这台机器作为一个节点"**。`tauri/commands/lan.rs` 用 `OnceLock<Arc<Mutex<Option<LanService>>>>`（:9）全局单例，`auto_start_lan` 从 SQLite 读/建 `my_user_id`（uuid）+ hostname 用户名（:94 逻辑）。**Web 端多用户访问同一台服务器时，应天然共享同一个节点身份**——一个进程、一个 `LanService`、一个 user_id，与桌面端一致。无需按用户拆实例。多人同时看到同一 LAN 节点是预期行为（服务器即节点，前端展示的"我"=服务器这台机器）。

### B.3 命令下沉（仿 database/cicd 范式）

既有范式（`core/src/commands_database.rs`：core 逻辑 + `ProgressSink` 抽象 + tauri 薄壳 + webserver 逐字复用）：

- 新建 `core/src/commands_lan.rs`：搬 tauri 命令层逻辑（43 个 `lan_*`），把 `LAN_SERVICE` 单例挪进 core，`get_lan_service()` 返回 `Arc<Mutex<Option<LanService>>>`；不含对话框。
- core `lan_service.rs` 修 `set_emitter`（唯一硬伤）。
- `tauri/src/commands/lan.rs` 收敛为薄壳：调 `supertool_core::commands_lan::*`；UI 对话框 3 命令保留 tauri 实现。
- `webserver` 注册新命令到 dispatch（可放手写 `dispatch.rs` 的 `match cmd`，避免重跑生成器覆盖）。

### B.4 事件桥 LanEmitter

`EventBus`（`webserver/src/events.rs`）已有 `emit_json(event, payload)` → `broadcast::Sender` → `ws.rs:handle_socket` 推 `{"event","payload"}` 给全部已鉴权 WS 客户端。这正是一个天然的 LanEmitter 实现：

- **新加** `Arc<dyn LanEmitter>` 实现（放 webserver，如 `LanEventBridge`）：`emit()` 内把 `payload` 序列化后调 `state.events.emit_json(event, &payload)``。
- 启动时构造 `LanService`，把 bridge 经修复后的 `set_emitter` 注入。
- **桌面端**：保留现有 `app_handle` 方案，或同样实现 `LanEmitter for AppEmitter`（`app.emit`）以复用 core LanService —— 后续可消除双份副本。
- 前端 `webListen` 已按事件名路由（`tauri-api.ts:71` 把 WS `{event,payload}` 分发给注册 handler），lan-* 事件**无需白名单**即可透传。

### B.5 前端零改动

- `src/views/lan/*.vue` 全部经 `tauriInvoke('lan_*')`/`listen`，而 `tauri-api.ts` 里 `tauriInvoke` 已按 `isTauri()` 分支：Web 走 `invokeWeb`（HTTP `/api/invoke`），`listen` 走 `webListen`（WS）。**Web 分支已存在且通用**。
- 仅 `ChatMessage.vue`、`LanUsers.vue` 用了 tauri 私有 API（`@tauri-apps/api/webviewWindow`、`convertFileSrc`）读本地图片/窗口引用，Web 下需换成字节流/公开 URL，**小改动**。核心 LAN 交互零改动。

### B.6 最小可行方案文件清单

| 文件 | 改动 | 工作量 |
|---|---|---|
| `core/src/lan_service.rs` | 修 `set_emitter` 为真正写回（+可选构造注入） | 小（~5 行） |
| `core/src/commands_lan.rs`（新） | 搬命令层 + 单例，复用逻辑 | 中 |
| `webserver/src/lan_bridge.rs`（新） | `LanEmitter` → `EventBus.emit_json` 桥 | 小（~30 行） |
| `webserver/src/state.rs` | 持 `OnceLock<LanService>` + 启动注入 bridge | 小 |
| `webserver/src/dispatch.rs` | 注册 `lan_*` 命令 | 小 |
| `core/src/lib.rs` | `pub mod commands_lan;` | 一行 |

**总量评估**：核心硬伤修复很小；主体工作是把命令层搬去 core（可脚本化，仿 database 下沉）＋写 Web emitter 桥。**可行。**

### B.7 风险清单

1. **硬伤（必须先修）**：core `set_emitter` 是 no-op（`lan_service.rs:418`）。不修则 Web 端发不出任何事件。归一要修复点。
2. **3 个命令不可搬**：`lan_open_file`/`lan_open_file_folder`/`lan_show_open_dialog_for_dirs` 依赖 tauri 原生对话框，Web 端无等价物，需前端降级/隐藏。
3. **广播无按用户隔离**：`ws.rs` 给所有已鉴权 WS 客户端广播，Web 多用户会各自收到同一 LAN 事件（同类 ws 现状）。因"机器即节点"，这符合语义，非缺陷。
4. **desktop/Web 事件遥测**：双份 `lan_service` 副本若不一致会漂移。修好 core emitter 后，长期应让 tauri 也复用 core 版，消除双轨。

---

**总结**：core 版功能完整、事件名与 tauri 版一一对应，唯一的硬障碍是 `set_emitter` 空实现（一处 ~5 行修复）。修复后按 B.6 的下沉 + EventBus 桥方案，Web 端可完整接入 LAN，前端核心交互零改动（仅 tauri 私有 API 两处小改）。