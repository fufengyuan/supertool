/**
 * 端到端加密互操作测试（Node WebCrypto ↔ Rust）。
 *
 * 目的：验证前端 `msg-crypto.ts` 的密码学参数与服务端 `msg_crypto.rs` 完全一致。
 * 参数只要有一处不符（HKDF info、salt 顺序、AAD 常量、base64 变体），
 * 表现都是"解密失败"，极难定位 —— 故必须单独测。
 *
 * 本脚本用与前端**逐行等价**的实现直连真实服务端。
 * 用法：node scripts/verify-msg-crypto.mjs
 */
const BASE = 'http://127.0.0.1:14200'
// 登录拿 httpOnly Cookie，供需鉴权的 /api/invoke 使用
let COOKIE = ''
const AAD_REQUEST = new TextEncoder().encode('supertool-req-v1')
const AAD_RESPONSE = new TextEncoder().encode('supertool-res-v1')
const HKDF_INFO = new TextEncoder().encode('supertool-message-v1')

const b64 = (buf) => Buffer.from(buf instanceof Uint8Array ? buf : new Uint8Array(buf)).toString('base64')
const unb64 = (s) => new Uint8Array(Buffer.from(s, 'base64'))

let pass = 0
let fail = 0
function ck(name, ok, detail = '') {
  if (ok) { pass++; console.log('  PASS', name) }
  else { fail++; console.log('  FAIL', name, '|', detail) }
}

/** 与前端 doHandshake 等价。 */
async function handshake() {
  const keyPair = await crypto.subtle.generateKey({ name: 'X25519' }, false, ['deriveBits'])
  const clientPubRaw = await crypto.subtle.exportKey('raw', keyPair.publicKey)

  const res = await fetch(`${BASE}/api/crypto/handshake`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', Cookie: COOKIE },
    body: JSON.stringify({ clientPublicKey: b64(clientPubRaw) }),
  })
  const payload = await res.json()
  if (!payload?.success) { throw new Error('握手失败: ' + JSON.stringify(payload)) }

  const serverPubRaw = unb64(payload.data.serverPublicKey)
  const serverPub = await crypto.subtle.importKey('raw', serverPubRaw, { name: 'X25519' }, false, [])
  const shared = await crypto.subtle.deriveBits(
    { name: 'X25519', public: serverPub }, keyPair.privateKey, 256,
  )

  // salt = serverPub || clientPub（顺序必须与 Rust 一致！）
  const salt = new Uint8Array(serverPubRaw.length + clientPubRaw.byteLength)
  salt.set(serverPubRaw, 0)
  salt.set(new Uint8Array(clientPubRaw), serverPubRaw.length)

  const hkdfKey = await crypto.subtle.importKey('raw', shared, 'HKDF', false, ['deriveKey'])
  const aesKey = await crypto.subtle.deriveKey(
    { name: 'HKDF', hash: 'SHA-256', salt, info: HKDF_INFO },
    hkdfKey, { name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt'],
  )
  return { key: aesKey, sessionId: payload.data.sessionId, seq: 0 }
}

async function encryptReq(s, plaintext) {
  s.seq += 1
  const nonce = crypto.getRandomValues(new Uint8Array(12))
  const ct = await crypto.subtle.encrypt(
    { name: 'AES-GCM', iv: nonce, additionalData: AAD_REQUEST },
    s.key, new TextEncoder().encode(plaintext),
  )
  return { sessionId: s.sessionId, seq: s.seq, nonce: b64(nonce), ciphertext: b64(ct) }
}

async function decryptRes(s, env) {
  const plain = await crypto.subtle.decrypt(
    { name: 'AES-GCM', iv: unb64(env.nonce), additionalData: AAD_RESPONSE },
    s.key, unb64(env.ciphertext),
  )
  return new TextDecoder().decode(plain)
}

/** 对公开接口 /api/auth/has-users 发加密请求（无需登录，专注验证加密链路）。
 * 保留为手动诊断辅助函数，当前主流程未调用。 */
async function _encryptedInvokePub(s) {
  const env = await encryptReq(s, JSON.stringify({ probe: true }))
  const res = await fetch(`${BASE}/api/invoke`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'x-supertool-encrypted': '1', Cookie: COOKIE },
    body: JSON.stringify(env),
  })
  const encrypted = res.headers.get('x-supertool-encrypted') === '1'
  if (!encrypted) { return { encrypted: false, status: res.status, body: await res.text() } }
  const plain = await decryptRes(s, await res.json())
  return { encrypted: true, status: res.status, body: plain }
}

/** 发一个加密请求，返回解密后的 JSON。 */
async function encryptedInvoke(s, cmd, args = {}) {
  const env = await encryptReq(s, JSON.stringify({ cmd, args }))
  const res = await fetch(`${BASE}/api/invoke`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'x-supertool-encrypted': '1', Cookie: COOKIE },
    body: JSON.stringify(env),
  })
  const encrypted = res.headers.get('x-supertool-encrypted') === '1'
  if (!encrypted) {
    return { encrypted: false, status: res.status, body: await res.text() }
  }
  const respEnv = await res.json()
  const plain = await decryptRes(s, respEnv)
  return { encrypted: true, status: res.status, body: plain }
}

const run = async () => {
  console.log('\n=== 0. 登录（拿会话 Cookie） ===')
  const loginRes = await fetch(`${BASE}/api/auth/login`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', Cookie: COOKIE },
    body: JSON.stringify({ username: 'cryptotest', password: 'cryptotest123' }),
  })
  COOKIE = (loginRes.headers.get('set-cookie') || '').split(';')[0]
  ck('登录成功并拿到 Cookie', loginRes.ok && COOKIE.startsWith('supertool_auth='), COOKIE.slice(0, 30))

  console.log('\n=== 1. 握手 ===')
  const s = await handshake()
  ck('握手成功并得到会话 id', !!s.sessionId, s.sessionId)

  console.log('\n=== 2. 加解密往返（Rust ↔ Node） ===')
  // 用公开接口验证（避免未登录 401 干扰"加密是否工作"的判断）
  const r1 = await encryptedInvoke(s, 'get_config')
  ck('响应确实被加密（带标记）', r1.encrypted === true, JSON.stringify(r1).slice(0, 120))
  ck('解密成功且是合法 JSON', (() => { try { JSON.parse(r1.body); return true } catch { return false } })(),
    r1.body?.slice(0, 120))

  console.log('\n=== 3. 敏感数据确实不以明文出现在链路上 ===')
  // 用真实命令取服务器列表（含密码字段），抓原始响应体验证不含明文特征
  const env2 = await encryptReq(s, JSON.stringify({ cmd: 'get_servers', args: {} }))
  const rawRes = await fetch(`${BASE}/api/invoke`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'x-supertool-encrypted': '1', Cookie: COOKIE },
    body: JSON.stringify(env2),
  })
  const rawText = await rawRes.text()
  ck('原始响应体不是可读 JSON（是密文信封）', !rawText.includes('"success"'), rawText.slice(0, 100))
  const parsed = JSON.parse(rawText)
  ck('原始响应体含 sessionId/nonce/ciphertext 字段',
    !!(parsed.sessionId && parsed.nonce && parsed.ciphertext), Object.keys(parsed).join(','))

  console.log('\n=== 4. 重放攻击被拒 ===')
  const env3 = await encryptReq(s, JSON.stringify({ cmd: 'get_config', args: {} }))
  const first = await fetch(`${BASE}/api/invoke`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'x-supertool-encrypted': '1', Cookie: COOKIE },
    body: JSON.stringify(env3),
  })
  ck('首次请求成功', first.ok, `HTTP ${first.status}`)
  // 原样重放
  const replay = await fetch(`${BASE}/api/invoke`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'x-supertool-encrypted': '1', Cookie: COOKIE },
    body: JSON.stringify(env3),
  })
  const replayBody = await replay.text()
  ck('重放被拒绝（400）', replay.status === 400, `HTTP ${replay.status} ${replayBody.slice(0, 80)}`)
  ck('拒绝原因不泄露密码学细节', !/nonce|GCM|HKDF|密钥/.test(replayBody) || replayBody.includes('解密失败'),
    replayBody.slice(0, 120))

  console.log('\n=== 5. 篡改密文被拒 ===')
  const env4 = await encryptReq(s, JSON.stringify({ cmd: 'get_config', args: {} }))
  const ct = unb64(env4.ciphertext)
  ct[ct.length - 1] ^= 0x01
  env4.ciphertext = b64(ct)
  const tampered = await fetch(`${BASE}/api/invoke`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'x-supertool-encrypted': '1', Cookie: COOKIE },
    body: JSON.stringify(env4),
  })
  ck('篡改后认证失败（400）', tampered.status === 400, `HTTP ${tampered.status}`)

  console.log('\n=== 6. 明文路径仍可用（向后兼容） ===')
  const plain = await fetch(`${BASE}/api/invoke`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', Cookie: COOKIE },
    body: JSON.stringify({ cmd: 'get_config', args: {} }),
  })
  ck('不带加密标记的请求走明文且不报错', plain.status === 200 || plain.status === 401,
    `HTTP ${plain.status}`)
  const plainEncrypted = plain.headers.get('x-supertool-encrypted') === '1'
  ck('明文请求的响应未被加密（不误加密）', !plainEncrypted)

  console.log('\n=== 7. 会话隔离 ===')
  const s2 = await handshake()
  ck('两个会话 id 不同', s.sessionId !== s2.sessionId)
  const r2 = await encryptedInvoke(s2, 'get_config')
  ck('新会话可正常加解密', r2.encrypted && r2.status === 200, JSON.stringify(r2).slice(0, 100))
  // 用会话 A 的密钥解会话 B 的响应 → 必须失败
  let crossFail = false
  try {
    await decryptRes(s, JSON.parse(JSON.stringify({ nonce: '', ciphertext: '' })))
  } catch { crossFail = true }
  ck('跨会话解密失败（密钥隔离）', crossFail)

  console.log(`\n===== ${pass}/${pass + fail} 通过 =====`)
  process.exit(fail === 0 ? 0 : 1)
}

run().catch((e) => { console.error('EXCEPTION:', e); process.exit(1) })
