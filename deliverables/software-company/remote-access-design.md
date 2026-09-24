# SuperTool 远程访问设计（参照 dsh-remote-web-ui）

> 目标：手机/其他电脑**零配置**访问本机 SuperTool，不依赖 VPN。
> 参照实现：`@linxin666/dsh-remote-web-ui` v0.3.24（本机 `~/.dsh/profiles/web/node_modules/`）

## 一、参照实现的核心机制拆解

| 模块 | 文件 | 机制 | 可复用性 |
|---|---|---|---|
| **配对状态机** | `src/pairing.ts` | 单活跃令牌 + 设备会话表。`issue()` 替换旧令牌；令牌在有效期内**可重复配对**（移动端跨 cookie 上下文）；`stop()` 撤销全部 | 逻辑直接移植 |
| **配对路由** | `src/routes.ts` | `/pair-accept`（令牌换会话，**不依赖 cookie**）→ `/pair-app`（交付应用壳）→ 重载到 `/` | 同构移植 |
| **访问门控** | `src/gate.ts` + `remote-channel-rules.ts` | 未配对设备 → 拦截页（无数据）；已配对 → `/remote` 通道 | 需按 SuperTool 路由重写 |
| **隧道管理** | `src/tunnel.ts` | spawn `cloudflared tunnel --url <local> --no-autoupdate`；从 stderr 提取 `https://xxx.trycloudflare.com`；带退避重启 | **同构移植**（Rust 版 spawn） |
| **隧道决策** | `src/tunnel-plan.ts` | `off` / `quick`（免账号临时域名）/ `named`（固定域名） | 纯函数，直接移植 |
| **LAN 绑定** | `src/lan-bind.ts` + `lan-bind-plan.ts` | 写配置切换 `0.0.0.0` ↔ `127.0.0.1` | SuperTool 已有类似能力 |
| **移动适配** | `src/client/` | 竖屏触控层；CSS Modules **语义后缀**选择器（抗重构） | 前端独立模块 |
| **设备管理** | `remote-api.ts` | 设备列表、在线状态、逐设备撤销 | 复用 |

### 关键设计决策（dsh 的选择及理由）

1. **不引入第二套界面**：扫码后进的是**官方 Web GUI 本身**，插件只注入移动适配层 → 避免功能漂移
2. **令牌可重复配对**：手机拍照→应用内浏览器→系统浏览器会跨 cookie 上下文，只用一次会失败
3. **内置 cloudflared 二进制**（38MB）：免用户安装、免账号、免域名
4. **控制面仅限本机**：`/api/pair/*`、`/api/update/*` 只在回环可调（公网打不到）

---

## 二、SuperTool 现状评估

### 已有基础（可复用）

| 能力 | 位置 | 说明 |
|---|---|---|
| Web 服务 | `webserver/`（Axum） | 已支持 `0.0.0.0` 绑定（`config.rs:15` 默认值） |
| 启动入口 | `cli/src/main.rs:237 cmd_serve` + `tauri/src/embedded_web.rs` | CLI 与桌面端都能起 Web 服务 |
| 认证 | `webserver/src/auth.rs`（JWT + scrypt） | 已有用户体系，配对可作为**前置门控**叠加 |
| 设备 | `webserver/src/security.rs` + `ratelimit.rs` | 已有安全与限流基础 |
| 局域网 | `core/src/lan.rs`（2534 行） | 设备发现/互传（与远程访问正交，可复用其 peer 概念） |
| 前端 | `src/`（Vue3 + tailwind + daisyUI） | 已有 `md:` 移动断点适配 |

### 缺口

| 缺口 | 影响 |
|---|---|
| 无配对/设备会话机制 | 公网暴露后只有 JWT 一道防线 |
| 无隧道能力 | 出门即无法访问 |
| 无二维码入口 | 手机需手输 URL |
| 移动适配仅基础 | 手机上操作体验一般 |

---

## 三、目标架构

```
┌──────────────── 手机/其他电脑 ────────────────┐
│  扫二维码 → /pair/accept?t=<token>            │
│         ↓ 换设备会话（HttpOnly Cookie）        │
│  重载到 / → SuperTool Web UI（移动适配层生效） │
└───────────────────┬───────────────────────────┘
                    │ https://xxx.trycloudflare.com
┌───────────────────▼───────────────────────────┐
│           cloudflared（子进程）                │
└───────────────────┬───────────────────────────┘
                    │ http://127.0.0.1:14200
┌───────────────────▼───────────────────────────┐
│         SuperTool webserver（Axum）           │
│  ┌─────────────────────────────────────────┐  │
│  │ 门控层（新增）                           │  │
│  │  未配对 → 拦截页                         │  │
│  │  已配对 → 放行到现有路由                 │  │
│  │  回环   → 直接放行（本机免配对）          │  │
│  └─────────────────────────────────────────┘  │
│  ┌─────────────────────────────────────────┐  │
│  │ 配对 API（仅回环可调）                    │  │
│  │  /api/remote/status|pair|devices|stop    │  │
│  └─────────────────────────────────────────┘  │
│  现有路由（/api/invoke、/ws、静态资源）        │
└───────────────────────────────────────────────┘
```

---

## 四、模块设计

### 4.1 新增 `webserver/src/remote/` 模块

| 文件 | 职责 | 对照 dsh |
|---|---|---|
| `pairing.rs` | 令牌 + 设备会话状态机（纯逻辑，注入 clock/random 便于测试） | `pairing.ts` |
| `tunnel.rs` | cloudflared 子进程管理（spawn / URL 提取 / 健康检查 / 退避重启） | `tunnel.ts` |
| `tunnel_plan.rs` | 隧道模式决策（纯函数） | `tunnel-plan.ts` |
| `gate.rs` | 门控中间件：回环放行、已配对放行、其余拦截 | `gate.ts` |
| `routes.rs` | 配对路由族 `/pair/*` + 管理 API `/api/remote/*` | `routes.ts` |
| `devices.rs` | 设备注册表持久化（`~/.supertool/remote-devices.json`） | `remote-api.ts` |

### 4.2 关键数据结构

```rust
/// 配对令牌（单活跃）
pub struct TokenRecord {
    pub id: String,           // 非密标识（可展示）
    secret: String,           // 令牌密文（不展示）
    pub issued_at: i64,
    pub expires_at: i64,      // 默认 10 分钟
    pub consumed: bool,       // 首次配对后置位，但窗口内可重复配对
}

/// 设备会话
pub struct DeviceSession {
    pub id: String,
    pub name: String,          // 由 User-Agent 推断
    pub ua: String,            // 原始 UA（不外泄）
    pub created_at: i64,
    pub last_seen_at: i64,
    pub revoked: bool,
}

/// 隧道状态
pub enum TunnelState { Off, Starting, Running { url: String }, Failed { reason: String } }
```

### 4.3 门控规则

| 请求来源 | 行为 |
|---|---|
| 回环（`127.0.0.1`/`::1`） | **直接放行**（本机免配对，不破坏现有桌面/CLI 体验） |
| `/pair/*` | 放行（配对链路本身） |
| `/api/remote/*` | **仅回环**（管理面，公网 403） |
| 静态资源 + 应用壳 | 放行（壳本身不含数据） |
| 其余 `/api/*`、`/ws` | 需**有效设备会话 Cookie**，否则 401 / 拦截页 |

> 与现有 JWT 的关系：**配对是外层门控，JWT 是内层认证**。两者叠加，配对只是"准入"，进入后仍需 JWT 登录（沿用现有账号体系）。

### 4.4 隧道管理

```
spawn cloudflared tunnel --url http://127.0.0.1:14200 --no-autoupdate
  → 解析 stderr 中 https://<random>.trycloudflare.com
  → 写入 TunnelState::Running { url }
  → 健康检查（HTTP 探测该 URL）
  → 进程退出 → 退避重启（1s→2s→4s→…→60s 上限）
destroy → kill 子进程 + 清理状态
```

- **二进制来源**：首版**复用本机已有的 cloudflared**（`~/.dsh/profiles/web/node_modules/@linxin666/dsh-remote-web-ui/cloudflared-bin`）或系统 PATH；后续可加自动下载
- **URL 变化**：快速隧道重启即换域名 → 需重新扫码（与 dsh 行为一致）；这是"快速"模式的固有代价

### 4.5 前端改动

| 文件 | 改动 |
|---|---|
| `src/views/settings/`（或新建 `RemoteAccessCard.vue`） | 远程访问设置卡片：开关、二维码、设备列表、隧道状态 |
| `src/views/RemotePair.vue`（新增） | 拦截页（未配对时展示配对指引） |
| `src/utils/mobile-adapt.ts`（新增） | 竖屏触控适配层（安全区、触控目标、字号） |

---

## 五、实施顺序（任务列表）

| # | 任务 | 产出 | 依赖 |
|---|---|---|---|
| S1 | 配对状态机 | `remote/pairing.rs` + 单测 | — |
| S2 | 设备注册表持久化 | `remote/devices.rs` | S1 |
| S3 | 门控中间件 | `remote/gate.rs` + 接线到 `lib.rs` | S1,S2 |
| S4 | 配对路由 + 管理 API | `remote/routes.rs` | S1-S3 |
| S5 | 隧道管理 | `remote/tunnel.rs` + `tunnel_plan.rs` | — |
| S6 | CLI/桌面端起停接线 | `cli/src/main.rs`、`tauri/src/embedded_web.rs` | S4,S5 |
| S7 | 前端设置卡片 + 二维码 | `RemoteAccessCard.vue` | S4,S5 |
| S8 | 拦截页 | `RemotePair.vue` | S3 |
| S9 | 移动适配层 | `mobile-adapt.ts` | S7 |
| S10 | 端到端验证 | 真机：手机扫码访问 | 全部 |

**依赖图**：S1→S2→S3→S4→S6；S5→S6；S4/S5→S7→S9；S3→S8；全部→S10

---

## 六、安全考量

| 风险 | 缓解 |
|---|---|
| 公网暴露 `0.0.0.0` 后 `/api` 裸奔 | 门控层拦截未配对请求；管理 API 仅回环 |
| 令牌泄露 | 单活跃 + 短有效期（10 分钟）+ 扫码后即换会话；`stop()` 全撤销 |
| 会话 Cookie 被盗 | `HttpOnly` + `Secure`（https 源）+ `SameSite=Lax` |
| 隧道子进程残留 | RAII 守护 + 进程组 kill；应用退出时清理 |
| 配对即完全控制 | **明确告知用户**（面板标注"配对设备拥有完全控制权"） |

---

## 七、已确认决策（2026-09-23 老板拍板）

| 决策项 | 结论 | 落地方式 |
|---|---|---|
| **cloudflared 二进制** | **复用本机已有的** | 优先 `~/.dsh/profiles/web/node_modules/@linxin666/dsh-remote-web-ui/cloudflared-bin`；其次系统 PATH；再其次 `~/.supertool/bin/cloudflared`。**不随包分发** |
| **配对后登录** | **双层：配对 + 登录** | 配对只做"准入"，进入后仍需 JWT 登录（沿用现有账号体系） |
| **VPS 中继** | **不做** | 只做 Cloudflare 隧道；VPS 方案放弃 |

### 二进制查找顺序（实现要点）
```
1. 环境变量 SUPERTOOL_CLOUDFLARED（显式指定，便于测试）
2. ~/.supertool/bin/cloudflared
3. 系统 PATH 中的 cloudflared
4. 已知的 dsh 插件路径（本机便利，非长期方案）
→ 全部未命中：面板提示「未找到 cloudflared」，给出安装指引，不阻塞其他功能
```

### 双层认证的交互流
```
扫码 → /pair/accept（换设备会话 Cookie）→ 重载到 /
  → 未登录：现有登录页（JWT）
  → 已登录：应用界面（移动适配层生效）
```
两层独立：配对 Cookie 管"能不能访问"，JWT 管"是谁"。`stop()` 撤销配对立即切断访问。

---

## 附：与 WG 方案的关系

远程访问（本设计）**不依赖 WG**，是独立能力。之前 WG 的问题（TUN 读路径、NAT 等）与本方案正交，可暂缓。
本方案落地后，用户出门即可用手机访问 SuperTool，**无需任何 VPN**。
