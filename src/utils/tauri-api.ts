/**
 * API 层 — 统一 IPC/HTTP 接口层
 * 覆盖 81+ 个命令，Tauri 模式走 invoke，Web 模式走 HTTP
 */

import { invoke } from '@tauri-apps/api/core'
import { listen as tauriListen, UnlistenFn } from '@tauri-apps/api/event'
import { open } from '@tauri-apps/plugin-dialog'
import type {
  Project, Server, ServerGroup, DbConnectionConfig, ProjectStats,
  Todo, Tag, Subtask, Note, NoteGroup, WeeklyReport, MfaSecret,
  AccountingRecord, AccountingCategory, Budget, LogPreset, NotificationSettings,
} from '../types'

// ============ 运行环境检测 ============

/** 是否运行在 Tauri 环境中 */
export function isTauri(): boolean {
  return typeof window !== 'undefined' && !!window.__TAURI_INTERNALS__
}

import {
  ENCRYPTED_HEADER,
  encryptRequest,
  decryptResponse,
  resetCryptoSession,
  type Envelope,
} from './msg-crypto'

/** Web 模式下的 JWT token（存在 localStorage） */
const TOKEN_KEY = 'supertool_token'

export function getToken(): string | null {
  return localStorage.getItem(TOKEN_KEY)
}

export function setToken(token: string | null) {
  if (token) {
    localStorage.setItem(TOKEN_KEY, token)
  } else {
    localStorage.removeItem(TOKEN_KEY)
  }
}

/** Web 模式下的 API base（默认同源） */
const API_BASE = import.meta.env.VITE_API_BASE || ''

// ============ 多用户 IM 通道（桌面端走本机内置 Web 服务，Web 端走同源 /api） ============
// 桌面端启动时顺带起了 127.0.0.1:14999 的本机 Web 服务（embedded_web.rs），
// 桌面端 IM 调用走该本机服务（HTTP + WS 定向推送）；Web 端走正常同源路径。
// 桌面端内置服务端口候选（embedded_web.rs：优先 14200 与独立部署地址一致，退 14999+）
const EMBEDDED_WEB_CANDIDATES = [
  'http://127.0.0.1:14200',
  'http://127.0.0.1:14999',
  'http://127.0.0.1:15000',
  'http://127.0.0.1:15001',
  'http://127.0.0.1:15002',
]
let imBaseResolved: string | null = null

async function resolveImBase(): Promise<string | null> {
  if (imBaseResolved) return imBaseResolved
  for (const base of EMBEDDED_WEB_CANDIDATES) {
    try {
      const ctrl = new AbortController()
      const timer = setTimeout(() => ctrl.abort(), 800)
      const r = await fetch(`${base}/api/health`, { signal: ctrl.signal })
      clearTimeout(timer)
      if (r.ok) { imBaseResolved = base; return base }
    } catch { /* 尝试下一个 */ }
  }
  return null
}
const IM_TOKEN_KEY = 'supertool_im_token'

function getImHttpBase(): string {
  // Tauri 桌面端 → 本机内置服务（已探测缓存）；Web 端 → 同源 API_BASE
  if (isTauri()) return imBaseResolved || EMBEDDED_WEB_CANDIDATES[0]
  return API_BASE || ''
}

function getImToken(): string | null {
  return localStorage.getItem(IM_TOKEN_KEY)
}
function setImToken(token: string | null) {
  if (token) localStorage.setItem(IM_TOKEN_KEY, token)
  else localStorage.removeItem(IM_TOKEN_KEY)
}

/** 解析 JWT token 并获取 exp 字段（秒级时间戳） */
function parseJwtExp(token: string): number | null {
  try {
    const parts = token.split('.')
    if (parts.length !== 3) return null
    const payload = JSON.parse(atob(parts[1].replace(/-/g, '+').replace(/_/g, '/')))
    return payload.exp ? Number(payload.exp) : null
  } catch {
    return null
  }
}

/** 检查 token 是否即将过期（剩余 <5 分钟则视为过期） */
function isTokenExpiringSoon(token: string): boolean {
  const exp = parseJwtExp(token)
  if (!exp) return true // 无法解析视为过期
  const now = Math.floor(Date.now() / 1000)
  return exp - now < 300 // 5 分钟缓冲
}

/** 桌面端：确保有本机 Web 服务的 JWT（**开箱即用**）。
 *  无 token 时直接登录内置身份（desktop / 后端启动时幂等创建），
 *  用户之后可在 IM 页「身份」入口重命名或登录其他已有账号。Web 端复用主 token。
 *
 *  注意：这里**没有注册**——HTTP 注册端点已删除，账号只在进程内部创建。
 *  **重要**：2026-10-21 修复 token 过期导致 WS 重连风暴。过期 token 会立即触发重新登录。 */
async function ensureImToken(): Promise<string | null> {
  // Web 端复用主 token（同源）
  if (!isTauri()) return getToken()
  // 桌面端：先探测本机服务端口
  const base = await resolveImBase()
  if (!base) {
    console.error('[IM] 桌面端未发现本机内置 Web 服务（候选端口均未响应）')
    return null
  }
  // 有 im token 但可能已过期 → 检查有效期
  const existing = getImToken()
  if (existing) {
    if (!isTokenExpiringSoon(existing)) {
      return existing // 未过期，直接使用
    }
    console.warn('[IM] IM token 已过期或即将过期，将重新登录')
    setImToken(null) // 清理过期 token
  }
  // 登录内置身份（desktop 账号由 webserver 启动时幂等创建，前端只做 login）
  try {
    const CRED = { username: 'desktop', password: 'desktop-embedded' }
    const loginRes = await fetch(`${base}/api/auth/login`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(CRED) }).then(r => r.json())
    if (loginRes?.success && loginRes.data?.token) {
      setImToken(loginRes.data.token)
      return loginRes.data.token
    }
    console.error('[IM] 内置身份自动登录失败', loginRes)
    return null
  } catch (e) {
    console.error('[IM] 桌面端无法连本机 Web 服务（内置服务未启动？）', e)
    return null
  }
}

/** IM 专用 invoke：桌面端走本机服务 HTTP，Web 端走同源 */
async function imInvoke<T>(command: string, args: Record<string, unknown> = {}): Promise<TauriResponse> {
  // ★ 桌面端必须先解析出真实端口再发请求。
  //   历史实现直接 `getImHttpBase()` → 恒等于硬编码的 14200：
  //   ① 14200 被别的程序/另一个 SuperTool 实例占用时，IM 会连到**错误的服务器**；
  //   ② 冷启动时内置 Web 还在异步 bind，请求直接失败（只 console.error）。
  //   表现为「同事机器 IM 对话框空白 / 时好时坏」（2026-11-26 审查 P0）。
  if (isTauri() && !imBaseResolved) {
    const resolved = await resolveImBase()
    if (!resolved) {
      // 内置服务可能还在启动：做一次短退避重试，仍失败则明确报错而不是静默
      await new Promise((r) => setTimeout(r, 600))
      const retried = await resolveImBase()
      if (!retried) {
        return {
          success: false,
          error: '无法连接本机内置服务（端口 14200/14999-15002 均不可用）。请确认 SuperTool 已正常启动，且没有其他程序占用该端口。',
        }
      }
    }
  }
  const base = getImHttpBase()
  const token = await ensureImToken()
  const headers: Record<string, string> = { 'Content-Type': 'application/json' }
  if (token) headers['Authorization'] = `Bearer ${token}`
  try {
    const res = await fetch(`${base}/api/invoke`, { method: 'POST', headers, body: JSON.stringify({ cmd: command, args }) })
    const data = await res.json()
    if (isStandardResponse(data)) return data as unknown as TauriResponse
    return { success: true, data: data as unknown as T }
  } catch (e) {
    return { success: false, error: e instanceof Error ? e.message : String(e) }
  }
}

/** IM 专用 tauriCall：imInvoke 后解 data，失败抛错（与 tauriCall 语义一致） */
async function imCall<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
  const res = await imInvoke<T>(command, args)
  if (!res.success) throw new Error(res.error || `IPC call failed: ${command}`)
  return res.data as T
}

// IM 专用 WS：桌面端连本机服务，Web 端连同源 /ws（独立于主 webWs，避免干扰）
const imWsHandlers = new Map<string, Set<(payload: any) => void>>()
let imWs: WebSocket | null = null
let imWsRetryTimer: ReturnType<typeof setTimeout> | null = null
function imWsUrl(): string {
  const httpBase = getImHttpBase()
  const base = httpBase || `${location.protocol}//${location.host}`
  return `${base.replace(/^http/, 'ws')}/ws?token=${encodeURIComponent(getImToken() || '')}`
}
async function imConnect() {
  if (imWs && (imWs.readyState === WebSocket.OPEN || imWs.readyState === WebSocket.CONNECTING)) return
  // 桌面端必须先把端口解析出来，否则 WS 会连到硬编码的 14200 并且永不纠正
  // （连接失败后 3s 重试仍用同一个错误地址 → 事件永远收不到）。
  if (isTauri() && !imBaseResolved) {
    if (!(await resolveImBase())) {
      if (imWsRetryTimer) clearTimeout(imWsRetryTimer)
      imWsRetryTimer = setTimeout(() => { void imConnect() }, 3000)
      return
    }
  }
  imWs = new WebSocket(imWsUrl())
  imWs.onmessage = (ev) => {
    try {
      const frame = JSON.parse(ev.data as string)
      const handlers = imWsHandlers.get(frame.event)
      handlers?.forEach(h => { try { h(frame.payload) } catch { /* noop */ } })
    } catch { /* noop */ }
  }
  imWs.onclose = () => {
    if (imWsRetryTimer) clearTimeout(imWsRetryTimer)
    imWsRetryTimer = setTimeout(() => { void imConnect() }, 3000)
  }
}
/** IM 事件监听：桌面端连本机 WS，Web 端连同源 /ws（定向推送 im:message 等） */
async function imListen(event: string, handler: (payload: any) => void): Promise<UnlistenFn> {
  if (isTauri()) {
    const token = await ensureImToken()
    if (!token) { console.warn('[IM] 桌面端无本机 token，无法监听', event); return () => {} }
    await imConnect()
    if (!imWsHandlers.has(event)) imWsHandlers.set(event, new Set())
    imWsHandlers.get(event)!.add(handler)
    return () => { imWsHandlers.get(event)?.delete(handler) }
  }
  return webListen(event, (e) => handler(e.payload))
}


/**
 * 事件监听 — Tauri 模式走原生事件，Web 模式走 /ws（后端把桌面端 emit 的同名事件
 * 经 EventBus 广播）。回调签名与 Tauri 原生 listen 完全一致：收到 EventObject，
 * 调用方自己取 `.payload`（全文件既有调用均为 `(event) => handler(event.payload)` 风格）。
 */
async function listen(event: string, callback: (payload: any) => void): Promise<UnlistenFn> {
  if (isTauri()) {
    return tauriListen(event, callback)
  }
  return webListen(event, callback)
}

// ============ Web 模式 WS 事件总线（单连接多路复用） ============

type WebHandler = (event: {event: string; payload: any}) => void
const webHandlers = new Map<string, Set<WebHandler>>()
let webWs: WebSocket | null = null
let webWsRetryTimer: ReturnType<typeof setTimeout> | null = null

function wsUrl(): string {
  const proto = location.protocol === 'https:' ? 'wss' : 'ws'
  const base = API_BASE || `${proto}://${location.host}`
  const httpBase = base.startsWith('http') ? base : `${location.protocol}//${base}`
  const token = getToken() || ''
  return `${httpBase.replace(/^http/, 'ws')}/ws?token=${encodeURIComponent(token)}`
}

function dispatchWebEvent(event: string, payload: unknown) {
  const set = webHandlers.get(event)
  if (!set) {return}
  // 构造成与 Tauri EventObject 同形的对象，保持调用方 `.payload` 取值口径
  const eventObject = {event, payload}
  for (const cb of [...set]) {
    try {cb(eventObject)} catch (e) {console.error(`[webListen] ${event} handler error`, e)}
  }
}

function ensureWsConnected() {
  if (webWs && (webWs.readyState === WebSocket.OPEN || webWs.readyState === WebSocket.CONNECTING)) {return}
  try {
    webWs = new WebSocket(wsUrl())
  } catch (e) {
    scheduleWsRetry()
    return
  }
  webWs.onmessage = (ev) => {
    try {
      const msg = JSON.parse(ev.data)
      if (msg && typeof msg.event === 'string') {dispatchWebEvent(msg.event, msg.payload)}
    } catch {/* 忽略非 JSON 帧 */}
  }
  webWs.onclose = () => {
    webWs = null
    scheduleWsRetry()
  }
  webWs.onerror = () => {
    webWs?.close()
  }
}

function scheduleWsRetry() {
  if (webWsRetryTimer || webHandlers.size === 0) {return}
  webWsRetryTimer = setTimeout(() => {
    webWsRetryTimer = null
    if (webHandlers.size > 0) {ensureWsConnected()}
  }, 3000)
}

function webListen(event: string, callback: WebHandler): UnlistenFn {
  let set = webHandlers.get(event)
  if (!set) {
    set = new Set()
    webHandlers.set(event, set)
  }
  set.add(callback)
  ensureWsConnected()
  return () => {
    const s = webHandlers.get(event)
    if (s) {
      s.delete(callback)
      if (s.size === 0) {webHandlers.delete(event)}
    }
    // 所有监听者退订后保持连接（后续事件仍可能到达，重连成本低）；不主动 close
  }
}

// ============ 日志脱敏 ============

/** 敏感字段名（大小写不敏感匹配，包含子串即命中） */
const SENSITIVE_KEYS = [
  'password', 'passwd', 'pwd', 'secret', 'token',
  'access_token', 'refresh_token', 'api_key', 'apikey', 'api_secret',
  'auth', 'authorization', 'credential',
  'private_key', 'ssh_key', 'privatekey',
  'sshkeypath', 'ssh_key_path',
  'dbpassword', 'db_password', 'sshpassword', 'ssh_password',
]

/** 递归脱敏，原地修改并返回 */
function sanitizeLogValue(val: unknown): unknown {
  if (val === null || val === undefined) {return val}
  if (Array.isArray(val)) {
    return val.map(v => sanitizeLogValue(v))
  }
  if (typeof val === 'object') {
    const obj = val as Record<string, unknown>
    for (const key of Object.keys(obj)) {
      const lower = key.toLowerCase()
      if (SENSITIVE_KEYS.some(sk => lower.includes(sk))) {
        const v = obj[key]
        obj[key] = typeof v === 'string' && v.length > 0 ? '**' : v
      } else {
        obj[key] = sanitizeLogValue(obj[key])
      }
    }
    return obj
  }
  return val
}

/** 将任意 JSON 值序列化为安全日志字符串（不超过 maxLen 字符） */
function safeJsonLog(val: unknown, maxLen = 300): string {
  try {
    const clone = JSON.parse(JSON.stringify(val))
    sanitizeLogValue(clone)
    const s = JSON.stringify(clone)
    return s.length <= maxLen ? s : s.slice(0, maxLen) + '...'
  } catch {
    return '[日志序列化失败]'
  }
}

// ============ 核心调用 ============

/** 检测后端返回是否已是标准响应格式 { success, data/error }（避免双层嵌套） */
function isStandardResponse(obj: unknown): boolean {
  if (obj === null || typeof obj !== 'object') {return false}
  const o = obj as Record<string, unknown>
  return typeof o['success'] === 'boolean' && ('data' in o || 'error' in o)
}

/** 后端响应结构不统一：标准 { success, data/error } 与扁平 { success, rows } 等并存，放宽为兼容结构 */
interface TauriResponse {
  success?: boolean
  error?: string
  data?: any
  [key: string]: any
}

async function tauriInvoke<T>(command: string, args: Record<string, unknown> = {}, silent = !import.meta.env.DEV): Promise<TauriResponse> {
  if (!silent) {console.log(`[API] → ${command}  ${safeJsonLog(args, 200)}`)}
  const t0 = performance.now()
  try {
    const raw = isTauri() ? await invokeTauri(command, args) : await invokeWeb(command, args)
    const elapsed = (performance.now() - t0).toFixed(0)
    if (!silent) {
      console.log(`[API] ← ${command} ✅ ${elapsed}ms  ${safeJsonLog(raw)}`)
    }
    // 后端已返回标准格式 { success, data/error } → 直接透传，避免再包一层造成双层嵌套
    if (isStandardResponse(raw)) {
      return raw as unknown as TauriResponse
    }
    // 非标准格式（裸值/扁平对象）→ 包装为统一响应。
    // 后端大量命令返回扁平结构（如 { success, type, ttl, length }、{ success, rows }），
    // 调用方既可能读 res.data 也可能直接读 res.type/res.rows —— 这里把扁平字段一并展开，
    // 否则会出现「后端有数据、前端拿到 undefined、面板永远空白」。
    const flat = (raw && typeof raw === 'object' && !Array.isArray(raw)) ? raw as Record<string, unknown> : {}
    return { success: true, data: raw as unknown as T, ...flat }
  } catch (err: unknown) {
    const elapsed = (performance.now() - t0).toFixed(0)
    const message = err instanceof Error ? err.message : String(err)
    // Always log errors even in silent mode
    console.error(`[API] ← ${command} ❌ ${elapsed}ms  ${message}`)
    return { success: false, error: message }
  }
}

/** Tauri 模式下的原生 invoke */
async function invokeTauri(command: string, args: Record<string, unknown>): Promise<unknown> {
  return invoke(command, args)
}

/**
 * 调用 `/api/auth/*` 系列接口（Cookie 认证 + 统一 JSON 处理）。
 *
 * 与 `invokeWeb` 的区别：这些是**独立路由**而非 `/api/invoke` 命令，
 * 且走 Cookie 认证（浏览器自动携带，前端不碰凭据）。
 *
 * 失败一律返回 `{ success: false, error }` 形状，**不抛异常** —— 调用方
 * （设置页卡片）只需判断 `success` 即可，不必处处 try/catch。
 */
async function authFetch(
  path: string,
  opts: { method?: string; body?: unknown } = {},
): Promise<any> {
  try {
    const res = await fetch(`${API_BASE}${path}`, {
      method: opts.method || 'GET',
      headers: { 'Content-Type': 'application/json' },
      credentials: 'same-origin',
      ...(opts.body !== undefined ? { body: JSON.stringify(opts.body) } : {}),
    })
    const data = await res.json().catch(() => null)
    if (!res.ok) {
      return { success: false, error: data?.error || `请求失败（HTTP ${res.status}）`, code: data?.code }
    }
    return data ?? { success: false, error: '响应格式异常' }
  } catch (e) {
    return { success: false, error: e instanceof Error ? e.message : String(e) }
  }
}

/**
 * 读取响应 JSON，必要时解密。
 *
 * 判定依据是**响应头 `x-supertool-encrypted: 1`**（不是「我们发了加密请求」）——
 * 服务端可能因响应体过大、非 JSON 内容而不加密，前端必须按实际标记分流，
 * 否则会把明文当信封解析。
 */
async function readMaybeEncryptedJson(
  res: Response,
  _sentSeq: number | null,
): Promise<any> {
  const isEncrypted = res.headers.get(ENCRYPTED_HEADER) === '1'
  if (!isEncrypted) {
    return res.json().catch(() => null)
  }
  let envelope: Envelope
  try {
    envelope = await res.json()
  } catch {
    return { success: false, error: '加密响应格式错误' }
  }
  const r = await decryptResponse(envelope)
  if (!r.ok) {
    // 解密失败（多为服务端重启导致会话失效）→ 重建会话并提示重试，
    // 不静默返回空数据（那会让上层以为"操作成功但没数据"）。
    resetCryptoSession()
    return { success: false, error: '加密会话已失效，请重试' }
  }
  try {
    return JSON.parse(r.plaintext)
  } catch {
    return { success: false, error: '解密后内容不是合法 JSON' }
  }
}

/** Web 模式下的 HTTP invoke */
async function invokeWeb(command: string, args: Record<string, unknown>): Promise<unknown> {
  const token = getToken()
  const headers: Record<string, string> = {
    'Content-Type': 'application/json',
  }
  // 认证走 httpOnly Cookie（浏览器自动携带，JS 读不到 → 防 XSS 窃取）。
  // 仅在 Cookie 不可用的兜底场景（如 token 由外部注入）才回退 Authorization 头。
  if (token) {
    headers['Authorization'] = `Bearer ${token}`
  }

   // 应用层报文加密（在 TLS 之上再加一层，见 msg-crypto.ts 的能力边界说明）。
   // 服务端不可用/浏览器不支持时**自动降级为明文**，绝不因加密失败而让功能不可用。
   const plainBody = JSON.stringify({ cmd: command, args })

   /** 发一次请求；返回响应负载与「是否因加密会话失效而失败」。 */
   const sendOnce = async (): Promise<{ res: Response; payload: any; sessionDead: boolean }> => {
     const sendHeaders = { ...headers }
     let body = plainBody
     let sentSeq: number | null = null
     const enc = await encryptRequest(plainBody)
     if (enc) {
       body = enc.body
       sentSeq = enc.seq
       sendHeaders[ENCRYPTED_HEADER] = '1'
     }
     const r = await fetch(`${API_BASE}/api/invoke`, {
       method: 'POST',
       headers: sendHeaders,
       // 同源请求也显式带上 Cookie（部分浏览器/嵌入式 webview 的默认策略不统一）
       credentials: 'same-origin',
       body,
     })
     const payload = await readMaybeEncryptedJson(r, sentSeq)
     // 服务端中间件对**请求体**解密失败时返回明文
     // `{success:false, error:"报文解密失败"}`（不泄露细节，防成解密预言机）。
     // 典型成因：服务端重启后会话密钥已换，而浏览器仍持旧会话。
     const sessionDead =
       !!enc &&
       payload != null &&
       payload.success === false &&
       typeof payload.error === 'string' &&
       payload.error.includes('报文解密失败')
     return { res: r, payload, sessionDead }
   }

   const first = await sendOnce()
   let res = first.res
   let resultPayload = first.payload
   const { sessionDead } = first

   // ★ 会话失效自愈：重建会话后**重试一次**。
   //
   // 响应侧早有同样的自愈（readMaybeEncryptedJson 里
   // 「解密失败（多为服务端重启导致会话失效）→ resetCryptoSession()」），
   // 但**请求侧此前没有**：服务端重启后浏览器持旧会话密钥，
   // 每个请求都被中间件以「报文解密失败」拒绝，用户只能看到一串
   // 「加载失败」，必须手动刷新页面才能恢复
   // （2026-10-14 重编重启服务后在 /alert 实测到，刷新即自愈）。
   // 只重试一次：若新会话仍失败说明不是会话问题，继续报错而不是循环。
   if (sessionDead) {
     resetCryptoSession()
     const retry = await sendOnce()
     res = retry.res
     resultPayload = retry.payload
   }

  // 凭证失效自愈：服务端密钥轮换/数据目录切换后，旧 token 会 InvalidSignature。
  // 自动清除并跳登录页，避免"页面能开但所有接口报 token 无效"的僵尸状态。
  if (res.status === 401) {
    const hadToken = !!token
    setToken(null)
    if (hadToken && !location.pathname.startsWith('/login')) {
      setTimeout(() => { location.href = '/login' }, 600)
    }
    return { success: false, error: '登录已过期，请重新登录' }
  }

  // 响应已由 `sendOnce` 内的 readMaybeEncryptedJson 解出（含会话失效重试），
  // 这里直接复用，不再二次读取。
  const data = resultPayload
  // 业务层 token 失效（HTTP 200 但 error 含签名/无效字样）同样自愈
  if (!isStandardResponse(data) && typeof data?.error === 'string'
      && /token|InvalidSignature|无效/i.test(data.error) && /token|签名/i.test(data.error)) {
    const hadToken = !!getToken()
    setToken(null)
    if (hadToken && !location.pathname.startsWith('/login')) {
      setTimeout(() => { location.href = '/login' }, 600)
    }
    return { success: false, error: '登录已过期，请重新登录' }
  }
  // Web 端统一返回 { success, data, error }，Tauri 侧可能返回裸值
  // 这里如果是标准响应直接返回，否则包一层
  if (isStandardResponse(data)) {
    return data
  }
  return data
}

/** tauriCall: like tauriInvoke but auto-unwraps .data */
async function tauriCall<T>(command: string, args: Record<string, unknown> = {}, silent = !import.meta.env.DEV): Promise<T> {
  const res = await tauriInvoke<T>(command, args, silent)
  if (!res.success) {throw new Error(res.error || `IPC call failed: ${command}`)}
  return res.data as T
}

// ============ 远程访问（/api/remote/*，仅回环可调） ============
// 这组端点是**独立于 /api/invoke 的管理面**：它们不携带 JWT（配对是外层门控，
// JWT 是内层认证），因此不走 tauriInvoke。回环访问天然放行；公网调用会被门控
// 以 403 拒绝（见 webserver/src/remote/gate.rs）。
//
// 桌面端（Tauri）：本机 webview 的 origin 是 tauri://localhost，直接 fetch
// 内置服务 http://127.0.0.1:14200 属跨域，CORS 已放行（见 webserver/src/lib.rs）。

/** 远程访问管理面的基址（桌面端指向内置服务；Web 端同源）。
 *
 * 桌面端必须先 `await ensureRemoteBase()` 解析端口再用，否则会连到硬编码的 14200。
 * 这里保留同步形态仅为兼容既有调用点，解析逻辑收口在 `ensureRemoteBase`。
 */
function remoteBase(): string {
  if (isTauri()) return imBaseResolved || EMBEDDED_WEB_CANDIDATES[0]
  return API_BASE || ''
}

/** 桌面端解析内置服务端口（幂等；失败返回 false，由调用方给出明确错误）。 */
async function ensureRemoteBase(): Promise<boolean> {
  if (!isTauri()) return Boolean(API_BASE || '')
  if (imBaseResolved) return true
  return Boolean(await resolveImBase())
}

/** 调用 /api/remote/* 管理端点，返回统一 { success, data, error } 结构。 */
export async function remoteApi<T = unknown>(
  path: string,
  init?: { method?: string; body?: unknown },
): Promise<{ success: boolean; data?: T; error?: string; code?: string }> {
  const method = init?.method || 'GET'
  const headers: Record<string, string> = { 'Content-Type': 'application/json' }
  if (isTauri() && !(await ensureRemoteBase())) {
    return {
      success: false,
      error: '无法连接本机内置服务（端口 14200/14999-15002 均不可用）',
    }
  }
  try {
    const res = await fetch(`${remoteBase()}/api/remote/${path}`, {
      method,
      headers,
      body: init?.body === undefined ? undefined : JSON.stringify(init.body),
    })
    const payload = await res.json().catch(() => null)
    if (payload && typeof payload === 'object') return payload
    return { success: false, error: `请求失败（HTTP ${res.status}）` }
  } catch (e) {
    return { success: false, error: e instanceof Error ? e.message : '网络错误' }
  }
}

export { tauriInvoke, tauriCall, getImHttpBase, ensureImToken, getImToken, setImToken }

// ============ 项目 ============

export function useProjectsAPI() {
  return {
    getServers: async (): Promise<Server[]> => {
      const res = await tauriInvoke<Server[]>('get_all_servers')
      return res.success ? (res.data ?? []) : []
    },
    getProjects: async (onlyActive = true): Promise<Project[]> => {
      const res = await tauriInvoke<Project[]>('get_projects', { onlyActive })
      return res.success ? (res.data ?? []) : []
    },
    addProject: async (project: Partial<Project>): Promise<Project> => {
      const fullProject = {
        id: project.id ?? crypto.randomUUID(), name: project.name ?? '',
        description: project.description ?? '', color: project.color ?? '#6366f1',
        repoPath: project.repoPath ?? null, branch: project.branch ?? null,
        repoPath2: project.repoPath2 ?? null, branch2: project.branch2 ?? null,
        gitUrl1: project.gitUrl1 ?? null, gitUrl2: project.gitUrl2 ?? null,
        category: project.category ?? null,
        createdAt: project.createdAt ?? new Date().toISOString(),
        updatedAt: project.updatedAt ?? new Date().toISOString(),
        archived: project.archived ?? false,
      }
      const res = await tauriInvoke<Project>('add_project', { project: fullProject })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    updateProject: async (project: Project): Promise<Project> => {
      const res = await tauriInvoke<Project>('update_project', { project })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    deleteProject: async (id: string): Promise<void> => {
      const res = await tauriInvoke<string>('delete_project', { id })
      if (!res.success) {throw new Error(res.error)}
    },
    getProjectStats: async (projectId: string): Promise<ProjectStats> => {
      const res = await tauriInvoke<ProjectStats>('get_project_stats', { projectId })
      return res.success ? (res.data ?? { total: 0, completed: 0, progress: 0 }) : { total: 0, completed: 0, progress: 0 }
    },
    getProjectTodos: async (projectId: string): Promise<any[]> => {
      const res = await tauriInvoke<any[]>('get_project_todos', { projectId })
      return res.success ? (res.data ?? []) : []
    },
  }
}

// ============ 服务器 ============

export function useServersAPI() {
  return {
    getServers: async (): Promise<Server[]> => {
      const res = await tauriInvoke<Server[]>('get_all_servers')
      return res.success ? (res.data ?? []) : []
    },
    getAllServers: async (): Promise<Server[]> => {
      const res = await tauriInvoke<Server[]>('get_all_servers')
      return res.success ? (res.data ?? []) : []
    },
    getServerById: async (serverId: string): Promise<Server | null> => {
      const res = await tauriInvoke<Server | null>('get_server_by_id', { serverId })
      return res.success ? (res.data ?? null) : null
    },
    addServer: async (server: Partial<Server>): Promise<Server> => {
      const fullServer = {
        id: server.id ?? crypto.randomUUID(), name: server.name ?? '',
        host: server.host ?? '', port: server.port ?? 22,
        username: server.username ?? '', sshKeyPath: server.sshKeyPath ?? null,
        password: server.password ?? null, description: server.description ?? '',
        // 认证方式（'password' | 'key'）：后端据此把另一项清成 NULL；不传则由后端按 sshKeyPath 推导
        authType: server.authType,
        tags: server.tags ?? [], groupId: server.groupId ?? null,
        requiresApproval: server.requiresApproval ?? false,
        createdAt: server.createdAt ?? new Date().toISOString(),
        updatedAt: server.updatedAt ?? new Date().toISOString(),
      }
      const res = await tauriInvoke<Server>('add_server', { server: fullServer })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    updateServer: async (server: Partial<Server>): Promise<Server> => {
      // ⚠️ 密码字段必须**区分 undefined 与 null/''**（后端三态语义）：
      //   undefined / 缺省 → 保留库中原密码（编辑时用户没改密码）
      //   ''              → 显式清空（切换到密钥认证时由 normalize_server_auth 设置）
      //   '明文'           → 设为新密码
      //
      // 危险点：`JSON.stringify` 会**丢弃值为 undefined 的键**，所以只要不显式
      // 塞 undefined，键就会缺席 → 后端收到 None → 保留原值（正确）。
      // 但若某处把 undefined 写成 null，后端会把它当「有值」处理并写入 NULL，
      // 密码就被静默清空了。故这里显式剔除 null（除非调用方明确要清空）。
      const payload: Record<string, unknown> = { ...server }
      if (payload.password === null) {
        // null 的语义不明确（既可能是"没带"也可能是"清空"），
        // 一律按"没带"处理更安全：真要清空必须显式传空字符串。
        delete payload.password
      }
      const res = await tauriInvoke<Server>('update_server', { server: payload })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    deleteServer: async (serverId: string): Promise<void> => {
      const res = await tauriInvoke<string>('delete_server', { serverId })
      if (!res.success) {throw new Error(res.error)}
    },
    getAllServerGroups: async (): Promise<ServerGroup[]> => {
      const res = await tauriInvoke<ServerGroup[]>('get_all_server_groups')
      return res.success ? (res.data ?? []) : []
    },
    addServerGroup: async (group: Partial<ServerGroup>): Promise<ServerGroup> => {
      const fullGroup = {
        id: group.id ?? crypto.randomUUID(), name: group.name ?? '',
        description: group.description ?? '', parentId: group.parentId ?? null,
        color: group.color ?? '#6c63ff',
        createdAt: group.createdAt ?? new Date().toISOString(),
        updatedAt: group.updatedAt ?? new Date().toISOString(),
      }
      const res = await tauriInvoke<ServerGroup>('add_server_group', { group: fullGroup })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    updateServerGroup: async (groupId: string, updates: { name?: string; description?: string; parentId?: string | null; color?: string }): Promise<ServerGroup> => {
      const res = await tauriInvoke<ServerGroup>('update_server_group', {
        groupId, name: updates.name ?? '', description: updates.description ?? '',
        parentId: updates.parentId ?? null, color: updates.color ?? '#6c63ff',
      })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    deleteServerGroup: async (groupId: string): Promise<void> => {
      const res = await tauriInvoke<string>('delete_server_group', { groupId })
      if (!res.success) {throw new Error(res.error)}
    },
    testConnection: async (server: Partial<Server>): Promise<{ success: boolean; error?: string }> => {
      // ★ 必须带 `serverId`：编辑既有服务器时密码框是空的（"留空则保留原密码"），
      //   只传空密码会让后端走"手工配置"分支 → 没有可用认证方式 → 测试连接必失败，
      //   而终端/SFTP 走按 id 取库中凭据的路径所以正常。
      //   传了 serverId 且未提供凭据时，后端用库里解密的密码/密钥建连（明文不出后端）。
      const res = await tauriInvoke<boolean>('test_connection', {
        serverId: server.id ?? null,
        host: server.host ?? '', port: server.port ?? 22,
        username: server.username ?? '', password: server.password ?? null,
        sshKeyPath: server.sshKeyPath ?? null,
        authType: server.authType ?? null,
      })
      return { success: !!res.success && res.data === true, error: res.error }
    },
  }
}

// ============ 数据库 ============

export function useDatabaseAPI() {
  return {
    dbConnect: async (config: DbConnectionConfig): Promise<{ success: boolean; error?: string }> => {
      // 清理重复字段
      const { database, user, ...normalized } = config as any
      normalized.type = config.type === 'postgresql' ? 'postgres' : config.type
      // username 是 Rust 端必填字段（String），所有类型都需要兜底默认值，否则反序列化失败
      normalized.username = normalized.username || user || ''
      if (!normalized.dbName && database) {normalized.dbName = database}
      const res = await tauriInvoke<boolean>('db_connect', { config: normalized })
      return { success: !!res.success, error: res.error }
    },
    dbDisconnect: async (id: string): Promise<{ success: boolean; error?: string }> => {
      const res = await tauriInvoke<boolean>('db_disconnect', { id })
      return { success: !!res.success, error: res.error }
    },
    dbExecuteWrite: async (id: string, sql: string): Promise<{ success: boolean; rows?: any; error?: string }> => {
      const res = await tauriInvoke<any>('db_execute_write', { id, sql })
      return res.success ? { success: true, rows: res.rows } : { success: false, error: res.error || '执行失败' }
    },
    dbQuery: async (id: string, sql: string): Promise<{ success: boolean; rows?: any; error?: string }> => {
      const res = await tauriInvoke<any>('db_query', { id, sql })
      // Rust 返回 { success, rows }，tauriInvoke 包装为 { success, data: { success, rows } }
      if (res.success && res.data) {
        return { success: res.data.success ?? true, rows: res.data.rows, error: res.data.error }
      }
      return { success: !!res.success, error: res.error }
    },
    getTables: async (id: string, dbName: string, schema?: string): Promise<{ success: boolean; tables?: any; error?: string }> => {
      const res = await tauriInvoke<any>('db_get_tables', { id, dbName, schema })
      if (res.success && res.data && res.data.rows) {
        // SHOW TABLES returns objects like { "Tables_in_dbname": "table1" }
        // Extract just the table names.
        const rows = res.data.rows;
        const tables = rows.map((r: any) => Object.values(r)[0] || r);
        return { success: true, tables: tables, error: res.data.error }
      }
      return { success: !!res.success, error: res.error }
    },
    getSchemas: async (id: string): Promise<{ success: boolean; schemas?: string[]; error?: string }> => {
      const res = await tauriInvoke<any>('db_get_schemas', { id })
      if (res.success && res.data && res.data.rows) {
        const names = res.data.rows.map((r: any) => {
          if (typeof r === 'object' && r !== null) {
            return Object.values(r)[0] as string
          }
          return r
        })
        return { success: true, schemas: names as string[], error: undefined }
      }
      return { success: !!res.success, error: res.error }
    },
    getDatabases: async (id: string): Promise<{ success: boolean; databases?: any; error?: string }> => {
      const res = await tauriInvoke<any>('db_get_databases', { id })
      if (res.success && res.data && res.data.rows) {
        const rows = res.data.rows;
        // 健壮性提取：兼容 { "Database": "name" } 或 { "datname": "name" } 或直接是字符串
        const names = rows.map((r: any) => {
          if (typeof r === 'object' && r !== null) {
            return Object.values(r)[0] as string;
          }
          return r;
        });
        return { success: true, databases: names, error: undefined }
      }
      return { success: !!res.success, error: res.error }
    },
    // 表结构 & 视图
    dbGetTableStructure: async (id: string, table: string, dbName?: string, schema?: string): Promise<any> => {
      const res = await tauriInvoke<any>('db_get_table_structure', { id, table, dbName, schema })
      if (res.success) {
        // Return full object with rows + indexes so composable can access both
        return { rows: res.rows ?? res.data?.rows ?? [], indexes: res.indexes ?? res.data?.indexes ?? [] }
      }
      return { rows: [], indexes: [] }
    },
    dbGetTablePrimaryKeys: async (id: string, table: string, dbName: string, schema?: string): Promise<any> => {
      const res = await tauriInvoke<any>('db_get_table_primary_keys', { id, table, dbName, schema })
      if (res.success && res.data?.rows) {
        const pks = res.data.rows.map((r: any) => r.COLUMN_NAME || r.column_name).filter(Boolean)
        return { success: true, primaryKeys: pks }
      }
      return { success: false, primaryKeys: [] }
    },
    dbGetViews: async (id: string, dbName: string, schema?: string): Promise<any> => {
      const res = await tauriInvoke<any>('db_get_views', { id, dbName, schema })
      // SHOW FULL TABLES returns rows like { "Tables_in_db": "view_name", "Table_type": "VIEW" }
      if (res.success && res.data && res.data.rows) {
        const rows = res.data.rows;
        // Extract view names (usually the first value or keyed by Tables_in_...)
        const views = rows.map((r: any) => {
            // Try common keys for table/view names
            const keys = Object.keys(r);
            // Look for a key that looks like a table name (not Table_type)
            const nameKey = keys.find(k => !k.includes('Type') && !k.includes('type')) || keys[0];
            return r[nameKey];
        });
        return views;
      }
      return [];
    },
    dbGetCreateSql: async (id: string, table: string, dbName?: string): Promise<string> => {
      const res = await tauriInvoke<any>('db_get_create_sql', { id, table, dbName })
      if (res.success && res.data?.rows && res.data.rows.length > 0) {
        return res.data.rows[0]['Create Table'] ?? res.data.rows[0]?.['Create View'] ?? ''
      }
      return ''
    },
    // 结构对比 & 同步
    dbCompareStructures: async (sourceId: string, sourceDb: string, targetId: string, targetDb: string): Promise<any> => {
      const res = await tauriInvoke<any>('db_compare_structures', { sourceId, sourceDb, targetId, targetDb })
      return !!res.success && res.data ? res.data : {}
    },
    dbExecuteStructureSync: async (id: string, sqls: string[], dbName: string): Promise<any> => {
      const res = await tauriInvoke<any>('db_execute_structure_sync', { id, sqls, targetDbName: dbName })
      return !!res.success && res.data ? res.data : null
    },
    // 数据对比 & 同步
    dbCompareData: async (params: Record<string, unknown>): Promise<any> => {
      // Rust expects: sourceId, targetId, tableName, primaryKeys, sourceDb, targetDb
      // Vue passes: sourceId, targetId, table, primaryKeys, columns, sourceDb, targetDb, tablePrimaryKeys
      const { table, ...rest } = params as any
      const res = await tauriInvoke<any>('db_compare_data', { ...rest, tableName: table })
      return !!res.success && res.data ? res.data : {}
    },
    dbExecuteDataSync: async (params: Record<string, unknown>): Promise<any> => {
      const res = await tauriInvoke<any>('db_execute_data_sync', { params })
      return !!res.success && res.data ? res.data : { synced: 0 }
    },
    // 数据库备份
    dbBackupCreate: async (id: string, dbName: string, objects: any[]): Promise<any> => {
      const res = await tauriInvoke<any>('db_backup_create', { id, dbName, objects })
      return !!res.success && res.data ? res.data : null
    },
    dbBackupList: async (id?: string): Promise<any[]> => {
      const res = await tauriInvoke<any>('db_backup_list', { id: id ?? null })
      return !!res.success && res.data ? (res.data.backups ?? []) : []
    },
    dbBackupRestore: async (id: string, file: string): Promise<any> => {
      const res = await tauriInvoke<any>('db_backup_restore', { id, file })
      return !!res.success && res.data ? res.data : null
    },
    dbBackupDelete: async (file: string): Promise<boolean> => {
      const res = await tauriInvoke<any>('db_backup_delete', { file })
      return !!res.success && res.data?.success === true
    },
    // Redis 操作
    dbRedisDatabases: async (id: string): Promise<{ success: boolean; databases: Array<{ db: number; keys: number }> }> => {
      const res = await tauriInvoke<any>('db_redis_databases', { id })
      if (res.success && res.data) {
        const databases = res.data.databases ?? [{ db: 0, keys: 0 }]
        return { success: true, databases }
      }
      return { success: false, databases: [] }
    },
    dbRedisKeys: async (id: string, dbIndex: number, pattern: string): Promise<string[]> => {
      const res = await tauriInvoke<any>('db_redis_keys', { id, dbIndex, pattern })
      return !!res.success && res.data ? (res.data.keys ?? []) : []
    },
    dbRedisKeysTree: async (id: string, dbIndex: number, pattern: string, prefixB64?: string): Promise<any> => {
      const res = await tauriInvoke<any>('db_redis_keys_tree', { id, dbIndex, pattern, prefixB64 })
      const data: any = (res as any).data ?? res
      if (!data?.success) {return { success: false, folders: [], leaves: [], hasMore: false }}
      // 后端已按「前缀之后的下一段」分好组（pattern 传 `models:` 时返回 models 这一层的子节点）
      if (Array.isArray(data.folders) || Array.isArray(data.leaves)) {
        return {
          success: true,
          // folders: {name,count,pathB64} / leaves: {name,type,keyB64}
          // pathB64/keyB64 是键名的原始字节 base64 —— 非 UTF-8 键只能靠它回传
          folders: data.folders || [],
          leaves: data.leaves || [],
          hasMore: !!data.hasMore
        }
      }
      // 兜底：老接口只返回全量 keys，这里做前缀感知的分组（去掉前缀再取下一段）
      const prefix = !pattern || pattern === '*' ? '' : pattern
      const folders = new Map<string, number>()
      const leaves: Array<{ name: string; type: string }> = []
      for (const k of (data.keys || []) as string[]) {
        const rest = prefix && k.startsWith(prefix) ? k.slice(prefix.length) : k
        const idx = rest.indexOf(':')
        if (idx > 0) {
          const folder = rest.substring(0, idx)
          folders.set(folder, (folders.get(folder) || 0) + 1)
        } else {
          leaves.push({ name: rest, type: 'string' })
        }
      }
      return {
        success: true,
        folders: Array.from(folders.entries()).map(([name, count]) => ({ name, count })),
        leaves,
        hasMore: false
      }
    },
    dbRedisKeysByType: async (id: string, dbIndex: number, pattern: string): Promise<any> => {
      const res = await tauriInvoke<any>('db_redis_keys_by_type', { id, dbIndex, pattern })
      return res.success ? { success: true, keysByType: res.keysByType || {} } : { success: false, keysByType: {}, error: res.error }
    },
    dbRedisKeyInfo: async (id: string, dbIndex: number, key: string, keyB64?: string): Promise<any> => {
      const res = await tauriInvoke<any>('db_redis_key_info', { id, dbIndex, key, keyB64 })
      return res.success ? { success: true, type: res.type, ttl: res.ttl, length: res.length } : { success: false, error: res.error || '未知错误' }
    },
    dbRedisKeyValue: async (id: string, dbIndex: number, key: string, keyB64?: string): Promise<any> => {
      const res = await tauriInvoke<any>('db_redis_key_value', { id, dbIndex, key, keyB64 })
      return res.success ? { success: true, value: res.value, type: res.type, binary: !!res.binary } : { success: false, error: res.error || '未知错误' }
    },
    dbRedisSetKey: async (id: string, dbIndex: number, key: string, value: string, ttl?: number, keyB64?: string): Promise<boolean> => {
      const res = await tauriInvoke<any>('db_redis_set_key', { id, dbIndex, key, value, ttl: ttl ?? 0, keyB64 })
      return res.success === true
    },
    dbRedisAddKey: async (id: string, dbIndex: number, keyType: string, key: string, value: any): Promise<boolean> => {
      const res = await tauriInvoke<any>('db_redis_add_key', { id, dbIndex, keyType, key, value })
      return res.success === true
    },
    dbRedisDeleteKey: async (id: string, dbIndex: number, key: string, keyB64?: string): Promise<boolean> => {
      const res = await tauriInvoke<any>('db_redis_delete_key', { id, dbIndex, key, keyB64 })
      return res.success === true
    },
    dbRedisExec: async (id: string, dbIndex: number, command: string): Promise<any> => {
      const res = await tauriInvoke<any>('db_redis_exec', { id, dbIndex, command })
      return res.success ? (res.result ?? null) : null
    },
    // Elasticsearch
    esClusterHealth: async (id: string): Promise<any> => {
      const res = await tauriInvoke<any>('es_cluster_health', { id })
      return res.success ? (res.data ?? null) : { success: false, error: res.error }
    },
    esNodes: async (id: string): Promise<any> => {
      const res = await tauriInvoke<any>('es_nodes', { id })
      return res.success ? (res.data ?? null) : { success: false, error: res.error }
    },
    esClusterStats: async (id: string): Promise<any> => {
      const res = await tauriInvoke<any>('es_cluster_stats', { id })
      return res.success ? (res.data ?? null) : { success: false, error: res.error }
    },
    esListIndices: async (id: string): Promise<any> => {
      const res = await tauriInvoke<any>('es_list_indices', { id })
      return res.success ? (res.data ?? []) : { success: false, error: res.error }
    },
    esIndexInfo: async (id: string, index: string): Promise<any> => {
      const res = await tauriInvoke<any>('es_index_info', { id, index })
      return res.success ? (res.data ?? null) : { success: false, error: res.error }
    },
    esIndexMapping: async (id: string, index: string): Promise<any> => {
      const res = await tauriInvoke<any>('es_index_mapping', { id, index })
      return res.success ? (res.data ?? null) : { success: false, error: res.error }
    },
    esCreateIndex: async (id: string, index: string, body: any): Promise<any> => {
      const res = await tauriInvoke<any>('es_create_index', { id, index, body })
      return res.success ? (res.data ?? null) : { success: false, error: res.error }
    },
    esUpdateIndexSettings: async (id: string, index: string, settings: any): Promise<any> => {
      const res = await tauriInvoke<any>('es_update_index_settings', { id, index, settings })
      return res.success ? (res.data ?? null) : { success: false, error: res.error }
    },
    esDeleteIndex: async (id: string, indices: string): Promise<any> => {
      const res = await tauriInvoke<any>('es_delete_index', { id, indices })
      return res.success ? (res.data ?? null) : { success: false, error: res.error }
    },
    esAliases: async (id: string): Promise<any> => {
      const res = await tauriInvoke<any>('es_aliases', { id })
      return res.success ? (res.data ?? []) : { success: false, error: res.error }
    },
    esUpdateAliases: async (id: string, actions: any): Promise<any> => {
      const res = await tauriInvoke<any>('es_update_aliases', { id, actions })
      return res.success ? (res.data ?? null) : { success: false, error: res.error }
    },
    esReindex: async (id: string, source: string, dest: string): Promise<any> => {
      const res = await tauriInvoke<any>('es_reindex', { id, source, dest })
      return res.success ? (res.data ?? null) : { success: false, error: res.error }
    },
    esSearch: async (id: string, index: string, body: any, from?: number, size?: number): Promise<any> => {
      const res = await tauriInvoke<any>('es_search', { id, index, body, from, size })
      return res.success ? (res.data ?? null) : { success: false, error: res.error }
    },
    esGetDocument: async (id: string, index: string, docId: string): Promise<any> => {
      const res = await tauriInvoke<any>('es_get_document', { id, index, docId })
      return res.success ? (res.data ?? null) : { success: false, error: res.error }
    },
    esIndexDocument: async (id: string, index: string, docId: string | undefined, body: any): Promise<any> => {
      const res = await tauriInvoke<any>('es_index_document', { id, index, docId, body })
      return res.success ? (res.data ?? null) : { success: false, error: res.error }
    },
    esUpdateDocument: async (id: string, index: string, docId: string, body: any): Promise<any> => {
      const res = await tauriInvoke<any>('es_update_document', { id, index, docId, body })
      return res.success ? (res.data ?? null) : { success: false, error: res.error }
    },
    esDeleteDocument: async (id: string, index: string, docId: string): Promise<any> => {
      const res = await tauriInvoke<any>('es_delete_document', { id, index, docId })
      return res.success ? (res.data ?? null) : { success: false, error: res.error }
    },
    // CICD 工具检测
    detectToolPaths: async (): Promise<Record<string, string>> => {
      const res = await tauriInvoke<Record<string, string>>('detect_tool_paths')
      return res.success ? (res.data ?? {}) : {}
    },
    detectBuildTools: async (): Promise<Record<string, any>> => {
      const res = await tauriInvoke<Record<string, any>>('detect_build_tools')
      return res.success ? (res.data ?? {}) : {}
    },
    detectSdkVersions: async (): Promise<Record<string, any>> => {
      const res = await tauriInvoke<Record<string, any>>('detect_sdk_versions')
      return res.success ? (res.data ?? {}) : {}
    },
    getCicdConfigs: async (): Promise<any[]> => {
      const res = await tauriInvoke<any[]>('get_cicd_configs')
      return res.success ? (res.data ?? []) : []
    },
    getCicdGroups: async (): Promise<any[]> => {
      const res = await tauriInvoke<any[]>('get_cicd_groups')
      return res.success ? (res.data ?? []) : []
    },
    // ── CICD Config CRUD ──
    getCicdConfigById: async (id: string): Promise<any> => {
      const res = await tauriInvoke<any>('get_cicd_config_by_id', { id })
      return res.success ? res.data : null
    },
    addCicdConfig: async (config: Record<string, unknown>, modules?: any[]): Promise<any> => {
      const res = await tauriInvoke<any>('save_cicd_config', { config, modules })
      return res.success ? res.data : { success: false, error: res.error }
    },
    updateCicdConfig: async (config: Record<string, unknown>): Promise<any> => {
      const res = await tauriInvoke<any>('save_cicd_config', { config })
      return res.success ? res.data : { success: false, error: res.error }
    },
    deleteCicdConfig: async (id: string): Promise<any> => {
      const res = await tauriInvoke<any>('delete_cicd_config', { id })
      return res.success ? res.data : { success: false, error: res.error }
    },
    // ── CICD Modules ──
    getDeployModules: async (configId: string): Promise<any[]> => {
      const res = await tauriInvoke<any[]>('get_deploy_modules', { configId })
      return res.success ? (res.data ?? []) : []
    },
    addDeployModule: async (module: Record<string, unknown>): Promise<any> => {
      const res = await tauriInvoke<any>('save_deploy_module', { module })
      return res.success ? res.data : { success: false, error: res.error }
    },
    updateDeployModule: async (module: Record<string, unknown>): Promise<any> => {
      const res = await tauriInvoke<any>('update_deploy_module', { module })
      return res.success ? res.data : { success: false, error: res.error }
    },
    deleteDeployModule: async (moduleId: string): Promise<any> => {
      // ★ 线上键必须是 `moduleId`（camelCase）。
      //
      // 桌面端签名是 `module_id: String` + `#[tauri::command(rename_all = "camelCase")]`
      //   → Tauri 实际接受的键是 **moduleId**；
      // Web 分支也是 `arg_str(&args, "moduleId")`。
      // 而这里原先发 `module_id` —— **两端都匹配不上**，
      // 删除部署模块必然 `missing param: moduleId`；
      // 又因调用方 `useCicdConfig.ts` 把它包在 try/catch（且第 942 行
      // 的清理循环连 catch 都没有日志），失败是**静默**的：
      // 模块删不掉、残留行越积越多，界面上却看不出异常。
      //
      // 本文件里有**两处同名实现**（`useDatabaseAPI` 的 return 与
      // `getTauriAPI` 的 return，均在各自的 API 对象内），
      // 另有一处 `TauriAPI` 接口声明（纯类型）。
      // `getTauriAPI()` 通过 `database = useDatabaseAPI()` 引用前者 ——
      // 两个对象各有自己的同名方法，**改一处不会影响另一处**，
      // 所以**两处实现都要改**（接口声明仅是类型，不改也不影响运行）。
      //
      // 由 `scripts/probe_param_keys.py --writes` 扫 219 个命令发现。
      const res = await tauriInvoke<any>('delete_deploy_module', { moduleId })
      return res.success ? res.data : { success: false, error: res.error }
    },
    // ── CICD Scan ──
    scanProject: async (localPath: string): Promise<any> => {
      const res = await tauriInvoke<any>('scan_project', { localPath })
      return res.success ? res.data : {}
    },
    scanProjectModules: async (projectPath: string): Promise<any> => {
      const res = await tauriInvoke<any>('scan_project_modules', { projectPath })
      return res.success ? res.data : { success: false, modules: [], error: '扫描失败' }
    },
    // ── SSH Test ──
    testSsh: async (config: Record<string, unknown>): Promise<any> => {
      const res = await tauriInvoke<any>('test_connection', config)
      return res.success ? res.data : { success: false, error: res.error }
    },
    checkNetworkPermission: async (host: string, port: number): Promise<{ success: boolean; error?: string }> => {
      const res = await tauriInvoke<boolean>('check_network_permission', { host, port })
      return { success: !!res.success && res.data === true, error: res.error }
    },
    // ── Schema modification ──
    // TODO: Re-implement with proper db_name support and matching frontend/Rust signatures.
    // Previously: dbAddColumn, dbDropColumn, dbModifyColumn, dbRenameColumn, dbAddIndex, dbDropIndex, dbRenameTable
    // All deleted from both frontend and Rust (L770-854 of database.rs) due to param mismatch and no consumers.
  }
}

// ============ LAN 协作 ============

/**
 * LAN 系命令的**双层信封**兼容解包（**唯一实现**，CLAUDE.md 第 19 条）。
 *
 * 多个 `lan_*` 命令的 core 实现自己返回 `{success, data:载荷}`，
 * 而 Web dispatch 又包一层，于是 `tauriInvoke` 拿到
 *
 *     { success, data: { success, data: <载荷> } }
 *
 * 只解一层会把**内层信封**当载荷用。实测后果（2026-10-16）：
 *   · `lan_get_all_unread_counts` → keys "success"/"data" 被当成 peerId，
 *     会话列表冒出两个假用户；
 *   · `lan_get_unread_count` → 返回对象而非其声明的 number；
 *   · `lan_check_network_permission` → 权限正常也判失败（误报"检测异常"）。
 *
 * 同时兼容**单层**（如 `lan_get_peer_remarks` 的 `{data:{remarks}}`），
 * 调用方无需知道具体命令属于哪一种。
 * 规则：传入 `res.data`；若它自身是"带对象型 data 字段的对象"则下钻一层。
 */
function unwrapLanPayload(outer: any): any {
  if (outer && typeof outer === 'object' && !Array.isArray(outer)
    && (outer as any).data && typeof (outer as any).data === 'object') {
    return (outer as any).data
  }
  return outer
}

export function useLanAPI() {
  return {
    lanSetStatus: async (status: string): Promise<void> => {
      await tauriInvoke('lan_set_status', { status })
    },
    lanRefreshDiscovery: async (): Promise<void> => {
      await tauriInvoke('lan_refresh_discovery')
    },
    /** 保证 LAN 服务在运行（断线/启动失败后的重连兜底） */
    lanStartIfStopped: async (): Promise<any> => {
      return await tauriInvoke<any>('lan_start_if_stopped')
    },
    lanGetUserInfo: async (): Promise<any> => {
      const res = await tauriInvoke<any>('lan_get_user_info')
      return res.success ? (res.data ?? {}) : {}
    },
    lanGetAllUnreadCounts: async (userId: string): Promise<Record<string, number>> => {
      const res = await tauriInvoke<any>('lan_get_all_unread_counts', { userId })
      if (res.success && res.data) {
        // Backend returns Record<peerId, { name, count }>; flatten to Record<peerId, number>
        // ★ 双层信封，必须用 unwrapLanPayload —— 否则 `res.data` 是内层信封
        //   `{success, data:{}}`，展开后 **keys 是 "success"/"data"**，
        //   会被当作 peerId 写进 unreadCounts / peerNameMap（假用户）。
        const data = unwrapLanPayload(res.data) as Record<string, { name?: string; count: number }>
        const result: Record<string, number> = {}
        for (const [peerId, info] of Object.entries(data)) {
          result[peerId] = info?.count ?? 0
        }
        return result
      }
      return {}
    },
    lanGetStatus: async (): Promise<any> => {
      const res = await tauriInvoke<any>('lan_get_status')
      return res.success ? (res.data ?? {}) : {}
    },
    lanGetNetworkInfo: async (): Promise<any> => {
      const res = await tauriInvoke<any>('lan_get_network_info')
      return res.success ? (res.data ?? {}) : {}
    },
    lanGetReceivePath: async (): Promise<string> => {
      const res = await tauriInvoke<string>('lan_get_receive_path')
      return res.success ? (res.data ?? '') : ''
    },
    lanGetPeers: async (): Promise<any[]> => {
      const res = await tauriInvoke<any[]>('lan_get_peers')
      return res.success ? (res.data ?? []) : []
    },
    lanSetNickName: async (name: string): Promise<void> => {
      await tauriInvoke('lan_set_nick_name', { name })
    },
    lanSetAvatar: async (avatar: string): Promise<void> => {
      await tauriInvoke('lan_set_avatar', { avatar })
    },
    lanSetPeerRemark: async (peerId: string, remark: string): Promise<void> => {
      await tauriInvoke('lan_set_peer_remark', { peerId, remark })
    },
    lanGetPeerRemarks: async (): Promise<Record<string, string>> => {
      const res = await tauriInvoke<any>('lan_get_peer_remarks')
      return !!res.success && res.data ? (res.data.remarks ?? {}) : {}
    },
    /** 查看局域网/IM 相关目录占用（只统计，不删除） */
    lanGetStorageUsage: async (): Promise<any> => {
      const res = await tauriInvoke<any>('lan_get_storage_usage')
      if (!res.success) throw new Error(res.error || '读取存储占用失败')
      return res.data ?? {}
    },
    /** 清理 tmp 与未引用的旧头像（**不会碰用户收到的文件**） */
    lanCleanupStorage: async (tmpMaxAgeHours: number): Promise<any> => {
      const res = await tauriInvoke<any>('lan_cleanup_storage', { tmpMaxAgeHours })
      if (!res.success) throw new Error(res.error || '清理失败')
      return res.data ?? {}
    },
    lanUploadAvatar: async (filePath: string): Promise<{ path: string; fullPath: string }> => {
      const res = await tauriInvoke<any>('lan_upload_avatar', { filePath })
      // ★ 双层信封（core 返回 `{success,data:{path,fullPath}}`，Web 再包一层）：
      //   原实现 `return res.data` 会把**内层信封**当结果给调用方，
      //   调用方读 `.path` 得 undefined。错误同理取不到（真错在内层）。
      const data = unwrapLanPayload(res.data)
      if (res.success && data && (data as any).success !== false) {return data as any}
      throw new Error((data as any)?.error || res.error || '上传失败')
    },
    lanGetAvatarPath: async (avatar: string): Promise<{ isEmoji: boolean; path: string }> => {
      const res = await tauriInvoke<any>('lan_get_avatar_path', { avatar })
      // ★ 双层信封：实测 `{success,data:{success,data:{isEmoji,path}}}`。
      //   原实现返回内层信封 → 调用方读 `.path` 与 `.isEmoji` **都是 undefined**，
      //   且兜底分支（res.data 为空时才走）不触发，所以连兜底都救不了。
      const data = unwrapLanPayload(res.data)
      if (res.success && data && (data as any).success !== false) {return data as any}
      return { isEmoji: true, path: avatar }
    },
    lanShowOpenDialogForDirs: async (): Promise<{ filePaths: string[]; canceled: boolean }> => {
      const selected = await open({
        directory: true,
        multiple: false,
        title: '选择文件保存目录',
      })
      if (!selected) {return { filePaths: [], canceled: true }}
      const paths = Array.isArray(selected) ? selected : [selected]
      return { filePaths: paths, canceled: false }
    },
    lanSetReceivePath: async (path: string): Promise<void> => {
      await tauriInvoke('lan_set_receive_path', { path })
    },
    lanGetFileTransferHistory: async (): Promise<any[]> => {
      const res = await tauriInvoke<any[]>('lan_get_file_transfer_history')
      return res.success ? (res.data ?? []) : []
    },
    lanGetLogs: async (): Promise<any[]> => {
      const res = await tauriInvoke<any[]>('lan_get_logs')
      return res.success ? (res.data ?? []) : []
    },
    lanGetUnreadCount: async (peerId: string): Promise<number> => {
      const res = await tauriInvoke<any>('lan_get_unread_count', { peerId })
      if (!res.success) {return 0}
      // ★ 双层信封，且载荷是 `{count}` —— 原实现把内层**信封对象**
      //   当 number 返回（声明也是 number），调用方拿到的是对象。
      const c = (unwrapLanPayload(res.data) as any)?.count
      return typeof c === 'number' ? c : 0
    },
    lanMarkMessagesRead: async (peerId: string): Promise<void> => {
      await tauriInvoke('lan_mark_messages_read', { peerId })
    },
    // ── 新增 LAN 方法 ──
    lanStop: async (): Promise<void> => {
      await tauriInvoke('lan_stop')
    },
    lanGetMessagesBetween: async (userId1: string, userId2: string, limit: number, offset: number): Promise<any[]> => {
      const res = await tauriInvoke<any>('lan_get_messages_between', { userId1, userId2, limit, offset })
      if (res.success && res.data) {
        return res.data as any[]
      }
      // ★ 不要把「读取失败」伪装成「没有消息」。
      //   历史教训（2026-11-26）：新装库的 chat_messages.progress 是 REAL、
      //   Rust 侧按 i64 解码报错，这里直接 `return []` 吞掉 → 对话框永久空白，
      //   而且调用方的 catch 成了死代码，缺陷潜伏数月无人发现。
      //   现在：抛错让调用方显示错误并保留原有列表，而不是清空成空对话。
      throw new Error(res.error || '读取聊天记录失败')
    },
    lanSendMessage: async (peerId: string, content: string): Promise<any> => {
      const res = await tauriInvoke<any>('lan_send_message', { peerId, content })
      // ★ 双层信封：**真正的成败在内层**。
      //   实测（2026-10-16）：对不存在的 peer，outer 是
      //   `{success:true, data:{success:false, error:"Peer not found"}}` ——
      //   原实现读 outer.success → **恒 true**，且 `res.data?.sent` 恒 undefined；
      //   `res.error` 也是 undefined（真正的错误在内层）。
      //   于是 ChatPanel 把**发送失败**的消息照常加进 UI，
      //   用户以为已送达，对方永远收不到（且无任何提示）。
      //   同时 ChatPanel 读取的 `queued`/`incompatibleVersion`
      //   在 core 的发送响应里**根本不存在**（那些分支是死的）；这里把内层 error 透传后，失败至少能被感知。
      //
      // ★ `messageId` 自 2026-11-10 起由后端回传（`send_message` 返回落库 id）。
      //   历史实现只在**接收**事件里有 messageId，发送侧没有 → 前端乐观消息只能用
      //   随机 id，与数据库行对不上，兜底增量刷新会把同一行再插一条（发出后回显两条）。
      const data = unwrapLanPayload(res.data)
      const ok = !!res.success && (data as any)?.success !== false && (data as any)?.sent === true
      return {
        success: ok,
        sent: ok,
        messageId: ok ? ((data as any)?.messageId as string | undefined) : undefined,
        error: ok ? undefined : ((data as any)?.error || res.error || '消息发送失败'),
      }
    },
    lanSendFile: async (peerId: string, filePath: string, fileName: string, resumeOffset = 0, fileId?: string): Promise<any> => {
      const res = await tauriInvoke<any>('lan_send_file', { peerId, filePath, fileName, resumeOffset, fileId })
      return res.success ? res.data : { success: false, error: res.error }
    },
    lanOnMessage: async (handler: (data: any) => void) => {
      return listen('lan-message-received', (event) => handler(event.payload))
    },
    lanOnFileTransferStarted: async (handler: (data: any) => void) => {
      return listen('lan-file-transfer-started', (event) => handler(event.payload))
    },
    lanOnFileTransferProgress: async (handler: (data: any) => void) => {
      return listen('lan-file-transfer-progress', (event) => handler(event.payload))
    },
    lanOnFileTransferCompleted: async (handler: (data: any) => void) => {
      return listen('lan-file-transfer-completed', (event) => handler(event.payload))
    },
    lanOnFileTransferError: async (handler: (data: any) => void) => {
      return listen('lan-file-transfer-error', (event) => handler(event.payload))
    },
    lanOnFileReceived: async (handler: (data: any) => void) => {
      return listen('lan-file-received', (event) => handler(event.payload))
    },
    lanOnTaskAssigned: async (handler: (data: any) => void) => {
      return listen('lan-task-assigned', (event) => handler(event.payload))
    },
    lanAssignTask: async (peerId: string, task: string): Promise<void> => {
      await tauriInvoke('lan_assign_task', { peerId, task })
    },
    lanSyncTaskStatus: async (taskJson: string): Promise<void> => {
      await tauriInvoke('lan_sync_task_status', { taskJson })
    },
    lanBroadcastMessage: async (message: string): Promise<void> => {
      await tauriInvoke('lan_broadcast_message', { message })
    },
    lanBroadcastTaskUpdate: async (task: string): Promise<void> => {
      await tauriInvoke('lan_broadcast_task_update', { task })
    },
    lanBroadcastTaskStatusChange: async (task: string): Promise<void> => {
      await tauriInvoke('lan_broadcast_task_status_change', { task })
    },
    lanBroadcastTaskComment: async (data: string): Promise<void> => {
      await tauriInvoke('lan_broadcast_task_comment', { data })
    },
    lanBroadcastCollaborationStarted: async (data: string): Promise<void> => {
      await tauriInvoke('lan_broadcast_collaboration_started', { data })
    },
    lanBroadcastCollaborationEnded: async (data: string): Promise<void> => {
      await tauriInvoke('lan_broadcast_collaboration_ended', { data })
    },
    lanScreenshot: async (): Promise<any> => {
      const res = await tauriInvoke<any>('lan_screenshot')
      // ★ 双层信封（同上）—— 消费方要的是截图载荷，不是内层信封
      return res.success ? (unwrapLanPayload(res.data) ?? {}) : {}
    },
    lanSaveTempFile: async (base64Data: string, fileName: string): Promise<any> => {
      const res = await tauriInvoke<any>('lan_save_temp_file', { base64Data, fileName })
      return res.success ? (res.data ?? null) : null
    },
    lanLoadLocalFileAsBase64: async (filePath: string): Promise<string> => {
      const res = await tauriInvoke<any>('lan_load_local_file_as_base64', { filePath })
      return res.success ? (res.data ?? '') : ''
    },
    lanOpenFile: async (filePath: string): Promise<void> => {
      await tauriInvoke('lan_open_file', { filePath })
    },
    lanOpenFileFolder: async (filePath: string): Promise<void> => {
      await tauriInvoke('lan_open_file_folder', { filePath })
    },
    lanCheckNetworkPermission: async (): Promise<{ success: boolean; error?: string; kind?: string }> => {
      const res = await tauriInvoke<{ success?: boolean; data?: { granted?: boolean; error?: string; kind?: string } }>('lan_check_network_permission')
      if (!res.success) {
        return { success: false, error: res.error }
      }
      // ★ 该命令返回**双层信封**：`{success, data:{success, data:{granted}}}`
      //   （实测 2026-10-16：`{"success":true,"data":{"success":true,"data":{"granted":true}}}`）。
      //   原实现只解一层，`res.data.granted` 恒为 undefined →
      //   **权限正常时也判为失败** → 界面显示"网络权限检测异常" +
      //   后端英文原文 `UDP broadcast test failed`，而同一面板里
      //   局域网用户列表**明明工作正常**（能发现 2 台设备）。
      //   这与本会话修过的 sftp_get_downloads_dir / find_log_matches /
      //   lan_get_peer_remarks 属同一类缺陷，故这里同时兼容单层与双层。
      const data = unwrapLanPayload(res.data)
      const granted = data?.granted === true
      return { success: granted, error: granted ? undefined : (data?.error ?? 'UDP broadcast test failed'), kind: data?.kind }
    },
    lanGetPermissionStatus: async (): Promise<any> => {
      const res = await tauriInvoke<any>('lan_get_permission_status')
      // ★ 双层信封：消费方要的是 `{status, detail}` 载荷，不是内层信封
      return res.success ? (unwrapLanPayload(res.data) ?? {}) : {}
    },
    // ── LAN 事件监听 ──
    onLanMessage: async (handler: (payload: any) => void): Promise<UnlistenFn> => {
      return listen('lan-message-received', (event) => handler(event.payload))
    },
    onLanTaskAssigned: async (handler: (payload: any) => void): Promise<UnlistenFn> => {
      return listen('lan-task-assigned', (event) => handler(event.payload))
    },
    onLanTaskUpdated: async (handler: (payload: any) => void): Promise<UnlistenFn> => {
      return listen('lan-task-updated', (event) => handler(event.payload))
    },
    onLanTaskStatusChanged: async (handler: (payload: any) => void): Promise<UnlistenFn> => {
      return listen('lan-task-status-changed', (event) => handler(event.payload))
    },
    onLanTaskCommentAdded: async (handler: (payload: any) => void): Promise<UnlistenFn> => {
      return listen('lan-task-comment-added', (event) => handler(event.payload))
    },
    onLanCollaborationStarted: async (handler: (payload: any) => void): Promise<UnlistenFn> => {
      return listen('lan-collaboration-started', (event) => handler(event.payload))
    },
    onLanCollaborationEnded: async (handler: (payload: any) => void): Promise<UnlistenFn> => {
      return listen('lan-collaboration-ended', (event) => handler(event.payload))
    },
    onLanFileTransferStarted: async (handler: (payload: any) => void): Promise<UnlistenFn> => {
      return listen('lan-file-transfer-started', (event) => handler(event.payload))
    },
    onLanFileTransferProgress: async (handler: (payload: any) => void): Promise<UnlistenFn> => {
      return listen('lan-file-transfer-progress', (event) => handler(event.payload))
    },
    onLanFileTransferCompleted: async (handler: (payload: any) => void): Promise<UnlistenFn> => {
      return listen('lan-file-transfer-completed', (event) => handler(event.payload))
    },
    onLanFileTransferError: async (handler: (payload: any) => void): Promise<UnlistenFn> => {
      return listen('lan-file-transfer-error', (event) => handler(event.payload))
    },
    onLanFileReceived: async (handler: (payload: any) => void): Promise<UnlistenFn> => {
      return listen('lan-file-received', (event) => handler(event.payload))
    },
    dbRedisScanKeys: async (id: string, dbIndex: number, pattern: string, type?: string): Promise<any> => {
      const res = await tauriInvoke<any>('db_redis_scan_keys', { id, dbIndex, pattern, type: type ?? '*' })
      return !!res.success && res.data ? (res.data.keys ?? []) : []
    },
  }
}

// ============ 多用户 IM（服务器中转，跨网）============

export function useImAPI() {
  return {
    imGetUsers: async (): Promise<any[]> => {
      const res = await imInvoke<any>('im_get_users')
      // 后端返回 { success, data: { success, data:[{id,username,online}] } } → res.data.data
      return res.success ? (res.data?.data ?? []) : []
    },
    imGetConversations: async (): Promise<any[]> => {
      const res = await imInvoke<any>('im_get_conversations')
      // 后端返回 { success, data: { success, data:Imlist } } → res.data.data
      if (res.success && res.data) {
        return Array.isArray(res.data) ? res.data : (res.data.data ?? [])
      }
      // ★ 失败必须抛错，不能 return []。
      //   "读取失败"伪装成"没有会话"会让界面显示空白且无任何提示
      //   （2026-11-26：与 LAN 的 lanGetMessagesBetween 同一类缺陷）。
      throw new Error(res.error || '读取会话列表失败')
    },
    imGetMessages: async (conversationId: string, beforeId?: string, limit = 50): Promise<any> => {
      const res = await imInvoke<any>('im_get_messages', { conversationId, beforeId: beforeId ?? null, limit })
      // 后端返回 { success, data: { success, data:[...], hasMore } } → res.data.data / res.data.hasMore
      if (res.success && res.data) {
        return { messages: res.data.data ?? [], hasMore: res.data.hasMore ?? false }
      }
      // 同上：失败不能伪装成"没有消息"
      throw new Error(res.error || '读取聊天记录失败')
    },
    imSendMessage: async (toUserId: string, content: string): Promise<any> => {
      // 返回 { success, data: { success, message:{...}, receiverId,... } } → 展开 message
      const data = await imCall<any>('im_send_message', { toUserId, content })
      return data
    },
    imMarkRead: async (conversationId: string, upToMessageId: string): Promise<any> => {
      return imCall('im_mark_read', { conversationId, upToMessageId })
    },
    imGetOnlineUsers: async (): Promise<string[]> => {
      const res = await imInvoke<any>('im_get_online_users')
      if (!res.success) throw new Error(res.error || '读取在线用户失败')
      return res.data?.data ?? []
    },
    imSendFileStart: async (toUserId: string, fileName: string, fileSize: number, mime?: string): Promise<any> => {
      return imCall('im_send_file_start', { toUserId, fileName, fileSize, mime: mime ?? '' })
    },
    imSendFileChunk: async (fileId: string, index: number, chunkBase64: string): Promise<any> => {
      return imCall('im_send_file_chunk', { fileId, index, chunkBase64 })
    },
    imSendFileComplete: async (fileId: string, sha256: string): Promise<any> => {
      return imCall('im_send_file_complete', { fileId, sha256 })
    },
    imSendFileCancel: async (fileId: string): Promise<any> => {
      return imCall('im_send_file_cancel', { fileId })
    },
    imGetFile: async (fileId: string): Promise<any> => {
      return imCall('im_get_file', { fileId })
    },
    /** 接收文件到本地 im_received 目录（桌面端），返回 { path, fileName } */
    imReceiveToFile: async (fileId: string, fileName?: string): Promise<any> => {
      const r = await imCall<any>('im_receive_to_local', { fileId, fileName: fileName ?? '' })
      return (r as any)?.data ?? r ?? {}
    },
    // 事件监听（桌面端连本机 WS，Web 端走 WS 定向通道）
    imOnMessage: async (handler: (data: any) => void): Promise<() => void> => {
      return imListen('im:message', handler)
    },
    imOnFile: async (handler: (data: any) => void): Promise<() => void> => {
      return imListen('im:file', handler)
    },
    imOnRead: async (handler: (data: any) => void): Promise<() => void> => {
      return imListen('im:read', handler)
    },
    // ===== 身份管理（桌面端初始化向导用；Web 端身份=登录页账号）=====
    /** 桌面端是否有本机 IM 身份（token） */
    imHasIdentity: async (): Promise<boolean> => {
      if (!isTauri()) return !!getToken()
      // 桌面端：无 token 时先自动创建/登录默认身份（开箱即用），再判断
      const tok = await ensureImToken()
      return !!tok
    },
    /** 桌面端：登录已有身份 */
    imLogin: async (username: string, password: string): Promise<{ success: boolean; error?: string }> => {
      const base = await resolveImBase()
      if (!base) return { success: false, error: '本机内置 Web 服务未启动' }
      try {
        const login = await fetch(`${base}/api/auth/login`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ username, password }) }).then(r => r.json())
        if (login?.success && login.data?.token) {
          setImToken(login.data.token)
          return { success: true }
        }
        return { success: false, error: login?.error || '登录失败' }
      } catch (e) {
        return { success: false, error: e instanceof Error ? e.message : String(e) }
      }
    },
    /** 桌面端：退出当前 IM 身份（清 token） */
    imLogoutIdentity: async (): Promise<void> => {
      setImToken(null)
    },
    /** 当前 IM 身份（从 token 的 JWT sub 解析；桌面/Web 通用） */
    imCurrentUserId: async (): Promise<string> => {
      const tok = isTauri() ? getImToken() : getToken()
      if (!tok) return ''
      try {
        const payload = JSON.parse(atob(tok.split('.')[1]))
        return payload.sub ?? ''
      } catch {
        return ''
      }
    },
  }
}

// ============ Todo ============

export function useTodosAPI() {
  return {
    getAllTodos: async (): Promise<Todo[]> => {
      const res = await tauriInvoke<Todo[]>('get_all_todos')
      return res.success ? (res.data ?? []) : []
    },
    addTodo: async (todo: Partial<Todo>): Promise<Todo> => {
      const full = {
        id: todo.id ?? crypto.randomUUID(), text: todo.text ?? '',
        completed: todo.completed ?? false, priority: todo.priority ?? 'medium',
        dueDate: todo.dueDate ?? null, description: todo.description ?? '',
        tag: todo.tag ?? null, projectId: todo.projectId ?? null,
        orderNum: todo.orderNum ?? 0, assignedBy: todo.assignedTo ?? null,
        createdAt: todo.createdAt ?? new Date().toISOString(),
        updatedAt: todo.updatedAt ?? new Date().toISOString(),
      }
      const res = await tauriInvoke<Todo>('add_todo', { todo: full })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    updateTodo: async (todo: Partial<Todo>): Promise<Todo> => {
      const res = await tauriInvoke<Todo>('update_todo', { params: todo })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    deleteTodo: async (id: string): Promise<void> => {
      const res = await tauriInvoke<string>('delete_todo', { id })
      if (!res.success) {throw new Error(res.error)}
    },
    getAllTags: async (): Promise<Tag[]> => {
      const res = await tauriInvoke<Tag[]>('get_all_tags')
      return res.success ? (res.data ?? []) : []
    },
    addTag: async (name: string): Promise<Tag> => {
      const res = await tauriInvoke<Tag>('add_tag', { name })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    // ★ 形参是**标签名**（不是 id），发给后端的键必须是 `name`。
    //
    // 三端都以 name 为准：
    //   · 桌面端 `tauri/commands/todos.rs::delete_tag(name: String)`
    //   · Web     `dispatch.rs` 里 `arg_str(&args, "name")`
    //   · core    `logic::todo.rs::delete_tag(name)` → `WHERE tag = ?1`
    // 原先声明成 `(id: string)` 并发 `{ id }` → 两端都收不到 name，
    // **删除标签在桌面端与 Web 上都必然失败**（missing param: name）。
    // 唯一调用方 `useTodos.ts` 传的其实也是 name，所以是封装层写错了。
    // （2026-10-15 由「运行时参数探测」发现：空参调后端拿到它要求的键名，
    //   再与前端实际发送的键比对，全站扫出这一处。）
    deleteTag: async (name: string): Promise<void> => {
      const res = await tauriInvoke<string>('delete_tag', { name })
      if (!res.success) {throw new Error(res.error)}
    },
    addSubtask: async (subtask: Partial<Subtask>): Promise<Subtask> => {
      const full = {
        id: subtask.id ?? crypto.randomUUID(), todoId: subtask.todoId ?? '',
        text: subtask.text ?? '', completed: subtask.completed ?? false,
        orderNum: subtask.orderNum ?? 0,
        createdAt: subtask.createdAt ?? new Date().toISOString(),
        updatedAt: subtask.updatedAt ?? new Date().toISOString(),
      }
      const res = await tauriInvoke<Subtask>('add_subtask', { subtask: full })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    updateSubtask: async (subtask: Partial<Subtask>): Promise<Subtask> => {
      const res = await tauriInvoke<Subtask>('update_subtask', subtask)
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    deleteSubtask: async (id: string): Promise<void> => {
      const res = await tauriInvoke<string>('delete_subtask', { id })
      if (!res.success) {throw new Error(res.error)}
    },
    getSubtasksForTodo: async (todoId: string): Promise<Subtask[]> => {
      const res = await tauriInvoke<Subtask[]>('get_subtasks_for_todo', { todoId })
      return res.success ? (res.data ?? []) : []
    },
  }
}

// ============ 笔记 ============

export function useNotesAPI() {
  return {
    getAllNotes: async (): Promise<Note[]> => {
      const res = await tauriInvoke<Note[]>('get_all_notes')
      return res.success ? (res.data ?? []) : []
    },
    addNote: async (note: Partial<Note>): Promise<Note> => {
      const full = {
        id: note.id ?? crypto.randomUUID(), title: note.title ?? '',
        content: note.content ?? '', groupId: note.groupId ?? null,
        createdAt: note.createdAt ?? new Date().toISOString(),
        updatedAt: note.updatedAt ?? new Date().toISOString(),
      }
      const res = await tauriInvoke<Note>('add_note', { note: full })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    updateNote: async (id: string, updates: Partial<Note>): Promise<Note> => {
      const res = await tauriInvoke<Note>('update_note', { id, updates })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    deleteNote: async (id: string): Promise<void> => {
      const res = await tauriInvoke<string>('delete_note', { id })
      if (!res.success) {throw new Error(res.error)}
    },
    getAllNoteGroups: async (): Promise<NoteGroup[]> => {
      const res = await tauriInvoke<NoteGroup[]>('get_all_note_groups')
      return res.success ? (res.data ?? []) : []
    },
    addNoteGroup: async (group: Partial<NoteGroup>): Promise<NoteGroup> => {
      const full = {
        id: group.id ?? crypto.randomUUID(), name: group.name ?? '',
        createdAt: group.createdAt ?? new Date().toISOString(),
        updatedAt: group.updatedAt ?? new Date().toISOString(),
      }
      const res = await tauriInvoke<NoteGroup>('add_note_group', { group: full })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    updateNoteGroup: async (id: string, updates: Partial<NoteGroup>): Promise<NoteGroup> => {
      const res = await tauriInvoke<NoteGroup>('update_note_group', { id, updates })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    deleteNoteGroup: async (id: string): Promise<void> => {
      const res = await tauriInvoke<string>('delete_note_group', { id })
      if (!res.success) {throw new Error(res.error)}
    },
  }
}

// ============ 周报 ============

export function useWeeklyAPI() {
  return {
    getWeeklyReports: async (): Promise<WeeklyReport[]> => {
      // 后端签名 limit: usize（必填），传固定上限拉最近 50 条
      const res = await tauriInvoke<WeeklyReport[]>('get_weekly_reports', { limit: 50 })
      return res.success ? (res.data ?? []) : []
    },
    getWeeklyReport: async (id: string): Promise<WeeklyReport | null> => {
      // 后端 id: i64，传数字
      const res = await tauriInvoke<WeeklyReport | null>('get_weekly_report', { id: Number(id) })
      return res.success ? (res.data ?? null) : null
    },
    saveWeeklyReport: async (report: Partial<WeeklyReport>): Promise<WeeklyReport> => {
      const full = {
        id: report.id ?? crypto.randomUUID(), weekStart: report.weekStart ?? '',
        weekEnd: report.weekEnd ?? '', content: report.content ?? '',
        createdAt: report.createdAt ?? new Date().toISOString(),
        updatedAt: report.updatedAt ?? new Date().toISOString(),
      }
      const res = await tauriInvoke<WeeklyReport>('save_weekly_report', { report: full })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
  }
}

// ============ MFA ============

export function useMfaAPI() {
  return {
    getAllMfaSecrets: async (): Promise<MfaSecret[]> => {
      const res = await tauriInvoke<MfaSecret[]>('get_all_mfa_secrets')
      return res.success ? (res.data ?? []) : []
    },
    addMfaSecret: async (secret: Partial<MfaSecret>): Promise<MfaSecret> => {
      const full = {
        id: secret.id ?? crypto.randomUUID(), name: secret.name ?? '',
        secret: secret.secret ?? '', issuer: secret.issuer ?? null,
        account: secret.account ?? null,
        algorithm: secret.algorithm ?? 'SHA1', digits: secret.digits ?? 6,
        period: secret.period ?? 30,
        createdAt: secret.createdAt ?? new Date().toISOString(),
        updatedAt: secret.updatedAt ?? new Date().toISOString(),
      }
      const res = await tauriInvoke<MfaSecret>('add_mfa_secret', { secret: full })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    updateMfaSecret: async (id: string, updates: Partial<MfaSecret>): Promise<MfaSecret> => {
      const res = await tauriInvoke<MfaSecret>('update_mfa_secret', { id, updates })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    deleteMfaSecret: async (id: string): Promise<void> => {
      const res = await tauriInvoke<string>('delete_mfa_secret', { id })
      if (!res.success) {throw new Error(res.error)}
    },
    generateTotp: async (secret: string, digits?: number, period?: number, algorithm?: string): Promise<string> => {
      const res = await tauriInvoke<any>('generate_totp', { secret, digits: digits ?? 6, period: period ?? 30, algorithm: algorithm ?? 'SHA1' })
      // 后端返回 { code, remaining, algorithm }，取 code 字段
      return res.success ? (res.data && typeof res.data === 'object' ? String(res.data.code ?? '') : '') : ''
    },
  }
}

// ============ 记账 ============

export function useAccountingAPI() {
  return {
    getAccountingRecords: async (params?: Record<string, unknown>): Promise<{ records: AccountingRecord[], total: number }> => {
      const res = await tauriInvoke<{ records: AccountingRecord[], total: number }>('get_accounting_records', { params: params ?? {} })
      return res.success ? (res.data ?? { records: [], total: 0 }) : { records: [], total: 0 }
    },
    addAccountingRecord: async (record: Partial<AccountingRecord>): Promise<AccountingRecord> => {
      // 直接透传 record，仅补全必需默认值，不重新拣选字段
      // 后端读取的字段名是 snake_case（invoice_number, tax_amount 等），
      // useAccountingBook.saveRecord 传进来的也是 snake_case，所以不能转换
      const full = {
        id: record.id ?? crypto.randomUUID(),
        date: record.date ?? new Date().toISOString().slice(0, 10),
        type: record.type ?? 'expense',
        category: record.category ?? '',
        amount: record.amount ?? 0,
        description: record.description ?? '',
        status: record.status ?? 'completed',
        createdAt: record.createdAt ?? new Date().toISOString(),
        updatedAt: record.updatedAt ?? new Date().toISOString(),
        // 以下字段原样透传（兼容 snake_case 和 camelCase 两种命名）
        entity: (record as any).entity,
        project: (record as any).project,
        supplier: (record as any).supplier,
        invoice_number: (record as any).invoice_number ?? (record as any).invoiceNumber,
        tax_amount: (record as any).tax_amount ?? (record as any).taxAmount,
        payment_method: (record as any).payment_method ?? (record as any).paymentMethod,
        approver: (record as any).approver,
        voucher_number: (record as any).voucher_number ?? (record as any).voucherNumber,
        attachments_json: (record as any).attachments_json ?? (record as any).attachmentsJson,
        receipt_path: (record as any).receipt_path ?? (record as any).receiptPath,
        receipt_type: (record as any).receipt_type ?? (record as any).receiptType,
        attachmentPath: (record as any).attachmentPath,
        createdBy: (record as any).createdBy,
      }
      const res = await tauriInvoke<AccountingRecord>('add_accounting_record', { record: full })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    updateAccountingRecord: async (id: string, updates: Partial<AccountingRecord>): Promise<AccountingRecord> => {
      const res = await tauriInvoke<AccountingRecord>('update_accounting_record', { id, updates })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    deleteAccountingRecord: async (id: string): Promise<void> => {
      const res = await tauriInvoke<string>('delete_accounting_record', { id })
      if (!res.success) {throw new Error(res.error)}
    },
    getAccountingCategories: async (): Promise<AccountingCategory[]> => {
      const res = await tauriInvoke<AccountingCategory[]>('get_accounting_categories')
      return res.success ? (res.data ?? []) : []
    },
    addAccountingCategory: async (cat: Partial<AccountingCategory>): Promise<AccountingCategory> => {
      const full = {
        id: cat.id ?? crypto.randomUUID(), name: cat.name ?? '',
        type: cat.type ?? 'expense', color: cat.color ?? '#6c63ff',
        icon: cat.icon ?? '',
        createdAt: cat.createdAt ?? new Date().toISOString(),
        updatedAt: cat.updatedAt ?? new Date().toISOString(),
      }
      const res = await tauriInvoke<AccountingCategory>('add_accounting_category', { category: full })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    updateAccountingCategory: async (id: string, updates: Partial<AccountingCategory>): Promise<AccountingCategory> => {
      const res = await tauriInvoke<AccountingCategory>('update_accounting_category', { id, updates })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    deleteAccountingCategory: async (id: string): Promise<void> => {
      const res = await tauriInvoke<string>('delete_accounting_category', { id })
      if (!res.success) {throw new Error(res.error)}
    },
    getAccountingStats: async (params?: Record<string, unknown>): Promise<any> => {
      const res = await tauriInvoke<any>('get_accounting_stats', { params: params ?? {} })
      return res.success ? (res.data ?? {}) : {}
    },
    getAccountingTrend: async (months?: number): Promise<any> => {
      const res = await tauriInvoke<any>('get_accounting_trend', { months: months ?? 12 })
      return res.success ? (res.data ?? []) : []
    },
    getBudgets: async (): Promise<Budget[]> => {
      const res = await tauriInvoke<Budget[]>('get_budgets')
      return res.success ? (res.data ?? []) : []
    },
    addBudget: async (budget: Partial<Budget>): Promise<Budget> => {
      const full = {
        category: budget.category ?? '',
        amount: budget.amount ?? 0,
      }
      const res = await tauriInvoke<Budget>('add_budget', { budget: full })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    updateBudget: async (id: string, updates: Partial<Budget>): Promise<Budget> => {
      const res = await tauriInvoke<Budget>('update_budget', { id, updates })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    deleteBudget: async (id: string): Promise<void> => {
      const res = await tauriInvoke<string>('delete_budget', { id })
      if (!res.success) {throw new Error(res.error)}
    },
    checkBudgetAlerts: async (): Promise<any> => {
      const res = await tauriInvoke<any>('check_budget_alerts')
      return res.success ? (res.data ?? {}) : {}
    },
    getTemplates: async (): Promise<any> => {
      const res = await tauriInvoke<any>('get_templates')
      return res.success ? (res.data ?? []) : []
    },
    addTemplate: async (template: Record<string, unknown>): Promise<any> => {
      const res = await tauriInvoke<any>('add_template', { template })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    updateTemplate: async (id: string, updates: Record<string, unknown>): Promise<any> => {
      const res = await tauriInvoke<any>('update_template', { id, updates })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    deleteTemplate: async (id: string): Promise<void> => {
      const res = await tauriInvoke<string>('delete_template', { id })
      if (!res.success) {throw new Error(res.error)}
    },
    useTemplate: async (id: string): Promise<any> => {
      const res = await tauriInvoke<any>('use_template', { id })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    uploadAccountingReceipt: async (name: string, data: string): Promise<any> => {
      const res = await tauriInvoke<any>('upload_accounting_receipt', { fileName: name, base64Data: data })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    getAccountingReceiptFile: async (filePath: string): Promise<any> => {
      const res = await tauriInvoke<any>('get_accounting_receipt_file', { filePath })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    exportAccountingCSV: async (params?: Record<string, unknown>): Promise<any> => {
      const res = await tauriInvoke<any>('export_accounting_csv', { params: params ?? {} })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
  }
}

// ============ 日志 ============

export function useLogsAPI() {
  return {
    getLogPresets: async (): Promise<LogPreset[]> => {
      const res = await tauriInvoke<LogPreset[]>('get_log_presets')
      return res.success ? (res.data ?? []) : []
    },
    addLogPreset: async (preset: Partial<LogPreset>): Promise<LogPreset> => {
      const full = {
        id: preset.id ?? crypto.randomUUID(), name: preset.name ?? '',
        path: preset.path ?? '', description: preset.description ?? '',
        createdAt: preset.createdAt ?? new Date().toISOString(),
        updatedAt: preset.updatedAt ?? new Date().toISOString(),
      }
      const res = await tauriInvoke<LogPreset>('add_log_preset', { preset: full })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    updateLogPreset: async (id: string, updates: Partial<LogPreset>): Promise<LogPreset> => {
      const res = await tauriInvoke<LogPreset>('update_log_preset', { id, updates })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    deleteLogPreset: async (id: string): Promise<void> => {
      const res = await tauriInvoke<string>('delete_log_preset', { id })
      if (!res.success) {throw new Error(res.error)}
    },
    logSearch: async (params: { query?: string; presetId?: string; lines?: number; date?: string; days?: number; summary?: boolean }): Promise<any> => {
      const res = await tauriCall<any>('log_search', {
        presetId: params.presetId,
        keyword: params.query,
        lines: params.lines ?? 50,
        date: params.date || null,
        days: params.days ?? null,
        summary: params.summary ?? false,
      })
      return res
    },
    logTail: async (params: { preset_id: string; lines?: number }): Promise<any> => {
      const res = await tauriCall<any>('log_tail', {
        presetId: params.preset_id,
        lines: params.lines ?? 100
      })
      return res
    },
    logsLoadMore: async (params: { streamId: string; presetId: string; currentCount: number; batchSize?: number }): Promise<any> => {
      const res = await tauriCall<any>('logs_load_more', {
        streamId: params.streamId,
        presetId: params.presetId,
        currentCount: params.currentCount,
        batchSize: params.batchSize ?? 500,
      })
      return res
    },
  }
}

// ============ Nginx ============

export function useNginxAPI() {
  return {
    // Presets
    getNginxPresets: async (): Promise<any> => tauriCall('get_all_nginx_presets'),
    addNginxPreset: async (preset: any): Promise<any> => tauriCall('add_nginx_preset', { preset }),
    updateNginxPreset: async (preset: any): Promise<any> => tauriCall('update_nginx_preset', { preset }),
    deleteNginxPreset: async (id: string): Promise<any> => tauriCall('delete_nginx_preset', { id }),
    // Config
    fetchNginxConfig: async (serverId: string, configPath: string): Promise<any> => tauriCall('fetch_nginx_config', { serverId, configPath }),
    testNginxConfig: async (serverId: string, configPath: string): Promise<any> => tauriCall('test_nginx_config', { serverId, configPath }),
    testNginxConfigContent: async (serverId: string, configPath: string, content: string): Promise<any> => tauriCall('test_nginx_config_content', { serverId, configPath, content }),
    deployNginxConfig: async (serverId: string, configPath: string, content: string, comment: string, confirmed?: boolean): Promise<any> => tauriCall('deploy_nginx_config', { serverId, configPath, content, comment, confirmed: confirmed || undefined }),
    getNginxConfigVersions: async (presetId: string): Promise<any> => tauriCall('get_nginx_config_versions', { presetId }),
    saveNginxConfigVersion: async (version: any): Promise<any> => tauriCall('save_nginx_config_version', { version }),
    setActiveNginxVersion: async (presetId: string, versionId: string): Promise<any> => tauriCall('set_active_nginx_version', { presetId, versionId }),
    generateNginxConfig: async (presetId: string): Promise<any> => tauriCall('generate_nginx_config', { presetId }),
    generateNginxConfigDecomposed: async (presetId: string): Promise<any> => tauriCall('generate_nginx_config_decomposed', { presetId }),
    previewNginxServer: async (presetId: string, server: any, locations: any[]): Promise<any> => tauriCall('preview_nginx_server', { presetId, server, locations }),
    deployNginxConfigDecomposed: async (serverId: string, configPath: string, mainContent: string, subFiles: Array<{filename: string, content: string}>, comment: string, confirmed?: boolean): Promise<any> =>
      tauriCall('deploy_nginx_config_decomposed', { serverId, configPath, mainContent, subFiles, comment, confirmed: confirmed || undefined }),
    // Servers
    getServersByPreset: async (presetId: string): Promise<any> => tauriCall('get_servers_by_preset', { presetId }),
    addNginxServer: async (server: any): Promise<any> => tauriCall('add_nginx_server', { server }),
    updateNginxServer: async (server: any): Promise<any> => tauriCall('update_nginx_server', { server }),
    deleteNginxServer: async (id: string): Promise<any> => tauriCall('delete_nginx_server', { id }),
    // Locations
    getLocationsByServer: async (serverId: string): Promise<any> => tauriCall('get_locations_by_server', { serverId }),
    addNginxLocation: async (location: any): Promise<any> => tauriCall('add_nginx_location', { location }),
    updateNginxLocation: async (location: any): Promise<any> => tauriCall('update_nginx_location', { location }),
    deleteNginxLocation: async (id: string): Promise<any> => tauriCall('delete_nginx_location', { id }),
    // Upstreams
    getUpstreamsByPreset: async (presetId: string): Promise<any> => tauriCall('get_upstreams_by_preset', { presetId }),
    addNginxUpstream: async (upstream: any): Promise<any> => tauriCall('add_nginx_upstream', { upstream }),
    updateNginxUpstream: async (upstream: any): Promise<any> => tauriCall('update_nginx_upstream', { upstream }),
    deleteNginxUpstream: async (id: string): Promise<any> => tauriCall('delete_nginx_upstream', { id }),
    // Upstream Servers
    getUpstreamServers: async (upstreamId: string): Promise<any> => tauriCall('get_upstream_servers', { upstreamId }),
    addNginxUpstreamServer: async (upstreamServer: any): Promise<any> => tauriCall('add_nginx_upstream_server', { upstreamServer }),
    updateNginxUpstreamServer: async (upstreamServer: any): Promise<any> => tauriCall('update_nginx_upstream_server', { upstreamServer }),
    deleteNginxUpstreamServer: async (id: string): Promise<any> => tauriCall('delete_nginx_upstream_server', { id }),
    // HTTP Params
    getHttpParamsByPreset: async (presetId: string): Promise<any> => tauriCall('get_http_params_by_preset', { presetId }),
    addNginxHttpParam: async (param: any): Promise<any> => tauriCall('add_nginx_http_param', { param }),
    updateNginxHttpParam: async (param: any): Promise<any> => tauriCall('update_nginx_http_param', { param }),
    deleteNginxHttpParam: async (id: string): Promise<any> => tauriCall('delete_nginx_http_param', { id }),
    // Streams
    getStreamsByPreset: async (presetId: string): Promise<any> => tauriCall('get_streams_by_preset', { presetId }),
    addNginxStream: async (stream: any): Promise<any> => tauriCall('add_nginx_stream', { stream }),
    updateNginxStream: async (stream: any): Promise<any> => tauriCall('update_nginx_stream', { stream }),
    deleteNginxStream: async (id: string): Promise<any> => tauriCall('delete_nginx_stream', { id }),
    // Certs
    getCertsByPreset: async (presetId: string): Promise<any> => tauriCall('get_certs_by_preset', { presetId }),
    addNginxCert: async (cert: any): Promise<any> => tauriCall('add_nginx_cert', { cert }),
    updateNginxCert: async (cert: any): Promise<any> => tauriCall('update_nginx_cert', { cert }),
    deleteNginxCert: async (id: string): Promise<any> => tauriCall('delete_nginx_cert', { id }),
    // Templates
    getTemplatesByPreset: async (presetId: string): Promise<any> => tauriCall('get_templates_by_preset', { presetId }),
    addNginxTemplate: async (template: any): Promise<any> => tauriCall('add_nginx_template', { template }),
    updateNginxTemplate: async (template: any): Promise<any> => tauriCall('update_nginx_template', { template }),
    deleteNginxTemplate: async (id: string): Promise<any> => tauriCall('delete_nginx_template', { id }),
    // Basic Settings (key-value)
    getBasicSettings: async (presetId: string): Promise<any> => tauriCall('get_basic_settings', { presetId }),
    saveBasicSettings: async (presetId: string, settings: any[]): Promise<any> => tauriCall('save_basic_settings', { presetId, settings }),
    // Params
    getParamsByPreset: async (presetId: string): Promise<any> => tauriCall('get_params_by_preset', { presetId }),
    addNginxParam: async (param: any): Promise<any> => tauriCall('add_nginx_param', { param }),
    updateNginxParam: async (param: any): Promise<any> => tauriCall('update_nginx_param', { param }),
    deleteNginxParam: async (id: string): Promise<any> => tauriCall('delete_nginx_param', { id }),
    // Deny/Allow
    getDenyAllowsByPreset: async (presetId: string): Promise<any> => tauriCall('get_deny_allows_by_preset', { presetId }),
    addNginxDenyAllow: async (denyAllow: any): Promise<any> => tauriCall('add_nginx_deny_allow', { denyAllow }),
    updateNginxDenyAllow: async (denyAllow: any): Promise<any> => tauriCall('update_nginx_deny_allow', { denyAllow }),
    deleteNginxDenyAllow: async (id: string): Promise<any> => tauriCall('delete_nginx_deny_allow', { id }),
    // Passwords
    getPasswordsByPreset: async (presetId: string): Promise<any> => tauriCall('get_passwords_by_preset', { presetId }),
    addNginxPassword: async (password: any): Promise<any> => tauriCall('add_nginx_password', { password }),
    updateNginxPassword: async (password: any): Promise<any> => tauriCall('update_nginx_password', { password }),
    deleteNginxPassword: async (id: string): Promise<any> => tauriCall('delete_nginx_password', { id }),
    // Import config
    importNginxConfig: async (presetId: string, configText: string): Promise<any> => tauriCall('import_nginx_config', { presetId, configText }),
    getNginxPresetStats: async (presetId: string): Promise<any> => tauriCall('get_nginx_preset_stats', { presetId }),
    // 多服务器同步（一键同步）
    getNginxPresetTargets: async (presetId: string): Promise<any> => tauriCall('get_nginx_preset_targets', { presetId }),
    setNginxPresetTargets: async (presetId: string, targets: Array<{ id?: string; serverId: string; configPath?: string; sort?: number }>): Promise<any> =>
      tauriCall('set_nginx_preset_targets', { presetId, targets }),
    syncNginxPresetToServers: async (presetId: string, content: string, comment: string, confirmed?: boolean): Promise<any> =>
      tauriCall('sync_nginx_preset_to_servers', { presetId, content, comment, confirmed: confirmed || undefined }),
    syncNginxPresetDecomposed: async (presetId: string, mainContent: string, subFiles: Array<{filename: string; content: string}>, comment: string, confirmed?: boolean): Promise<any> =>
      tauriCall('sync_nginx_preset_decomposed', { presetId, mainContent, subFiles, comment, confirmed: confirmed || undefined }),
    // ACME 证书
    detectAcmeSh: async (serverId: string): Promise<any> => tauriCall('detect_acme_sh', { serverId }),
    issueNginxCert: async (certId: string): Promise<any> => tauriCall('issue_nginx_cert', { certId }),
    renewNginxCert: async (certId: string): Promise<any> => tauriCall('renew_nginx_cert', { certId }),
    // 静态站点目录（www）
    getWwwDirsByPreset: async (presetId: string): Promise<any> => tauriCall('get_www_dirs_by_preset', { presetId }),
    addNginxWwwDir: async (item: any): Promise<any> => tauriCall('add_nginx_www_dir', { item }),
    updateNginxWwwDir: async (item: any): Promise<any> => tauriCall('update_nginx_www_dir', { item }),
    deleteNginxWwwDir: async (id: string): Promise<any> => tauriCall('delete_nginx_www_dir', { id }),
    uploadNginxWwwDir: async (id: string, localDir: string): Promise<any> => tauriCall('upload_nginx_www_dir', { id, localDir }),
    cleanNginxWwwDir: async (id: string): Promise<any> => tauriCall('clean_nginx_www_dir', { id }),
    // nginx 日志登记
    getNginxLogsByPreset: async (presetId: string): Promise<any> => tauriCall('get_nginx_logs_by_preset', { presetId }),
    addNginxLog: async (item: any): Promise<any> => tauriCall('add_nginx_log', { item }),
    updateNginxLog: async (item: any): Promise<any> => tauriCall('update_nginx_log', { item }),
    deleteNginxLog: async (id: string): Promise<any> => tauriCall('delete_nginx_log', { id }),
    resolveNginxLogServer: async (id: string): Promise<any> => tauriCall('resolve_nginx_log_server', { id }),
    buildNginxLogTailCmd: async (id: string, maxLines?: number): Promise<any> =>
      tauriCall('build_nginx_log_tail_cmd', { id, maxLines: maxLines || undefined }),
  };
}

// ============ 告警 ============

export function useAlertAPI() {
  return {
    getEmailConfig: async (): Promise<any> => tauriCall('get_email_config'),
    saveEmailConfig: async (config: any): Promise<any> => tauriCall('save_email_config', { ...config }),
    testEmailConfig: async (config: any): Promise<any> => tauriCall('test_email_config', { ...config }),
    getAlertServices: async (): Promise<any> => tauriCall('get_alert_services'),
    addAlertService: async (service: any): Promise<any> => tauriCall('add_alert_service', { service }),
    updateAlertService: async (service: any): Promise<any> => tauriCall('update_alert_service', { service }),
    deleteAlertService: async (id: string): Promise<any> => tauriCall('delete_alert_service', { id }),
    getAlertResources: async (): Promise<any> => tauriCall('get_alert_resources'),
    addAlertResource: async (resource: any): Promise<any> => tauriCall('add_alert_resource', { resource }),
    updateAlertResource: async (resource: any): Promise<any> => tauriCall('update_alert_resource', { resource }),
    deleteAlertResource: async (id: string): Promise<any> => tauriCall('delete_alert_resource', { id }),
    getAlertHistory: async (): Promise<any> => tauriCall('get_alert_history'),
    triggerAlertCheck: async (): Promise<any> => tauriCall('trigger_alert_check'),
  };
}

// ============ 设置 ============

export function useSettingsAPI() {
  return {
    getMenuIcon: async (key: string): Promise<string | null> => {
      const res = await tauriInvoke<string | null>('get_menu_icon', { key })
      return res.success ? (res.data ?? null) : null
    },
    // ---- 数据库自动快照（与「自动备份」是两个独立机制）----
    dbAutoSnapshotList: async (): Promise<any> => {
      const res = await tauriInvoke<any>('db_auto_snapshot_list')
      if (!res.success) throw new Error(res.error || '读取快照失败')
      return res.data ?? res
    },
    dbAutoSnapshotSetDisabled: async (disabled: boolean): Promise<any> => {
      return tauriInvoke<any>('db_auto_snapshot_set_disabled', { disabled })
    },
    dbAutoSnapshotClear: async (): Promise<any> => {
      return tauriInvoke<any>('db_auto_snapshot_clear')
    },

    getSetting: async (key: string): Promise<any> => {
      const res = await tauriInvoke<any>('get_setting', { key })
      return res.success ? res.data : null
    },
    setSetting: async (key: string, value: string): Promise<{ key: string; value: string } | undefined> => {
      const res = await tauriInvoke<{ key: string; value: string }>('set_setting', { key, value })
      if (!res.success) {throw new Error(res.error)}
      return res.data
    },
    // db_connections 专用接口：get 解密密码，set 加密密码后落盘
    getDbConnections: async (): Promise<any[]> => {
      const res = await tauriInvoke<any[]>('get_db_connections')
      return res.success ? (res.data ?? []) : []
    },
    setDbConnections: async (connections: any[]): Promise<void> => {
      const res = await tauriInvoke<string>('set_db_connections', { connections })
      if (!res.success) {throw new Error(res.error)}
    },
    getNotificationSettings: async (): Promise<NotificationSettings | null> => {
      const res = await tauriInvoke<NotificationSettings | null>('get_notification_settings')
      return res.success ? (res.data ?? null) : null
    },
    setNotificationSettings: async (settings: Partial<NotificationSettings>): Promise<void> => {
      const res = await tauriInvoke<string>('set_notification_settings', { settings })
      if (!res.success) {throw new Error(res.error)}
    },
  }
}

// ============ 数据备份 ============

export function useDataBackupAPI() {
  return {
    exportAllData: async (): Promise<any> => {
      const res = await tauriInvoke<any>('export_all_data')
      return res.success ? (res.data ?? res) : { success: false, error: res.error }
    },
    exportData: async (options: Record<string, unknown>): Promise<any> => {
      const res = await tauriInvoke<any>('export_data', options)
      return res.success ? (res.data ?? res) : { success: false, error: res.error }
    },
    importJson: async (options: Record<string, unknown>): Promise<any> => {
      const rustArgs: Record<string, unknown> = {}
      for (const [k, v] of Object.entries(options)) {
        const rustKey = k === 'importMode' ? 'import_mode' : k
        rustArgs[rustKey] = v
      }
      const res = await tauriInvoke<any>('import_json', rustArgs)
      // 后端返回 { success, importedCount, skippedCount, errors }（无 data/error 字段），
      // isStandardResponse 判定为非标准格式，tauriInvoke 会再包一层 { success:true, data:{...真实响应} }。
      // 这里需解包 data 把真实响应字段提到顶层，否则前端 result.importedCount 为 undefined。
      if (res && typeof res === 'object' && res.data && typeof res.data === 'object'
          && ('importedCount' in res.data || 'skippedCount' in res.data)) {
        return res.data
      }
      return res
    },
    exportCsv: async (options: Record<string, unknown>): Promise<any> => {
      return await tauriInvoke<any>('export_csv', options)
    },
    importAllData: async (data: any): Promise<void> => {
      const res = await tauriInvoke<string>('import_all_data', { data })
      if (!res.success) {throw new Error(res.error)}
    },
    getAppPath: async (): Promise<string> => {
      const res = await tauriInvoke<string>('get_app_path')
      return res.success ? (res.data ?? '') : ''
    },
    setAutoBackup: async (settings: Record<string, unknown>): Promise<void> => {
      const res = await tauriInvoke<string>('set_setting', { key: 'autoBackupSettings', value: settings })
      if (!res.success) {throw new Error(res.error)}
    },
    getDataDir: async (): Promise<any> => {
      return await tauriCall<any>('get_data_dir')
    },
    setDataDir: async (path: string): Promise<any> => {
      return await tauriCall<any>('set_data_dir', { path })
    },
  }
}

// ============ WireGuard ============

export function useWireGuardAPI() {
  return {
    wireguardGetAll: async (): Promise<any[]> => {
      const res = await tauriInvoke<any[]>('wireguard_get_all')
      return res.success ? (res.data ?? []) : []
    },
    wireguardGetById: async (id: string): Promise<any> => {
      const res = await tauriInvoke<any>('wireguard_get_by_id', { id })
      return res.success ? res.data : null
    },
    wireguardAdd: async (data: object): Promise<any> => {
      const res = await tauriInvoke<any>('wireguard_add', { data })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    wireguardUpdate: async (data: object): Promise<any> => {
      const res = await tauriInvoke<any>('wireguard_update', { data })
      if (!res.success) {throw new Error(res.error)}
      return res.data!
    },
    wireguardDelete: async (id: string): Promise<void> => {
      const res = await tauriInvoke<string>('wireguard_delete', { id })
      if (!res.success) {throw new Error(res.error)}
    },
    wireguardConnect: async (configId: string, configName: string, privateKey: string, peerPublicKey: string, peerEndpoint: string, presharedKey?: string, address?: string, mtu?: number, peerAllowedIPs?: string, dns?: string): Promise<any> => {
      const res = await tauriInvoke<any>('wireguard_connect', { configId, configName, privateKey, peerPublicKey, peerEndpoint, presharedKey, address, mtu, peerAllowedIPs, dns })
      if (!res.success) {throw new Error(res.error || '连接失败')}
      return res.data
    },
    wireguardDisconnect: async (): Promise<void> => {
      const res = await tauriInvoke<string>('wireguard_disconnect')
      if (!res.success) {throw new Error(res.error)}
    },
    wireguardGetStatus: async (): Promise<any> => {
      const res = await tauriInvoke<any>('wireguard_get_status', {}, true)
      return res.success ? res.data : null
    },
    wireguardGenerateKeypair: async (): Promise<{ privateKey: string; publicKey: string }> => {
      const res = await tauriInvoke<{ privateKey: string; publicKey: string }>('wireguard_generate_keypair')
      return res.success ? (res.data ?? { privateKey: '', publicKey: '' }) : { privateKey: '', publicKey: '' }
    },
    wireguardDerivePublicKey: async (privateKey: string): Promise<{ publicKey: string }> => {
      const res = await tauriInvoke<{ publicKey: string }>('wireguard_derive_public_key', { privateKey })
      return res.success ? (res.data ?? { publicKey: '' }) : { publicKey: '' }
    },
    wireguardParseConf: async (content: string, name?: string): Promise<any> => {
      const res = await tauriInvoke<any>('wireguard_parse_conf', { content, name })
      if (!res.success) {throw new Error(res.error || '配置解析失败')}
      return res.data
    },
    wireguardPasswordlessStatus: async (): Promise<{ installed: boolean }> => {
      const res = await tauriInvoke<any>('wireguard_passwordless_status')
      // ★ 必须读 data.installed：`tauriInvoke` 返回**信封** {success, data, error}，
      //   载荷在 data 里。原实现读 `res?.installed` → 永远 undefined，
      //   于是 installed **恒为 false**（无论是否已配置）。
      //   连带后果：VPNManager 安装成功后会重读状态、读到 false，
      //   误弹「未完成配置，请重试」。
      //   （2026-10-15 由「tauriInvoke 返回值是否被检查」的全站扫描发现。）
      return { installed: !!res?.data?.installed }
    },
    wireguardPasswordlessInstall: async (): Promise<any> => tauriInvoke('wireguard_passwordless_install'),
    wireguardPasswordlessUninstall: async (): Promise<any> => tauriInvoke('wireguard_passwordless_uninstall'),
  }
}

// ============ 统一 API ============

/** 抠图参数（与后端 `RemoveBgOptions` 字段一致）。 */
export interface RemoveBgOptions {
  /** 模型名。默认 `bria-rmbg`（质量最好，模型约 1GB）；`u2netp` 约 5MB 可秒用。 */
  model?: string
  /** alpha matting：发丝/半透明边缘更精细，但明显更慢。 */
  alphaMatting?: boolean
  /** 只输出遮罩（灰度图）。 */
  onlyMask?: boolean
  /** 背景替换为纯色 [r,g,b,a]。 */
  bgColor?: [number, number, number, number]
  /** 背景替换为图片（本地路径）。与 bgColor 同时给时以图片为准。 */
  bgImage?: string
}

/** 抠图进度事件（`remove-bg-progress`）。 */
export interface RemoveBgProgress {
  /** `starting` | `downloading-model` | `loading-model` | `error` | `done` */
  phase: string
  message: string
}

export interface TauriAPI {
  // Projects
  getProjects: (onlyActive?: boolean) => Promise<Project[]>
  addProject: (project: Partial<Project>) => Promise<Project>
  updateProject: (project: Project) => Promise<Project>
  deleteProject: (id: string) => Promise<void>
  getProjectStats: (projectId: string) => Promise<ProjectStats>
  getProjectTodos: (projectId: string) => Promise<any[]>
  getAllServers: () => Promise<Server[]>
  getServerById: (serverId: string) => Promise<Server | null>
  addServer: (server: Partial<Server>) => Promise<Server>
  updateServer: (server: Partial<Server>) => Promise<Server>
  deleteServer: (serverId: string) => Promise<void>
  getAllServerGroups: () => Promise<ServerGroup[]>
  getServerGroups: () => Promise<ServerGroup[]>
  addServerGroup: (group: Partial<ServerGroup>) => Promise<ServerGroup>
  updateServerGroup: (groupId: string, updates: any) => Promise<ServerGroup>
  deleteServerGroup: (groupId: string) => Promise<void>
  testServerConnection: (server: Partial<Server>) => Promise<{ success: boolean; error?: string }>
  // Database
  dbConnect: (config: DbConnectionConfig) => Promise<{ success: boolean; error?: string }>
  dbDisconnect: (id: string) => Promise<{ success: boolean; error?: string }>
  dbQuery: (id: string, sql: string) => Promise<{ success: boolean; rows?: any; error?: string }>
  dbExecuteWrite: (id: string, sql: string) => Promise<{ success: boolean; rows?: any; error?: string }>
  dbGetTables: (id: string, dbName: string, schema?: string) => Promise<{ success: boolean; tables?: any; error?: string }>
  dbGetSchemas: (id: string) => Promise<{ success: boolean; schemas?: string[]; error?: string }>
  dbGetDatabases: (id: string) => Promise<{ success: boolean; databases?: any; error?: string }>
  dbGetTableStructure: (id: string, table: string, dbName?: string, schema?: string) => Promise<any>
  dbGetTablePrimaryKeys: (id: string, table: string, dbName: string, schema?: string) => Promise<any>
  dbGetViews: (id: string, dbName: string, schema?: string) => Promise<any>
  dbGetCreateSql: (id: string, table: string, dbName?: string) => Promise<string>
  dbCompareStructures: (sourceId: string, sourceDb: string, targetId: string, targetDb: string) => Promise<any>
  dbExecuteStructureSync: (id: string, sqls: string[], dbName: string) => Promise<any>
  dbCompareData: (params: Record<string, unknown>) => Promise<any>
  dbExecuteDataSync: (params: Record<string, unknown>) => Promise<any>
  dbBackupCreate: (id: string, dbName: string, objects: any[]) => Promise<any>
  dbBackupList: (id?: string) => Promise<any[]>
  dbBackupRestore: (id: string, file: string) => Promise<any>
  dbBackupDelete: (file: string) => Promise<boolean>
  dbRedisDatabases: (id: string) => Promise<{ success: boolean; databases: Array<{ db: number; keys: number }> }>
  dbRedisKeysTree: (id: string, dbIndex: number, pattern: string, prefixB64?: string) => Promise<any>
  dbRedisKeysByType: (id: string, dbIndex: number, type: string) => Promise<any>
  dbRedisKeyInfo: (id: string, dbIndex: number, key: string, keyB64?: string) => Promise<any>
  dbRedisKeyValue: (id: string, dbIndex: number, key: string, keyB64?: string) => Promise<any>
  dbRedisSetKey: (id: string, dbIndex: number, key: string, value: string, ttl?: number, keyB64?: string) => Promise<boolean>
  dbRedisAddKey: (id: string, dbIndex: number, keyType: string, key: string, value: any) => Promise<boolean>
  dbRedisDeleteKey: (id: string, dbIndex: number, key: string, keyB64?: string) => Promise<boolean>
  dbRedisExec: (id: string, dbIndex: number, command: string) => Promise<any>
  // Elasticsearch
  esClusterHealth: (id: string) => Promise<any>
  esNodes: (id: string) => Promise<any>
  esClusterStats: (id: string) => Promise<any>
  esListIndices: (id: string) => Promise<any>
  esIndexInfo: (id: string, index: string) => Promise<any>
  esIndexMapping: (id: string, index: string) => Promise<any>
  esCreateIndex: (id: string, index: string, body: any) => Promise<any>
  esUpdateIndexSettings: (id: string, index: string, settings: any) => Promise<any>
  esDeleteIndex: (id: string, indices: string) => Promise<any>
  esAliases: (id: string) => Promise<any>
  esUpdateAliases: (id: string, actions: any) => Promise<any>
  esReindex: (id: string, source: string, dest: string) => Promise<any>
  esSearch: (id: string, index: string, body: any, from?: number, size?: number) => Promise<any>
  esGetDocument: (id: string, index: string, docId: string) => Promise<any>
  esIndexDocument: (id: string, index: string, docId: string | undefined, body: any) => Promise<any>
  esUpdateDocument: (id: string, index: string, docId: string, body: any) => Promise<any>
  esDeleteDocument: (id: string, index: string, docId: string) => Promise<any>
  dbTest: (config: Record<string, unknown>) => Promise<any>
  dbGetTableDataFiltered: (filter: Record<string, unknown>) => Promise<any>
  dbGetTablesFiltered: (filter: Record<string, unknown>) => Promise<any>
  dbUpdateTableRow: (connId: string, table: string, oldRow: Record<string, unknown>, newRow: Record<string, unknown>, dbName?: string) => Promise<any>
  dbInsertTableRow: (connId: string, table: string, row: Record<string, unknown>, dbName?: string) => Promise<any>
  dbDeleteTableRow: (connId: string, table: string, row: Record<string, unknown>, dbName?: string) => Promise<any>
  detectToolPaths: () => Promise<Record<string, string>>
  detectBuildTools: () => Promise<Record<string, any>>
  detectSdkVersions: () => Promise<Record<string, any>>
  getCicdConfigs: () => Promise<any[]>
  getCicdGroups: () => Promise<any[]>
  getCicdConfigById: (id: string) => Promise<any>
  addCicdConfig: (config: Record<string, unknown>, modules?: any[]) => Promise<any>
  updateCicdConfig: (config: Record<string, unknown>) => Promise<any>
  deleteCicdConfig: (id: string) => Promise<any>
  getDeployModules: (configId: string) => Promise<any[]>
  addDeployModule: (module: Record<string, unknown>) => Promise<any>
  updateDeployModule: (module: Record<string, unknown>) => Promise<any>
  deleteDeployModule: (moduleId: string) => Promise<any>
  scanProject: (localPath: string) => Promise<any>
  scanProjectModules: (projectPath: string) => Promise<any>
  testSsh: (config: Record<string, unknown>) => Promise<any>
  // ===== 图片处理 =====
  /** 压缩图片（兼容旧签名），返回体积统计与输出路径。 */
  imageCompress: (path: string, quality: number, format: string) => Promise<ImageCompressResult>
  /** 完整参数压缩：质量/目标格式/最大宽高/仅无损，返回体积统计。 */
  imageCompressWithOptions: (path: string, options?: ImageCompressOptions) => Promise<ImageCompressResult>
  /** 缩放图片。 */
  imageResize: (path: string, width: number | null, height: number | null, keepAspect: boolean, percent?: number) => Promise<string>
  /** 格式转换。 */
  imageConvert: (path: string, targetFormat: string) => Promise<string>
  /** 裁剪。 */
  imageCrop: (path: string, x: number, y: number, width: number, height: number) => Promise<string>
  /** 智能抠图（可能很慢：首次要下模型）。 */
  imageRemoveBg: (path: string, options?: RemoveBgOptions) => Promise<string>
  /** 取消正在进行的抠图；返回是否有任务被取消。 */
  removeBgCancel: () => Promise<boolean>
  /** rembg 环境状态（未安装时给出引导）。 */
  rembgStatus: () => Promise<{
    available: boolean
    python: string | null
    hint: string | null
    candidates: string[]
  }>
  /** 一键安装 rembg（耗时可能很久）。 */
  rembgInstall: () => Promise<string>
  /** AI 图像（D 档）：模型与运行时状态。 */
  aiImageStatus: () => Promise<{
    modelsDir: string
    runtime: boolean
    models: Record<string, { label: string; ready: boolean; sizeMb: number; downloadMb: number }>
  }>
  /** 确保某个 AI 模型已下载（幂等）。`face` 会一次下齐换脸所需的三个模型。 */
  aiModelEnsure: (model: 'sam' | 'lama' | 'face-hyperswap' | 'face-hyperswap_1a') => Promise<void>
  /** SAM 点提示分割 → 返回蒙版图片路径（白=前景）。 */
  aiSamSegment: (imageBase64: string, points: [number, number, number][]) => Promise<string>
  /** LaMa 局部修复（智能消除 / 扩图）→ 返回结果图片路径。 */
  aiLamaInpaint: (imageBase64: string, maskBase64: string | null, expand?: number) => Promise<string>
  /** AI 换脸：把 source 里的人脸换到 target 上 → 返回结果图片路径。
   * model: hyperswap_1a（默认，保身份）/ hyperswap（1c 高画质），均为 256 原生。 */
  aiFaceSwap: (targetBase64: string, sourceBase64: string, restore?: boolean, model?: 'hyperswap_1a' | 'hyperswap') => Promise<string>
  /** 取消当前 AI 任务。 */
  aiCancel: () => Promise<boolean>
  checkNetworkPermission: (host: string, port: number) => Promise<{ success: boolean; error?: string }>
  // Todos
  getAllTodos: () => Promise<Todo[]>
  addTodo: (todo: Partial<Todo>) => Promise<Todo>
  updateTodo: (todo: Partial<Todo>) => Promise<Todo>
  updateTodoCompletionBasedOnSubtasks: (todoId: string) => Promise<any>
  deleteTodo: (id: string) => Promise<void>
  getAllTags: () => Promise<Tag[]>
  addTag: (name: string) => Promise<Tag>
  deleteTag: (name: string) => Promise<void>
  addSubtask: (subtask: Partial<Subtask>) => Promise<Subtask>
  updateSubtask: (subtask: Partial<Subtask>) => Promise<Subtask>
  deleteSubtask: (id: string) => Promise<void>
  getSubtasksForTodo: (todoId: string) => Promise<Subtask[]>
  // Notes
  getAllNotes: () => Promise<Note[]>
  addNote: (note: Partial<Note>) => Promise<Note>
  updateNote: (id: string, updates: Partial<Note>) => Promise<Note>
  deleteNote: (id: string) => Promise<void>
  getAllNoteGroups: () => Promise<NoteGroup[]>
  getNoteGroups: () => Promise<NoteGroup[]>
  addNoteGroup: (group: Partial<NoteGroup>) => Promise<NoteGroup>
  updateNoteGroup: (id: string, updates: Partial<NoteGroup>) => Promise<NoteGroup>
  deleteNoteGroup: (id: string) => Promise<void>
  // Weekly
  getWeeklyReports: (params?: any) => Promise<WeeklyReport[]>
  getWeeklyReport: (id: string) => Promise<WeeklyReport | null>
  saveWeeklyReport: (report: Partial<WeeklyReport>) => Promise<WeeklyReport>
  // MFA
  getAllMfaSecrets: () => Promise<MfaSecret[]>
  getMfaSecrets: () => Promise<MfaSecret[]>
  addMfaSecret: (secret: Partial<MfaSecret>) => Promise<MfaSecret>
  updateMfaSecret: (id: string, updates: Partial<MfaSecret>) => Promise<MfaSecret>
  deleteMfaSecret: (id: string) => Promise<void>
  generateTotp: (secret: string, digits?: number, period?: number, algorithm?: string) => Promise<string>
  // Accounting
  getAccountingRecords: (params?: any) => Promise<{ records: AccountingRecord[], total: number }>
  addAccountingRecord: (record: Partial<AccountingRecord>) => Promise<AccountingRecord>
  updateAccountingRecord: (id: string, updates: Partial<AccountingRecord>) => Promise<AccountingRecord>
  deleteAccountingRecord: (id: string) => Promise<void>
  getAccountingCategories: () => Promise<AccountingCategory[]>
  addAccountingCategory: (cat: Partial<AccountingCategory>) => Promise<AccountingCategory>
  updateAccountingCategory: (id: string, updates: Partial<AccountingCategory>) => Promise<AccountingCategory>
  deleteAccountingCategory: (id: string) => Promise<void>
  getAccountingStats: (params?: Record<string, unknown>) => Promise<any>
  getAccountingTrend: (months?: number) => Promise<any>
  getBudgets: () => Promise<Budget[]>
  addBudget: (budget: Partial<Budget>) => Promise<Budget>
  updateBudget: (id: string, updates: Partial<Budget>) => Promise<Budget>
  deleteBudget: (id: string) => Promise<void>
  checkBudgetAlerts: () => Promise<any>
  getTemplates: () => Promise<any>
  addTemplate: (template: Record<string, unknown>) => Promise<any>
  updateTemplate: (id: string, updates: Record<string, unknown>) => Promise<any>
  deleteTemplate: (id: string) => Promise<void>
  useTemplate: (id: string) => Promise<any>
  uploadAccountingReceipt: (name: string, data: string) => Promise<any>
  getAccountingReceiptFile: (filePath: string) => Promise<any>
  exportAccountingCSV: (params?: Record<string, unknown>) => Promise<any>
  // Logs
  getLogPresets: () => Promise<LogPreset[]>
  logPresetsGetAll: () => Promise<LogPreset[]>
  addLogPreset: (preset: Partial<LogPreset>) => Promise<LogPreset>
  updateLogPreset: (id: string, updates: Partial<LogPreset>) => Promise<LogPreset>
  deleteLogPreset: (id: string) => Promise<void>
  logSearch: (params: any) => Promise<any>
  logTail: (params: { preset_id: string; lines?: number }) => Promise<any>
  logsLoadMore: (params: { streamId: string; presetId: string; currentCount: number; batchSize?: number }) => Promise<any>
  // Settings
  getMenuIcon: (key: string) => Promise<string | null>
  getSetting: (key: string) => Promise<any>
  dbAutoSnapshotList: () => Promise<any>
  dbAutoSnapshotSetDisabled: (disabled: boolean) => Promise<any>
  dbAutoSnapshotClear: () => Promise<any>
  setSetting: (key: string, value: string) => Promise<{ key: string; value: string } | undefined>
  getDbConnections: () => Promise<any[]>
  setDbConnections: (connections: any[]) => Promise<void>
  getNotificationSettings: () => Promise<NotificationSettings | null>
  setNotificationSettings: (settings: Partial<NotificationSettings>) => Promise<void>
  // App
  getAppVersion: () => Promise<string>
  // Data Backup
  exportAllData: () => Promise<any>
  exportData: (options: Record<string, unknown> | any) => Promise<any>
  importJson: (options: Record<string, unknown> | any) => Promise<any>
  exportCsv: (options: Record<string, unknown> | any) => Promise<any>
  importAllData: (data: any) => Promise<void>
  setAutoBackup: (settings: Record<string, unknown>) => Promise<void>
  getAppPath: () => Promise<string>
  getDataDir: () => Promise<any>
  setDataDir: (path: string) => Promise<any>
  // 加密密钥
  getEncryptionKey: () => Promise<{ success: boolean; key: string | null; isCustom: boolean }>
  rotateEncryptionKey: (newKey?: string) => Promise<{
    success: boolean
    key?: string
    reencrypted?: number
    total?: number
    error?: string
    failed?: string[]
  }>
  // WireGuard
  wireguardGetAll: () => Promise<any[]>
  wireguardGetById: (id: string) => Promise<any>
  wireguardAdd: (data: object) => Promise<any>
  wireguardUpdate: (data: object) => Promise<any>
  wireguardDelete: (id: string) => Promise<void>
  wireguardConnect: (configId: string, configName: string, privateKey: string, peerPublicKey: string, peerEndpoint: string, presharedKey?: string, address?: string, mtu?: number, peerAllowedIPs?: string, dns?: string) => Promise<any>
  wireguardDisconnect: () => Promise<void>
  wireguardGetStatus: () => Promise<any>
  wireguardGenerateKeypair: () => Promise<{ privateKey: string; publicKey: string }>
  wireguardDerivePublicKey: (privateKey: string) => Promise<{ publicKey: string }>
  wireguardParseConf: (content: string, name?: string) => Promise<any>
  wireguardPasswordlessStatus: () => Promise<{ installed: boolean }>
  wireguardPasswordlessInstall: () => Promise<any>
  wireguardPasswordlessUninstall: () => Promise<any>
  // Events
  onTaskUpdated: (callback: (data: any) => void) => Promise<UnlistenFn>
  onTaskStatusChanged: (callback: (data: any) => void) => Promise<UnlistenFn>
  gitSyncStatus: () => Promise<any>
  // Git Repo Management
  getGitRepos: () => Promise<any>
  addGitRepo: (repo: Record<string, unknown>) => Promise<any>
  updateGitRepo: (id: number | string, repo: Record<string, unknown>) => Promise<any>
  deleteGitRepo: (id: number | string) => Promise<any>
  validateGitRepoPath: (path: string) => Promise<any>
  showOpenDialogForDirs: (options?: { defaultPath?: string }) => Promise<any>
  showOpenDialog: (options?: Record<string, unknown>) => Promise<any>
  getGitCommits: (path: string, since?: string) => Promise<any>,
  scanLocalGitRepos: (directories?: string[]) => Promise<any>
  getGitBranches: (path: string) => Promise<any>
  openInFileManager: (path: string) => Promise<any>
  getGitCommitDetail: (repoPath: string, commitHash: string) => Promise<any>
  fetchPageContent: (url: string) => Promise<string>
  fetchPageContentJs: (url: string) => Promise<string>
  // Calculator
  getCalculatorHistory: (limit?: number) => Promise<any>
  onMenuNewTask: (callback: () => void) => Promise<UnlistenFn>
  onMenuExportMarkdown: (callback: () => void) => Promise<UnlistenFn>
  onMenuExportWord: (callback: () => void) => Promise<UnlistenFn>
  onMenuExportJson: (callback: () => void) => Promise<UnlistenFn>
  onMenuImportJson: (callback: () => void) => Promise<UnlistenFn>
  onMenuClearCompleted: (callback: () => void) => Promise<UnlistenFn>
  onMenuSearchTasks: (callback: () => void) => Promise<UnlistenFn>
  onMenuSelectAll: (callback: () => void) => Promise<UnlistenFn>
  onMenuDeleteSelected: (callback: () => void) => Promise<UnlistenFn>
  onMenuToggleComplete: (callback: () => void) => Promise<UnlistenFn>
  onMenuSetPriority: (callback: (priority: string) => void) => Promise<UnlistenFn>
  onMenuSetTag: (callback: () => void) => Promise<UnlistenFn>
  onMenuAbout: (callback: () => void) => Promise<UnlistenFn>
  onMenuShortcutsHelp: (callback: () => void) => Promise<UnlistenFn> | Promise<UnlistenFn>
  onMenuNav: (callback: (view: string) => void) => Promise<UnlistenFn>
  onMenuToggleLanPanel: (callback: () => void) => Promise<UnlistenFn> | Promise<UnlistenFn>
  onMenuToggleLocale: (callback: () => void) => Promise<UnlistenFn> | Promise<UnlistenFn>
  onMenuToggleTheme: (callback: () => void) => Promise<UnlistenFn>
  onMenuSearch: (callback: () => void) => Promise<UnlistenFn>
  onMenuSwitchView: (callback: (view: string) => void) => Promise<UnlistenFn> | Promise<UnlistenFn>
  onMenuCheckUpdate: (callback: () => void) => Promise<UnlistenFn>
  onTaskCommentAdded: (callback: (data: any) => void) => Promise<UnlistenFn>
  onTaskAssigned: (callback: (data: any) => void) => Promise<UnlistenFn>
  onDataChanged: (callback: (data: any) => void) => Promise<() => void>
  onTodosChanged: (callback: () => void) => Promise<() => void>
  // AI 配置助手
  assistantGetState: () => Promise<any>
  assistantChat: (turnId: string, message: string, history: any[], images?: { mediaType: string; dataBase64: string }[]) => Promise<any>
  assistantAbort: (turnId: string) => Promise<any>
  onAssistantEvent: (callback: (data: any) => void) => Promise<UnlistenFn>
  listAiProviders: () => Promise<any[]>
  saveAiProvider: (provider: any) => Promise<any>
  deleteAiProvider: (id: string) => Promise<any>
  fetchAiModels: (args: { providerId?: string; baseUrl?: string; apiKey?: string; protocol?: string }) => Promise<any>
  getActiveAiModel: () => Promise<any>
  setActiveAiModel: (providerId: string, modelId: string) => Promise<any>
  testAiModel: (providerId: string, modelId: string) => Promise<any>
  testAiModelRaw: (args: { baseUrl: string; apiKey: string; protocol: string; modelId: string }) => Promise<any>
  openFloatingAssistant: () => Promise<any>
  closeFloatingAssistant: () => Promise<any>
  toggleFloatingAssistant: () => Promise<any>
  setFloatingAssistantPinned: (pinned: boolean) => Promise<any>
  // AI 配置助手历史会话
  listAssistantSessions: (withMessages?: boolean) => Promise<any[]>
  getAssistantSession: (id: string) => Promise<any>
  saveAssistantSession: (id: string, title: string, messages: string) => Promise<any>
  deleteAssistantSession: (id: string) => Promise<any>
  // AI 配置助手技能
  assistantListSkills: () => Promise<any[]>
  assistantSaveSkill: (skill: Record<string, unknown>) => Promise<any>
  assistantSetSkillEnabled: (id: string, enabled: boolean) => Promise<any>
  assistantDeleteSkill: (id: string) => Promise<any>
  assistantResetBuiltinSkills: () => Promise<any[]>
  onDeployProgress: (callback: (data: any) => void) => Promise<UnlistenFn>
  onDeployNotification: (callback: (data: any) => void) => Promise<UnlistenFn>
  onDeployLogIdCreated: (callback: (data: any) => void) => Promise<UnlistenFn>
  onFileReceived: (callback: (data: any) => void) => Promise<UnlistenFn>
  onFileTransferCompleted: (callback: (data: any) => void) => Promise<UnlistenFn>
  onFileTransferError: (callback: (data: any) => void) => Promise<UnlistenFn>
  onFileTransferProgress: (callback: (data: any) => void) => Promise<UnlistenFn>
  onFileTransferStarted: (callback: (data: any) => void) => Promise<UnlistenFn>
  onGitSyncStatusUpdated: (callback: (data: any) => void) => Promise<UnlistenFn>
  onLanPeerDiscovered: (callback: (data: any) => void) => Promise<UnlistenFn>
  onLanPeerLost: (callback: (data: any) => void) => Promise<UnlistenFn>
  onLanPeerAvatarUpdated: (callback: (data: any) => void) => Promise<UnlistenFn>
  onMessage: (callback: (data: any) => void) => Promise<UnlistenFn>
  onServerConnected: (callback: (data: any) => void) => Promise<UnlistenFn>
  onServerDisconnected: (callback: (data: any) => void) => Promise<UnlistenFn>
  onServerHeartbeatFailed: (callback: (data: any) => void) => Promise<UnlistenFn>
  onSftpDownloadProgress: (callback: (data: any) => void) => Promise<UnlistenFn>
  onSftpUploadDone: (callback: (data: any) => void) => Promise<UnlistenFn>
  onSftpUploadProgress: (callback: (data: any) => void) => Promise<UnlistenFn>
  onTerminalClose: (callback: (data: any) => void) => Promise<() => void>
  onTerminalData: (callback: (data: any) => void) => Promise<UnlistenFn>
  onAutoBackupCompleted: (callback: (data: any) => void) => Promise<() => void>
  onCollaborationStarted: (callback: (data: any) => void) => Promise<UnlistenFn>
  onCollaborationEnded: (callback: (data: any) => void) => Promise<UnlistenFn>
  readFileContent: (repoPath: string, filePath: string) => Promise<string>
  saveFileContent: (repoPath: string, filePath: string, content: string) => Promise<void>
  readLogCacheFile: (path: string) => Promise<string>
  getFileTree: (repoPath: string, subdir?: string) => Promise<any>
  getUserInfo: () => Promise<any>
  lcGetProfile: () => Promise<{ device_id?: string; nickname?: string } | null>
  lanGetUserInfo: () => Promise<any>
  setStatus: (status: string) => Promise<any>
  refreshDiscovery: () => Promise<any>
  getAllUnreadCounts: (userId: string) => Promise<any>
  getStatus: (userId: string) => Promise<any>
  getNetworkInfo: () => Promise<any>
  getReceivePath: () => Promise<any>
  getPeers: () => Promise<any>
  setNickName: (name: string) => Promise<any>
  setAvatar: (avatar: string) => Promise<any>
  setReceivePath: (path: string) => Promise<any>
  getMessagesBetween: (userId: string, limit?: number) => Promise<any>
  markMessagesRead: (userId: string) => Promise<any>
  // ── LAN Chat ──
  lanGetMessagesBetween: (userId1: string, userId2: string, limit: number, offset: number) => Promise<any[]>
  lanSendMessage: (peerId: string, content: string) => Promise<any>
  lanSendFile: (peerId: string, filePath: string, fileName: string, resumeOffset?: number, fileId?: string) => Promise<any>
  lanMarkMessagesRead: (peerId: string) => Promise<any>
  lanGetUnreadCount: (peerId: string) => Promise<number>
  lanGetAllUnreadCounts: (userId: string) => Promise<any>
  lanSetStatus: (status: string) => Promise<void>
  lanRefreshDiscovery: () => Promise<void>
  lanStartIfStopped: () => Promise<any>
  lanGetStatus: () => Promise<any>
  lanGetNetworkInfo: () => Promise<any>
  lanGetReceivePath: () => Promise<string>
  lanGetPeers: () => Promise<any[]>
  lanSetNickName: (name: string) => Promise<void>
  lanSetAvatar: (avatar: string) => Promise<void>
  lanSetPeerRemark: (peerId: string, remark: string) => Promise<void>
  lanGetPeerRemarks: () => Promise<Record<string, string>>
  lanGetStorageUsage: () => Promise<any>
  lanCleanupStorage: (tmpMaxAgeHours: number) => Promise<any>
  lanUploadAvatar: (filePath: string) => Promise<{ path: string; fullPath: string }>
  lanGetAvatarPath: (avatar: string) => Promise<{ isEmoji: boolean; path: string }>
  lanShowOpenDialogForDirs: () => Promise<{ filePaths: string[]; canceled: boolean }>
  lanSetReceivePath: (path: string) => Promise<void>
  lanGetFileTransferHistory: () => Promise<any[]>
  lanGetLogs: () => Promise<any[]>
  lanStop: () => Promise<void>
  lanAssignTask: (peerId: string, task: string) => Promise<void>
  lanCheckNetworkPermission: () => Promise<{ success: boolean; error?: string; kind?: string }>
  onLogsLine: (callback: (data: any) => void) => Promise<UnlistenFn>
  onLogsServerEnd: (callback: (data: any) => void) => Promise<UnlistenFn>
  onLogsError: (callback: (data: any) => void) => Promise<UnlistenFn>
  onLogsStreamStopped: (callback: (data: any) => void) => Promise<UnlistenFn>
  onNav: (callback: (view: string) => void) => Promise<UnlistenFn>
  playSound: () => Promise<any>
  notificationTest: () => Promise<any>
  lanBroadcastMessage: (message: string) => Promise<void>
  lanBroadcastTaskUpdate: (task: string) => Promise<void>
  lanBroadcastTaskStatusChange: (task: string) => Promise<void>
  lanBroadcastTaskComment: (data: string) => Promise<void>
  lanBroadcastCollaborationStarted: (data: string) => Promise<void>
  lanBroadcastCollaborationEnded: (data: string) => Promise<void>
  lanOnMessage: (handler: (data: any) => void) => Promise<() => void>
  lanOnFileTransferStarted: (handler: (data: any) => void) => Promise<() => void>
  lanOnFileTransferProgress: (handler: (data: any) => void) => Promise<() => void>
  lanOnFileTransferCompleted: (handler: (data: any) => void) => Promise<() => void>
  lanOnFileTransferError: (handler: (data: any) => void) => Promise<() => void>
  lanOnFileReceived: (handler: (data: any) => void) => Promise<() => void>
  lanOnTaskAssigned: (handler: (data: any) => void) => Promise<() => void>
  lanSaveTempFile: (base64Data: string, fileName: string) => Promise<any>
  lanScreenshot: () => Promise<any>
  startLan: (userId: string, userName: string) => Promise<any>
  sendFile: (peerId: string, filePath: string, fileName: string) => Promise<any>
  openFile: (filePath: string) => Promise<any>
  openFileFolder: (filePath: string) => Promise<any>
  saveTempFile: (base64Data: string, fileName: string) => Promise<string | null>
  loadLocalFileAsBase64: (filePath: string) => Promise<string>
  // ===== 多用户 IM =====
  imGetUsers: () => Promise<any[]>
  imGetConversations: () => Promise<any[]>
  imGetMessages: (conversationId: string, beforeId?: string, limit?: number) => Promise<any>
  imSendMessage: (toUserId: string, content: string) => Promise<any>
  imMarkRead: (conversationId: string, upToMessageId: string) => Promise<any>
  imGetOnlineUsers: () => Promise<string[]>
  imSendFileStart: (toUserId: string, fileName: string, fileSize: number, mime?: string) => Promise<any>
  imSendFileChunk: (fileId: string, index: number, chunkBase64: string) => Promise<any>
  imSendFileComplete: (fileId: string, sha256: string) => Promise<any>
  imSendFileCancel: (fileId: string) => Promise<any>
  imGetFile: (fileId: string) => Promise<any>
  imReceiveToFile: (fileId: string, fileName?: string) => Promise<any>
  imOnMessage: (handler: (data: any) => void) => Promise<() => void>
  imOnFile: (handler: (data: any) => void) => Promise<() => void>
  imOnRead: (handler: (data: any) => void) => Promise<() => void>
  imHasIdentity: () => Promise<boolean>
  imLogin: (username: string, password: string) => Promise<{ success: boolean; error?: string }>
  imLogoutIdentity: () => Promise<void>
  imCurrentUserId: () => Promise<string>
  connectServer: (serverId: string) => Promise<any>
  disconnectServer: (serverId: string) => Promise<any>
  isServerConnected: (serverId: string) => Promise<any>
    createTerminal: (serverId: string, terminalId: string, rows?: number, cols?: number) => Promise<any>
  writeTerminal: (terminalId: string, data: string) => Promise<any>
  resizeTerminal: (terminalId: string, cols: number, rows: number) => Promise<any>
  closeTerminal: (terminalId: string) => Promise<any>
  readTerminal: (terminalId: string) => Promise<any>
  isTerminalActive: (terminalId: string) => Promise<any>
  deploy: (configId: string, confirmed?: boolean, branch?: string, environment?: string) => Promise<any>
  cancelDeploy: (deployLogId: string) => Promise<any>
  rollback: (configId: string, logId: string) => Promise<any>
  getDeployLogs: (configId: string, limit?: number) => Promise<any>
  getDeployStepLogs: (deployLogId: string) => Promise<any>
  readLogFile: (logId: string) => Promise<any>
  readLogFileLines: (filePath: string, start: number, count: number, keyword?: string) => Promise<any>
  findLogMatches: (filePath: string, keyword: string) => Promise<number[]>
  gunzipLocalFile: (gzPath: string) => Promise<{ decompressedPath: string; bytesWritten: number }>
  writeSystemLog: (level: string, prefix: string, message: string) => Promise<void>
  getServerMonitor: (serverId: string, commands: string[]) => Promise<any>
  listSftpDir: (serverId: string, path: string) => Promise<any>
  openSftpFileEditor: (serverId: string, filePath: string) => Promise<any>
  writeSftpFile: (serverId: string, filePath: string, content: string) => Promise<any>
  extractSftpArchive: (serverId: string, filePath: string) => Promise<any>
  deleteSftpFile: (serverId: string, filePath: string, isDir?: boolean) => Promise<any>
  getDownloadsDir: () => Promise<any>
  downloadFile: (serverId: string, remotePath: string, localPath: string) => Promise<any>
  downloadFileWithProgress: (downloadId: string, serverId: string, serverName: string, remotePath: string, localPath: string, fileName: string) => Promise<any>
  uploadFile: (serverId: string, localPath: string, remotePath: string) => Promise<any>
  sftpCreateDir: (serverId: string, path: string) => Promise<any>
  uploadFileWithProgress: (uploadId: string, serverId: string, serverName: string, remotePath: string, localPath: string, fileName: string) => Promise<any>
  uploadFolder: (serverId: string, localPath: string, remotePath: string) => Promise<any>
  sftpUploadFolderZip: (serverId: string, localDir: string, remoteDir: string) => Promise<any>
  dbRedisStreamInfo: (id: string, dbIndex: number, stream: string) => Promise<any>
  dbRedisStreams: (id: string, dbIndex: number, pattern: string) => Promise<any>
  dbRedisStreamAdd: (id: string, dbIndex: number, stream: string, fields: Record<string, unknown>) => Promise<any>
  dbRedisStreamMessages: (id: string, dbIndex: number, stream: string, start: string, end: string, count?: number) => Promise<any>
  dbRedisStreamDel: (id: string, dbIndex: number, stream: string, entryId: string) => Promise<any>
  dbRedisStreamDelete: (id: string, dbIndex: number, stream: string) => Promise<any>
  dbRedisStreamConsumers: (id: string, dbIndex: number, stream: string, group: string) => Promise<any>
  dbRedisStreamPending: (id: string, dbIndex: number, stream: string, group: string) => Promise<any>
  dbRedisStreamGroupCreate: (id: string, dbIndex: number, stream: string, group: string) => Promise<any>
  dbRedisStreamGroupDestroy: (id: string, dbIndex: number, stream: string, group: string) => Promise<any>
  dbRedisStreamClaim: (id: string, dbIndex: number, stream: string, group: string, consumer: string, entryId: string) => Promise<any>
  dbRedisStreamAck: (id: string, dbIndex: number, stream: string, group: string, entryId: string) => Promise<any>
  dbRedisStreamRetry: (id: string, dbIndex: number, stream: string, group: string, entryId: string) => Promise<any>
  dbRedisStreamTrim: (id: string, dbIndex: number, stream: string, maxLen: number) => Promise<any>
  dbRedisZSetRemove: (id: string, dbIndex: number, key: string, member: string) => Promise<any>
  dbRedisZSetRange: (id: string, dbIndex: number, key: string, start: number, stop: number) => Promise<any>
  logsStartStream: (params: Record<string, unknown>) => Promise<any>
  logsStopStream: (streamId: string) => Promise<any>
  logPresetsUpdate: (id: string, updates: Record<string, unknown>) => Promise<any>
  logPresetsAdd: (preset: Record<string, unknown>) => Promise<any>
  logPresetsDelete: (id: string) => Promise<any>
  parseOtpAuthUri: (uri: string) => Promise<any>
  apiRequestsUpdate: (id: string, updates: Record<string, unknown>) => Promise<any>
  apiRequestsAdd: (req: Record<string, unknown>) => Promise<any>
  apiRequestsDelete: (id: string) => Promise<any>
  apiRequestsGetAll: () => Promise<any>
  apiHttpRequest: (req: Record<string, unknown>) => Promise<any>
  assignTask: (todoId: string, userId: string) => Promise<any>
  broadcastTaskUpdate: (todo: Record<string, unknown>) => Promise<any>
  broadcastTaskComment: (todoId: string, comment: Record<string, unknown>) => Promise<any>
  getTodos: () => Promise<any>
  getTags: () => Promise<any>
  syncTaskStatus: (todoId: string, completed: boolean) => Promise<any>
  createRepeatInstance: (todoId: string) => Promise<any>
  deleteTodos: (ids: string[]) => Promise<any>
  updateTodoOrder: (items: any[]) => Promise<any>
  gitSyncInit: () => Promise<any>
  gitSyncPull: () => Promise<any>
  gitSyncPush: () => Promise<any>
  gitSyncConfigure: (params: Record<string, unknown>) => Promise<any>
  checkMavenAvailable: (path?: string) => Promise<any>
  checkJavaAvailable: (path?: string) => Promise<any>
  checkNodeAvailable: (path?: string) => Promise<any>
  screenshot: () => Promise<any>
  exportWordReport: (params: any) => Promise<any>
  // 操作审计
  auditList: (actor?: string, result?: string, limit?: number, offset?: number) => Promise<any>
  /** 登录二次验证（TOTP）状态查询。 */
  totpStatus: () => Promise<any>
  /** 生成待绑定的 TOTP 密钥与 otpauth 链接（此时尚未启用）。 */
  totpSetup: () => Promise<any>
  /** 用一次动态码确认绑定，返回恢复码。 */
  totpEnable: (code: string) => Promise<any>
  /** 关闭二次验证（需密码 + 动态码/恢复码）。 */
  totpDisable: (password: string, code: string) => Promise<any>
  /** 重新生成恢复码（需密码 + 动态码）。 */
  totpRegenRecovery: (password: string, code: string) => Promise<any>
  // CLI 安装器
  checkCliVersion: () => Promise<any>
  installCli: () => Promise<any>
  syncUserSkills: () => Promise<any>
  // Nginx
  getNginxPresets: () => Promise<any>
  addNginxPreset: (preset: any) => Promise<any>
  updateNginxPreset: (preset: any) => Promise<any>
  deleteNginxPreset: (id: string) => Promise<any>
  fetchNginxConfig: (serverId: string, configPath: string) => Promise<any>
  testNginxConfig: (serverId: string, configPath: string) => Promise<any>
  testNginxConfigContent: (serverId: string, configPath: string, content: string) => Promise<any>
  deployNginxConfig: (serverId: string, configPath: string, content: string, comment: string, confirmed?: boolean) => Promise<any>
  getNginxConfigVersions: (presetId: string) => Promise<any>
  saveNginxConfigVersion: (version: any) => Promise<any>
  setActiveNginxVersion: (presetId: string, versionId: string) => Promise<any>
  generateNginxConfig: (presetId: string) => Promise<any>
  generateNginxConfigDecomposed: (presetId: string) => Promise<any>
  previewNginxServer: (presetId: string, server: any, locations: any[]) => Promise<any>
  deployNginxConfigDecomposed: (serverId: string, configPath: string, mainContent: string, subFiles: Array<{filename: string, content: string}>, comment: string, confirmed?: boolean) => Promise<any>
  getServersByPreset: (presetId: string) => Promise<any>
  addNginxServer: (server: any) => Promise<any>
  updateNginxServer: (server: any) => Promise<any>
  deleteNginxServer: (id: string) => Promise<any>
  getLocationsByServer: (serverId: string) => Promise<any>
  addNginxLocation: (location: any) => Promise<any>
  updateNginxLocation: (location: any) => Promise<any>
  deleteNginxLocation: (id: string) => Promise<any>
  getUpstreamsByPreset: (presetId: string) => Promise<any>
  addNginxUpstream: (upstream: any) => Promise<any>
  updateNginxUpstream: (upstream: any) => Promise<any>
  deleteNginxUpstream: (id: string) => Promise<any>
  getUpstreamServers: (upstreamId: string) => Promise<any>
  addNginxUpstreamServer: (upstreamServer: any) => Promise<any>
  updateNginxUpstreamServer: (upstreamServer: any) => Promise<any>
  deleteNginxUpstreamServer: (id: string) => Promise<any>
  getHttpParamsByPreset: (presetId: string) => Promise<any>
  addNginxHttpParam: (param: any) => Promise<any>
  updateNginxHttpParam: (param: any) => Promise<any>
  deleteNginxHttpParam: (id: string) => Promise<any>
  getStreamsByPreset: (presetId: string) => Promise<any>
  addNginxStream: (stream: any) => Promise<any>
  updateNginxStream: (stream: any) => Promise<any>
  deleteNginxStream: (id: string) => Promise<any>
  getCertsByPreset: (presetId: string) => Promise<any>
  addNginxCert: (cert: any) => Promise<any>
  updateNginxCert: (cert: any) => Promise<any>
  deleteNginxCert: (id: string) => Promise<any>
  getTemplatesByPreset: (presetId: string) => Promise<any>
  addNginxTemplate: (template: any) => Promise<any>
  updateNginxTemplate: (template: any) => Promise<any>
  deleteNginxTemplate: (id: string) => Promise<any>
  getBasicSettings: (presetId: string) => Promise<any>
  saveBasicSettings: (presetId: string, settings: any[]) => Promise<any>
  getParamsByPreset: (presetId: string) => Promise<any>
  addNginxParam: (param: any) => Promise<any>
  updateNginxParam: (param: any) => Promise<any>
  deleteNginxParam: (id: string) => Promise<any>
  getDenyAllowsByPreset: (presetId: string) => Promise<any>
  addNginxDenyAllow: (denyAllow: any) => Promise<any>
  updateNginxDenyAllow: (denyAllow: any) => Promise<any>
  deleteNginxDenyAllow: (id: string) => Promise<any>
  getPasswordsByPreset: (presetId: string) => Promise<any>
  addNginxPassword: (password: any) => Promise<any>
  updateNginxPassword: (password: any) => Promise<any>
  deleteNginxPassword: (id: string) => Promise<any>
  importNginxConfig: (presetId: string, configText: string) => Promise<any>
  getNginxPresetStats: (presetId: string) => Promise<any>
  getNginxPresetTargets: (presetId: string) => Promise<any>
  setNginxPresetTargets: (presetId: string, targets: Array<{ id?: string; serverId: string; configPath?: string; sort?: number }>) => Promise<any>
  syncNginxPresetToServers: (presetId: string, content: string, comment: string, confirmed?: boolean) => Promise<any>
  syncNginxPresetDecomposed: (presetId: string, mainContent: string, subFiles: Array<{filename: string; content: string}>, comment: string, confirmed?: boolean) => Promise<any>
  detectAcmeSh: (serverId: string) => Promise<any>
  issueNginxCert: (certId: string) => Promise<any>
  renewNginxCert: (certId: string) => Promise<any>
  getWwwDirsByPreset: (presetId: string) => Promise<any>
  addNginxWwwDir: (item: any) => Promise<any>
  updateNginxWwwDir: (item: any) => Promise<any>
  deleteNginxWwwDir: (id: string) => Promise<any>
  uploadNginxWwwDir: (id: string, localDir: string) => Promise<any>
  cleanNginxWwwDir: (id: string) => Promise<any>
  getNginxLogsByPreset: (presetId: string) => Promise<any>
  addNginxLog: (item: any) => Promise<any>
  updateNginxLog: (item: any) => Promise<any>
  deleteNginxLog: (id: string) => Promise<any>
  resolveNginxLogServer: (id: string) => Promise<any>
  buildNginxLogTailCmd: (id: string, maxLines?: number) => Promise<any>
  // Alert
  getEmailConfig: () => Promise<any>
  saveEmailConfig: (config: any) => Promise<any>
  testEmailConfig: (config: any) => Promise<any>
  getAlertServices: () => Promise<any>
  addAlertService: (service: any) => Promise<any>
  updateAlertService: (service: any) => Promise<any>
  deleteAlertService: (id: string) => Promise<any>
  getAlertResources: () => Promise<any>
  addAlertResource: (resource: any) => Promise<any>
  updateAlertResource: (resource: any) => Promise<any>
  deleteAlertResource: (id: string) => Promise<any>
  getAlertHistory: () => Promise<any>
  triggerAlertCheck: () => Promise<any>
  // Git Operations
  gitStatus: (repoPath: string) => Promise<any>
  gitCurrentBranch: (repoPath: string) => Promise<any>
  gitBranches: (repoPath: string) => Promise<any>
  gitLog: (repoPath: string, limit?: number) => Promise<any>
  gitDiff: (repoPath: string, file?: string) => Promise<any>
  gitAdd: (repoPath: string, files: string[]) => Promise<any>
  gitReset: (repoPath: string, file?: string) => Promise<any>
  gitCommit: (repoPath: string, message: string, files?: string[], signoff?: boolean, noVerify?: boolean) => Promise<any>
  gitCheckout: (repoPath: string, branch: string) => Promise<any>
  gitCreateBranch: (repoPath: string, branchName: string, from?: string) => Promise<any>
  gitDeleteBranch: (repoPath: string, branchName: string, force: boolean) => Promise<any>
  gitMerge: (repoPath: string, branch: string) => Promise<any>
  gitPull: (repoPath: string) => Promise<any>
  gitPush: (repoPath: string) => Promise<any>
  gitForcePush: (repoPath: string) => Promise<any>
  gitFetch: (repoPath: string, remote?: string) => Promise<any>
  gitRemotes: (repoPath: string) => Promise<any>
  gitDiscardChanges: (repoPath: string, file: string) => Promise<any>
  gitStashSave: (repoPath: string, message?: string, includeUntracked?: boolean, keepIndex?: boolean) => Promise<any>
  gitStashList: (repoPath: string) => Promise<any>
  gitStashShow: (repoPath: string, stashRef?: string) => Promise<any>
  gitStashApply: (repoPath: string, stashRef?: string) => Promise<any>
  gitStashPop: (repoPath: string, stashRef?: string) => Promise<any>
  gitStashDrop: (repoPath: string, stashRef?: string) => Promise<any>
  gitListTags: (repoPath: string) => Promise<any>
  gitCreateTag: (repoPath: string, tagName: string, message?: string, force?: boolean) => Promise<any>
  gitDeleteTag: (repoPath: string, tagName: string) => Promise<any>
  gitRebase: (repoPath: string, targetBranch: string, onto?: string) => Promise<any>
  gitRebaseAbort: (repoPath: string) => Promise<any>
  gitRebaseContinue: (repoPath: string) => Promise<any>
  gitRebaseInteractive: (repoPath: string, baseCommit: string, operations: any[]) => Promise<any>
  gitRebaseTodoList: (repoPath: string, baseCommit: string) => Promise<any>
  gitFileHistory: (repoPath: string, filePath: string, limit?: number) => Promise<any>
  gitUnpushedCommits: (repoPath: string) => Promise<any>
  gitCherryPick: (repoPath: string, commitHash: string, noCommit?: boolean) => Promise<any>
  gitRevert: (repoPath: string, commitHash: string, noCommit?: boolean) => Promise<any>
  gitAmendCommit: (repoPath: string, message: string) => Promise<any>
  gitResetToCommit: (repoPath: string, commitHash: string, mode: string) => Promise<any>
  gitFileBlame: (repoPath: string, filePath: string) => Promise<any>
  gitSubmoduleList: (repoPath: string) => Promise<any>
  gitSubmoduleInit: (repoPath: string, recursive: boolean) => Promise<any>
  gitAddRemote: (repoPath: string, name: string, url: string) => Promise<any>
  gitDeleteRemote: (repoPath: string, name: string) => Promise<any>
  gitRenameBranch: (repoPath: string, oldName: string, newName: string) => Promise<any>
  gitDiffBranches: (repoPath: string, target: string) => Promise<any>
  gitPushTags: (repoPath: string) => Promise<any>
  gitClean: (repoPath: string, dryRun: boolean, force: boolean, includeIgnored: boolean, directories: boolean) => Promise<any>
  gitDeleteRemoteBranch: (repoPath: string, branch: string) => Promise<any>
  gitCheckoutRemoteBranch: (repoPath: string, branch: string) => Promise<any>
  gitGetFileAtRevision: (repoPath: string, commit: string, path: string) => Promise<string>
  // Git 高级操作
  gitSubmoduleUpdate: (repoPath: string, submodulePath: string, recursive: boolean) => Promise<any>
  gitSubmoduleUpdateAll: (repoPath: string, recursive: boolean) => Promise<any>
  gitCompareCommits: (repoPath: string, commit1: string, commit2: string) => Promise<any>
  gitCreatePatch: (repoPath: string, commit1: string, commit2: string) => Promise<any>
  gitApplyPatch: (repoPath: string, patchContent: string) => Promise<any>
  gitRawCommand: (repoPath: string, args: string[]) => Promise<any>

  // Floating Todo
  openFloatingTodo: () => Promise<any>
  closeFloatingTodo: () => Promise<any>
  toggleFloatingTodo: () => Promise<any>
  setFloatingTodoPinned: (pinned: boolean) => Promise<any>
}

let cachedAPI: TauriAPI | null = null

export function getTauriAPI(): TauriAPI {
  if (cachedAPI) {return cachedAPI}

  const projects = useProjectsAPI()
  const servers = useServersAPI()
  const database = useDatabaseAPI()
  const todos = useTodosAPI()
  const notes = useNotesAPI()
  const weekly = useWeeklyAPI()
  const mfa = useMfaAPI()
  const accounting = useAccountingAPI()
  const logs = useLogsAPI()
  const settings = useSettingsAPI()
  const dataBackup = useDataBackupAPI()
  const wireguard = useWireGuardAPI()
  const nginx = useNginxAPI()
  const alert = useAlertAPI()
  const lan = useLanAPI()
  const im = useImAPI()
  const image = useImageAPI()

  cachedAPI = {
    ...image,
    // Projects
    getProjects: projects.getProjects,
    addProject: projects.addProject,
    updateProject: projects.updateProject,
    deleteProject: projects.deleteProject,
    getProjectStats: projects.getProjectStats,
    getProjectTodos: projects.getProjectTodos,
    // Servers
    getAllServers: servers.getAllServers,
    getServerById: servers.getServerById,
    addServer: servers.addServer,
    updateServer: servers.updateServer,
    deleteServer: servers.deleteServer,
    getAllServerGroups: servers.getAllServerGroups,
    getServerGroups: servers.getAllServerGroups,
    addServerGroup: servers.addServerGroup,
    updateServerGroup: servers.updateServerGroup,
    deleteServerGroup: servers.deleteServerGroup,
    testServerConnection: servers.testConnection,
    // Database
    dbConnect: database.dbConnect,
    dbDisconnect: database.dbDisconnect,
    dbQuery: database.dbQuery,
    dbExecuteWrite: database.dbExecuteWrite,
    dbGetTables: database.getTables,
    dbGetSchemas: database.getSchemas,
    dbGetDatabases: database.getDatabases,
    dbGetTableStructure: database.dbGetTableStructure,
    dbGetTablePrimaryKeys: database.dbGetTablePrimaryKeys,
    dbGetViews: database.dbGetViews,
    dbGetCreateSql: database.dbGetCreateSql,
    dbCompareStructures: database.dbCompareStructures,
    dbExecuteStructureSync: database.dbExecuteStructureSync,
    dbCompareData: database.dbCompareData,
    dbExecuteDataSync: database.dbExecuteDataSync,
    dbBackupCreate: database.dbBackupCreate,
    dbBackupList: database.dbBackupList,
    dbBackupRestore: database.dbBackupRestore,
    dbBackupDelete: database.dbBackupDelete,
    dbRedisDatabases: database.dbRedisDatabases,
    dbRedisKeysTree: database.dbRedisKeysTree,
    dbRedisKeysByType: database.dbRedisKeysByType,
    dbRedisKeyInfo: database.dbRedisKeyInfo,
    dbRedisKeyValue: database.dbRedisKeyValue,
    dbRedisSetKey: database.dbRedisSetKey,
    dbRedisAddKey: database.dbRedisAddKey,
    dbRedisDeleteKey: database.dbRedisDeleteKey,
    dbRedisExec: database.dbRedisExec,
    // Elasticsearch
    esClusterHealth: database.esClusterHealth,
    esNodes: database.esNodes,
    esClusterStats: database.esClusterStats,
    esListIndices: database.esListIndices,
    esIndexInfo: database.esIndexInfo,
    esIndexMapping: database.esIndexMapping,
    esCreateIndex: database.esCreateIndex,
    esUpdateIndexSettings: database.esUpdateIndexSettings,
    esDeleteIndex: database.esDeleteIndex,
    esAliases: database.esAliases,
    esUpdateAliases: database.esUpdateAliases,
    esReindex: database.esReindex,
    esSearch: database.esSearch,
    esGetDocument: database.esGetDocument,
    esIndexDocument: database.esIndexDocument,
    esUpdateDocument: database.esUpdateDocument,
    esDeleteDocument: database.esDeleteDocument,
    detectToolPaths: database.detectToolPaths,
    detectBuildTools: database.detectBuildTools,
    detectSdkVersions: database.detectSdkVersions,
    getCicdConfigs: database.getCicdConfigs,
    getCicdGroups: database.getCicdGroups,
    getCicdConfigById: async (id: string) => {
      const res = await tauriInvoke<any>('get_cicd_config_by_id', { id })
      return res.success ? res.data : null
    },
    addCicdConfig: async (config: Record<string, unknown>) => {
      const res = await tauriInvoke<any>('save_cicd_config', { config })
      return res.success ? res.data : { success: false, error: res.error }
    },
    updateCicdConfig: async (config: Record<string, unknown>) => {
      const res = await tauriInvoke<any>('save_cicd_config', { config })
      return res.success ? res.data : { success: false, error: res.error }
    },
    deleteCicdConfig: async (id: string) => {
      const res = await tauriInvoke<any>('delete_cicd_config', { id })
      return res.success ? res.data : { success: false, error: res.error }
    },
    getDeployModules: async (configId: string) => {
      const res = await tauriInvoke<any[]>('get_deploy_modules', { configId })
      return res.success ? (res.data ?? []) : []
    },
    addDeployModule: async (module: Record<string, unknown>) => {
      const res = await tauriInvoke<any>('save_deploy_module', { module })
      return res.success ? res.data : { success: false, error: res.error }
    },
    updateDeployModule: async (module: Record<string, unknown>) => {
      const res = await tauriInvoke<any>('update_deploy_module', { module })
      return res.success ? res.data : { success: false, error: res.error }
    },
    deleteDeployModule: async (moduleId: string) => {
      // ★ 键名必须是 `moduleId`（详见本文件前一处同名实现的完整说明）。
      //   本文件存在两组同名实现、后者覆盖前者 —— 两处必须同时改。
      const res = await tauriInvoke<any>('delete_deploy_module', { moduleId })
      return res.success ? res.data : { success: false, error: res.error }
    },
    scanProject: async (localPath: string) => {
      const res = await tauriInvoke<any>('scan_project', { localPath })
      return res.success ? res.data : {}
    },
    scanProjectModules: async (projectPath: string) => {
      const res = await tauriInvoke<any>('scan_project_modules', { projectPath })
      return res.success ? res.data : { success: false, modules: [], error: '扫描失败' }
    },
    testSsh: async (config: Record<string, unknown>) => {
      const res = await tauriInvoke<any>('test_connection', config)
      return res.success ? res.data : { success: false, error: res.error }
    },
    checkNetworkPermission: database.checkNetworkPermission,
    // Todos
    getAllTodos: todos.getAllTodos,
    addTodo: todos.addTodo,
    updateTodo: todos.updateTodo,
    deleteTodo: todos.deleteTodo,
    getAllTags: todos.getAllTags,
    addTag: todos.addTag,
    deleteTag: todos.deleteTag,
    addSubtask: todos.addSubtask,
    updateSubtask: todos.updateSubtask,
    deleteSubtask: todos.deleteSubtask,
    getSubtasksForTodo: todos.getSubtasksForTodo,
    // Notes
    getAllNotes: notes.getAllNotes,
    addNote: notes.addNote,
    updateNote: notes.updateNote,
    deleteNote: notes.deleteNote,
    getAllNoteGroups: notes.getAllNoteGroups,
    getNoteGroups: notes.getAllNoteGroups,
    addNoteGroup: notes.addNoteGroup,
    updateNoteGroup: notes.updateNoteGroup,
    deleteNoteGroup: notes.deleteNoteGroup,
    // Weekly
    getWeeklyReports: weekly.getWeeklyReports,
    getWeeklyReport: weekly.getWeeklyReport,
    saveWeeklyReport: weekly.saveWeeklyReport,
    // MFA
    getAllMfaSecrets: mfa.getAllMfaSecrets,
    getMfaSecrets: mfa.getAllMfaSecrets,
    addMfaSecret: mfa.addMfaSecret,
    updateMfaSecret: mfa.updateMfaSecret,
    deleteMfaSecret: mfa.deleteMfaSecret,
    // Accounting
    getAccountingRecords: accounting.getAccountingRecords,
    addAccountingRecord: accounting.addAccountingRecord,
    updateAccountingRecord: accounting.updateAccountingRecord,
    deleteAccountingRecord: accounting.deleteAccountingRecord,
    getAccountingCategories: accounting.getAccountingCategories,
    addAccountingCategory: accounting.addAccountingCategory,
    updateAccountingCategory: accounting.updateAccountingCategory,
    deleteAccountingCategory: accounting.deleteAccountingCategory,
    getAccountingStats: accounting.getAccountingStats,
    getAccountingTrend: accounting.getAccountingTrend,
    getBudgets: accounting.getBudgets,
    addBudget: accounting.addBudget,
    updateBudget: accounting.updateBudget,
    deleteBudget: accounting.deleteBudget,
    checkBudgetAlerts: accounting.checkBudgetAlerts,
    getTemplates: accounting.getTemplates,
    addTemplate: accounting.addTemplate,
    updateTemplate: accounting.updateTemplate,
    deleteTemplate: accounting.deleteTemplate,
    useTemplate: accounting.useTemplate,
    uploadAccountingReceipt: accounting.uploadAccountingReceipt,
    getAccountingReceiptFile: accounting.getAccountingReceiptFile,
    exportAccountingCSV: accounting.exportAccountingCSV,
    // Logs
    getLogPresets: logs.getLogPresets,
    logPresetsGetAll: logs.getLogPresets,
    addLogPreset: logs.addLogPreset,
    updateLogPreset: logs.updateLogPreset,
    deleteLogPreset: logs.deleteLogPreset,
    logSearch: async (params: any): Promise<any> => tauriCall("log_search", {
      presetId: (params as any).preset_id || (params as any).presetId,
      keyword: (params as any).keyword || (params as any).query,
      lines: (params as any).lines ?? 50,
      date: (params as any).date ?? null,
      days: (params as any).days ?? null,
      summary: (params as any).summary ?? false
    }),
    logTail: logs.logTail,
    logsLoadMore: logs.logsLoadMore,
    // Settings
    getMenuIcon: settings.getMenuIcon,
    getEncryptionKey: async (): Promise<{ success: boolean; key: string | null; isCustom: boolean }> => {
      return await tauriCall<any>('get_encryption_key')
    },
    rotateEncryptionKey: async (newKey?: string): Promise<{
      success: boolean
      key?: string
      reencrypted?: number
      total?: number
      error?: string
      failed?: string[]
    }> => {
      return await tauriCall<any>('rotate_encryption_key', { newKey })
    },
    getSetting: settings.getSetting,
    setSetting: settings.setSetting,
    dbAutoSnapshotList: settings.dbAutoSnapshotList,
    dbAutoSnapshotSetDisabled: settings.dbAutoSnapshotSetDisabled,
    dbAutoSnapshotClear: settings.dbAutoSnapshotClear,
    getDbConnections: settings.getDbConnections,
    setDbConnections: settings.setDbConnections,
    getNotificationSettings: settings.getNotificationSettings,
    setNotificationSettings: settings.setNotificationSettings,
    // App
    getAppVersion: async (): Promise<string> => {
      try {
        const res = await tauriInvoke<string>('get_app_version')
        return res.success ? (res.data ?? __APP_VERSION__ ?? '1.0.0') : (__APP_VERSION__ ?? '1.0.0')
      } catch {
        return __APP_VERSION__ ?? '1.0.0'
      }
    },
    exportAllData: dataBackup.exportAllData,
    exportData: dataBackup.exportData,
    importJson: dataBackup.importJson,
    exportCsv: dataBackup.exportCsv,
    importAllData: dataBackup.importAllData,
    setAutoBackup: dataBackup.setAutoBackup,
    getAppPath: dataBackup.getAppPath,
    getDataDir: dataBackup.getDataDir,
    setDataDir: dataBackup.setDataDir,
      // WireGuard
    wireguardGetAll: wireguard.wireguardGetAll,
    wireguardGetById: wireguard.wireguardGetById,
    wireguardAdd: wireguard.wireguardAdd,
    wireguardUpdate: wireguard.wireguardUpdate,
    wireguardDelete: wireguard.wireguardDelete,
    wireguardConnect: wireguard.wireguardConnect,
    wireguardDisconnect: wireguard.wireguardDisconnect,
    wireguardGetStatus: wireguard.wireguardGetStatus,
    wireguardGenerateKeypair: wireguard.wireguardGenerateKeypair,
    wireguardDerivePublicKey: wireguard.wireguardDerivePublicKey,
    wireguardParseConf: wireguard.wireguardParseConf,
    wireguardPasswordlessStatus: wireguard.wireguardPasswordlessStatus,
    wireguardPasswordlessInstall: wireguard.wireguardPasswordlessInstall,
    wireguardPasswordlessUninstall: wireguard.wireguardPasswordlessUninstall,
    // Nginx
    getNginxPresets: nginx.getNginxPresets,
    addNginxPreset: nginx.addNginxPreset,
    updateNginxPreset: nginx.updateNginxPreset,
    deleteNginxPreset: nginx.deleteNginxPreset,
    fetchNginxConfig: nginx.fetchNginxConfig,
    testNginxConfig: nginx.testNginxConfig,
    testNginxConfigContent: nginx.testNginxConfigContent,
    deployNginxConfig: nginx.deployNginxConfig,
    getNginxConfigVersions: nginx.getNginxConfigVersions,
    saveNginxConfigVersion: nginx.saveNginxConfigVersion,
    setActiveNginxVersion: nginx.setActiveNginxVersion,
    generateNginxConfig: nginx.generateNginxConfig,
    generateNginxConfigDecomposed: nginx.generateNginxConfigDecomposed,
    previewNginxServer: nginx.previewNginxServer,
    deployNginxConfigDecomposed: nginx.deployNginxConfigDecomposed,
    getServersByPreset: nginx.getServersByPreset,
    addNginxServer: nginx.addNginxServer,
    updateNginxServer: nginx.updateNginxServer,
    deleteNginxServer: nginx.deleteNginxServer,
    getLocationsByServer: nginx.getLocationsByServer,
    addNginxLocation: nginx.addNginxLocation,
    updateNginxLocation: nginx.updateNginxLocation,
    deleteNginxLocation: nginx.deleteNginxLocation,
    getUpstreamsByPreset: nginx.getUpstreamsByPreset,
    addNginxUpstream: nginx.addNginxUpstream,
    updateNginxUpstream: nginx.updateNginxUpstream,
    deleteNginxUpstream: nginx.deleteNginxUpstream,
    getUpstreamServers: nginx.getUpstreamServers,
    addNginxUpstreamServer: nginx.addNginxUpstreamServer,
    updateNginxUpstreamServer: nginx.updateNginxUpstreamServer,
    deleteNginxUpstreamServer: nginx.deleteNginxUpstreamServer,
    getHttpParamsByPreset: nginx.getHttpParamsByPreset,
    addNginxHttpParam: nginx.addNginxHttpParam,
    updateNginxHttpParam: nginx.updateNginxHttpParam,
    deleteNginxHttpParam: nginx.deleteNginxHttpParam,
    getStreamsByPreset: nginx.getStreamsByPreset,
    addNginxStream: nginx.addNginxStream,
    updateNginxStream: nginx.updateNginxStream,
    deleteNginxStream: nginx.deleteNginxStream,
    getCertsByPreset: nginx.getCertsByPreset,
    addNginxCert: nginx.addNginxCert,
    updateNginxCert: nginx.updateNginxCert,
    deleteNginxCert: nginx.deleteNginxCert,
    getTemplatesByPreset: nginx.getTemplatesByPreset,
    addNginxTemplate: nginx.addNginxTemplate,
    updateNginxTemplate: nginx.updateNginxTemplate,
    deleteNginxTemplate: nginx.deleteNginxTemplate,
    getBasicSettings: nginx.getBasicSettings,
    saveBasicSettings: nginx.saveBasicSettings,
    getParamsByPreset: nginx.getParamsByPreset,
    addNginxParam: nginx.addNginxParam,
    updateNginxParam: nginx.updateNginxParam,
    deleteNginxParam: nginx.deleteNginxParam,
    getDenyAllowsByPreset: nginx.getDenyAllowsByPreset,
    addNginxDenyAllow: nginx.addNginxDenyAllow,
    updateNginxDenyAllow: nginx.updateNginxDenyAllow,
    deleteNginxDenyAllow: nginx.deleteNginxDenyAllow,
    getPasswordsByPreset: nginx.getPasswordsByPreset,
    addNginxPassword: nginx.addNginxPassword,
    updateNginxPassword: nginx.updateNginxPassword,
    deleteNginxPassword: nginx.deleteNginxPassword,
    importNginxConfig: nginx.importNginxConfig,
    getNginxPresetStats: nginx.getNginxPresetStats,
    getNginxPresetTargets: nginx.getNginxPresetTargets,
    setNginxPresetTargets: nginx.setNginxPresetTargets,
    syncNginxPresetToServers: nginx.syncNginxPresetToServers,
    syncNginxPresetDecomposed: nginx.syncNginxPresetDecomposed,
    detectAcmeSh: nginx.detectAcmeSh,
    issueNginxCert: nginx.issueNginxCert,
    renewNginxCert: nginx.renewNginxCert,
    getWwwDirsByPreset: nginx.getWwwDirsByPreset,
    addNginxWwwDir: nginx.addNginxWwwDir,
    updateNginxWwwDir: nginx.updateNginxWwwDir,
    deleteNginxWwwDir: nginx.deleteNginxWwwDir,
    uploadNginxWwwDir: nginx.uploadNginxWwwDir,
    cleanNginxWwwDir: nginx.cleanNginxWwwDir,
    getNginxLogsByPreset: nginx.getNginxLogsByPreset,
    addNginxLog: nginx.addNginxLog,
    updateNginxLog: nginx.updateNginxLog,
    deleteNginxLog: nginx.deleteNginxLog,
    resolveNginxLogServer: nginx.resolveNginxLogServer,
    buildNginxLogTailCmd: nginx.buildNginxLogTailCmd,
    // Alert
    getEmailConfig: alert.getEmailConfig,
    saveEmailConfig: alert.saveEmailConfig,
    testEmailConfig: alert.testEmailConfig,
    getAlertServices: alert.getAlertServices,
    addAlertService: alert.addAlertService,
    updateAlertService: alert.updateAlertService,
    deleteAlertService: alert.deleteAlertService,
    getAlertResources: alert.getAlertResources,
    addAlertResource: alert.addAlertResource,
    updateAlertResource: alert.updateAlertResource,
    deleteAlertResource: alert.deleteAlertResource,
    getAlertHistory: alert.getAlertHistory,
    triggerAlertCheck: alert.triggerAlertCheck,
    // Events
    onTaskUpdated: (_callback: (data: any) => void) => { return Promise.resolve(() => {}) },
    onTaskStatusChanged: (_callback: (data: any) => void) => { return Promise.resolve(() => {}) },
    gitSyncStatus: async (): Promise<any> => {
      const res = await tauriInvoke<any>('git_sync_status')
      // Rust returns flat { enabled, remote_url, branch, ... }, not { success, data }
      return (res as any)?.remote_url !== undefined ? res : { enabled: false, status: 'error', error: res.error || 'unknown' }
    },
    gitSyncConfigure: async (params: Record<string, unknown>): Promise<any> => {
      // Convert frontend camelCase to Rust snake_case
      const rustParams: Record<string, unknown> = {}
      if (params.enabled !== undefined) {rustParams.enabled = params.enabled === 'true' || params.enabled === true}
      if (params.remote_url) {rustParams.remote_url = params.remote_url}
      else if (params.remoteUrl) {rustParams.remote_url = params.remoteUrl}
      if (params.branch) {rustParams.branch = params.branch}
      if (params.interval !== undefined) {rustParams.interval = Number(params.interval) || 30}
      if (params.ssh_key) {rustParams.ssh_key = params.ssh_key}
      else if (params.ssh_key_path) {rustParams.ssh_key = params.ssh_key_path}
      else if (params.sshKey) {rustParams.ssh_key = params.sshKey}
      const res = await tauriInvoke<any>('git_sync_configure', { params: rustParams })
      if (!res.success) {throw new Error(res.error)}
      return res.data || res
    },
    gitSyncInit: async (): Promise<any> => {
      const res = await tauriInvoke<any>('git_sync_init')
      if (!res.success) {throw new Error(res.error)}
      return res.data
    },
    gitSyncPull: async (): Promise<any> => {
      const res = await tauriInvoke<any>('git_sync_pull')
      if (!res.success) {throw new Error(res.error)}
      // Rust returns flat { success, output, last_sync }, not { success, data }
      return res
    },
    gitSyncPush: async (): Promise<any> => {
      const res = await tauriInvoke<any>('git_sync_push')
      if (!res.success) {throw new Error(res.error)}
      return res
    },
    // Git Repo Management
    getGitRepos: async (): Promise<any> => {
      const res = await tauriInvoke<any>('get_git_repos')
      return res.success ? (res.data ?? []) : []
    },
    addGitRepo: async (repo: Record<string, unknown>): Promise<any> => { return tauriInvoke('add_git_repo', { data: repo }); },
    updateGitRepo: async (id: number | string, repo: Record<string, unknown>): Promise<any> => { return tauriInvoke('update_git_repo', { id, data: repo }); },
    deleteGitRepo: async (id: number | string): Promise<any> => { return tauriInvoke('delete_git_repo', { id }); },
    validateGitRepoPath: async (path: string): Promise<any> => { return tauriCall('validate_repo_path', { path }); },
    showOpenDialogForDirs: async (options?: { defaultPath?: string }): Promise<{ filePaths?: string[]; canceled?: boolean; unsupported?: boolean }> => {
      // Web 端无法取得**本地绝对路径**：plugin-dialog 未实现，浏览器沙箱也不给路径。
      // 原先这里直接 await open() → 抛错 → 调用方普遍无 catch → 表现为「点了没反应」。
      // 现在如实返回 canceled + unsupported，调用方可据此给出明确提示。
      if (!isTauri()) {return { filePaths: [], canceled: true, unsupported: true }}
      const selected = await open({ directory: true, multiple: false, defaultPath: options?.defaultPath })
      return { filePaths: selected ? [selected] : [] }
    },
    showOpenDialog: async (options?: Record<string, unknown>): Promise<any> => {
      // 同 showOpenDialogForDirs：Web 端取不到本地路径，如实返回而非抛错。
      if (!isTauri()) {return { success: true, canceled: true, filePaths: [], unsupported: true }}
      const filters = (options?.filters as any[])?.map((f: any) => ({
        name: f.name || 'Files',
        extensions: f.extensions || ['*']
      }));
      const filePaths = await open({
        multiple: options?.multiple as boolean || false,
        directory: options?.directory as boolean || false,
        filters: filters,
        title: options?.title as string || '选择文件',
      });
      return { success: true, filePaths: filePaths ? (Array.isArray(filePaths) ? filePaths : [filePaths]) : [] };
    },
    // Git
    getGitCommits: async (path: string, since?: string): Promise<any> => tauriCall('get_git_commits', { repoPath: path, since }),
    scanLocalGitRepos: async (directories?: string[]): Promise<any> => tauriCall('scan_local_repos', { directories: directories ?? [] }),
    getGitBranches: async (path: string): Promise<any> => tauriCall('get_git_branches', { repoPath: path }),
    openInFileManager: async (path: string): Promise<any> => tauriCall('open_in_file_manager', { path }),
    fetchPageContent: async (url: string): Promise<string> => tauriCall('fetch_page_content', { url }),
    fetchPageContentJs: async (url: string): Promise<string> => tauriCall('fetch_page_content_js', { url }),
    // Subtask
    updateTodoCompletionBasedOnSubtasks: async (todoId: string): Promise<any> => { return tauriCall('update_todo_completion_based_on_subtasks', { todoId }); },
    // Project
    // Calculator
    getCalculatorHistory: async (_limit?: number): Promise<any> => { return []; },
    // DB
    dbTest: async (config: Record<string, unknown>): Promise<any> => {
      // 清理重复字段：前端 DBConfig 同时有 database/dbName 和 user/username
      const { database, dbName, user, username, ...rest } = config
      const normalized: Record<string, unknown> = {
        ...rest,
        type: config.type === 'postgresql' ? 'postgres' : config.type,
        username: username || user || '',
        dbName: dbName || database || undefined,
      }
      return tauriCall('db_test', { config: normalized })
    },
    dbGetTableDataFiltered: async (filter: Record<string, unknown>): Promise<any> => {
      // 后端期望 6 个独立参数: id, dbName, tableName, filtersJson, limit, offset
      return tauriCall('db_get_table_data_filtered', {
        id: (filter as any).connId,
        dbName: (filter as any).dbName || (filter as any).database || '',
        tableName: (filter as any).table,
        filtersJson: (filter as any).filters ?? {},
        limit: (filter as any).pageSize ?? (filter as any).limit ?? 100,
        offset: (filter as any).offset ?? 0,
        sortColumn: (filter as any).sortColumn ?? null,
        sortDir: (filter as any).sortDirection ?? null,
      })
    },
    dbGetTablesFiltered: async (filter: Record<string, unknown>): Promise<any> => {
      // 与 dbGetTableDataFiltered 共用同一后端接口
      return tauriCall('db_get_table_data_filtered', {
        id: (filter as any).connectionId,
        dbName: (filter as any).dbName || (filter as any).database || '',
        tableName: (filter as any).tableName,
        filtersJson: (filter as any).filters ?? {},
        limit: (filter as any).limit ?? 100,
        offset: (filter as any).offset ?? 0,
      })
    },
    dbUpdateTableRow: async (connId: string, table: string, oldRow: Record<string, unknown>, newRow: Record<string, unknown>, dbName?: string): Promise<any> => {
      return tauriCall('db_update_table_row', {
        id: connId,
        tableName: table,
        primaryKeyJson: oldRow,
        valuesJson: newRow,
        dbName: dbName || null,
      })
    },
    dbInsertTableRow: async (connId: string, table: string, row: Record<string, unknown>, dbName?: string): Promise<any> => {
      return tauriCall('db_insert_table_row', { id: connId, tableName: table, valuesJson: row, dbName: dbName || null })
    },
    dbDeleteTableRow: async (connId: string, table: string, row: Record<string, unknown>, dbName?: string): Promise<any> => {
      return tauriCall('db_delete_table_row', { id: connId, tableName: table, primaryKeyJson: row, dbName: dbName || null })
    },
    // Menu events — listen to Tauri native menu events
    onMenuNewTask: (callback: () => void) => { return listen('menu:new-task', () => callback()) as Promise<UnlistenFn> },
    onMenuExportMarkdown: (callback: () => void) => { return listen('menu:export-markdown', () => callback()) as Promise<UnlistenFn> },
    onMenuExportWord: (callback: () => void) => { return listen('menu:export-word', () => callback()) as Promise<UnlistenFn> },
    onMenuExportJson: (callback: () => void) => { return listen('menu:export-json', () => callback()) as Promise<UnlistenFn> },
    onMenuImportJson: (callback: () => void) => { return listen('menu:import-json', () => callback()) as Promise<UnlistenFn> },
    onMenuClearCompleted: (callback: () => void) => { return listen('menu:clear-completed', () => callback()) as Promise<UnlistenFn> },
    onMenuSearchTasks: (callback: () => void) => { return listen('menu:search-tasks', () => callback()) as Promise<UnlistenFn> },
    onMenuSelectAll: (callback: () => void) => { return listen('menu:select-all', () => callback()) as Promise<UnlistenFn> },
    onMenuDeleteSelected: (callback: () => void) => { return listen('menu:delete-selected', () => callback()) as Promise<UnlistenFn> },
    onMenuToggleComplete: (callback: () => void) => { return listen('menu:toggle-complete', () => callback()) as Promise<UnlistenFn> },
    onMenuSetPriority: (callback: (priority: string) => void) => { return listen('menu:set-priority', () => callback('')) as Promise<UnlistenFn> },
    onMenuSetTag: (callback: () => void) => { return listen('menu:set-tag', () => callback()) as Promise<UnlistenFn> },
    onMenuAbout: (callback: () => void) => { return listen('menu:about', () => callback()) as Promise<UnlistenFn> },
    onMenuShortcutsHelp: (callback: () => void) => { return listen('menu:shortcuts-help', () => callback()) as Promise<UnlistenFn> },
    onMenuNav: (callback: (view: string) => void) => { return listen('menu:nav', (e) => callback(e.payload as string)) as Promise<UnlistenFn> },
    onMenuToggleLanPanel: (callback: () => void) => { return listen('menu:toggle-lan-panel', () => callback()) as Promise<UnlistenFn> },
    onMenuToggleLocale: (callback: () => void) => { return listen('menu:toggle-locale', () => callback()) as Promise<UnlistenFn> },
    onMenuToggleTheme: (callback: () => void) => { return listen('menu:toggle-theme', () => callback()) as Promise<UnlistenFn> },
    onMenuSearch: (callback: () => void) => { return listen('menu:search', () => callback()) as Promise<UnlistenFn> },
    onMenuSwitchView: (callback: (view: string) => void) => { return listen('menu:switch-view', (e) => callback(e.payload as string)) as Promise<UnlistenFn> },
    onMenuCheckUpdate: (callback: () => void) => { return listen('menu:check-update', () => callback()) as Promise<UnlistenFn> },
    // Nav event
    onNav: (callback: (view: string) => void) => { return listen('menu:nav', (e) => callback(e.payload as string)) as Promise<UnlistenFn> },
    // Collaboration & other events
    onTaskCommentAdded: (callback: (data: any) => void) => { return listen('task-comment-added', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onTaskAssigned: (callback: (data: any) => void) => { return listen('task-assigned', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onDataChanged: (callback: (data: any) => void) => { return listen('data-changed', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onTodosChanged: (callback: () => void) => { return listen('todos-changed', () => callback()) as Promise<UnlistenFn> },
    assistantGetState: async () => tauriCall('assistant_get_state'),
    assistantChat: async (turnId: string, message: string, history: any[], images?: { mediaType: string; dataBase64: string }[]) => { return tauriCall('assistant_chat', { turnId, message, history, images }); },
    assistantAbort: async (turnId: string) => { return tauriCall('assistant_abort', { turnId }); },
    onAssistantEvent: (callback: (data: any) => void) => { return listen('assistant-event', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    listAiProviders: async () => { return (await tauriCall('list_ai_providers')) as any[]; },
    saveAiProvider: async (provider: any) => tauriCall('save_ai_provider', { provider }),
    deleteAiProvider: async (id: string) => tauriCall('delete_ai_provider', { id }),
    fetchAiModels: async (args: { providerId?: string; baseUrl?: string; apiKey?: string; protocol?: string }) => { return tauriCall('fetch_ai_models', args); },
    getActiveAiModel: async () => tauriCall('get_active_ai_model'),
    setActiveAiModel: async (providerId: string, modelId: string) => { return tauriCall('set_active_ai_model', { providerId, modelId }); },
    testAiModel: async (providerId: string, modelId: string) => { return tauriCall('test_ai_model', { providerId, modelId }); },
    testAiModelRaw: async (args: { baseUrl: string; apiKey: string; protocol: string; modelId: string }) => { return tauriCall('test_ai_model_raw', args); },
    openFloatingAssistant: async () => tauriCall('open_floating_assistant'),
    closeFloatingAssistant: async () => tauriCall('close_floating_assistant'),
    toggleFloatingAssistant: async () => tauriCall('toggle_floating_assistant'),
    setFloatingAssistantPinned: async (pinned: boolean) => { return tauriCall('set_floating_assistant_pinned', { pinned }); },
    listAssistantSessions: async (withMessages?: boolean) => { return (await tauriCall('list_assistant_sessions', { withMessages })) as any[]; },
    getAssistantSession: async (id: string) => tauriCall('get_assistant_session', { id }),
    saveAssistantSession: async (id: string, title: string, messages: string) => { return tauriCall('save_assistant_session', { id, title, messages }); },
    deleteAssistantSession: async (id: string) => tauriCall('delete_assistant_session', { id }),
    // AI 配置助手技能
    assistantListSkills: async () => { return (await tauriCall('assistant_list_skills')) as any[]; },
    assistantSaveSkill: async (skill: Record<string, unknown>) => tauriCall('assistant_save_skill', { skill }),
    assistantSetSkillEnabled: async (id: string, enabled: boolean) => tauriCall('assistant_set_skill_enabled', { id, enabled }),
    assistantDeleteSkill: async (id: string) => tauriCall('assistant_delete_skill', { id }),
    assistantResetBuiltinSkills: async () => { return (await tauriCall('assistant_reset_builtin_skills')) as any[]; },
    onDeployProgress: (callback: (data: any) => void) => { return listen('deploy-progress', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onDeployNotification: (callback: (data: any) => void) => { return listen('deploy-notification', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onDeployLogIdCreated: (callback: (data: any) => void) => { return listen('deploy-log-id-created', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    // Log streaming events
    onLogsLine: (callback: (data: any) => void) => { return listen('logs:line', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onLogsServerEnd: (callback: (data: any) => void) => { return listen('logs:server-end', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onLogsError: (callback: (data: any) => void) => { return listen('logs:error', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onLogsStreamStopped: (callback: (data: any) => void) => { return listen('logs:stream-stopped', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onFileReceived: (callback: (data: any) => void) => { return listen('file-received', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onFileTransferCompleted: (callback: (data: any) => void) => { return listen('file-transfer-completed', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onFileTransferError: (callback: (data: any) => void) => { return listen('file-transfer-error', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onFileTransferProgress: (callback: (data: any) => void) => { return listen('file-transfer-progress', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onFileTransferStarted: (callback: (data: any) => void) => { return listen('file-transfer-started', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onGitSyncStatusUpdated: (callback: (data: any) => void) => { return listen('git-sync-status-updated', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onLanPeerDiscovered: (callback: (data: any) => void) => { return listen('lan-peer-discovered', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onLanPeerLost: (callback: (data: any) => void) => { return listen('lan-peer-lost', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onLanPeerAvatarUpdated: (callback: (data: any) => void) => { return listen('lan-peer-avatar-updated', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onMessage: (callback: (data: any) => void) => { return listen('message', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onServerConnected: (callback: (data: any) => void) => { return listen('server-connected', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onServerDisconnected: (callback: (data: any) => void) => { return listen('server-disconnected', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onServerHeartbeatFailed: (callback: (data: any) => void) => { return listen('server-heartbeat-failed', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onSftpUploadDone: (callback: (data: any) => void) => { return listen('sftp-upload-done', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onTerminalClose: (callback: (data: any) => void) => { return listen('terminal-close', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onTerminalData: (callback: (data: any) => void) => { return listen('terminal-data', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onAutoBackupCompleted: (callback: (data: any) => void) => { return listen('auto-backup-completed', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onCollaborationStarted: (callback: (data: any) => void) => { return listen('collaboration-started', (e) => callback(e.payload)) as Promise<UnlistenFn> },
    onCollaborationEnded: (callback: (data: any) => void) => { return listen('collaboration-ended', (e) => callback(e.payload)) as Promise<UnlistenFn> },

    // LAN Chat
    sendFile: async (peerId: string, filePath: string, fileName: string): Promise<any> => { return tauriCall('lan_send_file', { peerId, filePath, fileName }); },
    getMessagesBetween: async (peerId: string): Promise<any> => { return tauriCall('lan_get_message_history', { peerId }); },
    markMessagesRead: async (peerId: string): Promise<any> => { return tauriCall('lan_mark_messages_read', { peerId }); },
    // CICD Tool Checks
    checkJavaAvailable: async (javaHome?: string): Promise<any> => { return tauriCall('check_java', { javaHome: javaHome || null }); },
    checkMavenAvailable: async (mavenHome?: string): Promise<any> => { return tauriCall('check_maven', { mavenHome: mavenHome || null }); },
    checkNodeAvailable: async (nodeHome?: string): Promise<any> => { return tauriCall('check_node', { nodeHome: nodeHome || null }); },
    // Todo Batch Operations
    deleteTodos: async (ids: string[]): Promise<any> => { return tauriCall('delete_many', { ids }); },
    updateTodoOrder: async (items: any[]): Promise<any> => { return tauriCall('update_order', { items }); },
    createRepeatInstance: async (todoId: string): Promise<any> => { return tauriCall('create_repeat_instance', { todoId }); },
    // SFTP Operations
    uploadFile: async (serverId: string, remotePath: string, localPath: string): Promise<any> => { return tauriCall('sftp_upload_file', { serverId, remotePath, localPath }); },
    // 带进度事件的上传：通过 'sftp:upload-progress' 事件上报进度
    uploadFileWithProgress: async (uploadId: string, serverId: string, serverName: string, remotePath: string, localPath: string, fileName: string): Promise<any> => {
      return tauriCall('sftp_upload_file_with_progress', { uploadId, serverId, serverName, remotePath, localPath, fileName });
    },
    // 监听 SFTP 上传进度事件，返回 Promise<UnlistenFn>（取消监听）
    onSftpUploadProgress: async (handler: (payload: { uploadId: string; serverId: string; serverName: string; fileName: string; uploaded: number; total: number; percent: number }) => void): Promise<UnlistenFn> => {
      return listen('sftp:upload-progress', (event: any) => {
        handler(event.payload as any);
      });
    },
    downloadFile: async (serverId: string, remotePath: string, localPath: string): Promise<any> => { return tauriCall('sftp_download_file', { serverId, remotePath, localPath }); },
    uploadFolder: async (serverId: string, remotePath: string, localPath: string): Promise<any> => { return tauriCall('sftp_upload_folder', { serverId, remotePath, localPath }); },
    sftpUploadFolderZip: async (serverId: string, localDir: string, remoteDir: string): Promise<any> => { return tauriCall('sftp_upload_folder_zip', { serverId, localDir, remoteDir }); },
    // 带进度事件的下载：通过 'sftp:download-progress' 事件上报进度
    downloadFileWithProgress: async (downloadId: string, serverId: string, serverName: string, remotePath: string, localPath: string, fileName: string): Promise<any> => {
      return tauriCall('sftp_download_file_with_progress', { downloadId, serverId, serverName, remotePath, localPath, fileName });
    },
    // 监听 SFTP 下载进度事件，返回 Promise<UnlistenFn>（取消监听）
    onSftpDownloadProgress: async (handler: (payload: { downloadId: string; serverId: string; serverName: string; fileName: string; downloaded: number; total: number }) => void): Promise<UnlistenFn> => {
      return listen('sftp:download-progress', (event: any) => {
        handler(event.payload as any);
      });
    },
    getDownloadsDir: async (): Promise<any> => { return tauriCall('sftp_get_downloads_dir'); },
    // MFA
    parseOtpAuthUri: async (uri: string): Promise<any> => { return tauriCall('mfa_parse_uri', { uri }); },
    // Notification
    notificationTest: async (): Promise<any> => { return tauriCall('notification_test'); },
    playSound: async (): Promise<any> => { return tauriCall('play_sound'); },
    // Log
    readLogFile: async (filePath: string): Promise<any> => { return tauriCall('read_log_file', { filePath }); },
    // 分页读取日志文件：后端预拼接 HTML，前端只渲染
    readLogFileLines: async (filePath: string, start: number, count: number, keyword?: string): Promise<{
      totalLines: number;
      lines: Array<{ lineNo: number; html: string }>;
      start: number;
      end: number;
    }> => { return tauriCall('read_log_file_lines', { filePath, start, count, keyword: keyword ?? null }); },
    // 查找日志文件中所有匹配关键字的行号（vim 式搜索）
    findLogMatches: async (filePath: string, keyword: string): Promise<number[]> => {
      const res = await tauriCall<{ matchLineNos: number[] }>('find_log_matches', { filePath, keyword });
      return res?.matchLineNos ?? [];
    },
    // 解压本地 .gz 文件，返回解压后的文件路径
    gunzipLocalFile: async (gzPath: string): Promise<{ decompressedPath: string; bytesWritten: number }> => {
      return tauriCall('gunzip_local_file', { gzPath });
    },
    // LAN Chat
    startLan: async (userId: string, userName: string) => tauriCall("lan_start", { userId, userName }),
    getUserInfo: async () => tauriCall("lan_get_user_info"),
    setStatus: async (status: string) => tauriCall("lan_set_status", { status }),
    refreshDiscovery: async () => tauriCall("lan_refresh_discovery"),
    getAllUnreadCounts: async (userId: string) => tauriCall("lan_get_all_unread_counts", { userId }),
    getStatus: async () => tauriCall("lan_get_status"),
    getNetworkInfo: async () => tauriCall("lan_get_network_info"),
    getReceivePath: async () => {
      const res = await tauriCall("lan_get_receive_path")
      return (res as any)?.data as string || res as string || ''
    },
    getPeers: async (): Promise<any> => tauriCall("lan_get_peers"),
    setNickName: async (name: string) => tauriCall("lan_set_nick_name", { name }),
    setAvatar: async (avatar: string) => tauriCall("lan_set_avatar", { avatar }),
    setReceivePath: async (path: string) => tauriCall("lan_set_receive_path", { path }),
    openFile: async (filePath: string) => tauriCall("lan_open_file", { filePath }),
    openFileFolder: async (filePath: string) => tauriCall("lan_open_file_folder", { filePath }),
    saveTempFile: async (base64Data: string, fileName: string): Promise<string | null> => {
      // tauriCall 已解包：检查 success 后返回 res.data，所以 res 这里就是 { path: "..." }
      const res = await tauriCall<any>('lan_save_temp_file', { base64Data, fileName });
      if (!res) {return null;}
      return typeof res === 'string' ? res : (res.path ?? null);
    },
    loadLocalFileAsBase64: async (filePath: string) => tauriCall("lan_load_local_file_as_base64", { filePath }),
    // lanchat：本机 profile（昵称等）。旧 lan_get_user_info 已随 LAN 删除，
    // todo 协作取用户名改走这里。
    lcGetProfile: async (): Promise<{ device_id?: string; nickname?: string } | null> => {
      return tauriCall('lc_get_profile')
    },
    // SSH Terminal
    connectServer: async (serverId: string) => tauriCall("connect_server", { serverId }),
    disconnectServer: async (serverId: string) => tauriCall("disconnect_server", { serverId }),
    isServerConnected: async (serverId: string) => tauriCall("is_server_connected", { serverId }),
    createTerminal: async (serverId: string, terminalId: string, rows?: number, cols?: number) => tauriCall("create_terminal", { serverId, terminalId, rows, cols }),
    writeTerminal: async (terminalId: string, data: string) => tauriCall("write_to_terminal", { terminalId, data }),
    resizeTerminal: async (terminalId: string, cols: number, rows: number) => tauriCall("resize_terminal", { terminalId, cols, rows }),
    closeTerminal: async (terminalId: string) => tauriCall("close_terminal", { terminalId }),
    readTerminal: async (terminalId: string) => tauriCall("read_terminal", { terminalId }, true),
    isTerminalActive: async (terminalId: string) => tauriCall("is_terminal_active", { terminalId }),
    // Deploy
    deploy: async (configId: string, confirmed?: boolean, branch?: string, environment?: string) => tauriCall("deploy", { configId, confirmed, branch, environment: environment || undefined }),
    cancelDeploy: async (deployLogId: string) => tauriCall("cancel_deploy", { deployLogId }),
    rollback: async (configId: string, logId: string) => tauriCall("rollback", { configId, logId }),
    getDeployLogs: async (configId: string, limit?: number) => tauriCall("get_deploy_logs", { configId, limit }),
    getDeployStepLogs: async (deployLogId: string) => tauriCall("get_deploy_step_logs", { deployLogId }),
    writeSystemLog: async (level: string, prefix: string, message: string) => {
      await tauriInvoke("write_system_log", { level, prefix, message }, true)
    },
    // SFTP
    getServerMonitor: async (serverId: string, commands: string[]) => tauriCall("get_server_monitor", { serverId, commands }),
    listSftpDir: async (serverId: string, path: string) => tauriCall("list_sftp_dir", { serverId, path }),
    openSftpFileEditor: async (serverId: string, filePath: string) => tauriCall("open_sftp_file_editor", { serverId, filePath }),
  writeSftpFile: async (serverId: string, filePath: string, content: string) => tauriCall("write_sftp_file", { serverId, filePath, content }),
  extractSftpArchive: async (serverId: string, filePath: string) => tauriCall("extract_sftp_archive", { serverId, filePath }),
    deleteSftpFile: async (serverId: string, filePath: string, isDir = false) => tauriCall("delete_sftp_file", { serverId, filePath, isDir }),
    sftpCreateDir: async (serverId: string, path: string) => tauriCall("sftp_create_dir", { serverId, path }),
    // Redis Stream
    dbRedisStreamInfo: async (id: string, dbIndex: number, stream: string) => tauriCall("db_redis_stream_info", { id, dbIndex, stream }),
    dbRedisStreams: async (id: string, dbIndex: number, pattern: string) => tauriCall("db_redis_streams", { id, dbIndex, pattern }),
    dbRedisStreamAdd: async (id: string, dbIndex: number, stream: string, fields: Record<string, unknown>) => tauriCall("db_redis_stream_add", { id, dbIndex, stream, data: fields }),
    dbRedisStreamMessages: async (id: string, dbIndex: number, stream: string, start: string, end: string, count?: number) => tauriCall("db_redis_stream_messages", { id, dbIndex, stream, count, start, end }),
    dbRedisStreamDel: async (id: string, dbIndex: number, stream: string, entryId: string) => tauriCall("db_redis_stream_del", { id, dbIndex, stream, msgId: entryId }),
    dbRedisStreamDelete: async (id: string, dbIndex: number, stream: string) => tauriCall("db_redis_stream_delete", { id, dbIndex, stream }),
    dbRedisStreamConsumers: async (id: string, dbIndex: number, stream: string, group: string) => tauriCall("db_redis_stream_consumers", { id, dbIndex, stream, group }),
    dbRedisStreamPending: async (id: string, dbIndex: number, stream: string, group: string) => tauriCall("db_redis_stream_pending", { id, dbIndex, stream, group }),
    dbRedisStreamGroupCreate: async (id: string, dbIndex: number, stream: string, group: string) => tauriCall("db_redis_stream_group_create", { id, dbIndex, stream, group }),
    dbRedisStreamGroupDestroy: async (id: string, dbIndex: number, stream: string, group: string) => tauriCall("db_redis_stream_group_destroy", { id, dbIndex, stream, group }),
    dbRedisStreamClaim: async (id: string, dbIndex: number, stream: string, group: string, consumer: string, entryId: string) => tauriCall("db_redis_stream_claim", { id, dbIndex, stream, group, consumer, msgIds: [entryId] }),
    dbRedisStreamAck: async (id: string, dbIndex: number, stream: string, group: string, entryId: string) => tauriCall("db_redis_stream_ack", { id, dbIndex, stream, group, msgIds: [entryId] }),
    dbRedisStreamRetry: async (id: string, dbIndex: number, stream: string, group: string, entryId: string) => tauriCall("db_redis_stream_retry", { id, dbIndex, stream, group, consumer: "retry", msgIds: [entryId] }),
    dbRedisStreamTrim: async (id: string, dbIndex: number, stream: string, maxLen: number) => tauriCall("db_redis_stream_trim", { id, dbIndex, stream, count: maxLen }),
    dbRedisZSetRemove: async (id: string, dbIndex: number, key: string, member: string) => tauriCall("db_redis_zset_remove", { id, dbIndex, key, member }),
    dbRedisZSetRange: async (id: string, dbIndex: number, key: string, start: number, stop: number) => tauriCall("db_redis_zset_range", { id, dbIndex, key, start, stop }),
    // Logs
    logsStartStream: async (params: Record<string, unknown>) => tauriCall("logs_start_stream", { params }),
    logsStopStream: async (streamId: string) => tauriCall("logs_stop_stream", { streamId }),
    logPresetsUpdate: async (id: string, updates: Record<string, unknown>) => tauriCall("update_log_preset", { id, updates }),
    logPresetsAdd: async (preset: Record<string, unknown>) => tauriCall("add_log_preset", { preset }),
    logPresetsDelete: async (id: string) => tauriCall("delete_log_preset", { id }),
    // MFA
    generateTotp: async (secret: string, digits?: number, period?: number, algorithm?: string): Promise<string> => {
      const res: any = await tauriCall("generate_totp", { secret, digits, period, algorithm }, true)
      // 后端返回 { code, remaining, algorithm }，取 code 字段（曾整个对象被当验证码显示成 JSON）
      return res && typeof res === 'object' && 'code' in res ? String(res.code) : ''
    },
    // API Requests
    apiRequestsUpdate: async (id: string, updates: Record<string, unknown>) => tauriCall("api_requests_update", { id, updates }),
    apiRequestsAdd: async (req: Record<string, unknown>) => tauriCall("api_requests_add", { req }),
    apiRequestsDelete: async (id: string) => tauriCall("api_requests_delete", { id }),
    apiRequestsGetAll: async () => tauriCall("api_requests_get_all"),
    apiHttpRequest: async (req: Record<string, unknown>) => tauriCall("api_http_request", { req }),
    // Todo Collaboration
    assignTask: async (todoId: string, userId: string) => tauriCall("assign_task", { todoId, userId }),
    broadcastTaskUpdate: async (todo: Record<string, unknown>) => tauriCall("broadcast_task_update", { todo }),
    broadcastTaskComment: async (todoId: string, comment: Record<string, unknown>) => tauriCall("broadcast_task_comment", { todoId, comment }),
    getTodos: async () => tauriCall("get_todos"),
    getTags: async () => tauriCall("get_all_tags"),
    syncTaskStatus: async (todoId: string, completed: boolean) => tauriCall("lan_sync_task_status", { taskJson: JSON.stringify({ todoId, completed }) }),
    // Misc
    screenshot: async () => tauriCall("screenshot"),
    exportWordReport: async (params: Record<string, unknown>) => tauriCall("export_word_report", { params }),
    // LAN
    ...lan,
    // IM（多用户即时通信）
    ...im,
    // Git Operations
    gitStatus: async (repoPath: string) => tauriCall('git_status', { repoPath }),
    gitCurrentBranch: async (repoPath: string) => tauriCall('git_current_branch', { repoPath }),
    gitBranches: async (repoPath: string) => tauriCall('git_branches', { repoPath }),
    gitLog: async (repoPath: string, limit?: number) => tauriCall('git_log', { repoPath, limit }),
    gitDiff: async (repoPath: string, file?: string) => tauriCall('git_diff', { repoPath, file }),
    gitAdd: async (repoPath: string, files: string[]) => tauriCall('git_add', { repoPath, files }),
    gitReset: async (repoPath: string, file?: string) => tauriCall('git_reset', { repoPath, file }),
    gitCommit: async (repoPath: string, message: string, files?: string[], signoff?: boolean, noVerify?: boolean) => tauriCall('git_commit', { repoPath, message, files, signoff: signoff ?? false, noVerify: noVerify ?? false }),
    gitCheckout: async (repoPath: string, branch: string) => tauriCall('git_checkout', { repoPath, branch }),
    gitCreateBranch: async (repoPath: string, branchName: string, from?: string) => tauriCall('git_create_branch', { repoPath, branchName, from }),
    gitDeleteBranch: async (repoPath: string, branchName: string, force: boolean) => tauriCall('git_delete_branch', { repoPath, branchName, force }),
    gitMerge: async (repoPath: string, branch: string) => tauriCall('git_merge', { repoPath, branch }),
    gitPull: async (repoPath: string) => tauriCall('git_pull', { repoPath }),
    gitPush: async (repoPath: string) => tauriCall('git_push', { repoPath }),
    gitForcePush: async (repoPath: string) => tauriCall('git_force_push', { repoPath }),
    gitFetch: async (repoPath: string, remote?: string) => tauriCall('git_fetch', { repoPath, remote }),
    gitRemotes: async (repoPath: string) => tauriCall('git_remotes', { repoPath }),
    gitDiscardChanges: async (repoPath: string, file: string) => tauriCall('git_discard_changes', { repoPath, file }),
    gitStashSave: async (repoPath: string, message?: string, includeUntracked?: boolean, keepIndex?: boolean) => 
      tauriCall('git_stash_save', { repoPath, message, includeUntracked, keepIndex }),
    gitStashList: async (repoPath: string) => tauriCall('git_stash_list', { repoPath }),
    gitStashShow: async (repoPath: string, stashRef?: string) => tauriCall('git_stash_show', { repoPath, stashRef }),
    gitStashApply: async (repoPath: string, stashRef?: string) => tauriCall('git_stash_apply', { repoPath, stashRef }),
    gitStashPop: async (repoPath: string, stashRef?: string) => tauriCall('git_stash_pop', { repoPath, stashRef }),
    gitStashDrop: async (repoPath: string, stashRef?: string) => tauriCall('git_stash_drop', { repoPath, stashRef }),
    gitListTags: async (repoPath: string) => tauriCall('git_list_tags', { repoPath }),
    gitCreateTag: async (repoPath: string, tagName: string, message?: string, force?: boolean) => 
      tauriCall('git_create_tag', { repoPath, tagName, message, force }),
    gitDeleteTag: async (repoPath: string, tagName: string) => tauriCall('git_delete_tag', { repoPath, tagName }),
    gitRebase: async (repoPath: string, targetBranch: string, onto?: string) => tauriCall('git_rebase', { repoPath, targetBranch, onto }),
    gitRebaseAbort: async (repoPath: string) => tauriCall('git_rebase_abort', { repoPath }),
    gitRebaseContinue: async (repoPath: string) => tauriCall('git_rebase_continue', { repoPath }),
    gitRebaseInteractive: async (repoPath: string, baseCommit: string, operations: any[]) => tauriCall('git_rebase_interactive', { repoPath, baseCommit, operations }),
    gitRebaseTodoList: async (repoPath: string, baseCommit: string) => tauriCall('git_rebase_todo_list', { repoPath, baseCommit }),
    gitFileHistory: async (repoPath: string, filePath: string, limit?: number) => tauriCall('git_file_history', { repoPath, filePath, limit }),
    gitUnpushedCommits: async (repoPath: string) => tauriCall('git_unpushed_commits', { repoPath }),
    gitCherryPick: async (repoPath: string, commitHash: string, noCommit?: boolean) => tauriCall('git_cherry_pick', { repoPath, commitHash, noCommit }),
    gitRevert: async (repoPath: string, commitHash: string, noCommit?: boolean) => tauriCall('git_revert', { repoPath, commitHash, noCommit }),
    gitAmendCommit: async (repoPath: string, message: string) => tauriCall('git_amend_commit', { repoPath, message }),
    gitResetToCommit: async (repoPath: string, commitHash: string, mode: string) => tauriCall('git_reset_to_commit', { repoPath, commitHash, mode }),
    gitFileBlame: async (repoPath: string, filePath: string) => tauriCall('git_file_blame', { repoPath, filePath }),
    gitSubmoduleList: async (repoPath: string) => tauriCall('git_submodule_list', { repoPath }),
    gitSubmoduleInit: async (repoPath: string, recursive: boolean) => tauriCall('git_submodule_init', { repoPath, recursive }),
    gitAddRemote: async (repoPath: string, name: string, url: string) => tauriCall('git_add_remote', { repoPath, name, url }),
    gitDeleteRemote: async (repoPath: string, name: string) => tauriCall('git_delete_remote', { repoPath, name }),
    gitRenameBranch: async (repoPath: string, oldName: string, newName: string) => tauriCall('git_rename_branch', { repoPath, oldName, newName }),
    gitDiffBranches: async (repoPath: string, target: string) => tauriCall('git_diff_branches', { repoPath, target }),
    gitPushTags: async (repoPath: string) => tauriCall('git_push_tags', { repoPath }),
    gitClean: async (repoPath: string, dryRun: boolean, force: boolean, includeIgnored: boolean, directories: boolean) => tauriCall('git_clean', { repoPath, dryRun, force, includeIgnored, directories }),
    gitDeleteRemoteBranch: async (repoPath: string, branch: string) => tauriCall('git_delete_remote_branch', { repoPath, branch }),
    gitCheckoutRemoteBranch: async (repoPath: string, branch: string) => tauriCall('git_checkout_remote_branch', { repoPath, branch }),
    gitGetFileAtRevision: async (repoPath: string, commit: string, path: string) => tauriCall<string>('git_get_file_at_revision', { repoPath, commit, path }),
    // Git 高级操作
    gitSubmoduleUpdate: async (repoPath: string, submodulePath: string, recursive: boolean) => tauriCall('git_submodule_update', { repoPath, submodulePath, recursive }),
    gitSubmoduleUpdateAll: async (repoPath: string, recursive: boolean) => tauriCall('git_submodule_update_all', { repoPath, recursive }),
    gitCompareCommits: async (repoPath: string, commit1: string, commit2: string) => tauriCall('git_compare_commits', { repoPath, commit1, commit2 }),
    gitCreatePatch: async (repoPath: string, commit1: string, commit2: string) => tauriCall('git_create_patch', { repoPath, commit1, commit2 }),
    gitApplyPatch: async (repoPath: string, patchContent: string) => tauriCall('git_apply_patch', { repoPath, patchContent }),
    gitRawCommand: async (repoPath: string, args: string[]) => tauriCall('git_raw_command', { repoPath, args }),
    getGitCommitDetail: async (repoPath: string, commitHash: string) => tauriCall('get_git_commit_detail', { repoPath, commitHash }),
    // 文件浏览
    getFileTree: async (repoPath: string, subdir?: string) => tauriCall<any[]>('get_file_tree', { repoPath, subdir }),
    readFileContent: async (repoPath: string, filePath: string) => tauriCall<string>('read_file_content', { repoPath, filePath }),
  readLogCacheFile: async (path: string) => tauriCall<string>('read_log_cache_file', { path }),
    saveFileContent: async (repoPath: string, filePath: string, content: string) => tauriCall<void>('save_file_content', { repoPath, filePath, content }),

    // ============ 操作审计 ============
    // ===== 登录二次验证（TOTP）=====
    // 走 authApi 直连（这些是 /api/auth/* 路由，不是 /api/invoke 命令）
    totpStatus: () => authFetch('/api/auth/totp/status'),
    totpSetup: () => authFetch('/api/auth/totp/setup', { method: 'POST' }),
    totpEnable: (code: string) =>
      authFetch('/api/auth/totp/enable', { method: 'POST', body: { code } }),
    totpDisable: (password: string, code: string) =>
      authFetch('/api/auth/totp/disable', { method: 'POST', body: { password, code } }),
    totpRegenRecovery: (password: string, code: string) =>
      authFetch('/api/auth/totp/recovery-codes', { method: 'POST', body: { password, code } }),
    auditList: async (actor?: string, result?: string, limit = 100, offset = 0): Promise<any> =>
      tauriCall('audit_list', { actor: actor ?? null, result: result ?? null, limit, offset }),

    // ============ CLI 安装器 ============
    checkCliVersion: async (): Promise<any> => tauriCall('check_cli_version'),
    installCli: async (): Promise<any> => tauriCall('install_cli'),
    syncUserSkills: async (): Promise<any> => tauriCall('sync_user_skills'),

    // ============ Floating Todo ============
    openFloatingTodo: async () => tauriCall('open_floating_todo'),
    closeFloatingTodo: async () => tauriCall('close_floating_todo'),
    toggleFloatingTodo: async () => tauriCall('toggle_floating_todo'),
    setFloatingTodoPinned: async (pinned: boolean) => tauriCall('set_floating_todo_pinned', { pinned }),

  }

  return cachedAPI as TauriAPI
}

// ============ 账号管理 API（【桌面端独占】）============
//
// 账号管理只在桌面端 App 可见可用；Web 端（浏览器 / 局域网 / 公网隧道）不暴露。
// 后端双重防线：本组接口挂在需要 JWT 的路由下，且 handler 内校验**请求来源是否为
// 回环**（非回环一律 403，`code: "desktop-only"`，与角色无关）；
// 前端隐藏 Tab 只是体验优化，不是安全边界。

/** 账号信息（后端**永不返回 password_hash**）。 */
export interface AdminUser {
  id: string
  username: string
  role: string
  created_at: string
}

/**
 * 账号管理 API（**桌面端独占，走 IPC**）。
 *
 * **为什么是 IPC 而不是 HTTP**：账号管理是桌面端本机功能，桌面端 App 通过 Tauri
 * IPC 直连 core（`account_*` 命令），**无需 JWT、无需本机 Web 服务在跑**。
 * 历史实现误用 HTTP（`/api/admin/*`），导致桌面端因无 `supertool_token` 而 401。
 *
 * **不变量**：Web 端 `/api/invoke` dispatch **不注册** `account_*` 命令 ——
 * 因此账号管理对 Web / 公网**结构性不可达**（不是靠运行时来源判定）。
 * 前端 `SettingsView` 也仅在 `isTauri()` 时渲染该 Tab（双重）。
 */
export const adminApi = {
  /** 列出全部账号（用户名/角色/创建时间）。 */
  listUsers: async (): Promise<{ users: AdminUser[] }> => {
    const res = await tauriInvoke<{ users: AdminUser[] }>('account_list_users')
    if (!res.success) {throw new Error(res.error || '加载账号失败')}
    return res.data as { users: AdminUser[] }
  },

  /** 新建账号（role 缺省为普通用户）。 */
  createUser: async (
    username: string,
    password: string,
    role?: string,
  ): Promise<{ user: AdminUser }> => {
    const res = await tauriInvoke<{ user: AdminUser }>('account_create_user', {
      username,
      password,
      role: role ?? null,
    })
    if (!res.success) {throw new Error(res.error || '创建账号失败')}
    return res.data as { user: AdminUser }
  },

  /** 改密 / 改角色（至少给一项）。 */
  updateUser: async (
    id: string,
    patch: { password?: string; role?: string },
  ): Promise<{ user: AdminUser }> => {
    const res = await tauriInvoke<{ user: AdminUser }>('account_update_user', {
      id,
      password: patch.password ?? null,
      role: patch.role ?? null,
    })
    if (!res.success) {throw new Error(res.error || '更新账号失败')}
    return res.data as { user: AdminUser }
  },

  /** 删除账号（后端防呆：最后一个 admin / 内置 desktop 均拒绝）。 */
  deleteUser: async (id: string): Promise<void> => {
    const res = await tauriInvoke<unknown>('account_delete_user', { id })
    if (!res.success) {throw new Error(res.error || '删除账号失败')}
  },
}

/** 图片压缩参数（与 core::logic::image_compress::CompressOptions 对齐）。 */
export interface ImageCompressOptions {
  quality?: number
  targetFormat?: string | null
  maxWidth?: number | null
  maxHeight?: number | null
  lossless?: boolean
}

/** 图片压缩结果（与 core::logic::image_compress::CompressResult 对齐）。 */
export interface ImageCompressResult {
  outputPath: string
  originalBytes: number
  compressedBytes: number
  savedBytes: number
  savedPercent: number
  format: string
  unchanged: boolean
  width: number
  height: number
  note?: string | null
}

/** 图片处理 API（桌面端专属：依赖本机 Python 与图像库）。 */
export function useImageAPI() {
  return {
    //
    // 这几个命令**桌面端专属**（依赖本机 Python/图像库；Web 端没有对应实现）。
    // 走统一层而非裸 invoke 的价值：Web 模式下能给出**可读的降级提示**，
    // 而不是让 `invoke is not a function` 之类的底层错误冒到界面上。
    imageCompress: async (path: string, quality: number, format: string) => {
      const res = await tauriInvoke<ImageCompressResult>('image_compress', { path, quality, format })
      if (!res.success) {throw new Error(res.error || '压缩失败')}
      return res.data as ImageCompressResult
    },
    imageCompressWithOptions: async (path: string, options: ImageCompressOptions = {}) => {
      const res = await tauriInvoke<ImageCompressResult>('image_compress_with_options', {
        path,
        options,
      })
      if (!res.success) {throw new Error(res.error || '压缩失败')}
      return res.data as ImageCompressResult
    },
    imageResize: async (
      path: string,
      width: number | null,
      height: number | null,
      keepAspect: boolean,
      percent?: number,
    ) => {
      const res = await tauriInvoke<string>('image_resize', {
        path,
        width,
        height,
        keepAspect,
        // 百分比缩放：仅在未给宽高时才有意义（后端也是这个优先级）
        percent: percent ?? null,
      })
      if (!res.success) {throw new Error(res.error || '缩放失败')}
      return res.data as string
    },
    imageConvert: async (path: string, targetFormat: string) => {
      const res = await tauriInvoke<string>('image_convert', { path, targetFormat })
      if (!res.success) {throw new Error(res.error || '格式转换失败')}
      return res.data as string
    },
    imageCrop: async (path: string, x: number, y: number, width: number, height: number) => {
      const res = await tauriInvoke<string>('image_crop', { path, x, y, width, height })
      if (!res.success) {throw new Error(res.error || '裁剪失败')}
      return res.data as string
    },
    imageRemoveBg: async (path: string, options?: RemoveBgOptions) => {
      const res = await tauriInvoke<string>('image_remove_bg', {
        path,
        // 传 undefined 会让 serde 用默认值（后端 options 是 Option<RemoveBgOptions>）
        options: options ?? null,
      })
      if (!res.success) {throw new Error(res.error || '抠图失败')}
      return res.data as string
    },
    removeBgCancel: async () => {
      const res = await tauriInvoke<boolean>('remove_bg_cancel', {})
      // 取消是尽力而为：失败不抛错（前端只想安静地停止等待）
      return !!res.success && res.data === true
    },
    rembgStatus: async () => {
      const res = await tauriInvoke<{
        available: boolean
        python: string | null
        hint: string | null
        candidates: string[]
      }>('rembg_status', {})
      if (!res.success) {throw new Error(res.error || '无法查询抠图环境')}
      return res.data as any
    },
    rembgInstall: async () => {
      const res = await tauriInvoke<string>('rembg_install', {})
      if (!res.success) {throw new Error(res.error || '安装失败')}
      return res.data as string
    },
    aiImageStatus: async () => {
      const res = await tauriInvoke<{
        modelsDir: string
        runtime: boolean
        models: Record<string, { label: string; ready: boolean; sizeMb: number; downloadMb: number }>
      }>('ai_image_status', {})
      if (!res.success) {throw new Error(res.error || '无法查询 AI 环境')}
      return res.data as any
    },
    aiModelEnsure: async (model: 'sam' | 'lama' | 'face-hyperswap' | 'face-hyperswap_1a') => {
      const res = await tauriInvoke<void>('ai_model_ensure', { model })
      if (!res.success) {throw new Error(res.error || '模型下载失败')}
    },
    aiSamSegment: async (imageBase64: string, points: [number, number, number][]) => {
      const res = await tauriInvoke<string>('ai_sam_segment', { imageBase64, points })
      if (!res.success) {throw new Error(res.error || '分割失败')}
      return res.data as string
    },
    aiLamaInpaint: async (imageBase64: string, maskBase64: string | null, expand?: number) => {
      const res = await tauriInvoke<string>('ai_lama_inpaint', {
        imageBase64,
        maskBase64: maskBase64 ?? null,
        expand: expand ?? null,
      })
      if (!res.success) {throw new Error(res.error || '修复失败')}
      return res.data as string
    },
    aiFaceSwap: async (targetBase64: string, sourceBase64: string, restore?: boolean, model?: 'hyperswap_1a' | 'hyperswap') => {
      const res = await tauriInvoke<string>('ai_face_swap', { targetBase64, sourceBase64, restore: restore ?? null, model: model ?? null })
      if (!res.success) {throw new Error(res.error || '换脸失败')}
      return res.data as string
    },
    aiCancel: async () => {
      const res = await tauriInvoke<boolean>('ai_cancel', {})
      return !!res.success && res.data === true
    },
  }
}
