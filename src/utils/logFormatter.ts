/**
 * 日志行渲染：ANSI 转义 + 常见格式（JSON / XML / SQL）识别 + 日志 token 着色 + 关键字高亮。
 *
 * 背景：npm 没有可用的 Vue 日志查看组件（vue-log-viewer 不存在，
 * PatternFly 的是 React 版）；这里用 ansi-to-html 处理 ANSI，再自研轻量高亮。
 *
 * 设计取舍：
 * - 单行日志为主，但不破坏「前缀 + 结构化载荷」形态（如 `INFO payload {"a":1}`）：
 *   识别到 JSON/XML/SQL 时只高亮载荷段，前缀仍按时间/级别/Logger 着色。
 * - JSON 用 JSON.parse 判定，避免把 `[tomcat-handler-1866]` 误判成数组。
 * - SQL 需要强关键字（SELECT/INSERT INTO/…）且不是普通英文句子。
 * - 所有输入先 HTML 转义，再拼接受控标签，禁止把原文直接塞进 innerHTML。
 */
import Convert from 'ansi-to-html'

const ANSI_RE = new RegExp(String.fromCharCode(27) + '\\[[0-9;]*m')

/** 普通日志 token（时间戳/级别/线程/Logger/键名/UUID/URL/IP） */
const LOG_TOKEN_RE = new RegExp(
  [
    '(?<ts>\\b\\d{4}-\\d{2}-\\d{2}[ T]\\d{2}:\\d{2}:\\d{2}(?:[.,]\\d{1,6})?\\b)',
    '\\b(?<level>TRACE|DEBUG|INFO|WARN|WARNING|ERROR|FATAL)\\b',
    '\\[(?<thread>[A-Za-z][A-Za-z0-9_.-]{1,60})\\]',
    '\\b(?<logger>[a-z][a-z0-9_$]*(?:\\.[A-Za-z0-9_$]+){2,})\\b',
    '\\b(?<key>[A-Z][A-Z0-9_]{1,})(?=:)',
    '\\b(?<uuid>(?:[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}|[0-9a-fA-F]{32}))\\b',
    '(?<url>https?:\\/\\/[^\\s"\'<>]+)',
    '\\b(?<ip>\\d{1,3}(?:\\.\\d{1,3}){3})\\b',
  ].join('|'),
  'g',
)

/** JSON token：字符串（可选后跟冒号 → key）、数字、true/false/null、标点 */
const JSON_TOKEN_RE =
  /"(?:[^"\\]|\\.)*"(\s*:)?|-?\b\d+(?:\.\d+)?(?:[eE][+-]?\d+)?\b|\b(?:true|false|null)\b|[{}[\],:]/g

/** XML：注释 / CDATA / 标签（属性在回调里再解析） */
const XML_TOKEN_RE = /<!--[\s\S]*?-->|<!\[CDATA\[[\s\S]*?\]\]>|<\/?[A-Za-z][\w:.-]*(?:\s+[\w:.-]+\s*=\s*"[^"]*")*\s*\/?>/g
const XML_ATTR_RE = /([\w:.-]+)(\s*=\s*)("[^"]*")/g

/** SQL：注释 / 字符串 / 数字 / 关键字（一次扫描，互不覆盖） */
const SQL_TOKEN_RE = new RegExp(
  [
    '--[^\\n]*',
    '/\\*[\\s\\S]*?\\*/',
    "'(?:''|[^'])*'",
    '\\b\\d+(?:\\.\\d+)?\\b',
    '\\b(?:SELECT|FROM|WHERE|INSERT|INTO|VALUES|UPDATE|SET|DELETE|JOIN|LEFT|RIGHT|INNER|OUTER|ON|GROUP|BY|ORDER|HAVING|LIMIT|OFFSET|UNION|ALL|DISTINCT|AS|AND|OR|NOT|NULL|IS|IN|LIKE|BETWEEN|EXISTS|CREATE|TABLE|ALTER|DROP|INDEX|PRIMARY|KEY|FOREIGN|REFERENCES|DEFAULT|CASE|WHEN|THEN|ELSE|END|COUNT|SUM|AVG|MIN|MAX|CONCAT|COALESCE|CAST|BEGIN|COMMIT|ROLLBACK|TRANSACTION|TRUNCATE)\\b',
  ].join('|'),
  'gi',
)

const LEVEL_CLASS: Record<string, string> = {
  TRACE: 'trace',
  DEBUG: 'debug',
  INFO: 'info',
  WARN: 'warn',
  WARNING: 'warn',
  ERROR: 'error',
  FATAL: 'fatal',
}

const ESCAPE_MAP: Record<string, string> = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
  "'": '&#39;',
}

function escapeHtml(value: string): string {
  return value.replace(/[&<>"']/g, ch => ESCAPE_MAP[ch])
}

/**
 * 在原始文本上做 token 扫描：命中段交给 mapper 生成 HTML，未命中段统一转义。
 * mapper 返回 null 表示回落为普通转义文本。
 */
function tokenizeWithSpans(raw: string, re: RegExp, mapper: (m: RegExpExecArray) => string | null): string {
  let out = ''
  let last = 0
  re.lastIndex = 0
  let m: RegExpExecArray | null
  while ((m = re.exec(raw)) !== null) {
    out += escapeHtml(raw.slice(last, m.index))
    out += mapper(m) ?? escapeHtml(m[0])
    last = m.index + m[0].length
    if (m[0].length === 0) {re.lastIndex++}
  }
  out += escapeHtml(raw.slice(last))
  return out
}

/* ============================== ANSI ============================== */

const LIGHT_ANSI = [
  '#475569', '#dc2626', '#16a34a', '#ca8a04', '#2563eb', '#9333ea', '#0891b2', '#334155',
  '#64748b', '#ef4444', '#22c55e', '#eab308', '#3b82f6', '#a855f7', '#06b6d4', '#0f172a',
]
const DARK_ANSI = [
  '#94a3b8', '#f87171', '#4ade80', '#facc15', '#60a5fa', '#c084fc', '#22d3ee', '#e2e8f0',
  '#cbd5e1', '#fca5a5', '#86efac', '#fde047', '#93c5fd', '#d8b4fe', '#67e8f9', '#f8fafc',
]

type AnsiConverter = { toHtml(input: string): string }
const converters: Record<string, AnsiConverter> = {}

function ansiToHtml(text: string): string {
  const kind = typeof document !== 'undefined'
    ? (document.documentElement.getAttribute('data-theme-kind') || 'dark')
    : 'dark'
  if (!converters[kind]) {
    converters[kind] = new Convert({
      escapeXML: true,
      newline: false,
      stream: false,
      colors: kind === 'light' ? LIGHT_ANSI : DARK_ANSI,
    })
  }
  return converters[kind].toHtml(text)
}

/* ============================== 普通 token ============================== */

/** 普通日志文本着色（入参为原始文本） */
function tokenizePlain(raw: string, keyword?: string): string {
  let escaped = escapeHtml(raw)
  const kw = keyword?.trim()
  const escapedKw = kw ? escapeHtml(kw) : ''
  if (kw && escapedKw && escaped.includes(escapedKw)) {
    escaped = escaped.split(escapedKw).join(`\uE000HLS\uE000${escapedKw}\uE001HLE\uE001`)
  }
  escaped = escaped.replace(LOG_TOKEN_RE, (match, ...args) => {
    const groups = args[args.length - 1] as Record<string, string | undefined>
    if (groups.ts) {return `<span class="log-ts">${match}</span>`}
    if (groups.level) {
      return `<span class="log-level log-level-${LEVEL_CLASS[groups.level] || 'info'}">${match}</span>`
    }
    if (groups.thread) {return `<span class="log-thread">${match}</span>`}
    if (groups.logger) {return `<span class="log-logger">${match}</span>`}
    if (groups.key) {return `<span class="log-key">${match}</span>`}
    if (groups.uuid) {return `<span class="log-id">${match}</span>`}
    if (groups.url) {return `<span class="log-url">${match}</span>`}
    if (groups.ip) {return `<span class="log-ip">${match}</span>`}
    return match
  })
  if (kw && escapedKw) {
    escaped = escaped
      .replace(/\uE000HLS\uE000/g, '<mark class="log-mark">')
      .replace(/\uE001HLE\uE001/g, '</mark>')
  }
  return escaped
}

/* ============================== JSON ============================== */

function highlightJsonSegment(raw: string): string {
  return tokenizeWithSpans(raw, JSON_TOKEN_RE, m => {
    const token = m[0]
    if (token.startsWith('"')) {
      const isKey = !!m[1]
      if (!isKey) {return `<span class="log-json-string">${escapeHtml(token)}</span>`}
      // token 含尾部冒号（正则整段匹配），key 与冒号分开着色
      const colonIdx = token.lastIndexOf(':')
      const key = colonIdx >= 0 ? token.slice(0, colonIdx).trimEnd() : token
      const colon = colonIdx >= 0 ? token.slice(colonIdx) : ''
      return `<span class="log-json-key">${escapeHtml(key)}</span><span class="log-json-punct">${escapeHtml(colon)}</span>`
    }
    if (/^-?\d/.test(token)) {return `<span class="log-json-number">${token}</span>`}
    if (token === 'true' || token === 'false' || token === 'null') {
      return `<span class="log-json-literal">${token}</span>`
    }
    if ([...'{}[],:'].includes(token)) {return `<span class="log-json-punct">${token}</span>`}
    return null
  })
}

/** 在行内寻找可解析的 JSON 载荷（从 { 或 [ 开始），返回前缀与载荷 */
function splitJson(text: string): { prefix: string; json: string } | null {
  for (let i = 0; i < text.length; i++) {
    const ch = text[i]
    if (ch !== '{' && ch !== '[') {continue}
    const candidate = text.slice(i).trim().replace(/[;,]\s*$/, '')
    if (!candidate || (candidate[0] !== '{' && candidate[0] !== '[')) {continue}
    try {
      const parsed = JSON.parse(candidate)
      if (parsed && typeof parsed === 'object') {
        return { prefix: text.slice(0, i), json: candidate }
      }
    } catch {
      // 不是 JSON，继续找下一个起点
    }
  }
  return null
}

/* ============================== XML ============================== */

function highlightXmlSegment(raw: string): string {
  return tokenizeWithSpans(raw, XML_TOKEN_RE, m => {
    const token = m[0]
    if (token.startsWith('<!--') || token.startsWith('<![CDATA[')) {
      return `<span class="log-xml-comment">${escapeHtml(token)}</span>`
    }
    const isClose = token.startsWith('</')
    const selfClose = token.endsWith('/>')
    const nameMatch = /^<\/?([A-Za-z][\w:.-]*)/.exec(token)
    if (!nameMatch) {return escapeHtml(token)}
    const name = nameMatch[1]
    // 属性区：去掉开头的 <name 与结尾的 > / /> 
    const attrArea = token
      .replace(new RegExp('^</?' + name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')), '')
      .replace(/\/?>$/, '')
    let attrsHtml = ''
    XML_ATTR_RE.lastIndex = 0
    let a: RegExpExecArray | null
    while ((a = XML_ATTR_RE.exec(attrArea)) !== null) {
      attrsHtml += ` <span class="log-xml-attr">${escapeHtml(a[1])}</span><span class="log-xml-punct">${escapeHtml(a[2])}</span><span class="log-xml-string">${escapeHtml(a[3])}</span>`
    }
    return `<span class="log-xml-punct">${isClose ? '&lt;/' : '&lt;'}</span><span class="log-xml-tag">${escapeHtml(name)}</span>${attrsHtml}<span class="log-xml-punct">${selfClose ? '/&gt;' : '&gt;'}</span>`
  })
}

function splitXml(text: string): { prefix: string; xml: string } | null {
  const re = /<([A-Za-z][\w:.-]*)(\s[^<>]*)?\/?>|<\/[A-Za-z][\w:.-]*>/
  const match = re.exec(text)
  if (!match || !match[0].includes('>')) {return null}
  const idx = match.index
  return { prefix: text.slice(0, idx), xml: text.slice(idx) }
}

/* ============================== SQL ============================== */

function highlightSqlSegment(raw: string): string {
  return tokenizeWithSpans(raw, SQL_TOKEN_RE, m => {
    const token = m[0]
    if (token.startsWith('--') || token.startsWith('/*')) {
      return `<span class="log-sql-comment">${escapeHtml(token)}</span>`
    }
    if (token.startsWith("'")) {return `<span class="log-sql-string">${escapeHtml(token)}</span>`}
    if (/^\d/.test(token)) {return `<span class="log-sql-number">${token}</span>`}
    return `<span class="log-sql-keyword">${escapeHtml(token)}</span>`
  })
}

const SQL_START_RE =
  /\b(SELECT|INSERT\s+INTO|UPDATE\s+[A-Za-z_]\w*\s+SET|DELETE\s+FROM|CREATE\s+TABLE|ALTER\s+TABLE|DROP\s+TABLE|TRUNCATE\s+TABLE|WITH\s+[A-Za-z_]\w*\s+AS)\b/i

function splitSql(text: string): { prefix: string; sql: string } | null {
  const match = SQL_START_RE.exec(text)
  if (!match) {return null}
  const idx = match.index
  const before = text.slice(0, idx).trim()
  const rest = text.slice(idx)
  const looksSql = !before || /\b(FROM|WHERE|SET|VALUES|JOIN|INTO|UPDATE|SELECT)\b/i.test(rest)
  if (!looksSql) {return null}
  return { prefix: text.slice(0, idx), sql: rest }
}

/* ============================== 入口 ============================== */

const CACHE = new Map<string, string>()
const CACHE_MAX = 4000

export function formatLogLine(raw: unknown, keyword?: string): string {
  const text = String(raw ?? '').replace(/\r$/, '')
  if (!text) {return ''}

  const key = `${keyword?.trim() || ''}\u0001${text}`
  const hit = CACHE.get(key)
  if (hit !== undefined) {return hit}

  let html: string
  if (ANSI_RE.test(text)) {
    html = ansiToHtml(text)
  } else {
    const json = splitJson(text)
    if (json) {
      html = tokenizePlain(json.prefix, keyword) + highlightJsonSegment(json.json)
    } else {
      const xml = splitXml(text)
      if (xml) {
        html = tokenizePlain(xml.prefix, keyword) + highlightXmlSegment(xml.xml)
      } else {
        const sql = splitSql(text)
        html = sql
          ? tokenizePlain(sql.prefix, keyword) + highlightSqlSegment(sql.sql)
          : tokenizePlain(text, keyword)
      }
    }
  }

  if (CACHE.size >= CACHE_MAX) {CACHE.clear()}
  CACHE.set(key, html)
  return html
}

/** 测试/调试用：清空渲染缓存 */
export function clearLogFormatCache(): void {
  CACHE.clear()
}
