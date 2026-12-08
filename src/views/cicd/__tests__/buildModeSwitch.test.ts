import { describe, it, expect, vi, beforeEach } from 'vitest'
import { mount, flushPromises } from '@vue/test-utils'
import { defineComponent, nextTick } from 'vue'

import { normalizeBuildMode, isGitCloneMode, repoDirName, BUILD_MODE_OPTIONS } from '../buildMode'

// ── Mocks ─────────────────────────────────────────────────────────────────

vi.mock('@/components/ui/SvgIcon.vue', () => ({
  default: defineComponent({
    name: 'SvgIcon',
    props: ['name', 'size'],
    template: '<span class="svg-icon-stub" :data-name="name" />',
  }),
}))

vi.mock('vue-router', () => ({
  useRouter: () => ({ push: vi.fn() }),
}))

const REPO = { id: 'repo-a', name: 'alpha', path: '/work/alpha', branch: 'main' }

const scanProject = vi.fn(async () => ({
  buildTool: 'maven',
  projectName: 'alpha',
  currentBranch: 'main',
  isMultiModule: false,
  moduleNames: [],
  suggestedDeployPath: '/opt/alpha',
  npmScripts: [],
}))

const getDataDir = vi.fn(async () => ({ success: true, path: '/tmp/data-dir', isCustom: false }))

vi.mock('@/utils/tauri-api', () => ({
  getTauriAPI: () => ({
    getGitBranches: async () => ({ branches: ['main'] }),
    scanProject,
    getDataDir,
    detectToolPaths: async () => ({}),
    detectBuildTools: async () => ({}),
    detectSdkVersions: async () => ({}),
    showOpenDialogForDirs: async () => ({ canceled: true, filePaths: [] }),
  }),
}))

import CicdConfigWizard from '../CicdConfigWizard.vue'

const BUILD_TOOLS = [{ key: 'maven', name: 'Maven', icon: 'M', available: true }]
const SERVER = { id: 'srv-1', name: 'prod-1', host: '1.2.3.4', port: 22, username: 'root' }

function createWizard(props: Record<string, unknown> = {}) {
  return mount(CicdConfigWizard, {
    props: {
      gitRepos: [REPO],
      groups: ['未分组'],
      servers: [SERVER],
      serverGroups: [],
      buildTools: BUILD_TOOLS,
      defaultPaths: {},
      initial: null,
      ...props,
    },
  })
}

function buildModeButtons(wrapper: ReturnType<typeof createWizard>) {
  return wrapper.findAll('[data-build-mode]')
}

// ── 归一化纯函数 ──────────────────────────────────────────────────────────

describe('buildMode 归一化：默认本地，只有显式 git_clone 才克隆', () => {
  /**
   * 这条是本次报障的核心：后端旧判据是「等于 local 才本地，其余全克隆」，
   * 于是库里 single（助手默认）/ maven（core add_cicd_config 默认）/ 空串
   * 全部被送进 cicd-workspace，而配置页没有开关。归一化必须把它们都判成本地。
   */
  it('历史值 single / maven / 空串 / null 一律归一为 local', () => {
    for (const legacy of ['single', 'maven', '', '   ', null, undefined, 'LOCAL', 'gitclone']) {
      expect(normalizeBuildMode(legacy), `${String(legacy)} 应归一为 local`).toBe('local')
    }
  })

  it('只有 git_clone（容忍首尾空白）才是克隆模式', () => {
    expect(normalizeBuildMode('git_clone')).toBe('git_clone')
    expect(normalizeBuildMode(' git_clone ')).toBe('git_clone')
    expect(isGitCloneMode('git_clone')).toBe(true)
    expect(isGitCloneMode('local')).toBe(false)
    expect(isGitCloneMode('single')).toBe(false)
  })

  it('仓库名与后端 get_repo_name 一致：末段去 .git / 去尾斜杠', () => {
    expect(repoDirName('git@example.com:group/mall-server.git')).toBe('mall-server')
    expect(repoDirName('https://example.com/a/b/c.git/')).toBe('c')
    expect(repoDirName('/Users/otherdev/projects/mall-server')).toBe('mall-server')
    expect(repoDirName('')).toBe('repo')
  })

  it('两个模式选项都要有（少一个就等于"开关消失」）', () => {
    expect(BUILD_MODE_OPTIONS.map(o => o.key).sort()).toEqual(['git_clone', 'local'])
    // 结构图标必须是 SvgIcon 名称，不能是 emoji（项目 UI 纪律）
    for (const o of BUILD_MODE_OPTIONS) { expect(o.icon).toMatch(/^[a-zA-Z]+$/) }
  })
})

// ── 向导 UI：这就是"配置页面看不到这一项"的回归防线 ────────────────────────

describe('CicdConfigWizard：构建方式开关必须可见且可切换', () => {
  beforeEach(() => { vi.clearAllMocks() })

  /** 修复前（0cb4a7f2 之后）向导里根本没有任何 buildMode 控件 —— 这条会直接红。 */
  it('步骤 1 必须渲染两个构建方式按钮（本地目录 / 独立工作区）', async () => {
    const wrapper = createWizard()
    await flushPromises()
    await nextTick()
    const btns = buildModeButtons(wrapper)
    expect(btns.length, '配置页必须同时给出两种方式的入口').toBe(2)
    const keys = btns.map(b => b.attributes('data-build-mode'))
    expect(keys).toContain('local')
    expect(keys).toContain('git_clone')
  })

  it('新建时默认选中「本地目录构建」，并说明不会复制到 cicd-workspace', async () => {
    const wrapper = createWizard()
    await flushPromises()
    await nextTick()
    const vm = wrapper.vm as unknown as { draft: { buildMode: string } }
    expect(vm.draft.buildMode).toBe('local')
    const active = wrapper.find('[data-build-mode="local"]').classes().join(' ')
    expect(active).toContain('border-primary')
    expect(wrapper.text()).toContain('不会')
  })

  it('点「独立工作区」后显示真实克隆路径（取运行时数据目录 + 仓库名）', async () => {
    const wrapper = createWizard({
      initial: {
        id: 'cfg-1', name: 'alpha', gitRepoId: 'repo-a', deployBranch: 'main',
        buildTool: 'maven', deployPath: '/opt/alpha',
        repoUrl: 'git@example.com:group/mall-server.git',
        servers: JSON.stringify([{ serverId: 'srv-1', deployDir: '' }]),
        modules: [],
      },
    })
    await flushPromises()
    await nextTick()
    await wrapper.find('[data-build-mode="git_clone"]').trigger('click')
    await flushPromises()
    await nextTick()
    expect(wrapper.text()).toContain('/tmp/data-dir/cicd-workspace/mall-server')
  })

  /** 编辑存量配置：库里是历史值时必须显示为「本地目录」，而不是把 single 当真 */
  it('编辑存量配置：库里 buildMode=single 时展示为本地目录构建', async () => {
    const wrapper = createWizard({
      initial: {
        id: 'cfg-2', name: 'old', gitRepoId: 'repo-a', deployBranch: 'main',
        buildTool: 'maven', deployPath: '/opt/old', buildMode: 'single',
        servers: JSON.stringify([{ serverId: 'srv-1', deployDir: '' }]),
        modules: [],
      },
    })
    await flushPromises()
    await nextTick()
    const vm = wrapper.vm as unknown as { draft: { buildMode: string } }
    expect(vm.draft.buildMode, '历史值必须收敛成 local，不能显示成单选态缺失').toBe('local')
    expect(wrapper.find('[data-build-mode="local"]').classes().join(' ')).toContain('border-primary')
  })

  it('提交 payload 必须带上归一化后的 buildMode（否则保存即丢字段）', async () => {
    const wrapper = createWizard({
      initial: {
        id: 'cfg-3', name: 'alpha', gitRepoId: 'repo-a', deployBranch: 'main',
        buildTool: 'maven', deployPath: '/opt/alpha', buildMode: 'git_clone',
        servers: JSON.stringify([{ serverId: 'srv-1', deployDir: '' }]),
        modules: [],
      },
    })
    await flushPromises()
    await nextTick()
    const vm = wrapper.vm as unknown as { finish: () => Promise<void> }
    await vm.finish()
    await nextTick()
    await flushPromises()
    const events = wrapper.emitted('complete')
    expect(events, 'finish 应发出 complete 事件').toBeTruthy()
    const payload = events![events!.length - 1][0] as Record<string, unknown>
    expect(payload.buildMode).toBe('git_clone')
  })

  it('确认页摘要要写出构建方式与工作区目录（可核对）', async () => {
    const wrapper = createWizard({
      initial: {
        id: 'cfg-4', name: 'alpha', gitRepoId: 'repo-a', deployBranch: 'main',
        buildTool: 'maven', deployPath: '/opt/alpha', buildMode: 'git_clone',
        repoUrl: 'git@example.com:group/mall-server.git',
        servers: JSON.stringify([{ serverId: 'srv-1', deployDir: '' }]),
        modules: [],
      },
    })
    await flushPromises()
    await nextTick()
    for (let i = 0; i < 4; i++) {
      const next = wrapper.findAll('button').find(b => b.text().includes('下一步'))
      if (!next || (next.element as HTMLButtonElement).disabled) { break }
      await next.trigger('click')
      await nextTick(); await flushPromises()
    }
    const text = wrapper.text()
    expect(text).toContain('构建方式')
    expect(text).toContain('独立工作区构建')
    expect(text).toContain('/tmp/data-dir/cicd-workspace/mall-server')
  })
})
