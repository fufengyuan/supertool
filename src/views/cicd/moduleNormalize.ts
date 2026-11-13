/**
 * CICD 模块行规范化（纯函数，供向导与单测使用）。
 *
 * 背景（2026-11-13）：
 * - 旧扫描把子模块 pom 的 <parent><artifactId> 当成模块名，所有模块都成了父模块名；
 * - modulePath 可能带 localPath 前缀（localPath=…/SRC/yudao，模块路径=SRC/yudao/yudao-server），
 *   部署时 join 会拼出重复路径；
 * - 历史保存会写入重复模块行；
 * - 旧配置的 buildPath 可能残留父聚合根（SRC/yudao），对多模块行应视为「未指定」。
 */
export interface ModuleLike {
  moduleName?: string
  modulePath?: string
  buildPath?: string
  checked?: boolean
}

/** 路径末段（兼容 Windows 反斜杠） */
export function pathBase(input: string): string {
  const clean = String(input || '').replace(/\\/g, '/').replace(/\/+$/, '')
  return clean.split('/').filter(Boolean).pop() || ''
}

/** 去掉相对路径开头的 ./，统一分隔符 */
export function cleanRelPath(input: string): string {
  return String(input || '').trim().replace(/\\/g, '/').replace(/^(\.\/)+/, '').replace(/\/+/g, '/')
}

/** 若模块/构建目录带了 localPath 的路径前缀则剥掉（相对 localPath） */
export function stripLocalPrefix(input: string, localPath: string): string {
  const p = cleanRelPath(input)
  if (!p) {return ''}
  if (p.startsWith('/') || /^[A-Za-z]:\//.test(p)) {return p}
  const local = String(localPath || '').replace(/\\/g, '/').replace(/\/+$/, '')
  if (!local) {return p}
  const locals = local.split('/').filter(Boolean)
  for (let k = Math.min(locals.length, 8); k >= 1; k--) {
    const tail = locals.slice(-k).join('/')
    if (p === tail) {return '.'}
    if (p.startsWith(tail + '/')) {return p.slice(tail.length + 1)}
  }
  return p
}

/**
 * 规范化模块列表：
 * - 名字误取父模块名时用目录末段纠正；
 * - modulePath/buildPath 剥掉 localPath 前缀；
 * - 同 (modulePath, buildPath) 去重（保留已勾选状态）；
 * - buildPath 归一为 `.` 且模块本身不是 `.` 时，视为旧父构建路径，清空（模块默认在模块目录构建）。
 */
export function normalizeModuleList<T extends ModuleLike>(list: T[], localPath: string): T[] {
  const result: T[] = []
  const index = new Map<string, number>()
  for (const item of list) {
    const rawPath = cleanRelPath(item.modulePath || '')
    const parentDir = pathBase(rawPath.split('/').slice(0, -1).join('/'))
    const leaf = pathBase(rawPath)
    let moduleName = String(item.moduleName || '').trim()
    if (!moduleName || (moduleName === parentDir && leaf && leaf !== moduleName)) {
      moduleName = leaf || moduleName
    }
    const modulePath = stripLocalPrefix(rawPath, localPath) || leaf
    let buildPath = stripLocalPrefix(item.buildPath || '', localPath)
    if (buildPath === '.' && modulePath !== '.') {buildPath = ''}

    const key = `${modulePath}|${buildPath}`
    if (index.has(key)) {
      const kept = result[index.get(key)!]
      kept.checked = Boolean(kept.checked || item.checked)
      continue
    }
    index.set(key, result.length)
    result.push({ ...item, moduleName, modulePath, buildPath })
  }
  return result
}
