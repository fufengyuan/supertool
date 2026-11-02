/**
 * SFTP 面板的纯逻辑工具（与 Vue 组件解耦，便于单测）。
 *
 * 抽出来的原因：这些判断错了不会报错、只会「静默不工作」——
 * 比如压缩包后缀顺序写反（.tar.gz 被判成 .tar）就会用错解压命令；
 * base64 文本判定不严则会把二进制塞进 textarea、保存时损坏原文件。
 */

/** 压缩包后缀 → 解压方式（与 core::logic::ssh_ops::archive_kind 保持一致，后端才是权威） */
const ARCHIVE_SUFFIXES: Array<[string, string]> = [
  ['.tar.gz', 'tgz'],
  ['.tgz', 'tgz'],
  ['.tar.bz2', 'tbz2'],
  ['.tbz2', 'tbz2'],
  ['.tar.xz', 'txz'],
  ['.txz', 'txz'],
  ['.tar', 'tar'],
  ['.zip', 'zip'],
  ['.jar', 'zip'],
  ['.war', 'zip'],
]

/** 是否可自动解压的压缩包（大小写不敏感；顺序敏感，长后缀优先） */
export function isArchiveName(name: string): boolean {
  if (!name) {return false}
  const lower = name.toLowerCase()
  return ARCHIVE_SUFFIXES.some(([suffix]) => lower.endsWith(suffix))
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
