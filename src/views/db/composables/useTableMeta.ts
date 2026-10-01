import { ref } from 'vue'
import { getTauriAPI } from '../../../utils/tauri-api'

/**
 * 表元数据（Navicat 右侧「对象信息」面板数据源）。
 *
 * 全部走通用 `dbQuery` 通道按库类型拼 SQL，**不新增后端命令**：
 * - MySQL: SHOW TABLE STATUS / SHOW CREATE TABLE
 * - PostgreSQL: pg_class / pg_total_rel_size / information_schema
 * - SQLite: PRAGMA table_info / index_list
 *
 * 任何一项查询失败只丢那一项，不阻塞整体渲染（元数据是附加信息，不是关键路径）。
 */

export interface TableMetaColumn {
  name: string
  type: string
  nullable: boolean
  key: string        // PRI / UNI / MUL / ''
  default: string | null
  comment: string
  extra: string      // auto_increment 等
}

export interface TableMetaIndex {
  name: string
  columns: string
  unique: boolean
}

export interface TableMeta {
  tableName: string
  /** MySQL engine（InnoDB...），PG/SQLite 为 null */
  engine: string | null
  /** 估算/实际行数 */
  rowCount: number | null
  /** 是否为精确行数（table status 是估算值） */
  rowCountExact: boolean
  charset: string | null
  collation: string | null
  createdAt: string | null
  updatedAt: string | null
  /** 数据体积（字节），拿不到为 null */
  dataSize: number | null
  /** 表注释 */
  comment: string | null
  columns: TableMetaColumn[]
  indexes: TableMetaIndex[]
  createSql: string | null
}

function pickCell(row: Record<string, unknown>, ...keys: string[]): unknown {
  for (const k of keys) {
    if (k in row && row[k] !== undefined) {return row[k]}
    // SQLite/PG 大小写不敏感兜底
    const lower = k.toLowerCase()
    for (const rk of Object.keys(row)) {
      if (rk.toLowerCase() === lower) {return row[rk]}
    }
  }
  return undefined
}

function str(v: unknown): string | null {
  if (v === null || v === undefined || v === '') {return null}
  return String(v)
}

function num(v: unknown): number | null {
  if (v === null || v === undefined || v === '') {return null}
  const n = Number(v)
  return Number.isFinite(n) ? n : null
}

function quoteIdent(v: string): string {
  return v.replace(/`/g, '``')
}

/** 从 `SHOW TABLE STATUS` 行提取表级属性（MySQL） */
function fromMySqlStatus(row: Record<string, unknown>, table: string): Partial<TableMeta> {
  return {
    tableName: table,
    engine: str(pickCell(row, 'Engine')),
    rowCount: num(pickCell(row, 'Rows')),
    rowCountExact: false,
    charset: str(pickCell(row, 'Collation'))?.split('_')[0] ?? null,
    collation: str(pickCell(row, 'Collation')),
    createdAt: str(pickCell(row, 'Create_time')),
    updatedAt: str(pickCell(row, 'Update_time')),
    dataSize: num(pickCell(row, 'Data_length')),
    comment: str(pickCell(row, 'Comment')),
  }
}

/** PG：pg_class + 大小函数 */
async function fromPostgres(connId: string, table: string): Promise<Partial<TableMeta>> {
  const q = async (sql: string): Promise<Record<string, unknown>[]> => {
    try {
      const res = await getTauriAPI().dbQuery(connId, sql)
      if (res && typeof res === 'object' && 'rows' in res) {
        const rows = (res as any).rows
        return Array.isArray(rows) ? rows : []
      }
      return []
    } catch {
      return []
    }
  }
  const t = table.replace(/'/g, "''")
  const [stat] = await q(
    `SELECT c.reltuples::bigint AS rows_estimate, obj_description(c.oid) AS comment, ` +
    `pg_total_relation_size(c.oid) AS total_size, pg_relation_size(c.oid) AS data_size ` +
    `FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace ` +
    `WHERE n.nspname = current_schema() AND c.relname = '${t}'`
  )
  const [charsetRow] = await q(
    `SELECT pg_encoding_to_char(encoding) AS charset, datcollate AS collation FROM pg_database WHERE datname = current_database()`
  )
  const [ct] = await q(`SELECT now()::text AS created_at`)
  return {
    tableName: table,
    engine: null,
    rowCount: stat ? num(stat.rows_estimate ?? stat.rowsEstimate ?? stat['rows_estimate']) : null,
    rowCountExact: false,
    charset: charsetRow ? str(charsetRow.charset) : null,
    collation: charsetRow ? str(charsetRow.collation) : null,
    createdAt: ct ? str(ct.created_at) : null,
    updatedAt: null,
    dataSize: stat ? num(stat.data_size) : null,
    comment: stat ? str(stat.comment) : null,
  }
}

/** SQLite：PRAGMA 拿不到引擎/行数，用 COUNT(*) 精确行数 */
async function fromSqlite(connId: string, table: string): Promise<Partial<TableMeta>> {
  const t = table.replace(/"/g, '""')
  let rowCount: number | null = null
  try {
    const res = await getTauriAPI().dbQuery(connId, `SELECT COUNT(*) AS c FROM "${t}"`)
    if (res && typeof res === 'object' && 'rows' in res) {
      const rows = (res as any).rows
      rowCount = rows?.[0] ? num(rows[0].c ?? rows[0].C) : null
    }
  } catch { /* ignore */ }
  return {
    tableName: table,
    engine: 'SQLite',
    rowCount,
    rowCountExact: true,
    charset: 'UTF-8',
    collation: null,
    createdAt: null,
    updatedAt: null,
    dataSize: null,
    comment: null,
  }
}

/**
 * 加载表元数据。返回 ref<TableMeta | null> + loading/error。
 * columns/indexes 直接复用 `dbGetTableStructure`（三种库都有实现），
 * 表级属性按库类型另外查。
 */
export function useTableMeta(connectionId: () => string, dbName: () => string | undefined, tableName: () => string, dbType: () => string) {
  const meta = ref<TableMeta | null>(null)
  const loading = ref(false)

  async function load() {
    const connId = connectionId()
    const table = tableName()
    if (!connId || !table) {meta.value = null; return}
    loading.value = true
    try {
      // 1) 字段 + 索引（三种库通用通道）
      let columns: TableMetaColumn[] = []
      let indexes: TableMetaIndex[] = []
      let createSql: string | null = null
      try {
        const st = await getTauriAPI().dbGetTableStructure(connId, table, dbName())
        const rawCols: any[] = Array.isArray(st?.rows) ? st.rows : []
        columns = rawCols.map(r => ({
          name: String(pickCell(r, 'COLUMN_NAME', 'column_name') ?? ''),
          type: String(pickCell(r, 'COLUMN_TYPE', 'column_type') ?? ''),
          nullable: String(pickCell(r, 'IS_NULLABLE', 'is_nullable') ?? 'YES').toUpperCase() === 'YES',
          key: String(pickCell(r, 'COLUMN_KEY', 'column_key') ?? ''),
          default: str(pickCell(r, 'COLUMN_DEFAULT', 'column_default')),
          comment: String(pickCell(r, 'COLUMN_COMMENT', 'column_comment') ?? ''),
          extra: String(pickCell(r, 'EXTRA', 'extra') ?? ''),
        }))

        const rawIdx: any[] = Array.isArray(st?.indexes) ? st.indexes : []
        const byName = new Map<string, { cols: string[]; unique: boolean }>()
        for (const r of rawIdx) {
          const name = String(pickCell(r, 'Key_name', 'index_name', 'name') ?? '')
          if (!name) {continue}
          const col = String(pickCell(r, 'Column_name', 'columns', 'column_name') ?? '')
          const nonUnique = pickCell(r, 'Non_unique', 'non_unique', 'is_unique')
          const unique = String(nonUnique) === '0' || String(nonUnique) === 'true' || String(nonUnique) === '1' && name === 'PRIMARY'
          const cur = byName.get(name) ?? { cols: [], unique }
          if (col) {cur.cols.push(col)}
          if (String(nonUnique) === '0' || String(nonUnique) === 'false') {cur.unique = true}
          byName.set(name, cur)
        }
        indexes = [...byName.entries()].map(([name, v]) => ({ name, columns: v.cols.join(', '), unique: v.unique }))
      } catch { /* 字段/索引失败不影响表级属性 */ }

      // 2) 建表 SQL（失败可忽略）
      try {
        createSql = (await getTauriAPI().dbGetCreateSql(connId, table, dbName())) || null
      } catch { createSql = null }

      // 3) 表级属性（按类型分流）
      const t = dbType()
      let base: Partial<TableMeta>
      if (t === 'mysql') {
        base = { tableName: table }
        try {
          const db = dbName()
          const safeDb = db ? `\`${quoteIdent(db)}\`` : 'DATABASE()'
          const res = await getTauriAPI().dbQuery(
            connId,
            `SHOW TABLE STATUS FROM ${safeDb} LIKE '${table.replace(/'/g, "''")}'`
          )
          const rows = res && typeof res === 'object' && 'rows' in res ? ((res as any).rows ?? []) : []
          if (rows.length > 0) {base = fromMySqlStatus(rows[0], table)}
          else {
            // 兜底：COUNT(*) 精确行数
            const c = await getTauriAPI().dbQuery(connId, `SELECT COUNT(*) AS c FROM ${safeDb}.\`${quoteIdent(table)}\``)
            const crows = c && typeof c === 'object' && 'rows' in c ? ((c as any).rows ?? []) : []
            base = {
              tableName: table,
              engine: null,
              rowCount: crows.length ? num(crows[0].c) : null,
              rowCountExact: true,
              charset: null, collation: null, createdAt: null, updatedAt: null,
              dataSize: null, comment: null,
            }
          }
        } catch {
          base = { tableName: table }
        }
      } else if (t === 'postgresql') {
        base = await fromPostgres(connId, table)
      } else if (t === 'sqlite') {
        base = await fromSqlite(connId, table)
      } else {
        base = { tableName: table }
      }

      meta.value = {
        engine: null, rowCount: null, rowCountExact: false, charset: null, collation: null,
        createdAt: null, updatedAt: null, dataSize: null, comment: null,
        ...base,
        columns,
        indexes,
        createSql,
      } as TableMeta
    } finally {
      loading.value = false
    }
  }

  return { meta, loading, load }
}

export function formatBytes(n: number | null): string {
  if (n === null) {return '—'}
  if (n < 1024) {return `${n} B`}
  if (n < 1024 * 1024) {return `${(n / 1024).toFixed(1)} KB`}
  return `${(n / 1024 / 1024).toFixed(1)} MB`
}

export function formatCount(n: number | null, exact: boolean): string {
  if (n === null) {return '—'}
  return exact ? String(n) : `≈ ${n.toLocaleString()}`
}
