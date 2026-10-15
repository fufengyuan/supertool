/**
 * 模块级单例共享 CICD 数据层。
 *
 * 解决 CICD 页面 DeployPanel + CiCdConfig 各自重复加载相同数据集的问题。
 * 模块级 ref 是单例的（ESM 模块缓存），多次调用 useSharedCicdData() 返回同一份数据。
 * 首次调用 load() 触发实际加载，后续调用直接跳过。
 * refresh() 强制重新加载所有数据。
 */

import { ref, type Ref } from 'vue'
import { getTauriAPI } from '../utils/tauri-api'
import type { Project, Server } from '../types'

export interface CicdConfigEntry {
  id: string
  name?: string
  gitRepoId?: string
  deployBranch?: string
  buildTool?: string
  updatedAt?: string
  createdAt?: string
  lastDeployedAt?: string
  groupName?: string
  requiresApproval?: boolean
  servers?: string
  [key: string]: unknown
}

export interface ServerGroupEntry {
  id: string
  name: string
  color: string
  parentId: string | null
}

// ─── Module-level singleton state (ESM 隐式单例) ───

const configs: Ref<CicdConfigEntry[]> = ref([])
const projects: Ref<Project[]> = ref([])
const servers: Ref<Server[]> = ref([])
const serverGroups: Ref<ServerGroupEntry[]> = ref([])
const gitRepos: Ref<any[]> = ref([])

let _loaded = false
let _loading = false
let _loadPromise: Promise<void> | null = null
/**
 * 数据代次。用于处理「失效时仍有请求在飞」的竞态：
 * 失效后，先前发出的旧请求即使后到达，也不能再把 `_loaded` 置回 true，
 * 否则用户看到的还是失效前的数据（且不会再触发重取）。
 */
let _generation = 0

/**
 * 让已缓存的共享数据失效（**不**立即重取，下次 `load()` 才会取）。
 *
 * 为什么需要它（2026-10-15 浏览器实测）：
 *
 * CI/CD 与 Git 页共用这份模块级单例缓存，但缓存只在
 * `CiCdConfig` 的 `onMounted` 里 `shared.load()` 一次；
 * 而本应用把页面作为**常驻 tab** 保留 —— 组件不会重新挂载，
 * 所以「去 Git 页添加了仓库 → 回 CI/CD 新建配置」时，
 * Git 仓库下拉仍然只有占位项，并提示"还没有 Git 仓库"。
 * **必须整页刷新才能看到新仓库**（实测：刷新后即出现）。
 *
 * 修法遵循"谁改数据谁负责失效"：Git 页的新增/删除/改路径后调用本函数，
 * 下次进入 CI/CD 触发 `load()` 时就会重取。
 * 之所以不在读取侧加 TTL：读取侧不知道"数据到底有没有变"，
 * 只能靠要么定时重取（会打断正在填的向导）、要么永不过期（就是现在的 bug）。
 */
export function invalidateSharedCicdData(): void {
  _loaded = false
  _generation++
}

export function useSharedCicdData() {
  async function load(refresh = false): Promise<void> {
    // 如果已加载且不需要刷新，立即跳过
    if (_loaded && !refresh) {return}
    // 本次加载所属代次（用于完成后判断期间是否被失效过）
    const gen = _generation
    // 如果正在加载中，等待完成，再根据 refresh 决定是否重载
    if (_loading) {
      await _loadPromise
      if (refresh) {
        // 刚完成的加载可能已设置了 _loaded，需要强制重载
        _loaded = false
      } else {
        return // 数据已就绪，无需额外操作
      }
    }

    _loading = true
    _loadPromise = (async () => {
      try {
        const [allConfigs, allProjects, allServers, allSGroups, allGitRepos] = await Promise.all([
          getTauriAPI().getCicdConfigs?.() as Promise<CicdConfigEntry[]> | undefined,
          getTauriAPI().getProjects?.() as Promise<Project[]> | undefined,
          getTauriAPI().getAllServers?.() as Promise<Server[]> | undefined,
          getTauriAPI().getAllServerGroups?.() as Promise<ServerGroupEntry[]> | undefined,
          getTauriAPI().getGitRepos?.() as Promise<any> | undefined,
        ])

        configs.value = (allConfigs as CicdConfigEntry[]) || []
        projects.value = (allProjects as Project[]) || []
        servers.value = (allServers as Server[]) || []
        serverGroups.value = (allSGroups as ServerGroupEntry[]) || []

        const repoResult = allGitRepos as any
        gitRepos.value = repoResult?.success && repoResult?.data ? repoResult.data : (Array.isArray(repoResult) ? repoResult : [])

        // 只有**未被失效过**的这一代才允许标记为已加载：
        // 失效后旧请求迟到会把状态"焊死"成已加载，数据仍是旧的且不再重取。
        _loaded = gen === _generation
      } finally {
        _loading = false
        _loadPromise = null
      }
    })()
    await _loadPromise
  }

  async function refresh(): Promise<void> {
    _loaded = false
    await load(true)
  }

  function isLoaded(): boolean {
    return _loaded
  }

  function getGitRepoName(id?: string) {
    if (!id) {return '';}
    const repo = gitRepos.value.find((r: any) => r.id === id);
    return repo ? repo.name : '';
  }

  return {
    configs,
    projects,
    servers,
    serverGroups,
    gitRepos,
    getGitRepoName,
    load,
    refresh,
    isLoaded,
  }
}
