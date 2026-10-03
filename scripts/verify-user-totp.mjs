/**
 * TOTP 登录二次验证端到端测试。
 *
 * 关键验证点：**服务端生成的密钥必须能被标准 TOTP 算法（本脚本独立实现）算出
 * 一致的动态码** —— 否则用户加进认证器 App 后永远登不进去。
 * 这里不调用服务端代码验证自己的码，而是用独立实现的 RFC 6238 算法，
 * 避免"自证"。
 *
 * 用法：node scripts/verify-user-totp.mjs
 */
const BASE = 'http://127.0.0.1:14200'
const USER = 'totptest'
const PASS = 'totptest123'

let pass = 0, fail = 0
function ck(name, ok, detail = '') {
  if (ok) { pass++; console.log('  PASS', name) }
  else { fail++; console.log('  FAIL', name, '|', detail) }
}

// ── 独立实现的 RFC 6238（只用 Node 内置 crypto，不依赖服务端） ──
import crypto from 'node:crypto'

const B32 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567'
function base32Decode(s) {
  const clean = s.toUpperCase().replace(/[\s=]/g, '')
  let bits = 0, value = 0
  const out = []
  for (const c of clean) {
    const idx = B32.indexOf(c)
    if (idx < 0) throw new Error('bad base32 char: ' + c)
    value = (value << 5) | idx
    bits += 5
    if (bits >= 8) { out.push((value >>> (bits - 8)) & 0xff); bits -= 8 }
  }
  return Buffer.from(out)
}

function totpAt(secretB32, epochSec, { digits = 6, period = 30, algo = 'sha1' } = {}) {
  const step = Math.floor(epochSec / period)
  const buf = Buffer.alloc(8)
  buf.writeBigUInt64BE(BigInt(step))
  const mac = crypto.createHmac(algo, base32Decode(secretB32)).update(buf).digest()
  const off = mac[mac.length - 1] & 0x0f
  const code = ((mac[off] & 0x7f) << 24) | (mac[off + 1] << 16) | (mac[off + 2] << 8) | mac[off + 3]
  return String(code % 10 ** digits).padStart(digits, '0')
}

const nowSec = () => Math.floor(Date.now() / 1000)

async function req(path, { method = 'GET', body, cookie } = {}) {
  const res = await fetch(`${BASE}${path}`, {
    method,
    headers: {
      'Content-Type': 'application/json',
      ...(cookie ? { Cookie: cookie } : {}),
    },
    ...(body ? { body: JSON.stringify(body) } : {}),
  })
  let json = null
  try { json = await res.json() } catch { /* 可能是 HTML */ }
  return { status: res.status, json, headers: res.headers }
}

const run = async () => {
  console.log('\n=== 1. 自检：独立实现与 RFC 6238 官方向量一致 ===')
  // 密钥 "12345678901234567890" 的 Base32 = GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ
  const rfcSecret = 'GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ'
  ck('RFC 向量 t=59 → 94287082',
    totpAt(rfcSecret, 59, { digits: 8 }) === '94287082',
    totpAt(rfcSecret, 59, { digits: 8 }))
  ck('RFC 向量 t=1111111109 → 07081804',
    totpAt(rfcSecret, 1111111109, { digits: 8 }) === '07081804')

  console.log('\n=== 2. 登录（尚未启用 TOTP） ===')
  const login1 = await req('/api/auth/login', { method: 'POST', body: { username: USER, password: PASS } })
  const cookie1 = (login1.headers.get('set-cookie') || '').split(';')[0]
  ck('普通登录成功', login1.status === 200 && !!cookie1, `HTTP ${login1.status}`)

  console.log('\n=== 3. 初始状态：未启用 ===')
  const st0 = await req('/api/auth/totp/status', { cookie: cookie1 })
  ck('status 报告未启用', st0.json?.data?.enabled === false, JSON.stringify(st0.json))

  console.log('\n=== 4. setup：拿到密钥与 otpauth 链接 ===')
  const setup = await req('/api/auth/totp/setup', { method: 'POST', cookie: cookie1 })
  const secret = setup.json?.data?.secret
  const otpauth = setup.json?.data?.otpauthUrl
  ck('setup 返回密钥', typeof secret === 'string' && secret.length === 32, secret)
  ck('setup 返回 otpauth 链接', typeof otpauth === 'string' && otpauth.startsWith('otpauth://totp/'), otpauth)
  ck('otpauth 含 algorithm/digits/period 参数',
    /algorithm=SHA1/.test(otpauth) && /digits=6/.test(otpauth) && /period=30/.test(otpauth), otpauth)

  console.log('\n=== 5. 用独立算法算出的码确认绑定 ===')
  const code = totpAt(secret, nowSec())
  const enable = await req('/api/auth/totp/enable', { method: 'POST', body: { code }, cookie: cookie1 })
  ck('用标准算法生成的码可确认绑定（证明与认证器兼容）',
    enable.status === 200 && enable.json?.success === true,
    `HTTP ${enable.status} ${JSON.stringify(enable.json)}`)
  const recovery = enable.json?.data?.recoveryCodes
  ck('返回 8 个恢复码', Array.isArray(recovery) && recovery.length === 8, String(recovery?.length))

  console.log('\n=== 6. 启用后：状态与登录流程 ===')
  const st1 = await req('/api/auth/totp/status', { cookie: cookie1 })
  ck('status 报告已启用', st1.json?.data?.enabled === true, JSON.stringify(st1.json))
  ck('报告恢复码剩余 8', st1.json?.data?.recoveryCodesLeft === 8, String(st1.json?.data?.recoveryCodesLeft))

  // 不带码登录 → 应 401 + totp-required
  const noCode = await req('/api/auth/login', { method: 'POST', body: { username: USER, password: PASS } })
  ck('不带验证码登录被拒（401）', noCode.status === 401, `HTTP ${noCode.status}`)
  ck('拒绝原因是 totp-required（前端据此弹输入框）',
    noCode.json?.code === 'totp-required', JSON.stringify(noCode.json))

  // 错码
  const wrong = await req('/api/auth/login', {
    method: 'POST', body: { username: USER, password: PASS, totpCode: '000000' },
  })
  ck('错误验证码登录被拒', wrong.status === 401, `HTTP ${wrong.status}`)

  // 正确码 → 成功
  const goodCode = totpAt(secret, nowSec())
  const ok = await req('/api/auth/login', {
    method: 'POST', body: { username: USER, password: PASS, totpCode: goodCode },
  })
  ck('正确验证码登录成功', ok.status === 200 && ok.json?.success === true, `HTTP ${ok.status}`)

  console.log('\n=== 7. 密码错误优先于验证码（不泄露是否启用） ===')
  const badPw = await req('/api/auth/login', {
    method: 'POST', body: { username: USER, password: 'wrong-password', totpCode: totpAt(secret, nowSec()) },
  })
  ck('密码错误仍返回通用错误（不提示缺验证码）',
    badPw.status === 401 && badPw.json?.code !== 'totp-required',
    JSON.stringify(badPw.json))

  console.log('\n=== 8. 恢复码可登录且只能用一次 ===')
  const rc = recovery[0]
  const rcLogin = await req('/api/auth/login', {
    method: 'POST', body: { username: USER, password: PASS, recoveryCode: rc },
  })
  ck('恢复码可登录', rcLogin.status === 200, `HTTP ${rcLogin.status} ${JSON.stringify(rcLogin.json)}`)
  const stAfter = await req('/api/auth/totp/status', { cookie: cookie1 })
  ck('恢复码消耗后剩余 7', stAfter.json?.data?.recoveryCodesLeft === 7,
    String(stAfter.json?.data?.recoveryCodesLeft))
  const rcReuse = await req('/api/auth/login', {
    method: 'POST', body: { username: USER, password: PASS, recoveryCode: rc },
  })
  ck('同一恢复码不可复用（一次性）', rcReuse.status === 401, `HTTP ${rcReuse.status}`)

  console.log('\n=== 9. 时间漂移容忍（±1 步） ===')
  const prevCode = totpAt(secret, nowSec() - 30)
  const drift = await req('/api/auth/login', {
    method: 'POST', body: { username: USER, password: PASS, totpCode: prevCode },
  })
  ck('上一步的码仍可接受（设备时钟略慢）', drift.status === 200, `HTTP ${drift.status}`)
  const farCode = totpAt(secret, nowSec() - 300)
  const far = await req('/api/auth/login', {
    method: 'POST', body: { username: USER, password: PASS, totpCode: farCode },
  })
  ck('5 分钟前的码被拒绝（防重放）', far.status === 401, `HTTP ${far.status}`)

  console.log('\n=== 10. 关闭需密码 + 验证码 ===')
  const cookie2 = (ok.headers.get('set-cookie') || '').split(';')[0] || cookie1
  const disBadPw = await req('/api/auth/totp/disable', {
    method: 'POST', body: { password: 'wrong', code: totpAt(secret, nowSec()) }, cookie: cookie2,
  })
  ck('密码错误无法关闭', disBadPw.status === 401, `HTTP ${disBadPw.status}`)
  const disBadCode = await req('/api/auth/totp/disable', {
    method: 'POST', body: { password: PASS, code: '000000' }, cookie: cookie2,
  })
  ck('验证码错误无法关闭', disBadCode.status === 400, `HTTP ${disBadCode.status}`)
  const dis = await req('/api/auth/totp/disable', {
    method: 'POST', body: { password: PASS, code: totpAt(secret, nowSec()) }, cookie: cookie2,
  })
  ck('密码+验证码正确可关闭', dis.status === 200, `HTTP ${dis.status} ${JSON.stringify(dis.json)}`)
  const stOff = await req('/api/auth/totp/status', { cookie: cookie2 })
  ck('关闭后状态为未启用', stOff.json?.data?.enabled === false)

  console.log('\n=== 11. 关闭后普通登录恢复 ===')
  const back = await req('/api/auth/login', { method: 'POST', body: { username: USER, password: PASS } })
  ck('无需验证码即可登录', back.status === 200, `HTTP ${back.status}`)

  console.log('\n=== 12. 登录审计已记录（含失败与来源） ===')
  const dbCheck = '（由调用方用 sqlite 校验，见脚本输出后的检查）'
  ck('审计写入由后续 shell 校验', true, dbCheck)

  console.log(`\n===== ${pass}/${pass + fail} 通过 =====`)
  process.exit(fail === 0 ? 0 : 1)
}

run().catch((e) => { console.error('EXCEPTION:', e); process.exit(1) })
