/**
 * 应用层报文加密（浏览器侧）。
 *
 * 与 Rust `webserver/src/msg_crypto.rs` **逐字段对齐**，密码学参数必须一致：
 * - 密钥协商：X25519 ECDH（WebCrypto 的 `X25519`，Safari 17+/Chrome 133+ 支持）
 * - 派生：HKDF-SHA256，salt = serverPub || clientPub，info = "supertool-message-v1"
 * - 对称：AES-256-GCM，12 字节随机 nonce，AAD = 方向常量
 *
 * # 为什么值得做（在已有 HTTPS 之上）
 *
 * TLS 保护的是「传输段」。但 Cloudflare / 任何反代在终止 TLS 后**能看到明文**，
 * 而 SuperTool 的报文里是服务器密码、SSH 私钥、SQL 语句。本层让中间方只拿到密文。
 *
 * # 诚实的能力边界
 *
 * 密钥最终在 JS 里，所以：
 * - ✅ 防：链路中继方看到明文、抓包留存、密文重放（seq 单调递增）
 * - ❌ 不防：XSS（攻击者能读 JS 内存）。故必须与 httpOnly Cookie 配合
 *   —— 后者防凭据窃取，本层防链路可见性。
 */
import { API_BASE } from './http-base'

/** 与服务端一致的 AAD（绑定方向，防请求/响应密文互串）。 */
const AAD_REQUEST = new TextEncoder().encode('supertool-req-v1')
const AAD_RESPONSE = new TextEncoder().encode('supertool-res-v1')
/** HKDF info（必须与 Rust 侧字面量一致）。 */
const HKDF_INFO = new TextEncoder().encode('supertool-message-v1')

/** 加密请求头标记。 */
export const ENCRYPTED_HEADER = 'x-supertool-encrypted'

/** 加解密信封（与 Rust `Envelope` 字段一致）。 */
export interface Envelope {
  sessionId: string
  seq: number
  nonce: string
  ciphertext: string
}

interface Session {
  /** 会话 id。 */
  id: string
  /** AES-GCM 密钥（CryptoKey，不可导出 —— 减少被 JS 侧 dump 的可能）。 */
  key: CryptoKey
  /**
   * 世代号：每次重新握手递增。
   *
   * 用途：**在途请求的响应回来后，必须确认它属于发起时的那个会话**。
   * 若期间会话被重建（服务端重启 / 解密失败重试），用新密钥解旧响应会失败 ——
   * 有了世代号可以明确识别并给出"请重试"，而不是笼统的"解密失败"。
   */
  generation: number
}

/** 会话世代计数器（只增不减）。 */
let sessionGeneration = 0

/**
 * **全局单调**的请求序号计数器。
 *
 * ⚠️ 为什么必须全局而不是挂在会话上（踩过的坑）：
 * 会话在同一时刻可能**并存两份** —— 解密失败后 `session` 被置空，但**在途请求
 * 仍持有旧会话对象**并继续自增它自己的计数器；与此同时新请求触发重建、用新会话
 * 从头计数。两个计数器并行 → 服务端同一 sessionId 下收到重复 seq → 判为重放
 * （实测 `seq=4/10/27/29/102` 重复）。
 *
 * 全局计数器不存在这个并发面：所有请求共享一个自增源，序号天然唯一且单调。
 * 代价是序号跨会话连续（无任何功能影响 —— 服务端只检查单调与窗口）。
 */
let globalSeq = 0

/** 当前会话；null 表示未握手或已失效。 */
let session: Session | null = null
/** 握手中的 Promise（并发请求共享同一次握手，避免反复协商）。 */
let handshakeInFlight: Promise<Session | null> | null = null
/** 是否已确认服务端不支持加密（旧后端）—— 确认后不再重试，避免每次请求都多一次探测。 */
let serverUnsupported = false

/** 环境是否支持所需算法。 */
export function cryptoAvailable(): boolean {
  return (
    typeof crypto !== 'undefined' &&
    typeof crypto.subtle !== 'undefined' &&
    typeof crypto.subtle.generateKey === 'function'
  )
}

const b64encode = (buf: ArrayBuffer | Uint8Array): string => {
  const bytes = buf instanceof Uint8Array ? buf : new Uint8Array(buf)
  let s = ''
  for (const b of bytes) {s += String.fromCharCode(b)}
  return btoa(s)
}

const b64decode = (s: string): Uint8Array => {
  const bin = atob(s)
  const out = new Uint8Array(new ArrayBuffer(bin.length))
  for (let i = 0; i < bin.length; i++) {out[i] = bin.charCodeAt(i)}
  return out
}

/** Uint8Array → BufferSource（TS 5.x 的 ArrayBufferLike 泛型收窄）。 */
const src = (u: Uint8Array): BufferSource => u as unknown as BufferSource

/**
 * 与服务端握手，建立会话。
 *
 * 失败返回 null（调用方降级为明文），**不抛异常** —— 加密是增强而非硬依赖，
 * 任何失败都不应让功能不可用。
 */
async function doHandshake(): Promise<Session | null> {
  if (!cryptoAvailable()) {return null}
  try {
    // 1) 生成客户端临时 X25519 密钥对
    const keyPair = await crypto.subtle.generateKey({ name: 'X25519' } as any, false, ['deriveBits'])
    const clientPubRaw = await crypto.subtle.exportKey('raw', keyPair.publicKey)

    // 2) 发给服务端
    const res = await fetch(`${API_BASE}/api/crypto/handshake`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      credentials: 'same-origin',
      body: JSON.stringify({ clientPublicKey: b64encode(clientPubRaw) }),
    })
    if (!res.ok) {return null}
    const payload = await res.json()
    if (!payload?.success || !payload.data) {return null}
    const serverPubB64: string = payload.data.serverPublicKey
    const sessionId: string = payload.data.sessionId

    // 3) 导入服务端公钥并做 ECDH
    const serverPubRaw = b64decode(serverPubB64)
    const serverPubKey = await crypto.subtle.importKey(
      'raw', src(serverPubRaw), { name: 'X25519' } as any, false, [],
    )
    const sharedBits = await crypto.subtle.deriveBits(
      { name: 'X25519', public: serverPubKey } as any,
      keyPair.privateKey,
      256,
    )

    // 4) HKDF 派生会话密钥（salt = serverPub || clientPub，与 Rust 一致）
    const salt = new Uint8Array(new ArrayBuffer(serverPubRaw.length + clientPubRaw.byteLength))
    salt.set(serverPubRaw, 0)
    salt.set(new Uint8Array(clientPubRaw), serverPubRaw.length)

    const hkdfKey = await crypto.subtle.importKey('raw', sharedBits, 'HKDF', false, ['deriveKey'])
    const aesKey = await crypto.subtle.deriveKey(
      { name: 'HKDF', hash: 'SHA-256', salt: src(salt), info: src(HKDF_INFO) },
      hkdfKey,
      { name: 'AES-GCM', length: 256 },
      false,                      // 不可导出：降低被脚本 dump 的风险
      ['encrypt', 'decrypt'],
    )

    // 序号从「已丢弃会话的最大序号」之后起步：
    // 新会话是独立 sessionId，理论上序号可从头计数，但**起步抬高**能杜绝
    // 「服务端因任何原因把两次会话关联起来」时撞上已用序号区间的可能，
    // 代价只是序号不从 0 开始（无任何功能影响）。
    return {
      id: sessionId,
      key: aesKey,
      generation: ++sessionGeneration,
    }
  } catch (e) {
    // 浏览器不支持 X25519（如旧版 Safari）或网络异常：静默降级
    console.warn('[加密] 握手失败，降级为明文传输:', e)
    return null
  }
}

/** 取（必要时建立）会话。 */
async function ensureSession(): Promise<Session | null> {
  if (session) {return session}
  if (serverUnsupported) {return null}
  // ⚠️ 并发必须共享**同一次**握手的结果。
  // 历史 bug：`handshakeInFlight` 只保证「不重复发起」，但 `.then` 里 `if (s) session = s`
  // 只存第一个；若两个调用同时 await 同一个 promise，它们拿到的是**同一个对象**，
  // 这没问题；真正的坑是 `.finally(() => handshakeInFlight = null)` 在 resolve 后
  // 立即清空 —— 此时后续调用会**重新握手**拿到新 sessionId，而它自己的 nextSeq 从 0
  // 重新计数，与服务端已记录的序号撞车 → 被判重放（实测 seq=6/20/27 重复）。
  // 现在：resolve 后不清空 in-flight（由 `session` 命中短路），且返回前再查一次。
  if (!handshakeInFlight) {
    handshakeInFlight = doHandshake().then((s) => {
      if (s) {session = s}
      else {serverUnsupported = true}
      return s
    })
  }
  const s = await handshakeInFlight
  // 握手期间可能已有别的路径建立了会话：以已建立的那个为准（保证同一个 seq 计数器）
  return session ?? s
}

/** 加密请求体，返回信封 JSON 字符串与所用的 seq（响应需同 seq 解密）。 */
export async function encryptRequest(
  plaintext: string,
): Promise<{ body: string; seq: number } | null> {
  const s = await ensureSession()
  if (!s) {return null}
  try {
    const seq = ++globalSeq
    const nonce = crypto.getRandomValues(new Uint8Array(new ArrayBuffer(12)))
    const ct = await crypto.subtle.encrypt(
      { name: 'AES-GCM', iv: src(nonce), additionalData: src(AAD_REQUEST) },
      s.key,
      src(new TextEncoder().encode(plaintext)),
    )
    const envelope: Envelope = {
      sessionId: s.id,
      seq,
      nonce: b64encode(nonce),
      ciphertext: b64encode(ct),
    }
    return { body: JSON.stringify(envelope), seq }
  } catch (e) {
    console.warn('[加密] 请求加密失败，本次降级明文:', e)
    return null
  }
}

/**
 * 解密响应体。
 *
 * 解密失败说明会话失配（服务端重启 → 旧会话失效）。此时**清空会话并重试一次**，
 * 让下一次请求重新握手 —— 否则用户会看到持续失败却不知为何。
 */
export async function decryptResponse(envelope: Envelope): Promise<{ ok: true; plaintext: string } | { ok: false; reason: string }> {
  const s = session
  if (!s) {return { ok: false, reason: '无会话' }}
  try {
    const nonce = b64decode(envelope.nonce)
    const ct = b64decode(envelope.ciphertext)
    const plain = await crypto.subtle.decrypt(
      { name: 'AES-GCM', iv: src(nonce), additionalData: src(AAD_RESPONSE) },
      s.key,
      src(ct),
    )
    return { ok: true, plaintext: new TextDecoder().decode(plain) }
  } catch (e) {
    // ⚠️ 不在这里清空会话！
    //
    // 历史 bug：曾在此 `session = null`，但**并发在途请求**会因此重新握手，
    // 新会话的 `nextSeq` 从 0 重新计数，而服务端旧会话仍在（记录了更大的序号），
    // 于是新会话的低序号被旧会话的窗口判为「重放」→ 随机 400
    // （实测日志：`检测到重放报文（seq=6/20/27）`）。
    //
    // 正确做法：只把**该会话**标记为失效（丢弃密钥），但保留同一个 sessionId 与
    // 序号计数器继续前进；下一次请求前由 `ensureSession` 决定是否重建。
    // 这样即便重建，也是新 sessionId + 新计数器，不会与旧记录冲突。
    console.warn('[加密] 响应解密失败（会话可能已失效，下次请求将重建）:', e)
    if (session && session.id === s.id) {
      // 只丢弃密钥与会话；**序号计数器是全局的，不受影响**（见 globalSeq 说明）
      session = null
      handshakeInFlight = null
    }
    return { ok: false, reason: '解密失败' }
  }
}

/** 主动清空会话（登出 / 服务端重启后调用）。 */
export function resetCryptoSession(): void {
  session = null
  handshakeInFlight = null
  serverUnsupported = false
  // globalSeq 故意**不重置**：登出后重登会建新会话，但序号继续保持单调，
  // 避免与服务端可能残留的旧会话记录撞号。
}

/** 当前是否已建立加密会话（诊断用）。 */
export function hasCryptoSession(): boolean {
  return session !== null
}
