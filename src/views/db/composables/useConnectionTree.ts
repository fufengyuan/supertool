
import * as logger from '../../../services/logger'
import { ref, watch, computed } from 'vue'
import type { DBConnection } from '../../../composables/useDBManager'
import { getTauriAPI } from '../../../utils/tauri-api'

// ============ Context Menu SVG Icon Helper ============

function ctxIcon(name: string): string {
  const icons: Record<string, string> = {
    terminal: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="4 17 10 11 4 5"/><line x1="12" y1="19" x2="20" y2="19"/></svg>',
    archive: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="3" width="20" height="18" rx="2" ry="2"/><line x1="2" y1="9" x2="22" y2="9"/></svg>',
    refresh: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 2v6h-6"/><path d="M3 12a9 9 0 0 1 15-6.7L21 8"/><path d="M3 22v-6h6"/><path d="M21 12a9 9 0 0 1-15 6.7L3 16"/></svg>',
    plus: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>',
    copy: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="13" height="13" rx="2" ry="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>',
    eye: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z"/><circle cx="12" cy="12" r="3"/></svg>',
    trash: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/></svg>',
    pencil: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 4H4a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"/><path d="M18.5 2.5a2.121 2.121 0 0 1 3 3L12 15l-4 1 1-4 9.5-9.5z"/></svg>',
    barChart: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="20" x2="18" y2="10"/><line x1="12" y1="20" x2="12" y2="4"/><line x1="6" y1="20" x2="6" y2="14"/></svg>',
    file: '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><polyline points="14 2 14 8 20 8"/><line x1="16" y1="13" x2="8" y2="13"/><line x1="16" y1="17" x2="8" y2="17"/></svg>',
  }
  return icons[name] || ''
}

// ============ Emit Events Type ============
type ConnectionTreeEmit = (
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  event: any,
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  ...args: any[]
) => void

export function useConnectionTree(
  props: {
    sortedConnections: DBConnection[]
    activeConnectionId: string | null
    selectedTable: string | null
    isConnectionExpanded: (id: string) => boolean
    areTablesExpanded: (id: string) => boolean
    isDatabaseExpanded: (connId: string, dbName: string) => boolean
    areDbTablesExpanded: (connId: string, dbName: string) => boolean
    areDbViewsExpanded: (connId: string, dbName: string) => boolean
    isRedisDatabaseExpanded: (connId: string, dbIndex: number) => boolean
    isRedisFolderExpanded: (connId: string, dbIndex: number, folderPath: string) => boolean
    /** 展开状态的真实 Set：watch 必须追踪 Set 本体，函数式 isXxxExpanded 收集不到依赖 */
    expandedSets?: {
      connections: Set<string>
      tables: Set<string>
      databases: Set<string>
      dbTables: Set<string>
      dbViews: Set<string>
      redisDatabases: Set<string>
      redisFolders: Set<string>
    }
  },
  emit: ConnectionTreeEmit
) {


// ============ Redis Tree Node Interface ============

interface RedisTreeNode {
  segment: string           // This segment of the path (e.g., "user", "1001", "name")
  children: Map<string, RedisTreeNode>  // Child segments
  isLeaf: boolean           // True if this represents an actual Redis key
  key: string | null        // Full Redis key (only for leaf nodes)
  keyB64?: string | null    // 键名原始字节的 base64（非 UTF-8 键只能靠它回传）
  pathB64?: string | null   // 目录完整前缀（含结尾冒号）的字节 base64
  type: string | null       // Redis key type (only for leaf nodes)
  totalCount: number        // Total leaf keys under this node
  declaredCount?: number    // 后端 SCAN 得到的真实 key 数（未展开时用它，避免显示 0）
  loading?: boolean         // 该目录子节点正在拉取（展开时立刻给反馈，不再"空一下才有内容"）
}

// ============ Search State ============
const searchQuery = ref('')



// ============ State ============

// Database list per connection
const databases = ref<Record<string, string[]>>({})
const loadingDatabases = ref<Record<string, boolean>>({})

// Tables per database (key: "connId:dbName")
const dbTables = ref<Record<string, string[]>>({})
const loadingTables = ref<Record<string, boolean>>({})

// Views per database (key: "connId:dbName")
const dbViews = ref<Record<string, string[]>>({})
const loadingViews = ref<Record<string, boolean>>({})

// Redis databases per connection
const redisDatabases = ref<Record<string, Array<{ db: number; keys: number }>>>({})
const loadingRedisDatabases = ref<Record<string, boolean>>({})

// Redis key tree by db (key: "connId:dbIndex") -> root node of parsed path tree
const redisKeyTrees = ref<Record<string, RedisTreeNode>>({})
const loadingRedisKeyTrees = ref<Record<string, boolean>>({})

// Elasticsearch indices per connection（展开 ES 连接时拉取，索引列表渲染在连接节点下方）
const esIndices = ref<Record<string, Array<{ index: string; health?: string; 'docs.count'?: string; 'store.size'?: string }>>>({})
const loadingEsIndices = ref<Record<string, boolean>>({})

// Table comments (key: "connId:dbName:tableName") -> comment
const tableComments = ref<Record<string, string>>({})
const loadingTableComments = ref<Record<string, boolean>>({})

// ============ Table Comment Helpers ============

function tableCommentKey(connId: string, table: string): string {
  return `${connId}:${table}`
}

function getTableComment(connId: string, table: string): string {
  return tableComments.value[tableCommentKey(connId, table)] || ''
}

function getTableTooltip(connId: string, table: string): string {
  const comment = getTableComment(connId, table)
  return comment ? `${table} — ${comment}` : table
}

async function loadTableComments(connId: string, dbName: string, tables: string[]) {
  if (!tables || tables.length === 0) {return}
  const conn = props.sortedConnections.find(c => c.id === connId)
  if (!conn || conn.type === 'redis') {return}

  // Skip if already loaded for this db
  const loadKey = `${connId}:${dbName}`
  if (loadingTableComments.value[loadKey]) {return}
  loadingTableComments.value[loadKey] = true

  try {
    const safeDb = dbName ? dbName.replace(/'/g, "''") : null
    let sql: string
    if (conn.type === 'mysql') {
      const dbCond = safeDb ? `TABLE_SCHEMA = '${safeDb}'` : 'TABLE_SCHEMA = DATABASE()'
      sql = `SELECT TABLE_NAME, TABLE_COMMENT FROM INFORMATION_SCHEMA.TABLES WHERE ${dbCond} AND TABLE_TYPE = 'BASE TABLE'`
    } else if (conn.type === 'postgresql') {
      // Use dbName as schema name, fall back to 'public'
      const safeSchema = dbName ? dbName.replace(/'/g, "''") : 'public'
      sql = `SELECT t.tablename AS table_name, pg_catalog.obj_description(c.oid, 'pg_class') AS table_comment FROM pg_tables t LEFT JOIN pg_class c ON c.relname = t.tablename AND c.relnamespace = (SELECT oid FROM pg_namespace WHERE nspname = t.schemaname) WHERE t.schemaname = '${safeSchema}'`
    } else {
      // SQLite: no native table comment support
      loadingTableComments.value[loadKey] = false
      return
    }

    const result = await getTauriAPI().dbQuery(connId, sql)
    const rows: Array<Record<string, unknown>> = Array.isArray(result)
      ? result as Array<Record<string, unknown>>
      : []

    for (const row of rows) {
      const name = (row.TABLE_NAME ?? row.table_name) as string | undefined
      const comment = (row.TABLE_COMMENT ?? row.table_comment) as string | undefined
      if (name && comment && comment.trim()) {
        const key = tableCommentKey(connId, name)
        tableComments.value[key] = comment.trim()
      }
    }
  } catch (_e) {
    // Silently fail — comments are optional
  } finally {
    loadingTableComments.value[loadKey] = false
  }
}

// ============ Search Filtering ============

function hasMatchingTables(connId: string, dbName: string): boolean {
  const key = dbKey(connId, dbName)
  const tables = dbTables.value[key] || []
  const views = dbViews.value[key] || []
  return tables.some(t => matchesSearch(t)) || views.some(v => matchesSearch(v))
}

function getFilteredDatabases(connId: string): string[] {
  const dbs = databases.value[connId] || []
  if (!searchQuery.value.trim()) {return dbs}
  return dbs.filter(db => matchesSearch(db) || hasMatchingTables(connId, db))
}

function getFilteredTables(connId: string, dbName: string): string[] {
  const key = dbKey(connId, dbName)
  const tables = dbTables.value[key] || []
  if (!searchQuery.value.trim()) {return tables}
  return tables.filter(t => matchesSearch(t))
}

function getFilteredViews(connId: string, dbName: string): string[] {
  const key = dbKey(connId, dbName)
  const views = dbViews.value[key] || []
  if (!searchQuery.value.trim()) {return views}
  return views.filter(v => matchesSearch(v))
}

function getFilteredRedisDatabases(connId: string): Array<{ db: number; keys: number }> {
  const dbs = redisDatabases.value[connId] || []
  if (!searchQuery.value.trim()) {return dbs}
  return dbs.filter(redisDb => {
    const rk = redisDbKey(connId, redisDb.db)
    const tree = redisKeyTrees.value[rk]
    if (!tree) {return false}
    return treeHasMatchingKey(tree)
  })
}

function treeHasMatchingKey(node: RedisTreeNode): boolean {
  if (node.isLeaf && node.key) {return matchesSearch(node.key)}
  for (const child of node.children.values()) {
    if (treeHasMatchingKey(child)) {return true}
  }
  return false
}

function filterTreeNode(node: RedisTreeNode): RedisTreeNode | null {
  if (node.isLeaf) {
    return node.key && matchesSearch(node.key) ? node : null
  }
  const filteredChildren = new Map<string, RedisTreeNode>()
  for (const [seg, child] of node.children.entries()) {
    const filtered = filterTreeNode(child)
    if (filtered) {filteredChildren.set(seg, filtered)}
  }
  if (filteredChildren.size === 0) {return null}
  return {
    ...node,
    children: filteredChildren,
    totalCount: countLeaves(filteredChildren)
  }
}

function countLeaves(children: Map<string, RedisTreeNode>): number {
  let count = 0
  for (const child of children.values()) {
    count += child.isLeaf ? 1 : countLeaves(child.children)
  }
  return count
}

// ============ Elasticsearch Helpers ============

// 展开搜索时过滤 ES 索引名
function getFilteredEsIndices(connId: string): Array<{ index: string; health?: string; 'docs.count'?: string; 'store.size'?: string }> {
  const list = esIndices.value[connId] || []
  if (!searchQuery.value.trim()) {return list}
  return list.filter(idx => matchesSearch(String(idx.index || '')))
}

function onSelectEsIndex(connId: string, index: string) {
  emit('open-es-index', connId, index)
}

function onEsIndexContext(event: MouseEvent, conn: DBConnection, index: string) {
  const items: (ContextMenuItem | ContextMenuSeparator)[] = [
    {
      icon: ctxIcon('barChart'),
      label: '查看文档',
      action: () => { emit('open-es-index', conn.id, index); closeContextMenu() }
    },
    {
      icon: ctxIcon('copy'),
      label: '复制索引名',
      action: () => {
        navigator.clipboard?.writeText(index).catch(() => {})
        closeContextMenu()
      }
    },
    { separator: true },
    {
      icon: ctxIcon('trash'),
      label: '删除索引',
      action: () => { emit('delete-es-index', conn.id, index); closeContextMenu() }
    }
  ]
  showContextMenu(event.clientX, event.clientY, items)
}

// 重新拉取某 ES 连接的索引列表（概览页刷新/变更后调用）
async function refreshEsIndices(connId: string) {
  const conn = props.sortedConnections.find(c => c.id === connId)
  if (!conn || conn.type !== 'elasticsearch') {return}
  loadingEsIndices.value[connId] = true
  try {
    await ensureConnected(conn)
    const result = await getTauriAPI().esListIndices(connId)
    esIndices.value[connId] = result && result.success === false ? [] : (Array.isArray(result) ? result : [])
  } catch (e) {
    console.error('[ConnectionTree] Failed to refresh ES indices:', e)
    esIndices.value[connId] = []
  } finally {
    loadingEsIndices.value[connId] = false
  }
}

// ============ Search Helpers ============

function matchesSearch(text: string): boolean {
  if (!searchQuery.value.trim()) {return true}
  return text.toLowerCase().includes(searchQuery.value.toLowerCase())
}

function onSearchFocus() {
  if (searchQuery.value.trim()) {
    expandAllForSearch()
  }
}

function expandAllForSearch() {
  for (const conn of props.sortedConnections) {
    if (conn.type === 'redis' || conn.type === 'elasticsearch') {
      if (!props.isConnectionExpanded(conn.id)) {
        emit('toggle', conn.id)
      }
      if (conn.type === 'redis') {
        for (const redisDb of redisDatabases.value[conn.id] || []) {
          if (!props.isRedisDatabaseExpanded(conn.id, redisDb.db)) {
            emit('toggle-redis-database', conn.id, redisDb.db)
          }
        }
      }
    } else {
      if (!props.isConnectionExpanded(conn.id)) {
        emit('toggle', conn.id)
      }
      for (const dbName of databases.value[conn.id] || []) {
        if (!props.isDatabaseExpanded(conn.id, dbName)) {
          emit('toggle-database', conn.id, dbName)
        }
        if (hasMatchingTables(conn.id, dbName)) {
          if (!props.areDbTablesExpanded(conn.id, dbName)) {
            emit('toggle-db-tables', conn.id, dbName)
          }
          if (!props.areDbViewsExpanded(conn.id, dbName)) {
            emit('toggle-db-views', conn.id, dbName)
          }
        }
      }
    }
  }
}

// Auto-expand when search query changes
watch(searchQuery, (newVal) => {
  if (newVal.trim()) {
    expandAllForSearch()
  }
})

// ============ Event Handlers ============

// ============ Context Menu ============

interface ContextMenuItem {
  icon: string
  label: string
  action: () => void
  separator?: never
}
interface ContextMenuSeparator {
  separator: true
  icon?: never
  label?: never
  action?: never
}

const contextMenu = ref<{
  visible: boolean
  x: number
  y: number
  items: (ContextMenuItem | ContextMenuSeparator)[]
}>({
  visible: false,
  x: 0,
  y: 0,
  items: []
})

function closeContextMenu() {
  contextMenu.value.visible = false
}

function showContextMenu(x: number, y: number, items: (ContextMenuItem | ContextMenuSeparator)[]) {
  contextMenu.value = { visible: true, x, y, items }
}

// ============ Event Handlers ============

function dbKey(connId: string, dbName: string): string {
  return `${connId}:${dbName}`
}

function onToggleDatabase(connId: string, dbName: string) {
  emit('toggle-database', connId, dbName)
}

function onToggleDbTables(connId: string, dbName: string) {
  emit('toggle-db-tables', connId, dbName)
  // Auto-load table comments when expanding
  const key = dbKey(connId, dbName)
  const tables = dbTables.value[key]
  if (tables && tables.length > 0) {
    loadTableComments(connId, dbName, tables)
  }
}

function onToggleDbViews(connId: string, dbName: string) {
  emit('toggle-db-views', connId, dbName)
}

function onSelectTable(connId: string, table: string, dbName?: string) {
  emit('select-table', connId, table, dbName)
}

// ============ Redis Helpers ============

function redisDbKey(connId: string, dbIndex: number): string {
  return `${connId}:${dbIndex}`
}

function typeIcon(type: string): string {
  const icons: Record<string, string> = {
    string: '📝',
    hash: '🗂️',
    list: '📃',
    set: '🔵',
    zset: '📊'
  }
  return icons[type] || '🔑'
}

function onToggleRedisDatabase(connId: string, dbIndex: number) {
  emit('toggle-redis-database', connId, dbIndex)
}

async function onToggleRedisFolder(connId: string, dbIndex: number, folderPath: string, isExpanded: boolean) {
  if (!isExpanded) {return} // Only load on expand
  
  const key = redisDbKey(connId, dbIndex)
  const root = redisKeyTrees.value[key]
  if (!root) {return}
  
  // Find the target node
  const parts = folderPath.split(':')
  let targetNode = root
  for (const part of parts) {
    if (targetNode.children.has(part)) {
      targetNode = targetNode.children.get(part)!
    } else {
      return // Node not found
    }
  }
  
  // Check if already loaded (children exist or isLeaf)
  if (targetNode.children.size > 0) {return}
  
  // Load children —— 把加载态挂在节点上，子组件立即能渲染出占位，而不是空着等数据
  const loadingKey = `loading:${key}:${folderPath}`
  loadingRedisKeyTrees.value[loadingKey] = true
  targetNode.loading = true
  
  try {
    const conn = props.sortedConnections.find(c => c.id === connId)
    if (conn) {await ensureConnected(conn)}
    
    const prefix = folderPath + ':'
    // pathB64 存在时按字节匹配前缀，避免非 UTF-8 目录段被 lossy 文本对不上
    const result = await getTauriAPI().dbRedisKeysTree(connId, dbIndex, prefix, targetNode.pathB64 ?? undefined)
    if (result && result.success) {
      mergeKeysIntoTree(targetNode, result.folders || [], result.leaves || [], prefix)
      fixTreeCounts(targetNode)
      // Propagate counts up to root
      fixTreeCounts(root)
    }
  } catch (e) {
    console.error('[ConnectionTree] Failed to load folder children:', e)
  } finally {
    targetNode.loading = false
    delete loadingRedisKeyTrees.value[loadingKey]
  }
}

function onOpenRedisKey(connId: string, dbIndex: number, key: string, keyB64?: string | null) {
  emit('open-redis-key', connId, dbIndex, key, keyB64 || undefined)
}

// ============ Build Redis Key Tree ============

function mergeKeysIntoTree(
  tree: RedisTreeNode,
  folders: Array<{ name: string; count: number; pathB64?: string }>,
  leaves: Array<{ name: string; type: string; keyB64?: string }>,
  prefix: string = ''
): void {
  // Merge new folders
  for (const folder of folders) {
    if (!tree.children.has(folder.name)) {
      tree.children.set(folder.name, {
        segment: folder.name,
        children: new Map(),
        isLeaf: false,
        key: null,
        loading: false,
        pathB64: folder.pathB64 ?? null,
        type: null,
        totalCount: folder.count,
        declaredCount: folder.count
      })
    } else {
      // Update count if it already exists
      const existing = tree.children.get(folder.name)!
      if (existing.totalCount < folder.count) {
        existing.totalCount = folder.count
      }
      existing.declaredCount = Math.max(existing.declaredCount ?? 0, folder.count)
    }
  }

  // Merge new leaves
  for (const leaf of leaves) {
    if (!tree.children.has(leaf.name)) {
      tree.children.set(leaf.name, {
        segment: leaf.name,
        children: new Map(),
        isLeaf: true,
        key: prefix + leaf.name,        // 展示用完整键名（非 UTF-8 时为 lossy 文本）
        keyB64: leaf.keyB64 ?? null,    // 命令调用一律优先用它
        type: leaf.type,
        totalCount: 1
      })
    }
  }

  // Re-sort children to maintain alphabetical order
  const sortedEntries = Array.from(tree.children.entries()).sort((a, b) => {
    // Folders first, then leaves; alphabetical within groups
    const aIsFolder = !a[1].isLeaf
    const bIsFolder = !b[1].isLeaf
    if (aIsFolder !== bIsFolder) {return aIsFolder ? -1 : 1}
    return a[0].localeCompare(b[0])
  })
  tree.children = new Map(sortedEntries)
}

function getRedisRootNodes(connId: string, dbIndex: number): RedisTreeNode[] {
  const rk = redisDbKey(connId, dbIndex)
  const tree = redisKeyTrees.value[rk]
  if (!tree) {return []}

  const node = searchQuery.value.trim() ? filterTreeNode(tree) : tree
  if (!node) {return []}

  // If search narrowed down to a single leaf, show it
  if (node.isLeaf) {return [node]}

  return Array.from(node.children.values())
}

// ============ Redis Context Menus ============

function onRedisDatabaseContext(event: MouseEvent, conn: DBConnection, dbIndex: number) {
  const items: (ContextMenuItem | ContextMenuSeparator)[] = [
    {
      icon: ctxIcon('terminal'),
      label: '打开控制台',
      action: () => { emit('open-sql', conn.id); closeContextMenu() }
    },
    {
      icon: ctxIcon('archive'),
      label: '消息队列',
      action: () => { emit('open-redis-queue', conn.id, dbIndex); closeContextMenu() }
    },
    { separator: true },
    {
      icon: ctxIcon('refresh'),
      label: '刷新',
      action: () => { emit('refresh-tables', conn.id); closeContextMenu() }
    }
  ]
  showContextMenu(event.clientX, event.clientY, items)
}

function onRedisFolderContext(event: MouseEvent, conn: DBConnection, dbIndex: number, folderPath: string) {
  const items: (ContextMenuItem | ContextMenuSeparator)[] = [
    {
      icon: ctxIcon('plus'),
      label: '新建键',
      action: () => { emit('open-redis-key', conn.id, dbIndex, ''); closeContextMenu() }
    },
    { separator: true },
    {
      icon: ctxIcon('copy'),
      label: '复制路径',
      action: () => {
        navigator.clipboard?.writeText(folderPath).catch(() => {})
        closeContextMenu()
      }
    },
    { separator: true },
    {
      icon: ctxIcon('refresh'),
      label: '刷新',
      action: () => { emit('refresh-tables', conn.id); closeContextMenu() }
    }
  ]
  showContextMenu(event.clientX, event.clientY, items)
}

function onRedisKeyContext(event: MouseEvent, conn: DBConnection, dbIndex: number, key: string, _type: string, keyB64?: string | null) {
  const items: (ContextMenuItem | ContextMenuSeparator)[] = [
    {
      icon: ctxIcon('eye'),
      label: '查看值',
      action: () => { emit('open-redis-key', conn.id, dbIndex, key, keyB64 ?? undefined); closeContextMenu() }
    },
    { separator: true },
    {
      icon: ctxIcon('copy'),
      label: '复制键名',
      action: () => {
        navigator.clipboard?.writeText(key).catch(() => {})
        closeContextMenu()
      }
    },
    {
      icon: ctxIcon('trash'),
      label: '删除',
      action: async () => {
        try {
          const res = await getTauriAPI().dbRedisDeleteKey(conn.id, conn.dbIndex || 0, key, keyB64 ?? undefined)
          if (res) {
            // Invalidate cached tree for this db to force reload
            const rk = redisDbKey(conn.id, dbIndex)
            delete redisKeyTrees.value[rk]
          }
        } catch (e) {
          console.error('Failed to delete Redis key:', e)
        }
        closeContextMenu()
      }
    }
  ]
  showContextMenu(event.clientX, event.clientY, items)
}

// ============ Context Menus ============

function onConnContext(event: MouseEvent, conn: DBConnection) {
  const items: (ContextMenuItem | ContextMenuSeparator)[] = [
    {
      icon: ctxIcon('pencil'),
      label: '新建查询',
      action: () => { emit('open-sql', conn.id); closeContextMenu() }
    },
    { separator: true },
    {
      icon: ctxIcon('refresh'),
      label: '刷新',
      action: () => { emit('refresh-tables', conn.id); closeContextMenu() }
    },
    { separator: true },
    {
      icon: ctxIcon('pencil'),
      label: '编辑连接',
      action: () => { emit('edit', conn); closeContextMenu() }
    },
    {
      icon: ctxIcon('trash'),
      label: '删除连接',
      action: () => { emit('delete', conn.id); closeContextMenu() }
    }
  ]
  showContextMenu(event.clientX, event.clientY, items)
}

function onDatabaseContext(event: MouseEvent, conn: DBConnection, dbName: string) {
  const items: (ContextMenuItem | ContextMenuSeparator)[] = [
    {
      icon: ctxIcon('pencil'),
      label: '新建查询',
      action: () => { emit('open-sql', conn.id); closeContextMenu() }
    },
    { separator: true },
    {
      icon: ctxIcon('copy'),
      label: '复制数据库名称',
      action: () => {
        navigator.clipboard?.writeText(dbName).catch(() => {})
        closeContextMenu()
      }
    },
    { separator: true },
    {
      icon: ctxIcon('refresh'),
      label: '刷新',
      action: () => { emit('refresh-tables', conn.id); closeContextMenu() }
    }
  ]
  showContextMenu(event.clientX, event.clientY, items)
}

function onFolderContext(event: MouseEvent, conn: DBConnection) {
  const items: (ContextMenuItem | ContextMenuSeparator)[] = [
    {
      icon: ctxIcon('pencil'),
      label: '新建查询',
      action: () => { emit('open-sql', conn.id); closeContextMenu() }
    },
    { separator: true },
    {
      icon: ctxIcon('refresh'),
      label: '刷新表列表',
      action: () => { emit('refresh-tables', conn.id); closeContextMenu() }
    }
  ]
  showContextMenu(event.clientX, event.clientY, items)
}

function onTableContext(event: MouseEvent, conn: DBConnection, table: string, dbName?: string) {
  const items: (ContextMenuItem | ContextMenuSeparator)[] = [
    {
      icon: ctxIcon('barChart'),
      label: '查看数据',
      action: () => { emit('open-table-data', conn.id, table, dbName); closeContextMenu() }
    },
    {
      icon: ctxIcon('file'),
      label: '查看结构',
      action: () => { emit('open-table-structure', conn.id, table, dbName); closeContextMenu() }
    },
    { separator: true },
    {
      icon: ctxIcon('copy'),
      label: '复制表名',
      action: () => {
        navigator.clipboard?.writeText(table).catch(() => {})
        closeContextMenu()
      }
    },
    { separator: true },
    {
      icon: ctxIcon('pencil'),
      label: '生成 SELECT 查询',
      action: () => { emit('open-sql', conn.id, table, dbName); closeContextMenu() }
    },
    { separator: true },
    {
      icon: ctxIcon('trash'),
      label: '删除表',
      action: () => { emit('delete-table', conn.id, table, dbName); closeContextMenu() }
    }
  ]
  showContextMenu(event.clientX, event.clientY, items)
}

function onViewContext(event: MouseEvent, conn: DBConnection, view: string, dbName?: string) {
  const items: (ContextMenuItem | ContextMenuSeparator)[] = [
    {
      icon: ctxIcon('barChart'),
      label: '查看数据',
      action: () => { emit('open-table-data', conn.id, view, dbName); closeContextMenu() }
    },
    {
      icon: ctxIcon('file'),
      label: '查看结构',
      action: () => { emit('open-table-structure', conn.id, view, dbName); closeContextMenu() }
    },
    { separator: true },
    {
      icon: ctxIcon('copy'),
      label: '复制视图名称',
      action: () => {
        navigator.clipboard?.writeText(view).catch(() => {})
        closeContextMenu()
      }
    }
  ]
  showContextMenu(event.clientX, event.clientY, items)
}

// ============ Lazy Loading ============

// Ensure connection is connected
async function ensureConnected(conn: DBConnection) {
  const result = await getTauriAPI().dbConnect(JSON.parse(JSON.stringify(conn)))
  if (!result.success) {
    throw new Error(result.error || '连接失败')
  }
}

// Load databases when connection expands
watch(
  () => props.sortedConnections.map(c => ({ id: c.id, expanded: props.expandedSets ? props.expandedSets.connections.has(c.id) : props.isConnectionExpanded(c.id) })),
  async (items) => {
    for (const item of items) {
      if (item.expanded && !databases.value[item.id] && !loadingDatabases.value[item.id]) {
        const conn = props.sortedConnections.find(c => c.id === item.id)
        if (!conn) {continue}

        // Redis / Elasticsearch don't have databases (ES 索引在 EsManager 内管理)
        if (conn.type === 'redis' || conn.type === 'elasticsearch') {
          databases.value[item.id] = []
          continue
        }

        // SQLite: use fixed database name matching the template hardcoded key
        if (conn.type === 'sqlite') {
          loadingDatabases.value[item.id] = true
          try {
            await ensureConnected(conn)
            databases.value[item.id] = ['sqlite_main']
          } catch (e) {
            console.error('[ConnectionTree] Failed to connect SQLite:', e)
            databases.value[item.id] = []
          } finally {
            loadingDatabases.value[item.id] = false
          }
          continue
        }

        loadingDatabases.value[item.id] = true
        try {
          await ensureConnected(conn)

          const result = await getTauriAPI().dbGetDatabases(item.id)
          if (result && result.success && result.databases) {
            databases.value[item.id] = result.databases
          } else {
            databases.value[item.id] = []
          }
        } catch (e) {
          console.error('[ConnectionTree] Failed to load databases:', e)
          databases.value[item.id] = []
        } finally {
          loadingDatabases.value[item.id] = false
        }
      }
    }
  },
  { immediate: true }
)

// Load tables when database Tables folder expands.
// 依赖追踪说明：`areDbTablesExpanded()` 是函数，watch 收集不到它的内部依赖；
// 而 Set 直接传给 has() 也不总能建立依赖。这里显式读取 Set 的 size，
// 并用展开项列表的快照做比较，确保「展开数据库」「展开表分组」都能触发加载。
watch(
  () => {
    const dbs = props.expandedSets?.databases
    const tabs = props.expandedSets?.dbTables
    const dbsSize = dbs ? dbs.size : -1
    const tabsSize = tabs ? tabs.size : -1
    // 把两个 size 拼进返回值，size 变化即触发（展开/收起必然改变 size）
    return props.sortedConnections.flatMap(conn => {
      if (conn.type === 'redis') {return []}
      const dbList = databases.value[conn.id] || []
      return dbList.map(dbName => {
        const k = dbKey(conn.id, dbName)
        return {
          connId: conn.id,
          dbName,
          conn,
          expanded: tabs ? tabs.has(k) : props.areDbTablesExpanded(conn.id, dbName),
          _dbsSize: dbsSize,
          _tabsSize: tabsSize,
        }
      })
    })
  },
  async (items) => {
    for (const item of items) {
      const key = dbKey(item.connId, item.dbName)
      if (item.expanded && dbTables.value[key] === undefined && !loadingTables.value[key]) {
        loadingTables.value[key] = true
        try {
          await ensureConnected(item.conn)
          const result = await getTauriAPI().dbGetTables(item.connId, item.dbName)
          if (result && typeof result === 'object' && 'tables' in result) {
            dbTables.value[key] = (result.success ? (result.tables || []) : []) as string[]
          } else if (Array.isArray(result)) {
            dbTables.value[key] = result
          } else {
            dbTables.value[key] = []
          }
        } catch (e) {
          console.error('[ConnectionTree] Failed to load tables:', e)
          dbTables.value[key] = []
        } finally {
          loadingTables.value[key] = false
        }
      }
    }
  },
  {}
)

// Load views when database Views folder expands
watch(
  () => props.sortedConnections.flatMap(conn => {
    if (conn.type === 'redis') {return []}
    const dbList = databases.value[conn.id] || []
    return dbList.map(dbName => ({
      connId: conn.id,
      dbName,
      conn,
      expanded: (() => {
        const set = props.expandedSets?.dbViews
        return set ? set.has(dbKey(conn.id, dbName)) : props.areDbViewsExpanded(conn.id, dbName)
      })()
    }))
  }),
  async (items) => {
    for (const item of items) {
      const key = dbKey(item.connId, item.dbName)
      if (item.expanded && dbViews.value[key] === undefined && !loadingViews.value[key]) {
        loadingViews.value[key] = true
        try {
          await ensureConnected(item.conn)
          const result = await getTauriAPI().dbGetViews(item.connId, item.dbName)
          if (result && result.success && result.views) {
            dbViews.value[key] = result.views
          } else {
            dbViews.value[key] = []
          }
        } catch (e) {
          console.error('[ConnectionTree] Failed to load views:', e)
          dbViews.value[key] = []
        } finally {
          loadingViews.value[key] = false
        }
      }
    }
  },
  {}
)

// Load Redis databases when connection expands
watch(
  () => props.sortedConnections.map(c => ({ id: c.id, expanded: props.expandedSets ? props.expandedSets.connections.has(c.id) : props.isConnectionExpanded(c.id) })),
  async (items) => {
    for (const item of items) {
      const conn = props.sortedConnections.find(c => c.id === item.id)
      if (!conn || conn.type !== 'redis') {continue}

      if (item.expanded && !redisDatabases.value[item.id] && !loadingRedisDatabases.value[item.id]) {
        loadingRedisDatabases.value[item.id] = true
        try {
          await ensureConnected(conn)
          const result = await getTauriAPI().dbRedisDatabases(item.id)
          if (result && result.success && result.databases) {
            redisDatabases.value[item.id] = result.databases
          } else {
            redisDatabases.value[item.id] = []
          }
        } catch (e) {
          console.error('[ConnectionTree] Failed to load Redis databases:', e)
          redisDatabases.value[item.id] = []
        } finally {
          loadingRedisDatabases.value[item.id] = false
        }
      }
    }
  },
  { immediate: true }
)

// Load Elasticsearch indices when an ES connection expands
watch(
  () => props.sortedConnections.map(c => ({ id: c.id, expanded: props.expandedSets ? props.expandedSets.connections.has(c.id) : props.isConnectionExpanded(c.id) })),
  async (items) => {
    for (const item of items) {
      const conn = props.sortedConnections.find(c => c.id === item.id)
      if (!conn || conn.type !== 'elasticsearch') {continue}

      if (item.expanded && !esIndices.value[item.id] && !loadingEsIndices.value[item.id]) {
        loadingEsIndices.value[item.id] = true
        try {
          await ensureConnected(conn)
          const result = await getTauriAPI().esListIndices(item.id)
          if (result && result.success === false) {
            esIndices.value[item.id] = []
          } else {
            esIndices.value[item.id] = Array.isArray(result) ? result : []
          }
        } catch (e) {
          console.error('[ConnectionTree] Failed to load ES indices:', e)
          esIndices.value[item.id] = []
        } finally {
          loadingEsIndices.value[item.id] = false
        }
      }
    }
  },
  { immediate: true }
)

// Track hasMore state for each Redis DB
const redisDbHasMore = ref<Record<string, boolean>>({})

// Load Redis keys when a Redis DB is expanded
// Use a computed to track both database list AND expansion state changes
const redisDbExpansionState = computed(() => {
  const result = props.sortedConnections
    .filter(c => c.type === 'redis')
    .flatMap(conn => {
      const dbList = redisDatabases.value[conn.id] || []
      return dbList.map(redisDb => ({
        connId: conn.id,
        dbIndex: redisDb.db,
        conn,
        expanded: props.expandedSets
          ? props.expandedSets.redisDatabases.has(`${conn.id}:${redisDb.db}`)
          : props.isRedisDatabaseExpanded(conn.id, redisDb.db)
      }))
    })
  logger.info('[ConnectionTree] redisDbExpansionState computed:', result.map(r => `${r.connId}:db${r.dbIndex}=${r.expanded}`).join(', '))
  return result
})

watch(redisDbExpansionState, async (items) => {
  logger.info(`[ConnectionTree] redisDbExpansionState watch fired, items: ${items.length}`)
    for (const item of items) {
      const key = redisDbKey(item.connId, item.dbIndex)
      // 空树视为「没加载成功」，允许再次展开时重试（否则一次失败就永久空白）
      const treeLoaded = redisKeyTrees.value[key] !== undefined && redisKeyTrees.value[key].children.size > 0
      const isLoading = loadingRedisKeyTrees.value[key]
      logger.info(`[ConnectionTree] Checking db${item.dbIndex}: expanded=${item.expanded}, treeLoaded=${treeLoaded}, isLoading=${isLoading}`)
      if (item.expanded && !treeLoaded && !loadingRedisKeyTrees.value[key]) {
        logger.info(`[ConnectionTree] → Loading keys for ${item.connId}:db${item.dbIndex}...`)
        loadingRedisKeyTrees.value[key] = true
        try {
          await ensureConnected(item.conn)
          logger.info(`[ConnectionTree] → Calling dbRedisKeysTree(${item.connId}, ${item.dbIndex}, '*')`)
          // Initial load: pattern '*' 匹配所有 key（空字符串在 Redis KEYS 中返回空数组）
          const result = await getTauriAPI().dbRedisKeysTree(item.connId, item.dbIndex, '*')
          logger.info(`[ConnectionTree] → dbRedisKeysTree result:`, JSON.stringify(result).slice(0, 300))
          if (result && result.success) {
            const root: RedisTreeNode = {
              segment: '__root__',
              children: new Map(),
              isLeaf: false,
              key: null,
              type: null,
              totalCount: 0
            }
            // Merge initial batch
            logger.info(`[ConnectionTree] → Folders: ${(result.folders || []).length}, Leaves: ${(result.leaves || []).length}, hasMore: ${result.hasMore}`)
            mergeKeysIntoTree(root, result.folders || [], result.leaves || [], '')
            // Fix totalCounts
            fixTreeCounts(root)
            logger.info(`[ConnectionTree] → Root totalCount: ${root.totalCount}, children: ${root.children.size}`)
            
            redisKeyTrees.value[key] = root
            redisDbHasMore.value[key] = result.hasMore || false
          } else {
            // Fallback for error/empty
            console.warn('[ConnectionTree] → Result not success:', result?.error || 'unknown')
            redisKeyTrees.value[key] = {
              segment: '__root__',
              children: new Map(),
              isLeaf: false,
              key: null,
              type: null,
              totalCount: 0
            }
            redisDbHasMore.value[key] = false
          }
        } catch (e) {
          console.error('[ConnectionTree] → FAILED to load Redis keys:', e)
          redisKeyTrees.value[key] = {
            segment: '__root__',
            children: new Map(),
            isLeaf: false,
            key: null,
            type: null,
            totalCount: 0
          }
          redisDbHasMore.value[key] = false
        } finally {
          loadingRedisKeyTrees.value[key] = false
          logger.info(`[ConnectionTree] → Loading finished for db${item.dbIndex}`)
        }
      }
    }
  },
  { immediate: true }
)

async function loadMoreRedisKeys(connId: string, dbIndex: number) {
  const key = redisDbKey(connId, dbIndex)
  if (loadingRedisKeyTrees.value[key] || !redisDbHasMore.value[key]) {return}
  
  loadingRedisKeyTrees.value[key] = true
  try {
    const conn = props.sortedConnections.find(c => c.id === connId)
    if (conn) {await ensureConnected(conn)}
    
    // Incremental load: pattern '*' 匹配所有 key
    const result = await getTauriAPI().dbRedisKeysTree(connId, dbIndex, '*')
    if (result && result.success) {
      const root = redisKeyTrees.value[key]
      if (root) {
        mergeKeysIntoTree(root, result.folders || [], result.leaves || [], '')
        fixTreeCounts(root)
      }
      redisDbHasMore.value[key] = result.hasMore || false
    }
  } catch (e) {
    console.error('[ConnectionTree] Failed to load more Redis keys:', e)
  } finally {
    loadingRedisKeyTrees.value[key] = false
  }
}

function fixTreeCounts(n: RedisTreeNode): number {
  if (n.isLeaf) {
    n.totalCount = 1
    return 1
  }
  let loaded = 0
  for (const child of n.children.values()) {
    loaded += fixTreeCounts(child)
  }
  // 目录未展开时 children 为空，loaded=0；此时用后端 SCAN 出的真实数量，
  // 否则计数要等用户展开后才对（旧行为：一律显示 0）
  n.totalCount = Math.max(loaded, n.declaredCount ?? 0)
  return n.totalCount
}

// ============ Icons ============

function dbTypeIcon(type: string): string {
  const icons: Record<string, string> = {
    mysql: '🐬',
    postgresql: '🐘',
    redis: '🔴',
    sqlite: '📄'
  }
  return icons[type] || '🗄️'
}

// ============ Refresh ============

async function refreshTables(connId: string) {
    // Clear cached data for this connection
    delete databases.value[connId]
    loadingDatabases.value[connId] = true

    try {
      const conn = props.sortedConnections.find(c => c.id === connId)
      if (!conn) {return}

      if (conn.type === 'redis') {
        // Clear all Redis caches for this connection
        delete redisDatabases.value[connId]
        delete loadingRedisDatabases.value[connId]
        const dbList = Object.keys(redisKeyTrees.value).filter(k => k.startsWith(`${connId}:`))
        for (const key of dbList) {delete redisKeyTrees.value[key]}
        const loadingKeys = Object.keys(loadingRedisKeyTrees.value).filter(k => k.startsWith(`${connId}:`))
        for (const key of loadingKeys) {delete loadingRedisKeyTrees.value[key]}

        // Re-load Redis databases
        try {
          await ensureConnected(conn)
          const result = await getTauriAPI().dbRedisDatabases(connId)
          if (result && result.success && result.databases) {
            redisDatabases.value[connId] = result.databases
          } else {
            redisDatabases.value[connId] = []
          }
        } catch (e) {
          console.error('[ConnectionTree] Failed to refresh Redis databases:', e)
          redisDatabases.value[connId] = []
        }
        return
      }

      if (conn.type === 'sqlite') {
        try {
          await ensureConnected(conn)
          databases.value[connId] = ['sqlite_main']
          // Clear cached tables/views
          const key = dbKey(connId, 'sqlite_main')
          delete dbTables.value[key]
          delete dbViews.value[key]
        } catch (e) {
          console.error('[ConnectionTree] Failed to refresh SQLite:', e)
          databases.value[connId] = ['sqlite_main']
        }
        return
      }

      await ensureConnected(conn)

      const result = await getTauriAPI().dbGetDatabases(connId)
      if (result && result.success && result.databases) {
        databases.value[connId] = result.databases

        // Also refresh all loaded tables/views for each database
        for (const dbName of result.databases) {
          const key = dbKey(connId, dbName)
          delete dbTables.value[key]
          delete dbViews.value[key]
        }
      } else {
        databases.value[connId] = []
      }
    } catch (e) {
      console.error('[ConnectionTree] Failed to refresh:', e)
      databases.value[connId] = []
    } finally {
      loadingDatabases.value[connId] = false
    }
  }

  return {
    searchQuery, contextMenu,
    databases, dbTables, dbViews, loadingDatabases, loadingTables, loadingViews, loadingTableComments,
    redisDatabases, redisDbExpansionState, redisDbHasMore, loadingRedisDatabases,
    redisKeyTrees, loadingRedisKeyTrees, tableComments,
    esIndices, loadingEsIndices,
    getFilteredEsIndices, onSelectEsIndex, onEsIndexContext, refreshEsIndices,
    dbTypeIcon, typeIcon, redisDbKey, tableCommentKey,
    closeContextMenu, showContextMenu,
    onSearchFocus, onSelectTable,
    onConnContext, onDatabaseContext, onTableContext, onViewContext,
    onToggleDatabase, onToggleDbTables, onToggleDbViews,
    onRedisDatabaseContext, onRedisFolderContext, onRedisKeyContext,
    onToggleRedisDatabase, onToggleRedisFolder, onOpenRedisKey, onFolderContext,
    ensureConnected, getTableTooltip, getTableComment,
    getFilteredDatabases, getFilteredTables, getFilteredViews,
    getFilteredRedisDatabases, getRedisRootNodes,
    loadTableComments, loadMoreRedisKeys,
    filterTreeNode, matchesSearch, treeHasMatchingKey,
    countLeaves, fixTreeCounts, mergeKeysIntoTree,
    expandAllForSearch, hasMatchingTables,
    dbKey, refreshTables,
  }
}