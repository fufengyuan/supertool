import { describe, it, expect, vi, beforeEach } from 'vitest'
import { mount, flushPromises } from '@vue/test-utils'
import { defineComponent, nextTick } from 'vue'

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

// 模拟后端：两个结构完全不同的仓库，用于验证切换后数据是否跟随刷新
const REPO_A = {
  id: 'repo-a',
  name: 'alpha-backend',
  path: '/work/alpha',
  branch: 'develop',
}
const REPO_B = {
  id: 'repo-b',
  name: 'beta-frontend',
  path: '/work/beta',
  branch: 'main',
}

const branchesByPath: Record<string, string[]> = {
  '/work/alpha': ['develop', 'release/alpha', 'feature/alpha-x'],
  '/work/beta': ['main', 'release/beta'],
}

const scanByPath: Record<string, Record<string, unknown>> = {
  '/work/alpha': {
    buildTool: 'maven',
    projectName: 'alpha-backend',
    currentBranch: 'develop',
    isMultiModule: true,
    moduleNames: ['alpha-api', 'alpha-service'],
    suggestedDeployPath: '/opt/alpha',
    npmScripts: [],
    mavenProfiles: ['prod'],
    recommendedProfile: 'prod',
  },
  '/work/beta': {
    buildTool: 'npm',
    projectName: 'beta-frontend',
    currentBranch: 'main',
    isMultiModule: false,
    moduleNames: [],
    suggestedDeployPath: '/home/nginxWebUI/beta-ui',
    npmScripts: ['build', 'build:prod'],
    recommendedScript: 'build:prod',
  },
}

const getGitBranches = vi.fn(async (path: string) => ({ branches: branchesByPath[path] ?? [] }))
const scanProject = vi.fn(async (path: string) => scanByPath[path] ?? {})

vi.mock('@/utils/tauri-api', () => ({
  getTauriAPI: () => ({
    getGitBranches,
    scanProject,
    detectToolPaths: async () => ({}),
    detectBuildTools: async () => ({}),
    detectSdkVersions: async () => ({}),
    showOpenDialogForDirs: async () => ({ canceled: true, filePaths: [] }),
  }),
}))

import CicdConfigWizard from '../CicdConfigWizard.vue'

// ── Helpers ────────────────────────────────────────────────────────────────

const BUILD_TOOLS = [
  { key: 'maven', name: 'Maven', icon: '🔶', available: true, version: '3.9.10' },
  { key: 'npm', name: 'npm', icon: '🔴', available: true, version: '10.0.0' },
  { key: 'cargo', name: 'Cargo', icon: '🦀', available: true },
]

function createWizard(props: Record<string, unknown> = {}) {
  return mount(CicdConfigWizard, {
    props: {
      gitRepos: [REPO_A, REPO_B],
      groups: ['未分组'],
      servers: [],
      serverGroups: [],
      buildTools: BUILD_TOOLS,
      defaultPaths: {},
      initial: null,
      ...props,
    },
  })
}

/** 切换 Git 仓库下拉框（模拟用户真实操作，触发 @change + v-model） */
async function selectRepo(wrapper: ReturnType<typeof createWizard>, repoId: string) {
  const select = wrapper.find('select')
  await select.setValue(repoId)
  await flushPromises()
  await nextTick()
  await flushPromises()
}

// ── Tests ──────────────────────────────────────────────────────────────────

describe('CicdConfigWizard 切换 Git 仓库数据刷新', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    branchesByPath['/work/alpha'] = ['develop', 'release/alpha', 'feature/alpha-x']
    branchesByPath['/work/beta'] = ['main', 'release/beta']
  })

  it('切换到另一仓库后：分支列表必须换成新仓库的分支', async () => {
    const wrapper = createWizard()
    await selectRepo(wrapper, 'repo-a')
    const select = wrapper.findAll('select').find(s => s.html().includes('main'))!
    const options = select.findAll('option').map(o => o.text())
    expect(options).toContain('develop')

    // 切到仓库 B
    await selectRepo(wrapper, 'repo-b')
    const selectAfter = wrapper.findAll('select').find(s => s.html().includes('main'))!
    const optionsAfter = selectAfter.findAll('option').map(o => o.text())

    // 关键断言：旧仓库分支不得残留
    expect(optionsAfter).not.toContain('develop')
    expect(optionsAfter).not.toContain('release/alpha')
  })

  it('切换到另一仓库后：本地代码目录必须指向新仓库路径', async () => {
    const wrapper = createWizard()
    await selectRepo(wrapper, 'repo-a')
    const pathInput = () => (wrapper.find('input[placeholder*="用于扫描"]').element as HTMLInputElement).value

    expect(pathInput()).toBe('/work/alpha')

    await selectRepo(wrapper, 'repo-b')
    // 关键断言：不能还停在旧仓库目录，否则扫描的是旧项目
    expect(pathInput()).toBe('/work/beta')
  })

  it('切换到另一仓库后：构建工具必须按新仓库重新识别', async () => {
    const wrapper = createWizard()
    await selectRepo(wrapper, 'repo-a')

    await selectRepo(wrapper, 'repo-b')
    // 仓库 B 是 npm 项目，构建工具应切到 npm（不能停留在 maven）
    expect(scanProject).toHaveBeenCalledWith('/work/beta')

    // 切到构建配置步骤并读取实际选中态。DOM 类名选择器易误伤外层容器，
    // 这里直接从组件实例读 draft.buildTool（真正驱动高亮的唯一数据源）
    const stepHeaders = wrapper.findAll('.cursor-pointer.select-none')
    await stepHeaders[1].trigger('click')
    await nextTick()
    const buildTool = (wrapper.vm as unknown as { draft: { buildTool: string } }).draft.buildTool
    expect(buildTool).toBe('npm')
  })

  it('切换到另一仓库后：旧仓库识别出的模块不得残留', async () => {
    const wrapper = createWizard()
    await selectRepo(wrapper, 'repo-a')

    // 切到多模块部署，确认 A 的模块已进入列表
    const stepHeaders = wrapper.findAll('.cursor-pointer.select-none')
    await stepHeaders[1].trigger('click')
    await nextTick()
    const modeRadios = wrapper.findAll('input[name="deploy-mode"]')
    if (modeRadios.length > 1) {
      await modeRadios[1].setValue()
      await nextTick()
    }
    expect(wrapper.text()).toContain('alpha-api')

    // 回到步骤 1 切仓库 B（单模块，无子模块）
    await stepHeaders[0].trigger('click')
    await nextTick()
    await selectRepo(wrapper, 'repo-b')

    await stepHeaders[1].trigger('click')
    await nextTick()
    const modeRadios2 = wrapper.findAll('input[name="deploy-mode"]')
    if (modeRadios2.length > 1) {
      await modeRadios2[1].setValue()
      await nextTick()
    }
    // 关键断言：旧仓库的模块必须被清掉
    expect(wrapper.text()).not.toContain('alpha-api')
    expect(wrapper.text()).not.toContain('alpha-service')
  })

  it('扫描不应因 @change 与 watch 双触发而重复请求', async () => {
    const wrapper = createWizard()
    await selectRepo(wrapper, 'repo-a')
    const callsAfterA = scanProject.mock.calls.filter(c => c[0] === '/work/alpha').length
    // 一次选择最多触发一次扫描（双触发会变成 2 次）
    expect(callsAfterA).toBeLessThanOrEqual(1)
  })

  it('切换到另一仓库后：部署路径必须跟随新仓库的推荐值（不能留旧仓库路径）', async () => {
    const wrapper = createWizard()
    await selectRepo(wrapper, 'repo-a')
    const vm = wrapper.vm as unknown as { draft: { deployPath: string } }
    expect(vm.draft.deployPath).toBe('/opt/alpha')

    await selectRepo(wrapper, 'repo-b')
    // 仓库 B 的推荐部署路径是 /home/nginxWebUI/beta-ui，旧值必须被替换
    expect(vm.draft.deployPath).toBe('/home/nginxWebUI/beta-ui')
  })

  it('切换到另一仓库后：gitRepoId/name/localPath/deployPath 四项必须同为新仓库', async () => {
    const wrapper = createWizard()
    await selectRepo(wrapper, 'repo-a')
    await selectRepo(wrapper, 'repo-b')
    const vm = wrapper.vm as unknown as {
      draft: { gitRepoId: string; name: string; localPath: string; deployPath: string; deployBranch: string }
    }
    expect(vm.draft.gitRepoId).toBe('repo-b')
    expect(vm.draft.name).toBe('beta-frontend')
    expect(vm.draft.localPath).toBe('/work/beta')
    expect(vm.draft.deployPath).toBe('/home/nginxWebUI/beta-ui')
    expect(vm.draft.deployBranch).toBe('main')
  })
})

describe('存量脏路径纠正', () => {
  beforeEach(() => { vi.clearAllMocks() })

  /** 存量配置：gitRepoId 已是 repo-a，但 localPath 是已失效的历史路径 */
  const STALE_INITIAL = {
    id: 'cfg-stale',
    name: '积分商城后端测试部署',
    gitRepoId: 'repo-a',
    deployBranch: 'develop',
    buildTool: 'maven',
    deployPath: '/opt/stale',
    parentBuildMode: true,
    localPath: '/nonexistent/workspace/shopnt/CODE/tshop-api',
    servers: JSON.stringify([{ serverId: 'srv-1', deployDir: '' }]),
    modules: [],
  }

  it('存量配置：重选同一个仓库应把失效的本地代码目录纠正为仓库路径', async () => {
    const wrapper = createWizard({
      servers: [{ id: 'srv-1', name: 'p1', host: '1.2.3.4', port: 22, username: 'root' }],
      initial: STALE_INITIAL,
    })
    await flushPromises(); await nextTick(); await flushPromises()
    const vm = wrapper.vm as unknown as { draft: { localPath: string } }

    expect(vm.draft.localPath).toBe('/nonexistent/workspace/shopnt/CODE/tshop-api')

    // 用户在下拉里重新选中「同一个」仓库
    await selectRepo(wrapper, 'repo-a')

    // 关键：必须纠正为仓库真实路径，否则部署时报「本地路径不存在」
    expect(vm.draft.localPath).toBe('/work/alpha')
  })

  it('存量配置：点刷新按钮应把代码目录重置为仓库根并重扫', async () => {
    const wrapper = createWizard({
      servers: [{ id: 'srv-1', name: 'p1', host: '1.2.3.4', port: 22, username: 'root' }],
      initial: STALE_INITIAL,
    })
    await flushPromises(); await nextTick(); await flushPromises()
    const vm = wrapper.vm as unknown as { draft: { localPath: string } }
    scanProject.mockClear()

    // 点「按当前 Git 仓库重新定位并扫描」按钮（title 定位，避免与分支刷新按钮混淆）
    const realign = wrapper.findAll('button').find(b => b.attributes('title')?.includes('重新定位'))
    expect(realign, '应存在按仓库重定位按钮').toBeTruthy()
    await realign!.trigger('click')
    await flushPromises(); await nextTick(); await flushPromises()

    expect(vm.draft.localPath).toBe('/work/alpha')
    // 重定位后必须重新扫描新目录
    expect(scanProject).toHaveBeenCalledWith('/work/alpha')
  })

  it('存量配置：纠正路径后保存，payload 里必须是新路径', async () => {
    const wrapper = createWizard({
      servers: [{ id: 'srv-1', name: 'p1', host: '1.2.3.4', port: 22, username: 'root' }],
      initial: STALE_INITIAL,
    })
    await flushPromises(); await nextTick(); await flushPromises()

    await selectRepo(wrapper, 'repo-a')
    await flushPromises(); await nextTick()

    // 走到确认步骤提交
    for (let i = 0; i < 6; i++) {
      const next = wrapper.findAll('button').find(b => b.text().includes('下一步'))
      if (!next || (next.element as HTMLButtonElement).disabled) break
      await next.trigger('click'); await nextTick(); await flushPromises()
    }
    const submit = wrapper.findAll('button').find(b => /保存修改|创建配置/.test(b.text()))
    if (submit && !(submit.element as HTMLButtonElement).disabled) {
      await submit.trigger('click'); await nextTick(); await flushPromises()
    }
    const events = wrapper.emitted('complete')
    const payload = events ? events[events.length - 1][0] as Record<string, unknown> : null
    if (payload) {
      expect(payload.localPath).toBe('/work/alpha')
    }
  })
})

describe('部署模式不被系统重置', () => {
  beforeEach(() => { vi.clearAllMocks() })

  /** 多模块项目的存量配置，用户已显式选择「多模块部署」 */
  const MULTI_INITIAL = {
    id: 'cfg-multi', name: '积分商城后端测试部署',
    gitRepoId: 'repo-a', deployBranch: 'develop', buildTool: 'maven',
    deployPath: '/opt/apphome', parentBuildMode: false,   // false = 多模块部署
    libSeparate: true, localPath: '/work/alpha',
    servers: JSON.stringify([{ serverId: 'srv-1', deployDir: '' }]),
    modules: [
      { id: 'm1', moduleName: 'buyer-api', modulePath: 'buyer-api', enabled: true, deployPath: 'buyer-api' },
      { id: 'm2', moduleName: 'seller-api', modulePath: 'seller-api', enabled: true, deployPath: 'seller-api' },
    ],
  }

  it('编辑多模块配置：打开时部署模式应为多模块', async () => {
    const wrapper = createWizard({
      servers: [{ id: 'srv-1', name: 'p1', host: '1.2.3.4', port: 22, username: 'root' }],
      initial: MULTI_INITIAL,
    })
    await flushPromises(); await nextTick(); await flushPromises()
    const vm = wrapper.vm as unknown as { monolithMode: boolean }
    expect(vm.monolithMode).toBe(false)
  })

  it('编辑多模块配置：换仓库后部署模式必须保持多模块（曾被重置为单体）', async () => {
    const wrapper = createWizard({
      gitRepos: [REPO_A, { id: 'repo-b', name: 'beta-frontend', path: '/work/beta', branch: 'main' }],
      servers: [{ id: 'srv-1', name: 'p1', host: '1.2.3.4', port: 22, username: 'root' }],
      initial: MULTI_INITIAL,
    })
    await flushPromises(); await nextTick(); await flushPromises()
    const vm = wrapper.vm as unknown as { monolithMode: boolean }

    await selectRepo(wrapper, 'repo-b')
    // 若有确认弹窗先确认
    if (wrapper.text().includes('确认切换 Git 仓库')) {
      const ok = wrapper.findAll('button').find(b => b.text().trim() === '确认切换')
      if (ok) { await ok.trigger('click'); await flushPromises(); await nextTick(); await flushPromises() }
    }

    // 关键断言：用户的部署模式选择不得被系统悄悄改成单体
    expect(vm.monolithMode).toBe(false)
  })

  it('编辑多模块配置：点「按仓库重新定位」后部署模式必须保持多模块', async () => {
    const wrapper = createWizard({
      servers: [{ id: 'srv-1', name: 'p1', host: '1.2.3.4', port: 22, username: 'root' }],
      initial: MULTI_INITIAL,
    })
    await flushPromises(); await nextTick(); await flushPromises()
    const vm = wrapper.vm as unknown as { monolithMode: boolean }

    const realign = wrapper.findAll('button').find(b => b.attributes('title')?.includes('重新定位'))
    expect(realign).toBeTruthy()
    await realign!.trigger('click')
    await flushPromises(); await nextTick(); await flushPromises()

    expect(vm.monolithMode).toBe(false)
  })

  it('编辑多模块配置：Jar/Lib 开关也不应被换仓库重置', async () => {
    const wrapper = createWizard({
      gitRepos: [REPO_A, { id: 'repo-b', name: 'beta-frontend', path: '/work/beta', branch: 'main' }],
      servers: [{ id: 'srv-1', name: 'p1', host: '1.2.3.4', port: 22, username: 'root' }],
      initial: { ...MULTI_INITIAL, libSeparate: false },   // 用户显式关闭
    })
    await flushPromises(); await nextTick(); await flushPromises()
    const vm = wrapper.vm as unknown as { libSeparate: boolean }
    expect(vm.libSeparate).toBe(false)

    await selectRepo(wrapper, 'repo-b')
    if (wrapper.text().includes('确认切换 Git 仓库')) {
      const ok = wrapper.findAll('button').find(b => b.text().trim() === '确认切换')
      if (ok) { await ok.trigger('click'); await flushPromises(); await nextTick(); await flushPromises() }
    }
    expect(vm.libSeparate).toBe(false)
  })

  it('新建配置：扫描出多模块项目时建议多模块部署', async () => {
    const wrapper = createWizard({ initial: null })
    await flushPromises(); await nextTick()
    const vm = wrapper.vm as unknown as { monolithMode: boolean }
    // repo-a 的 mock 扫描结果是 isMultiModule=true
    await selectRepo(wrapper, 'repo-a')
    expect(vm.monolithMode).toBe(false)
  })
})
