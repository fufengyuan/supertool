/// <reference types="vite/client" />

declare module '*.vue' {
  import type { DefineComponent } from 'vue'
  const component: DefineComponent<{}, {}, any>
  export default component
}

// Missing types for migrated components
interface DBConfig {
  id: string
  name: string
  type: 'mysql' | 'postgresql' | 'redis' | 'sqlite' | 'elasticsearch'
  host: string
  port: number
  user: string
  password?: string
  database?: string
  dbIndex?: number
  path?: string
  requiresApproval?: boolean
}

declare const __APP_VERSION__: string

// Tauri 全局变量
interface Window {
  __TAURI_INTERNALS__?: Record<string, unknown>
}
