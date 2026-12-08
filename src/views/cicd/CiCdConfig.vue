<template>
  <div class="flex flex-col h-full overflow-hidden">
    <!-- Top Tab Bar -->
    <div role="tablist" class="tabs tabs-bordered bg-base-200 flex-shrink-0">
      <button role="tab" class="tab" :class="{ 'tab-active': cicdTab === 'deploy' }" @click="cicdTab = 'deploy'">
        <SvgIcon name="rocket" :size="14" class="inline-block align-text-bottom" /> 一键部署
      </button>
      <button role="tab" class="tab" :class="{ 'tab-active': cicdTab === 'config' }" @click="cicdTab = 'config'">
        <SvgIcon name="settings" :size="14" class="inline-block align-text-bottom" /> 部署配置
      </button>
    </div>

    <div v-if="cicdTab === 'deploy'" class="flex-1 min-h-0 overflow-hidden">
      <DeployPanel />
    </div>

    <div v-else class="flex h-full overflow-hidden bg-base-200 max-md:flex-col">
      <!-- Left Sidebar: Config List（移动端选中配置后隐藏） -->
      <aside :class="[
        'border-r border-base-content/10 bg-base-100 flex flex-col flex-shrink-0 transition-all duration-300 overflow-hidden',
        sidebarCollapsed ? 'w-[52px] min-w-[52px] border-r-transparent hover:border-r-base-content/10' : 'w-[300px] min-w-[260px] max-w-[360px]',
        'max-md:w-full max-md:min-w-0 max-md:max-w-none max-md:border-r-0',
        (selectedConfigId || isNewConfig) ? 'max-md:hidden' : ''
      ]">
        <!-- 收起态：竖排图标 -->
        <div v-if="sidebarCollapsed" class="flex flex-col items-center px-2 pt-3 gap-2.5">
          <button @click="createNewConfig" class="btn btn-primary btn-sm btn-square rounded-xl" title="新建配置">
            <SvgIcon name="plus" :size="16" :stroke-width="2.5" />
          </button>
          <button @click="sidebarCollapsed = false" class="btn btn-ghost btn-sm btn-square rounded-xl" title="展开列表">
            <SvgIcon name="chevronRight" :size="16" />
          </button>
        </div>

        <!-- 展开态：标题一行 + 操作一行（300px 宽放不下三按钮同行，避免标题被挤成竖排） -->
        <div v-else class="flex flex-col gap-2.5 px-4 pt-3 pb-3">
          <div class="flex items-center justify-between gap-2">
            <h3 class="m-0 text-base font-bold text-base-content flex items-center gap-1.5 whitespace-nowrap min-w-0">
              <SvgIcon name="rocket" :size="16" class="shrink-0" />
              <span class="truncate">部署配置</span>
            </h3>
            <button @click="sidebarCollapsed = true" class="btn btn-ghost btn-sm btn-square shrink-0" title="收起列表">
              <SvgIcon name="chevronLeft" :size="16" />
            </button>
          </div>
          <div class="flex gap-2">
            <button @click="createNewConfig" class="btn btn-primary btn-sm flex-1 whitespace-nowrap" title="新建配置">
              <SvgIcon name="plus" :size="15" :stroke-width="2.5" />
              <span>新建配置</span>
            </button>
            <button @click="addGroup()" class="btn btn-ghost btn-sm flex-1 whitespace-nowrap" title="新建分组">
              <SvgIcon name="folder" :size="15" />
              <span>新建分组</span>
            </button>
          </div>
        </div>

        <div class="relative px-4 pb-3" v-show="!sidebarCollapsed">
          <SvgIcon name="search" :size="14" class="absolute left-7 top-1/2 -translate-y-1/2 text-base-content/60 pointer-events-none" />
          <input v-model="searchQuery" placeholder="搜索配置..." class="input input-bordered w-full pl-8 h-9 text-sm bg-base-200" />
        </div>

        <div class="flex-1 overflow-y-auto px-3 pb-3" v-show="!sidebarCollapsed">
          <!-- Empty state -->
          <div v-if="groupedConfigs.size === 0" class="flex flex-col items-center py-10 px-5 text-center text-base-content/60 gap-3">
            <SvgIcon name="folder" :size="40" :stroke-width="1.5" class="opacity-30" />
            <p class="m-0 text-sm">{{ configs.length === 0 ? '还没有部署配置' : '没有匹配的搜索结果' }}</p>
            <button @click="createNewConfig" class="btn btn-primary btn-sm">创建第一个</button>
          </div>

          <!-- 树形配置列表：groupName 用 `/` 表示层级，配置是叶子节点 -->
          <template v-for="row in treeRows" :key="row.key">
            <!-- 分组节点 -->
            <div v-if="row.kind === 'group'" class="border-b border-base-content/10 last:border-b-0">
              <div
                class="flex items-center gap-1.5 pr-2.5 py-2 cursor-pointer select-none text-xs font-semibold text-base-content bg-base-content/5 hover:bg-base-content/10 transition-colors duration-100"
                :style="{ paddingLeft: `${10 + row.depth * 14}px` }"
                :title="row.path"
                @click="toggleGroup(row.path)"
              >
                <SvgIcon name="chevronDown" :size="14" class="text-base-content/60 transition-transform duration-200 flex-shrink-0" :class="{ '-rotate-90': !row.expanded }" />
                <span class="flex-1 truncate">{{ row.name }}</span>
                <span class="text-xs font-normal text-base-content/60 bg-base-content/5 px-1.5 py-0.5 rounded-full">{{ row.count }}</span>
                <span class="flex items-center gap-0.5 shrink-0">
                  <button
                    class="btn btn-ghost btn-xs px-0.5 py-0 min-h-0 h-auto opacity-0 hover:opacity-100 hover:bg-base-content/10"
                    title="在此分组新建配置"
                    @click.stop="createConfigInGroup(row.path)">
                    <SvgIcon name="plus" :size="12" />
                  </button>
                  <button
                    v-if="row.path !== '未分组'"
                    class="btn btn-ghost btn-xs px-0.5 py-0 min-h-0 h-auto opacity-0 hover:opacity-100 hover:bg-base-content/10"
                    title="在此分组下新建子分组"
                    @click.stop="addGroup(undefined, row.path)">
                    <SvgIcon name="folderPlus" :size="12" />
                  </button>
                  <button v-if="row.path !== '未分组'" @click.stop="renameGroup(row.path)" class="btn btn-ghost btn-xs px-0.5 py-0 min-h-0 h-auto opacity-0 hover:opacity-100 hover:bg-base-content/10" title="重命名分组（含子分组）">
                    <SvgIcon name="pencil" :size="12" />
                  </button>
                  <button v-if="row.path !== '未分组'" @click.stop="removeGroup(row.path)" class="btn btn-ghost btn-xs px-0.5 py-0 min-h-0 h-auto opacity-0 hover:opacity-100 hover:bg-error/20 hover:text-error" title="删除分组（含子分组）">
                    <SvgIcon name="trash" :size="12" />
                  </button>
                </span>
              </div>
            </div>

            <!-- 空分组提示：本地新建的分组还没有配置 -->
            <div
              v-else-if="row.kind === 'empty'"
              class="flex items-center gap-2 pr-2.5 py-2 text-xs text-base-content/50 border-b border-base-content/5 last:border-b-0"
              :style="{ paddingLeft: `${24 + row.depth * 14}px` }"
            >
              <span class="flex-1 italic">暂无配置</span>
              <button class="btn btn-ghost btn-xs min-h-0 h-auto py-0.5 px-1.5" @click.stop="createConfigInGroup(row.path)">
                新建配置
              </button>
            </div>

            <!-- 配置叶子 -->
            <div
              v-else
              class="group/row flex items-center gap-2 pr-2.5 py-1.5 cursor-pointer transition-colors duration-100 text-xs border-b border-base-content/5 last:border-b-0 hover:bg-primary/5"
              :class="{ 'bg-primary/10 text-primary': selectedConfigId === row.config.id }"
              :style="{ paddingLeft: `${10 + row.depth * 14}px` }"
              :title="`${row.config.name || getGitRepoName(row.config.gitRepoId)} · ${getServerLabel(row.config)}`"
              @click="openEditWizard(row.config.id)"
            >
              <span class="flex-1 font-medium truncate min-w-0">
                {{ row.config.name || getGitRepoName(row.config.gitRepoId) }}
              </span>
              <span class="flex items-center gap-1 text-[11px] text-base-content/60 shrink-0">
                <span class="font-mono text-[10px] bg-base-content/5 px-1.5 py-0.5 rounded-sm" :class="{ 'bg-base-content/15 text-primary': selectedConfigId === row.config.id }">{{ row.config.deployBranch || 'main' }}</span>
                <span class="opacity-40">·</span>
                <span>{{ getServerCount(row.config) }}台</span>
              </span>
              <span v-if="row.config.lastDeployedAt" class="text-xs text-success font-bold shrink-0" title="最近部署过">✓</span>
              <span v-if="row.config.requiresApproval" class="shrink-0" title="需要审核确认"><SvgIcon name="lock" :size="12" class="inline-block align-text-bottom" /></span>
              <span class="hidden group-hover/row:flex items-center gap-0.5 shrink-0">
                <button @click.stop="copyConfig(row.config.id)" class="bg-transparent border-none cursor-pointer p-0.5 rounded text-base-content/60 hover:text-primary hover:bg-primary/10" title="复制配置">
                  <SvgIcon name="copy" :size="12" />
                </button>
                <button @click.stop="deleteConfig(row.config.id)" class="bg-transparent border-none cursor-pointer p-0.5 rounded text-base-content/60 hover:text-error hover:bg-error/10" title="删除">
                  <SvgIcon name="trash" :size="12" />
                </button>
              </span>
            </div>
          </template>
        </div>
      </aside>

      <!-- Right Main Area（移动端未选配置时隐藏，避免与列表空状态重复） -->
      <main class="flex-1 overflow-y-auto flex flex-col" :class="(selectedConfigId || isNewConfig) ? '' : 'max-md:hidden'">
        <!-- No config selected -->
        <div v-if="!selectedConfigId && !isNewConfig" class="flex-1 flex flex-col items-center justify-center gap-4 text-base-content/60">
          <div class="opacity-20">
            <SvgIcon name="folderPlus" :size="64" :stroke-width="1.5" />
          </div>
          <h3 class="m-0 text-xl text-base-content">选择或创建部署配置</h3>
          <p class="m-0 text-sm">从左侧选择一个已有配置，或创建新的部署配置</p>
          <button @click="createNewConfig" class="btn btn-primary btn-lg">＋ 新建部署配置</button>
        </div>

        <!-- Config Wizard: 新建 + 编辑共用 -->
        <div v-else class="flex-1 flex flex-col">
          <!-- 移动端返回配置列表 -->
          <div class="md:hidden px-2 pt-2">
            <button
              class="btn btn-ghost btn-sm gap-1 text-base-content/70"
              @click="cancelWizard"
            >
              <SvgIcon name="chevronLeft" size="15" /> 配置列表
            </button>
          </div>
          <CicdConfigWizard
            :key="isNewConfig ? 'new' : (selectedConfigId || 'none')"
            :git-repos="gitRepos"
            :groups="groups"
            :servers="servers"
            :server-groups="serverGroups"
            :build-tools="availableBuildTools"
            :default-paths="defaultPaths"
            :initial="editWizardInitial"
            @complete="applyWizardPayload"
            @cancel="cancelWizard"
            @create-group="addGroup"
          />
        </div>
      </main>

      <!-- Group Name Dialog -->
      <div v-if="showGroupDialog" class="fixed inset-0 bg-black/60 flex items-center justify-center z-[10000]" @click.self="cancelGroupDialog">
        <div class="bg-base-200 border border-base-content/10 rounded-xl p-6 w-[360px] max-w-[90vw] shadow-[0_20px_60px_rgba(0,0,0,0.5)] animate-[slideUp_0.2s_ease]" @keydown.escape="cancelGroupDialog">
          <h4 class="m-0 mb-4 text-base text-base-content">{{ groupDialogMode === 'add' ? '新建分组' : '重命名分组' }}</h4>
          <input
            v-model="groupNameInput"
            ref="groupNameInputRef"
            class="input input-bordered w-full bg-base-200 text-sm mb-2"
            placeholder="输入分组名称，可用 / 分层"
            @keydown.enter="confirmGroupDialog"
            autofocus
          />
          <p v-if="groupDialogParent" class="text-xs text-base-content/50 mb-4">
            父分组：{{ groupDialogParent }}
          </p>
          <p v-else class="text-xs text-base-content/50 mb-4">
            用 / 表示层级，例如：示例项目/测试环境/后端
          </p>
          <div class="flex justify-end gap-2">
            <button class="btn btn-ghost" @click="cancelGroupDialog">取消</button>
            <button class="btn btn-primary" @click="confirmGroupDialog" :disabled="!groupNameInput.trim()">确定</button>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'CiCdConfig' })
import { useCicdConfig } from './composables/useCicdConfig';
import ModuleTreeNode from './ModuleTreeNode.vue';
import DeployModeSelector from './DeployModeSelector.vue';
import GroupedServerSelector from '../server/GroupedServerSelector.vue';
import CicdConfigWizard from './CicdConfigWizard.vue';
import { computed, defineAsyncComponent, onBeforeUnmount, ref } from 'vue'
import SvgIcon from '@/components/ui/SvgIcon.vue';

const DeployPanel = defineAsyncComponent(() => import('./DeployPanel.vue'));

const cicdTab = ref<'deploy' | 'config'>('deploy')

// Listen for DeployPanel's "go to config" event
const _onSwitchCicdTab = ((e: CustomEvent) => {
  cicdTab.value = e.detail
}) as EventListener
if (typeof window !== 'undefined') {
  window.addEventListener('switch-cicd-tab', _onSwitchCicdTab)
}
onBeforeUnmount(() => {
  if (typeof window !== 'undefined') {
    window.removeEventListener('switch-cicd-tab', _onSwitchCicdTab)
  }
})

// 保存/测试连接防重复点击
const cicd = useCicdConfig();

// 编辑模式预填数据：config + modules（合成向导 initial）
const editWizardInitial = computed<Record<string, unknown> | null>(() => {
  if (cicd.isNewConfig.value || !selectedConfigId.value) {return null;}
  return { ...cicd.config.value, modules: cicd.modules.value, servers: cicd.deployServers.value };
});

// 点击已有配置：加载后进入编辑向导
async function openEditWizard(id: string) {
  cicd.isNewConfig.value = false;
  cicd.selectedConfigId.value = id;
  try { await cicd.loadConfig(id); } catch {/* 忽略 */}
}

function cancelWizard() {
  cicd.isNewConfig.value = false;
  cicd.selectedConfigId.value = '';
}

// 向导完成：新建 or 更新（payload 携带 id 即为编辑）
async function applyWizardPayload(payload: Record<string, unknown>) {
  const p = payload as {
    id?: string | null; name?: string; gitRepoId?: string; groupName?: string; deployBranch?: string;
    buildTool?: string; mavenProfile?: string; npmScript?: string; npmCustomScript?: string;
    restartScript?: string; deployPath?: string; localPath?: string; repoUrl?: string; buildMode?: string;
    mavenHome?: string; javaHome?: string; nodeHome?: string; mavenSettings?: string; buildCommand?: string;
    parentBuildMode?: boolean; parentBuildPath?: string; outputPath?: string; libFilterRules?: string; libSeparate?: boolean;
    incrementalUpload?: boolean; requiresApproval?: boolean;
    healthCheckUrl?: string; healthCheckTimeout?: number; healthCheckRetries?: number;
    environments?: Record<string, unknown>[];
    servers?: { serverId: string; label?: string; deployDir?: string }[];
    modules?: (DeployModule | { moduleName: string; modulePath: string; enabled: boolean })[];
  };
  Object.assign(cicd.config.value, {
    name: p.name || '',
    gitRepoId: p.gitRepoId || '',
    groupName: p.groupName || '未分组',
    deployBranch: p.deployBranch || 'main',
    buildTool: p.buildTool || '',
    mavenProfile: p.mavenProfile || 'prod',
    npmScript: p.npmScript || 'build',
    npmCustomScript: p.npmCustomScript || '',
    restartScript: p.restartScript || './restart.sh',
    deployPath: p.deployPath || '',
    repoUrl: p.repoUrl || '',
    // 构建方式：向导显式传入即生效；未传（老调用方）保留当前值而不是清空，
    // 否则一次普通保存就会把用户的「独立工作区」选择静默改回本地目录
    buildMode: p.buildMode ?? cicd.config.value.buildMode,
    mavenHome: p.mavenHome || '',
    javaHome: p.javaHome || '',
    nodeHome: p.nodeHome || '',
    mavenSettings: p.mavenSettings || '',
    buildCommand: p.buildCommand || '',
    incrementalUpload: p.incrementalUpload ?? cicd.config.value.incrementalUpload ?? true,
    requiresApproval: p.requiresApproval ?? cicd.config.value.requiresApproval ?? false,
    healthCheckUrl: p.healthCheckUrl || cicd.config.value.healthCheckUrl || '',
    healthCheckTimeout: p.healthCheckTimeout ?? cicd.config.value.healthCheckTimeout ?? 30,
    healthCheckRetries: p.healthCheckRetries ?? cicd.config.value.healthCheckRetries ?? 2,
    // 部署模式：向导显式传入，覆盖默认（避免多模块一律强制成父模块单 jar）
    parentBuildMode: p.parentBuildMode ?? cicd.config.value.parentBuildMode,
    parentBuildPath: p.parentBuildPath ?? cicd.config.value.parentBuildPath,
    outputPath: p.outputPath ?? (cicd.config.value.outputPath || ''),
    libFilterRules: p.libFilterRules ?? (cicd.config.value.libFilterRules || ''),
    libSeparate: p.libSeparate ?? cicd.config.value.libSeparate,
    environments: p.environments && p.environments.length ? p.environments : cicd.config.value.environments || [],
  });
  // 代码实际目录（可能不在 git 仓库根目录，如 src/xxx）
  if (p.localPath) { cicd.config.value.localPath = p.localPath; }
  cicd.deployServers.value = (p.servers || []).map(s => {
    // 编辑时保留已有 deployDir（向导不涉及该字段）
    const existing = cicd.deployServers.value.find(d => d.serverId === s.serverId);
    return { serverId: s.serverId, label: s.label || '', deployDir: s.deployDir || existing?.deployDir || '' };
  });
  // 多模块：编辑时保留已有模块 id（复用 src 原字段仅调 enabled）；新建时重建
  cicd.modules.value = (p.modules || []).map(m => {
    const src = (m as DeployModule);
    const mm = m as Record<string, unknown>;
    const isExisting = src.id != null;
    // 新建（无 id）时 src 为空对象，需从 payload 直接读取向导带入的模块级配置
    return {
      id: isExisting ? src.id : null,
      configId: isExisting ? (cicd.config.value.id == null ? null : cicd.config.value.id) : null,
      moduleName: (m as { moduleName: string }).moduleName,
      modulePath: (m as { modulePath: string }).modulePath || (m as { moduleName: string }).moduleName,
      artifactName: (src.artifactName as string) || (mm.artifactName as string) || '',
      artifactType: (src.artifactType as string) || (mm.artifactType as string) || '',
      buildCommand: (src.buildCommand as string) || (mm.buildCommand as string) || '',
      buildPath: (src.buildPath as string) || (mm.buildPath as string) || '',
      outputPath: (src.outputPath as string) || (mm.outputPath as string) || '',
      libFilterRules: (src.libFilterRules as string) || (mm.libFilterRules as string) || '',
      buildTool: (src.buildTool as string) || (mm.buildTool as string) || '',
      deployPath: (src.deployPath as string) || (mm.deployPath as string) || '',
      enabled: (m as { enabled: boolean }).enabled !== false,
      deployOrder: src.deployOrder ?? 0,
      createdAt: src.createdAt || new Date().toISOString(),
      updatedAt: src.updatedAt || new Date().toISOString(),
    } as DeployModule;
  });
  // 单 jar 模式（parentBuildMode=true）：补充父构建目录。
  // 仅 maven 场景需要：父统一构建要求构建根指向含父 POM 的「代码实际目录」（localPath，
  // 可能被向导选到仓库子目录如 SRC/mall 聚合根）；切勿回填 gitRepo.path（仓库根可能没有
  // pom.xml，例如代码在 src/xxx 的 monorepo）。localPath 为空才回退仓库路径。
  if (
    cicd.config.value.parentBuildMode &&
    !cicd.config.value.parentBuildPath &&
    (cicd.config.value.buildTool === 'maven' ||
      (!cicd.config.value.buildTool && cicd.config.value.javaHome))
  ) {
    const repo = gitRepos.value.find((r: any) => r.id === p.gitRepoId);
    cicd.config.value.parentBuildPath = cicd.config.value.localPath || repo?.path || '';
  }
  await cicd.saveConfig();
  // 保存成功（saveConfig 内部已把 isNewConfig 置 false）后退出向导，停在被编辑配置的列表选中态
  charmAfterSave();
}

function charmAfterSave() {
  // 保存后停在向导态，不跳转
}

// ─── 多环境：环境内服务器管理 ───
function addEnvServer() {
  const env = cicd.config.value.environments[cicd.activeEnvIdx.value];
  if (env) { env.servers.push({ serverId: '', deployDir: '' }); }
}
function removeEnvServer(i: number) {
  const env = cicd.config.value.environments[cicd.activeEnvIdx.value];
  if (env) { env.servers.splice(i, 1); }
}

// 删除模块前确认（已保存模块会删库）
async function confirmDeleteModule(module: { id: string | null; moduleName: string }) {
  if (module.id && !(await confirmDialog(`确定删除模块「${module.moduleName || '未命名'}」吗？此操作会从数据库中删除。`, { title: '确认', kind: 'warning' }))) { return; }
  cicd.deleteModule(module.id);
}

// Git 仓库名称查找函数（供模板使用）
function openInFileManager(path: string) {
  import('../../utils/tauri-api').then(({ getTauriAPI }) => {
    getTauriAPI().openInFileManager(path).catch(() => {});
  });
}

// 服务器数量（紧凑行显示用：解析 servers JSON 计数）
function getServerCount(cfg: Record<string, unknown>): number {
  try {
    const parsed = typeof cfg.servers === 'string' ? JSON.parse(cfg.servers || '[]') : (cfg.servers || []);
    return Array.isArray(parsed) ? parsed.length : 0;
  } catch { return 0; }
}

// Computed getter/setter for the dynamic `config.*Home` property based on buildTool
const currentHomePath = computed({
  get: () => (cicd.config.value as Record<string, any>)[`${cicd.config.value.buildTool}Home`] ?? '',
  set: (val: string) => { (cicd.config.value as Record<string, any>)[`${cicd.config.value.buildTool}Home`] = val; },
});

// Helper to access defaultPaths.*Home dynamically
function getDefaultPathFor(tool: string): string {
  return (cicd.defaultPaths.value as Record<string, any>)[`${tool}Home`] ?? '';
}

// Destructure all refs, computed, and functions for template access
const {
  configs, projects, gitRepos, servers, serverGroups, selectedConfigId, isNewConfig, searchQuery, sidebarCollapsed,
  selectedServerId, deployServers, activeServerIdx, groups, expandedGroups,
  showGroupDialog, groupNameInput, groupDialogMode, groupDialogOldName, groupDialogParent,
  showGroupEditor, newGroupName,
  config, modules, testResult, detectedTools, availableBranches, loadingBranches,
  scannedModules, scanningModules, showModuleTree, expandedTreeNodes,
  defaultPaths, sdkVersions, selectedJavaVersion, selectedNodeVersion, detectingPaths,
  sdkmanInstallGuide, nvmInstallGuide,
  filteredConfigs, groupedConfigs, treeRows, hasAnyGitSource, gitSources,
  projectShortName, availableBuildTools, addedModulePaths, buildToolDefs,
  parentBuildAutoDetected, parentBuildDetectedPath, selectedGitRepo,
  openGroupDialog, confirmGroupDialog, cancelGroupDialog, initExpandedGroups,
  makeDefaultServer, getServerName, onServerSelect, addServer, removeServer,
  testServerById, onJavaVersionSelected, onNodeVersionSelected, reDetectToolPaths,
  getProjectName, getGitRepoName, getToolBadge, getBuildToolIcon, getBuildToolName, formatTime,
  toggleGroup, renameGroup, addGroup, removeGroup, createConfigInGroup, getServerLabel,
  loadConfigs, createNewConfig, selectConfig, onProjectChange, onGitRepoChange, selectLocalDir,
  selectServer, copyGitUrl, loadBranches, testConnection,
  addModule, scanModules, toggleTreeNode, isModuleAlreadyAdded,
  addModuleFromScan, addAllDetectedModules, flattenModuleTree, autoDetectParentBuild, deleteModule,
  saveConfig, deleteConfig, copyConfig, loadConfig, loadServers, loadProjects, loadGitRepos,
  switchToGitCloneMode, fetchGitRemoteUrl,
  activeEnvIdx, addEnvironment, removeEnvironment,
  defaultConfig, pageLoading,
} = cicd;

// Re-export types for template
import type { CicdConfigEntry, DeployModule, DeployServerEntry, ConfigForm } from './composables/useCicdConfig';
import { confirmDialog } from '@/utils/confirmDialog'
</script>
