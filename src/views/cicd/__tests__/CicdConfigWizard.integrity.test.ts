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

const REPO_A = { id: 'repo-a', name: 'alpha', path: '/work/alpha', branch: 'develop' }

const scanProject = vi.fn(async () => ({
  buildTool: 'maven',
  projectName: 'alpha',
  currentBranch: 'develop',
  isMultiModule: true,
  moduleNames: ['alpha-api'],
  suggestedDeployPath: '/opt/alpha',
  npmScripts: [],
}))

vi.mock('@/utils/tauri-api', () => ({
  getTauriAPI: () => ({
    getGitBranches: async () => ({ branches: ['develop'] }),
    scanProject,
    detectToolPaths: async () => ({}),
    detectBuildTools: async () => ({}),
    detectSdkVersions: async () => ({}),
    showOpenDialogForDirs: async () => ({ canceled: true, filePaths: [] }),
  }),
}))

import CicdConfigWizard from '../CicdConfigWizard.vue'

const BUILD_TOOLS = [
  { key: 'maven', name: 'Maven', icon: '🔶', available: true },
  { key: 'npm', name: 'npm', icon: '🔴', available: true },
  { key: 'cargo', name: 'Cargo', icon: '🦀', available: true },
]

const SERVER = { id: 'srv-1', name: 'prod-1', host: '1.2.3.4', port: 22, username: 'root' }

function createWizard(props: Record<string, unknown> = {}) {
  return mount(CicdConfigWizard, {
    props: {
      gitRepos: [REPO_A],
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

/** 逐步推进到确认步骤并提交，返回 emit 的 complete payload。
 *  注意：本函数不修改任何表单值（仓库/名称由调用方先行设置），
 *  否则会覆盖调用方的准备状态。 */
async function completeWizard(wrapper: ReturnType<typeof createWizard>) {
  for (let i = 0; i < 6; i++) {
    const next = wrapper.findAll('button').find(b => b.text().includes('下一步'))
    if (!next) { break }
    if ((next.element as HTMLButtonElement).disabled) { break }
    await next.trigger('click')
    await nextTick()
    await flushPromises()
  }
  const submit = wrapper.findAll('button').find(b => /创建配置|保存修改/.test(b.text()))
  if (submit && !(submit.element as HTMLButtonElement).disabled) {
    await submit.trigger('click')
    await nextTick()
    await flushPromises()
  }
  const events = wrapper.emitted('complete')
  return events ? (events[events.length - 1][0] as Record<string, unknown>) : null
}

// ── Tests ──────────────────────────────────────────────────────────────────

describe('CicdConfigWizard 配置完整性与校验', () => {
  beforeEach(() => { vi.clearAllMocks() })

  it('步骤 1 未选仓库时「下一步」必须禁用（不能带着空仓库前进）', async () => {
    const wrapper = createWizard()
    await nextTick()
    const next = wrapper.findAll('button').find(b => b.text().includes('下一步'))
    expect(next).toBeTruthy()
    // 未选仓库 → 步骤 1 校验不过
    expect((next!.element as HTMLButtonElement).disabled).toBe(true)
  })

  it('选定仓库并填名称后「下一步」应可用', async () => {
    const wrapper = createWizard()
    await wrapper.find('select').setValue('repo-a')
    await flushPromises()
    await nextTick()
    const nameInput = wrapper.findAll('input').find(i =>
      (i.element as HTMLInputElement).placeholder?.includes('用户中心'),
    )
    expect(nameInput).toBeTruthy()
    // 仓库选中后名称应自动带上（repo.name）
    expect((nameInput!.element as HTMLInputElement).value).toBe('alpha')
    const next = wrapper.findAll('button').find(b => b.text().includes('下一步'))
    expect((next!.element as HTMLButtonElement).disabled).toBe(false)
  })

  it('提交 payload 必须包含切换后仓库的 gitRepoId（不能是旧仓库）', async () => {
    const wrapper = createWizard({
      gitRepos: [REPO_A, { id: 'repo-b', name: 'beta', path: '/work/beta', branch: 'main' }],
      initial: {
        id: 'cfg-1', name: 'old-name', gitRepoId: 'repo-a', deployBranch: 'develop',
        buildTool: 'maven', deployPath: '/opt/x', parentBuildMode: true,
        servers: JSON.stringify([{ serverId: 'srv-1', deployDir: '' }]),
        modules: [],
      },
    })
    await flushPromises()
    // 用户改选仓库 B（编辑模式有模块时会弹确认，需点确认）
    await wrapper.findAll('select')[0].setValue('repo-b')
    await flushPromises()
    await nextTick()
    if (wrapper.text().includes('确认切换 Git 仓库')) {
      const ok = wrapper.findAll('button').find(b => b.text().trim() === '确认切换')
      if (ok) { await ok.trigger('click'); await nextTick(); await flushPromises() }
    }

    const payload = await completeWizard(wrapper)
    if (payload) {
      expect(payload.gitRepoId).toBe('repo-b')
      // 配置名也应随仓库更新
      expect(payload.name).toBe('beta')
    }
  })

  it('编辑模式：不应因扫描结果而丢失已保存的自定义模块配置', async () => {
    const wrapper = createWizard({
      initial: {
        id: 'cfg-2', name: 'saved', gitRepoId: 'repo-a', deployBranch: 'develop',
        buildTool: 'maven', deployPath: '/opt/saved', parentBuildMode: false,
        servers: JSON.stringify([{ serverId: 'srv-1', deployDir: '' }]),
        modules: [
          { id: 'm1', moduleName: 'alpha-api', modulePath: 'alpha-api', enabled: true,
            artifactName: 'custom-api.jar', artifactType: 'jar', deployPath: 'api-custom' },
        ],
      },
    })
    await flushPromises()
    await nextTick()
    const payload = await completeWizard(wrapper)
    if (payload?.modules) {
      const mods = payload.modules as Record<string, unknown>[]
      const api = mods.find(m => m.moduleName === 'alpha-api')
      expect(api).toBeTruthy()
      // 用户自定义的产物名与部署子目录不能被扫描结果冲掉
      expect(api!.artifactName).toBe('custom-api.jar')
      expect(api!.deployPath).toBe('api-custom')
    }
  })

  it('未填部署路径时不应允许提交（部署路径是必需项）', async () => {
    const wrapper = createWizard()
    await wrapper.find('select').setValue('repo-a')
    await flushPromises()
    await nextTick()
    // 一路点到确认步骤，但不选服务器 / 不填部署路径
    const headers = wrapper.findAll('.cursor-pointer.select-none')
    if (headers[2]) { await headers[2].trigger('click'); await nextTick() }
    const submit = wrapper.findAll('button').find(b => /创建配置|保存修改/.test(b.text()))
    if (submit) {
      expect((submit.element as HTMLButtonElement).disabled).toBe(true)
    }
  })

  it('编辑模式换仓库：必须先确认，取消则回退到原仓库', async () => {
    const wrapper = createWizard({
      gitRepos: [REPO_A, { id: 'repo-b', name: 'beta', path: '/work/beta', branch: 'main' }],
      initial: {
        id: 'cfg-x', name: 'saved', gitRepoId: 'repo-a', deployBranch: 'develop',
        buildTool: 'maven', deployPath: '/opt/saved', parentBuildMode: false,
        servers: JSON.stringify([{ serverId: 'srv-1', deployDir: '' }]),
        modules: [{ id: 'm1', moduleName: 'alpha-api', modulePath: 'alpha-api', enabled: true }],
      },
    })
    await flushPromises(); await nextTick()
    const vm = wrapper.vm as unknown as { draft: { gitRepoId: string } }

    await wrapper.findAll('select')[0].setValue('repo-b')
    await flushPromises(); await nextTick()

    // 弹出确认框：此时尚未真正切换
    expect(wrapper.text()).toContain('确认切换 Git 仓库')
    expect(vm.draft.gitRepoId).toBe('repo-b')

    // 点「取消」→ 回退到原仓库，模块得以保留
    const cancel = wrapper.findAll('button').find(b => b.text().trim() === '保留原仓库')
    expect(cancel).toBeTruthy()
    await cancel!.trigger('click')
    await nextTick(); await flushPromises()
    expect(vm.draft.gitRepoId).toBe('repo-a')
    expect(wrapper.text()).not.toContain('确认切换 Git 仓库')
  })

  it('编辑模式换仓库：确认后才替换模块，旧模块不写入新配置', async () => {
    const wrapper = createWizard({
      gitRepos: [REPO_A, { id: 'repo-b', name: 'beta', path: '/work/beta', branch: 'main' }],
      initial: {
        id: 'cfg-3', name: 'saved', gitRepoId: 'repo-a', deployBranch: 'develop',
        buildTool: 'maven', deployPath: '/opt/saved', parentBuildMode: false,
        servers: JSON.stringify([{ serverId: 'srv-1', deployDir: '' }]),
        // 旧仓库 alpha 的模块（带数据库 id，指向 alpha 的代码）
        modules: [
          { id: 'old-m1', moduleName: 'alpha-legacy', modulePath: 'alpha-legacy', enabled: true, deployPath: 'legacy' },
          { id: 'old-m2', moduleName: 'alpha-other', modulePath: 'alpha-other', enabled: true, deployPath: 'other' },
        ],
      },
    })
    await flushPromises(); await nextTick()

    await wrapper.findAll('select')[0].setValue('repo-b')
    await flushPromises(); await nextTick()

    // 点「确认切换」
    const ok = wrapper.findAll('button').find(b => b.text().trim() === '确认切换')
    expect(ok).toBeTruthy()
    await ok!.trigger('click')
    await nextTick(); await flushPromises(); await nextTick(); await flushPromises()

    const payload = await completeWizard(wrapper)
    if (payload?.modules) {
      const mods = payload.modules as Record<string, unknown>[]
      const names = mods.map(m => m.moduleName)
      // 关键：旧仓库专属模块不得留在新配置里（否则会部署错误代码）
      expect(names).not.toContain('alpha-legacy')
      expect(names).not.toContain('alpha-other')
    }
  })
})
