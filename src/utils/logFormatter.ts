/**
 * 日志行渲染：ANSI 转义 + 常见日志 token 着色 + 关键字高亮。
 *
 * 为什么不是直接用现成组件：npm 上没有可用的 Vue 日志查看组件
 * （`vue-log-viewer` 不存在，PatternFly 的 log viewer 是 React 专用）。
 * 这里用 `ansi-to-html`（MIT，0.7.2）处理 ANSI 彩色日志，
 * 再用一次正则扫描给 Spring/Tomcat 这类纯文本日志着色。
 */
import Convert from 'ansi-to-html'

const ANSI_RE = new RegExp(String.fromCharCode(27) + '\\[[0-9;]*m')

/** 单次扫描的 token 正则（顺序即优先级，避免二次扫描插入的标签被再次匹配） */
const TOKEN_RE = new RegExp(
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

/** 亮色背景用的 ANSI 调色板（深色值在浅色主题会看不清） */
const LIGHT_ANSI = [
  '#475569', '#dc2626', '#16a34a', '#ca8a04', '#2563eb', '#9333ea', '#0891b2', '#334155',
  '#64748b', '#ef4444', '#22c55e', '#eab308', '#3b82f6', '#a855f7', '#06b6d4', '#0f172a',
]
/** 深色背景用的 ANSI 调色板 */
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

const CACHE = new Map<string, string>()
const CACHE_MAX = 4000

function cacheKey(text: string, keyword?: string): string {
  return `${keyword ? keyword.trim() : ''}\u0001${text}`
}

/**
 * 渲染一行日志。
 * @param raw 原始日志文本（可含 ANSI 转义）
 * @param keyword 需要高亮的关键字（搜索模式）
 */
export function formatLogLine(raw: unknown, keyword?: string): string {
  const text = String(raw ?? '').replace(/\r$/, '')
  if (!text) {return ''}

  const key = cacheKey(text, keyword)
  const hit = CACHE.get(key)
  if (hit !== undefined) {return hit}

  let html: string
  if (ANSI_RE.test(text)) {
    html = ansiToHtml(text)
  } else {
    let escaped = escapeHtml(text)

    // 关键字先打占位符：token 扫描不会再处理占位符，最后替换成 <mark>
    const kw = keyword?.trim()
    if (kw) {
      const escapedKw = escapeHtml(kw)
      if (escapedKw && escaped.includes(escapedKw)) {
        escaped = escaped.split(escapedKw).join(`\uE000HLS\uE000${escapedKw}\uE001HLE\uE001`)
      }
    }

    html = escaped.replace(TOKEN_RE, (match, ...args) => {
      const groups = args[args.length - 1] as Record<string, string | undefined>
      if (groups.ts) {return `<span class="log-ts">${match}</span>`}
      if (groups.level) {
        const level = LEVEL_CLASS[groups.level] || 'info'
        return `<span class="log-level log-level-${level}">${match}</span>`
      }
      if (groups.thread) {return `<span class="log-thread">${match}</span>`}
      if (groups.logger) {return `<span class="log-logger">${match}</span>`}
      if (groups.key) {return `<span class="log-key">${match}</span>`}
      if (groups.uuid) {return `<span class="log-id">${match}</span>`}
      if (groups.url) {return `<span class="log-url">${match}</span>`}
      if (groups.ip) {return `<span class="log-ip">${match}</span>`}
      return match
    })

    if (kw) {
      html = html
        .replace(/\uE000HLS\uE000/g, '<mark class="log-mark">')
        .replace(/\uE001HLE\uE001/g, '</mark>')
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
