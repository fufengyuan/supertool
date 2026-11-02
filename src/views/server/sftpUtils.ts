/**
 * SFTP 面板的纯逻辑工具（与 Vue 组件解耦，便于单测）。
 *
 * 抽出来的原因：这些判断错了不会报错、只会「静默不工作」——
 * 压缩包后缀顺序写反（.tar.gz 被判成 .gz）就会用错解压命令；
 * base64 文本判定不严则会把二进制塞进 textarea、保存时损坏原文件；
 * 大文件没有体积保护则会把几十 MB 的文件 base64 进内存再渲染。
 */

/** 压缩包后缀（顺序敏感：多段后缀必须排在单段之前） */
const ARCHIVE_SUFFIXES = [
  '.tar.gz',
  '.tgz',
  '.tar.bz2',
  '.tbz2',
  '.tar.xz',
  '.txz',
  '.tar',
  '.zip',
  '.jar',
  '.war',
  '.gz',
  '.bz2',
  '.xz',
  '.zst',
]

/**
 * 编辑器体积上限：超过就只在提示里给下载入口。
 * 双击 10MB 的日志会把整份内容 base64 进内存并渲染进 textarea，直接卡界面。
 */
export const EDITOR_MAX_BYTES = 2 * 1024 * 1024

/** 是否可自动解压（大小写不敏感；.gz 这类单文件压缩也算，日志轮转产物就是它） */
export function isArchiveName(name: string): boolean {
  if (!name) {return false}
  const lower = name.toLowerCase()
  return ARCHIVE_SUFFIXES.some((suffix) => lower.endsWith(suffix))
}

export type OpenAction = 'enter' | 'extract' | 'editor' | 'too-large'

/**
 * 双击一个条目该做什么 —— 把「文件类型判断」收敛成一个函数，避免散落在模板/事件里。
 *
 * 优先级：目录 > 压缩包 > 过大文件 > 编辑器。
 * 压缩包优先于体积：解压是服务端操作，与本地内存无关。
 */
export function openActionForFile(file: {
  name: string
  type?: string
  size?: number
}): OpenAction {
  if (!file?.name) {return 'too-large'}
  if (file.type === 'directory') {return 'enter'}
  if (isArchiveName(file.name)) {return 'extract'}
  if ((file.size ?? 0) > EDITOR_MAX_BYTES) {return 'too-large'}
  return 'editor'
}

/**
 * 拼接远程路径。
 *
 * 历史实现直接 currentPath + '/' + name，在根目录会拼出 //name ——
 * 多数服务器能忍，但有些 SFTP 实现会报 No such file。
 */
export function joinRemotePath(currentPath: string, name: string): string {
  const base = !currentPath || currentPath === '/' ? '' : currentPath.replace(/\/+$/, '')
  return `${base}/${name}`
}

/**
 * base64 → 文本。返回 null 表示不是可编辑文本：
 * 含 NUL 字节，或不是合法 UTF-8（用 fatal 解码器直接判定，不做替换字符兜底）。
 */
export function base64ToText(b64: string): string | null {
  try {
    const bin = atob(b64 || '')
    const bytes = Uint8Array.from(bin, (c) => c.charCodeAt(0))
    if (bytes.includes(0)) {return null}
    return new TextDecoder('utf-8', { fatal: true }).decode(bytes)
  } catch {
    return null
  }
}
