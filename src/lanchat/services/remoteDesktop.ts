/**
 * 局域网远程控制（RustDesk 引擎）的前端服务层。
 *
 * 只在桌面端（Tauri）可用：帧走 `Channel`，这是 Tauri 原生 IPC 能力，Web 模式下不存在。
 * 调用方应先用 `isTauri()` 守卫，非桌面环境直接隐藏入口。
 *
 * # 帧格式（来自 Rust 侧 `rustdesk_bridge.rs`，改动须两侧同步）
 *
 * 每个 Channel 消息是一个 ArrayBuffer：
 *
 * ```text
 * [display: u32 LE][width: u32 LE][height: u32 LE][bgra: width*height*4]
 * ```
 *
 * **字节序是 BGRA，不是 RGBA。** 引擎在 macOS 非 flutter 分支产出
 * `ImageFormat::ARGB`，libyuv 的 `ARGB` 指内存里 B,G,R,A 顺序
 * （`third_party/rustdesk/libs/scrap/src/common/convert.rs:73-74`）。
 * 直接 `putImageData` 会红蓝互换，必须先转。
 *
 * 行是紧凑的（没有 padding），所以 `width * height * 4` 就是 payload 的精确长度。
 */

import { Channel, invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'

/** 帧头长度：display + width + height，各 u32 LE。 */
const FRAME_HEADER_LEN = 12

/** 引擎侧固定的局域网直连端口，仅用于界面展示与排错。 */
export const RD_DEFAULT_PORT = 29116

export interface RdServerInfo {
  appName: string
  directPort: number
  directServer: boolean
  ipcOk: boolean
  ipcError: string | null
  ipcPath: string
  /** 引擎当前是否真的在监听 directPort。false 说明被控端没起来。 */
  listening: boolean
  pid: number
  /**
   * 引擎当前接受的一次性密码。
   *
   * RustDesk 只把它放在进程内存里，不落盘、随用随换。嵌入宿主没有 RustDesk 窗口，
   * 没有这个字段用户就无处可查——对面弹出的「Password Required」将永远无法回答。
   */
  temporaryPassword: string
  /** 是否设置过永久密码。 */
  permanentPasswordSet: boolean
  /** `use-temporary-password` / `use-permanent-password` / `use-both-passwords` 等。 */
  verificationMethod: string
  /** `both` / `password` / `click`：对端要用密码、要点击确认，还是都行。 */
  approveMode: string
  /**
   * 系统是否已把「屏幕录制」授权记到这个 App 上。
   *
   * 与 `screenCaptureOk` 是两件事，别合并判断：macOS 15 起
   * `CGDisplayStreamCreateWithDispatchQueue` 在无授权时**静默返回 NULL**，
   * 不弹窗也不报错。系统设置里那个开关可能显示开着（adhoc 签名每次打包
   * CDHash 都变，旧记录对不上），但这里仍是 false。
   */
  screenCaptureAuthorized: boolean
  /** 这个平台是否存在「屏幕录制权限」这个概念（macOS 有，其它平台没有）。 */
  screenCaptureSupported: boolean
}

export interface RdDisplay {
  id: number
  x: number
  y: number
  width: number
  height: number
}

export interface RdFrame {
  display: number
  width: number
  height: number
  /** BGRA，长度 = width * height * 4。 */
  bgra: Uint8Array
}

export type RdSessionState =
  | { kind: 'idle' }
  | { kind: 'connecting'; peerId: string }
  | { kind: 'awaiting-credential'; peerId: string; sessionId: string }
  | { kind: 'connected'; peerId: string; sessionId: string; displays: RdDisplay[] }
  | { kind: 'closed'; peerId: string; reason?: string }
  | { kind: 'failed'; peerId: string; error: string }

export interface RdSessionHandlers {
  onFrame: (frame: RdFrame) => void
  onState: (state: RdSessionState) => void
  onMessage: (level: string, text: string) => void
  onDisplays: (displays: RdDisplay[]) => void
}

/**
 * 解一个帧包。返回 `null` 表示长度不合法（引擎侧已在发送前校验，这里再防一次）。
 *
 * 注意 payload 来自 IPC，是 `ArrayBuffer`；`byteOffset` 必须带上，否则视图会错位。
 */
export function decodeFrame(buffer: ArrayBuffer): RdFrame | null {
  if (buffer.byteLength < FRAME_HEADER_LEN) return null
  const view = new DataView(buffer)
  const display = view.getUint32(0, true)
  const width = view.getUint32(4, true)
  const height = view.getUint32(8, true)
  const expected = width * height * 4
  if (width === 0 || height === 0) return null
  if (buffer.byteLength - FRAME_HEADER_LEN < expected) return null
  return {
    display,
    width,
    height,
    bgra: new Uint8Array(buffer, FRAME_HEADER_LEN, expected),
  }
}

/**
 * BGRA → RGBA，原地转换。
 *
 * 只在整块数据上做一次，不要逐像素建新数组（1080p 有 200 万像素，逐像素分配会卡）。
 */
export function bgraToRgba(bgra: Uint8Array): Uint8ClampedArray {
  const out = new Uint8ClampedArray(bgra.length)
  for (let i = 0; i < bgra.length; i += 4) {
    out[i] = bgra[i + 2]     // R ← B
    out[i + 1] = bgra[i + 1] // G
    out[i + 2] = bgra[i]     // B ← R
    out[i + 3] = bgra[i + 3] // A
  }
  return out
}

interface ActiveSession {
  sessionId: string
  peerId: string
  channel: Channel<ArrayBuffer>
  unlisteners: UnlistenFn[]
}

/**
 * 一个远控会话的生命周期封装。
 *
 * 用法：
 * ```ts
 * const session = new RdSession({ onFrame, onState, onMessage, onDisplays })
 * await session.start(peer.address)       // peer.address 是裸 IP，主进程会补端口
 * session.sendMouseMove(x, y)             // 坐标是本端画面内的坐标
 * await session.close()
 * ```
 */
export class RdSession {
  private active: ActiveSession | null = null
  private handlers: RdSessionHandlers
  private closedByUs = false

  constructor(handlers: RdSessionHandlers) {
    this.handlers = handlers
  }

  get sessionId(): string | null {
    return this.active?.sessionId ?? null
  }

  get isActive(): boolean {
    return this.active !== null
  }

  /**
   * 发起远控。
   *
   * `peerId` 传局域网设备的裸 IP（如 `192.168.1.5`）；主进程的 `qualify_peer_id`
   * 会补上 `:29116`。已经带端口的不会被改写。
   */
  async start(peerId: string, password?: string, forceRelay?: boolean): Promise<string> {
    if (this.active) throw new Error('已有进行中的远控会话，先关闭再开新的')
    this.closedByUs = false
    this.handlers.onState({ kind: 'connecting', peerId })

    const channel = new Channel<ArrayBuffer>()
    channel.onmessage = (buffer) => {
      const frame = decodeFrame(buffer)
      if (frame) this.handlers.onFrame(frame)
    }

    const unlisteners: UnlistenFn[] = []
    const sessionId = await invoke<string>('rd_start_session', {
      peerId,
      password: password ?? null,
      isSharedPassword: false,
      forceRelay: forceRelay ?? false,
      connType: 0,
      onFrame: channel,
    })

    // 事件按 sessionId 过滤：引擎可能同时跑多个会话，别把别人的事件收进来。
    const matches = (payload: unknown): payload is { sessionId: string } =>
      !!payload && typeof payload === 'object' && (payload as { sessionId?: string }).sessionId === sessionId

    unlisteners.push(
      await listen<{ sessionId: string; connType: number }>('rd:connected', (e) => {
        if (!matches(e.payload)) return
        this.handlers.onState({
          kind: 'connected',
          peerId,
          sessionId,
          displays: [],
        })
      }),
    )

    unlisteners.push(
      await listen<{ sessionId: string }>('rd:closed', (e) => {
        if (!matches(e.payload)) return
        this.cleanup()
        if (!this.closedByUs) {
          this.handlers.onState({ kind: 'closed', peerId })
        }
      }),
    )

    unlisteners.push(
      await listen<{ sessionId: string; level: string; text: string }>('rd:message', (e) => {
        if (!matches(e.payload)) return
        this.handlers.onMessage(e.payload.level, e.payload.text)
      }),
    )

    unlisteners.push(
      await listen<{ sessionId: string; displays: RdDisplay[] }>('rd:displays', (e) => {
        if (!matches(e.payload)) return
        this.handlers.onDisplays(e.payload.displays)
      }),
    )

    this.active = { sessionId, peerId, channel, unlisteners }
    return sessionId
  }

  /** 对端要求输密码时调用。 */
  async login(password: string, remember = false): Promise<void> {
    if (!this.active) throw new Error('没有进行中的会话')
    await invoke('rd_login', {
      sessionId: this.active.sessionId,
      password,
      remember,
    })
  }

  /** 对端要求两步验证时调用。 */
  async send2fa(code: string, trustThisDevice = false): Promise<void> {
    if (!this.active) throw new Error('没有进行中的会话')
    await invoke('rd_send_2fa', {
      sessionId: this.active.sessionId,
      code,
      trustThisDevice,
    })
  }

  /** 鼠标移动。(x, y) 是**对端真实屏幕坐标**，调用方负责按缩放比换算。 */
  async sendMouseMove(x: number, y: number): Promise<void> {
    if (!this.active) return
    await invoke('rd_send_mouse', {
      sessionId: this.active.sessionId,
      action: 'move',
      x, y,
    })
  }

  async sendMouseButton(button: 'left' | 'right' | 'wheel', down: boolean, x: number, y: number): Promise<void> {
    if (!this.active) return
    await invoke('rd_send_mouse', {
      sessionId: this.active.sessionId,
      action: down ? 'down' : 'up',
      button,
      x, y,
    })
  }

  async sendWheel(deltaX: number, deltaY: number): Promise<void> {
    if (!this.active) return
    await invoke('rd_send_mouse', {
      sessionId: this.active.sessionId,
      action: 'wheel',
      x: deltaX,
      y: deltaY,
    })
  }

  /**
   * 键盘事件。
   *
   * `name` 必须是**引擎键名表里的名字**（`client.rs` 的 `KEY_MAP`，110 项），
   * 即 `VK_A` / `VK_1` / `VK_RETURN` / `VK_UP` / `VK_F5` 这种 Windows 风格写法。
   *
   * 不要传浏览器 `KeyboardEvent.code`（`KeyA` / `Enter` / `ArrowUp`）：
   * 引擎查不到就 `if let Some(key)` 静默跳过，不报错、不提示，
   * 表现是键盘完全没反应（2026-12-10 踩过）。转换用 `mapKeyboardEvent`。
   *
   * 修饰键通过 `mods` 作为标志位随每次按键带上，不要单独发 Shift/Control 键名。
   */
  async sendKey(
    name: string,
    down: boolean,
    press: boolean,
    mods: { alt?: boolean; ctrl?: boolean; shift?: boolean; command?: boolean } = {},
  ): Promise<void> {
    if (!this.active) return
    await invoke('rd_send_key', {
      sessionId: this.active.sessionId,
      name,
      down,
      press,
      alt: mods.alt ?? false,
      ctrl: mods.ctrl ?? false,
      shift: mods.shift ?? false,
      command: mods.command ?? false,
    })
  }

  /** 直接输入一段文本（走输入法/粘贴路径，比逐键模拟快且不会丢字符）。 */
  async sendText(value: string): Promise<void> {
    if (!this.active) return
    await invoke('rd_send_text', { sessionId: this.active.sessionId, value })
  }

  async switchDisplay(display: number): Promise<void> {
    if (!this.active) return
    await invoke('rd_switch_display', { sessionId: this.active.sessionId, display })
  }

  /** 主动断开。引擎那边可能也会回 `rd:closed`，用 `closedByUs` 区分，不重复报状态。 */
  async close(): Promise<void> {
    const active = this.active
    if (!active) return
    this.closedByUs = true
    this.cleanup()
    try {
      await invoke('rd_close_session', { sessionId: active.sessionId })
    } catch (e) {
      // 会话可能已经因为对端断开而消失了，关闭失败不算错误。
      console.warn('[rd] close_session 失败（可能已自然结束）', e)
    }
  }

  private cleanup(): void {
    const active = this.active
    if (!active) return
    for (const un of active.unlisteners) {
      try { un() } catch { /* 已卸载 */ }
    }
    active.channel.onmessage = () => {}
    this.active = null
  }
}

/** 查询引擎状态（端口是否在听、IPC 是否正常）。用于界面提示「被控端未启动」。 */
export async function getServerInfo(): Promise<RdServerInfo> {
  return invoke<RdServerInfo>('rd_get_server_info')
}

// ---------------------------------------------------------------------------------------------
// 画质
// ---------------------------------------------------------------------------------------------

/**
 * 画质档位。
 *
 * `best` 对应引擎 `ImageQuality::Best`（码率系数 1.5），`balanced` 是引擎默认（0.67），
 * `low` 是 0.5，`custom:<n>` 是引擎的自定义档（n ∈ 0..4095，值越高越清晰）。
 *
 * 为什么默认要能改：`balanced` 在 1920×1080 下喂不满编码器，画面是块的。用户看到
 * 「糊」时几乎都以为是分辨率被压了，其实是这一档。
 */
export type RdImageQualityTier = 'best' | 'balanced' | 'low' | `custom:${number}`

/** 切换画质，立即生效。返回引擎实际接受的档位（不要假设它一定等于入参）。 */
export async function setImageQuality(sessionId: string, tier: RdImageQualityTier): Promise<RdImageQualityTier> {
  return invoke<RdImageQualityTier>('rd_set_image_quality', { sessionId, tier })
}

/** 读当前画质档位。 */
export async function getImageQuality(sessionId: string): Promise<RdImageQualityTier> {
  return invoke<RdImageQualityTier>('rd_get_image_quality', { sessionId })
}

// ---------------------------------------------------------------------------------------------
// 被控端策略（永久密码 / 允许方式 / 点击确认）
// ---------------------------------------------------------------------------------------------

/** 被控端的凭据与授权策略，以及是否有连接在等确认。 */
export interface RdHostPolicy {
  /** 是否已设置可用的永久密码。 */
  permanentPasswordSet: boolean
  /** `use-temporary-password` / `use-permanent-password` / `use-both-passwords`。 */
  verificationMethod: string
  /** `password` / `click` / `both`。 */
  approveMode: string
  /** 一次性密码当前是否会被接受（「仅永久密码」时为 false）。 */
  temporaryEnabled: boolean
  /**
   * 内建连接管理器是否就绪。
   *
   * **选「仅点击确认」前必须为 true**：点击确认要靠宿主自己监听引擎的 `_cm` 通道，
   * 没有它，对端会一直停在「等待接受」直到登录超时（180 秒）。
   */
  clickAcceptReady: boolean
  /** 正在等用户点确认的连接 id。 */
  pendingIncoming: number[]
}

export async function getHostPolicy(): Promise<RdHostPolicy> {
  return invoke<RdHostPolicy>('rd_get_host_policy')
}

/** 设置永久密码；传空字符串即清除。返回引擎是否接受。 */
export async function setPermanentPassword(password: string): Promise<boolean> {
  return invoke<boolean>('rd_set_permanent_password', { password })
}

export type RdVerificationMethod = 'use-temporary-password' | 'use-permanent-password' | 'use-both-passwords'

/** 设置「对端能用什么凭据」。返回生效值。 */
export async function setVerificationMethod(method: RdVerificationMethod): Promise<string> {
  return invoke<string>('rd_set_verification_method', { method })
}

export type RdApproveMode = 'password' | 'click' | 'both'

/** 设置「入站连接怎么被接受」。返回生效值。 */
export async function setApproveMode(mode: RdApproveMode): Promise<string> {
  return invoke<string>('rd_set_approve_mode', { mode })
}

/** 回答一个等待确认的入站连接。返回 false 表示该 id 已失效。 */
export async function answerIncoming(connId: number, accept: boolean): Promise<boolean> {
  return invoke<boolean>('rd_answer_incoming', { connId, accept })
}

/** 一个等待用户确认的入站连接。 */
export interface RdIncomingRequest {
  connId: number
  peerId: string
  name: string
  isFileTransfer: boolean
  authorized: boolean
}

/**
 * 订阅入站确认请求。
 *
 * 两个来源必须都接：
 * - `rd:incoming` 事件（实时）；
 * - `getHostPolicy().pendingIncoming`（补偿）。
 *
 * 只接事件会漏：窗口还没创建时 `emit` 会被 Tauri 丢弃，而「第一次有人连进来」恰好
 * 常常发生在这种时刻。
 */
export async function listenIncomingRequests(
  onRequest: (req: RdIncomingRequest) => void,
  onResolved: (connId: number) => void,
): Promise<() => void> {
  const { listen } = await import('@tauri-apps/api/event')
  const unReq = await listen<RdIncomingRequest>('rd:incoming', (e) => onRequest(e.payload))
  const unRes = await listen<{ connId: number }>('rd:incoming-resolved', (e) => onResolved(e.payload.connId))
  return () => {
    unReq()
    unRes()
  }
}

/** 手动启动被控端（宿主配置成按需启动时用）。 */
export async function startServer(): Promise<void> {
  await invoke('rd_start_server')
}

/**
 * 主动向系统申请「屏幕录制」授权。
 *
 * 只在用户明确点按钮时调用：macOS 只会弹一次系统授权框，滥用会让它再也不弹。
 * 返回申请之后的状态——注意**不等于**已生效，用户通常还要去系统设置里确认，
 * 并且重启 App 才真正接管。
 */
/**
 * 触发一次系统授权弹窗。
 *
 * **不返回权限结果，这是有意的**：引擎底层 `is_can_screen_recording(true)` 返回的是
 * *请求之前*的值（`src/platform/macos.mm` 里 `return res` 在 `CGRequestScreenCaptureAccess()`
 * 之前取值），所以首次调用必然 false。拿它当结果会让界面永远显示「申请失败」。
 * 调用方只能引导用户去系统设置确认，之后靠 `probeScreenCapturePermission()` 复核。
 */
export async function requestScreenPermission(): Promise<void> {
  await invoke('rd_request_screen_permission')
}

/** 打开系统设置里的「屏幕与系统音频录制」面板，让用户自己开那一行。 */
export async function openScreenPermissionSettings(): Promise<void> {
  await invoke('rd_open_screen_permission_settings')
}

export interface ScreenCaptureProbe {
  /** 探测那一刻的 TCC 记账答案。可能比页面加载时更新（用户可能刚点过开关）。 */
  authorized: boolean
  ok: boolean
  detail: string
}

/**
 * 真跑一次抓屏探测：建一次抓屏器、拿到帧才算成功。
 *
 * 与 `RdServerInfo.screenCaptureAuthorized` 的区别是本函数**会真的去抓**。
 * 授权为 true 但这里为 false 是真实状态（授权后未重启 App）。
 */
export async function probeScreenCapturePermission(): Promise<ScreenCaptureProbe> {
  return invoke<ScreenCaptureProbe>('rd_probe_screen_capture')
}

/**
 * 把浏览器 `KeyboardEvent` 映射成 RustDesk 的键名。
 *
 * 分两种情况，判据是**有没有按下 Ctrl / Cmd / Alt**：
 *
 * - **无修饰键**：只发控制键（Enter / Tab / 方向键 / 功能键…）。可打印字符一律返回
 *   `null`，交给 textarea 的 input 事件走 `sendText` —— 那条路对中文输入法、大小写、
 *   键盘布局都对，而逐键模拟会因为这些细节算错字符。
 *
 * - **有修饰键**：字母、数字、标点也必须发下去，而且必须是**键名**而不是文本。
 *   因为 Cmd+C / Cmd+V / Ctrl+Z 这类组合键对端认的是物理键 + 修饰位，
 *   发文本「c」过去只会打出一个字母，不会触发复制。
 *   这正是「复制粘贴完全没反应」的原因之一：原先这类键一律返回 null，
 *   本机浏览器吃掉组合键（甚至可能触发自己的快捷键），对端什么也收不到。
 */
export function mapKeyboardEvent(e: KeyboardEvent): string | null {
  // 返回的是**引擎认识的键名**，不是浏览器 code。
  //
  // 踩坑（2026-12-10）：这里原先直接返回浏览器的 `e.code`（KeyA / Enter / ArrowUp），
  // 而引擎的键名表（client.rs 的 KEY_MAP，110 项）只有 VK_ 开头的 Windows 风格名字，
  // 如 VK_A / VK_RETURN / VK_UP。查不到就 `if let Some(key)` 直接跳过——
  // 不报错、不提示，键盘于是「完全没反应」，而鼠标左右键正常（走的是另一条通道）。
  //
  // 修饰键本身（ShiftLeft / ControlRight / MetaLeft…）不单独发送：
  // 每次按键都把 alt/ctrl/shift/command 作为标志位带给引擎，单独发一份修饰键
  // 会和对端状态互相打结。
  const controlKeys: Record<string, string> = {
    Enter: 'VK_RETURN',
    NumpadEnter: 'VK_RETURN',
    Escape: 'VK_ESCAPE',
    Tab: 'VK_TAB',
    Backspace: 'VK_BACK',
    Delete: 'VK_DELETE',
    Home: 'VK_HOME',
    End: 'VK_END',
    PageUp: 'VK_PRIOR',
    PageDown: 'VK_NEXT',
    ArrowUp: 'VK_UP',
    ArrowDown: 'VK_DOWN',
    ArrowLeft: 'VK_LEFT',
    ArrowRight: 'VK_RIGHT',
    Insert: 'VK_INSERT',
    F1: 'VK_F1', F2: 'VK_F2', F3: 'VK_F3', F4: 'VK_F4',
    F5: 'VK_F5', F6: 'VK_F6', F7: 'VK_F7', F8: 'VK_F8',
    F9: 'VK_F9', F10: 'VK_F10', F11: 'VK_F11', F12: 'VK_F12',
  }
  const control = controlKeys[e.code]
  if (control) return control

  // 以下只处理「按住了修饰键」的组合键。没有修饰键时返回 null，字符交给 sendText。
  const hasModifier = e.ctrlKey || e.metaKey || e.altKey
  if (!hasModifier) return null

  // 字母与数字：KeyA → VK_A，Digit5 → VK_5（KEY_MAP 里两种写法都存在）。
  if (/^Key[A-Z]$/.test(e.code)) {
    // V 是唯一例外：粘贴由本地 paste 事件走 sendText 送达（见 onPaste），
    // 这里再发一个 VK_V 会让对端粘两次——一次它自己的剪贴板、一次我们推过去的文本。
    // 其余组合键（C / X / A / Z…）必须发给对端，因为「复制哪个选区」只有对端知道，
    // 本机没法代它做。
    if (e.code === 'KeyV') return null
    return `VK_${e.code.slice(3)}`
  }
  if (/^Digit[0-9]$/.test(e.code)) return `VK_${e.code.slice(5)}`

  // 标点：KEY_MAP 用的名字和浏览器 code 完全对不上，逐项列出。
  // 注意 KEY_MAP 里没有 VK_PERIOD / VK_EQUAL / VK_BACKQUOTE，
  // 这三者由服务端按字符处理，所以这里返回 null 不算是漏发。
  const punctuation: Record<string, string> = {
    Minus: 'VK_MINUS',
    Equal: 'VK_PLUS',
    Comma: 'VK_COMMA',
    Slash: 'VK_SLASH',
    Semicolon: 'VK_SEMICOLON',
    Quote: 'VK_QUOTE',
    BracketLeft: 'VK_LBRACKET',
    BracketRight: 'VK_RBRACKET',
    Backslash: 'VK_BACKSLASH',
    Space: 'VK_SPACE',
  }
  return punctuation[e.code] ?? null
}

/**
 * 把浏览器的滚轮增量换算成引擎要的「滚动步数 + 协议方向」。
 *
 * 两件事都不做就会坏，而且都是静默的：
 *
 * 1. **量级**：引擎收的是「步数」不是像素（服务端 `for _ in 0..length` 逐次投递，
 *    见 enigo 的 `mouse_scroll_impl`）。浏览器 `deltaY` 是像素量级（一格常见 100 上下），
 *    触控板还会给小数。小数在 Tauri 反序列化成 i32 时直接失败 → 整条事件被丢掉。
 *
 * 2. **方向**：服务端对滚轮又取了一次反（`input_service.rs` 的 `y = -evt.y`），
 *    而官方 Flutter 端在发送前就把方向翻好了（`input_model.dart`：`dy > 0 → dy = -accel`）。
 *    我们照着浏览器的符号直接发，等于漏翻一次，结果上下颠倒。
 *
 * 返回值的符号遵循**引擎协议**：`y = -1` 表示远端向下滚。3 步封顶与官方 Flutter 端一致。
 */
export function wheelSteps(
  deltaX: number,
  deltaY: number,
  deltaMode: number,
): { x: number; y: number } {
  // deltaMode: 0 = 像素, 1 = 行, 2 = 页。行/页本来就接近「步」，不需要再除。
  const unit = deltaMode === 0 ? 100 : 1
  const step = (v: number) => {
    if (!Number.isFinite(v) || v === 0) return 0
    const n = Math.round(v / unit)
    const mag = n === 0 ? 1 : Math.min(3, Math.abs(n))
    // 浏览器正方向（向下/向右）对应协议负方向。
    return v > 0 ? -mag : mag
  }

  // 只保留主导轴，另一轴清零。
  //
  // 触控板斜着滑时 deltaX 和 deltaY 同时非零，两轴都发会让对端在水平和垂直方向
  // 同时滚动，观感是「画面乱窜」。官方 Flutter 端也是这么做的
  // （input_model.dart：`if (rawDx.abs() > rawDy.abs()) dy = 0; else dx = 0;`）。
  if (Math.abs(deltaX) > Math.abs(deltaY)) return { x: step(deltaX), y: 0 }
  return { x: 0, y: step(deltaY) }
}