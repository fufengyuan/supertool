<template>
  <div class="h-screen flex flex-col bg-base-200">
    <!-- stool CLI 版本更新提示横幅（dmg 安装无 postinstall，靠 App 检测自动安装） -->
    <div v-if="cliUpdate.needUpdate" class="flex items-center gap-3 px-4 py-2 bg-warning/10 border-b border-warning/30 text-xs">
      <span class="text-base-content">🔧 stool CLI 有新版本（{{ cliUpdate.installed || '未安装' }} → {{ cliUpdate.bundled }}）</span>
      <button class="btn btn-primary btn-xs" :disabled="cliInstalling" @click="updateCli">
        {{ cliInstalling ? '安装中...' : '一键更新' }}
      </button>
      <button class="btn btn-ghost btn-xs ml-auto" @click="cliUpdate.needUpdate = false">忽略</button>
    </div>
    <!-- 无自定义标题栏 — 使用原生窗口边框 -->
    <div class="flex flex-1 overflow-hidden relative">
      <!-- 左侧导航栏（桌面端显示） -->
      <aside
        class="sidebar-scrollbar hidden md:flex flex-none bg-base-100 border-r border-base-300 transition-[width] duration-200 overflow-y-auto overflow-x-hidden flex-col"
        :class="sidebarCollapsed ? 'w-[68px]' : 'w-[232px]'"
      >
        <!-- 品牌区 -->
        <div
          class="flex items-center gap-2.5 h-14 px-2 shrink-0 border-b border-base-300/60"
          :class="sidebarCollapsed ? 'justify-center' : ''"
        >
          <!-- 折叠时品牌图标本身就是展开按钮（68px 宽放不下独立按钮，避免被裁掉） -->
          <button
            class="flex h-8 w-8 shrink-0 items-center justify-center rounded-[10px] bg-primary/15 text-primary transition-colors"
            :class="sidebarCollapsed ? 'hover:bg-primary/25 cursor-pointer' : 'cursor-default'"
            :title="sidebarCollapsed ? '展开侧栏' : 'SuperTool'"
            @click="sidebarCollapsed && (sidebarCollapsed = false)"
          >
            <SvgIcon name="zap" :size="16" />
          </button>
          <div v-show="!sidebarCollapsed" class="min-w-0 flex-1">
            <div class="text-[13px] font-bold leading-tight truncate text-base-content">SuperTool</div>
            <div class="text-[10px] leading-tight text-base-content/40">运维工具箱</div>
          </div>
          <button
            v-show="!sidebarCollapsed"
            class="flex items-center justify-center w-7 h-7 rounded-lg text-base-content/45 hover:text-base-content hover:bg-base-content/5 transition-colors shrink-0"
            @click="sidebarCollapsed = true"
            title="折叠侧栏"
          >
            <SvgIcon name="chevronLeft" :size="16" />
          </button>
        </div>

        <!-- 导航菜单：分组标题 + 激活 pill/左侧光线 -->
        <nav class="flex-1 overflow-y-auto flex flex-col p-2.5 gap-3">
          <div v-for="group in navGroupList" :key="group.id" class="flex flex-col gap-0.5">
            <div
              v-show="!sidebarCollapsed"
              class="px-2.5 pt-1 pb-1.5 text-[10px] font-semibold uppercase tracking-[0.14em] text-base-content/35 select-none"
            >{{ group.label }}</div>
            <router-link
              v-for="item in group.items"
              :key="item.path"
              :to="item.path"
              class="nav-item"
              :class="[
                $route.path === item.path ? 'nav-item-active' : '',
                sidebarCollapsed ? 'justify-center !px-0' : '',
              ]"
              :title="sidebarCollapsed ? item.label : undefined"
              @click="onNavClick(item.viewId, item.path)"
            >
              <span
                class="flex h-7 w-7 shrink-0 items-center justify-center rounded-[8px] transition-transform duration-150"
                :style="navChipStyle(item.viewId, $route.path === item.path)"
              >
                <component :is="iconMap[item.viewId]" size="17" :style="navIconStyle(item.viewId)" stroke-width="2" />
              </span>
              <span v-show="!sidebarCollapsed" class="text-[13px] truncate">{{ item.label }}</span>
              <span
                v-if="$route.path === item.path && !sidebarCollapsed"
                class="ml-auto h-1.5 w-1.5 shrink-0 rounded-full bg-primary"
              ></span>
            </router-link>
          </div>
        </nav>

        <!-- 底部工具条 -->
        <div
          class="border-t border-base-300/60 px-2 py-1.5 flex gap-1 shrink-0"
          :class="sidebarCollapsed ? 'flex-col' : 'flex-row'"
        >
          <button
            class="flex flex-1 items-center justify-center h-8 rounded-lg text-base-content/60 hover:text-base-content hover:bg-base-content/5 transition-colors"
            @click="router.push('/more')" title="更多功能（含设置）"
          >
            <span class="flex h-5 w-5 shrink-0 items-center justify-center rounded-md"
              :style="navChipStyle('more', $route.path === '/more')">
              <SvgIcon name="grid" :size="14" stroke-width="1.7" :style="navIconStyle('more')" />
            </span>
          </button>
          <button
            class="flex flex-1 items-center justify-center h-8 rounded-lg text-base-content/60 hover:text-base-content hover:bg-base-content/5 transition-colors"
            @click="router.push('/assistant')" title="AI 配置助手"
          >
            <span class="flex h-5 w-5 shrink-0 items-center justify-center rounded-md"
              :style="navChipStyle('assistant', $route.path === '/assistant')">
              <SvgIcon name="bot" :size="14" stroke-width="1.7" :style="navIconStyle('assistant')" />
            </span>
          </button>
          <button
            class="flex flex-1 items-center justify-center h-8 rounded-lg transition-colors"
            :class="showLan ? 'text-primary bg-primary/10' : 'text-base-content/60 hover:text-base-content hover:bg-base-content/5'"
            @click="toggleLan" title="局域网协作"
          >
            <span class="relative flex h-5 w-5 shrink-0 items-center justify-center rounded-md"
              :style="navChipStyle('lan', showLan)">
              <IconNetwork size="14" stroke-width="1.7" :style="navIconStyle('lan')" />
              <span v-if="lanStore.totalUnread > 0" class="absolute -top-1.5 -right-2 badge badge-error badge-xs min-w-4 h-4 text-[10px] px-1 shadow-[0_2px_8px_rgba(239,68,68,0.4)]">
                {{ lanStore.totalUnread > 99 ? '99+' : lanStore.totalUnread }}
              </span>
            </span>
          </button>
        </div>
      </aside>

      <!-- 主内容区（含标签栏） -->
      <div class="flex-1 flex flex-col overflow-hidden">
        <!-- Tab 标签栏（至少有2个标签时显示） -->
        <TabBar v-if="tabStore.tabs.length > 0" />
        <main class="flex-1 overflow-y-auto p-3 md:p-4 lg:p-5 pb-20 md:pb-4">
          <router-view v-slot="{ Component }">
            <!-- 去掉 mode="out-in"：fragment 根页面会导致 isLeaving 永久卡死，后续所有页面白屏 -->
            <transition name="page">
              <keep-alive :max="8" :include="tabStore.includeList">
                <component :is="Component" />
              </keep-alive>
            </transition>
          </router-view>
        </main>
      </div>

      <!-- 右侧 LAN 面板 -->
      <aside v-if="showLan" class="hidden md:flex flex-none w-96 bg-base-100 border-l border-base-300 overflow-y-auto flex-col">
        <div class="sticky top-0 bg-base-100 border-b border-base-300 p-3 flex items-center justify-between z-10">
          <h3 class="font-semibold text-base"><IconNetwork size="16" stroke-width="1.5" class="shrink-0 inline-block align-text-bottom" /> 局域网协作</h3>
          <button class="btn btn-ghost btn-sm btn-circle" @click="showLan = false">
            <SvgIcon name="x" size="14" />
          </button>
        </div>
        <div class="p-3">
          <LanUsers @open-chat="onOpenChat" />
          <ChatPanel v-if="chatPeer" :peer="chatPeer" @close="chatPeer = null" class="mt-3" />
        </div>
      </aside>
    </div>

    <!-- 移动端：底部 Tab 导航（与桌面侧栏同一份菜单，横向滚动，无差异） -->
    <nav class="md:hidden fixed bottom-0 left-0 right-0 bg-base-100 border-t border-base-300 z-50 pb-safe">
      <div class="flex items-stretch h-16 overflow-x-auto mobile-nav-scroll">
        <button
          v-for="item in flatNavItems"
          :key="item.path"
          class="flex flex-col items-center justify-center shrink-0 min-w-[64px] px-2 h-full gap-0.5 transition-colors"
          :class="route.path === item.path ? 'text-primary' : 'text-base-content/60'"
          @click="onMobileNavClick(item.viewId, item.path)"
        >
          <component :is="iconMap[item.viewId]" :size="22" stroke-width="1.8" />
          <span class="text-[10px] font-medium whitespace-nowrap">{{ item.label }}</span>
        </button>
        <!-- 与桌面侧栏底部「更多功能」入口对齐 -->
        <button
          class="flex flex-col items-center justify-center shrink-0 min-w-[64px] px-2 h-full gap-0.5 transition-colors"
          :class="route.path === '/more' ? 'text-primary' : 'text-base-content/60'"
          @click="onMobileNavClick('more', '/more')"
        >
          <SvgIcon name="grid" :size="22" stroke-width="1.8" />
          <span class="text-[10px] font-medium whitespace-nowrap">更多功能</span>
        </button>
      </div>
    </nav>
  </div>
  <!-- 页面内查找组件 -->
  <PageFind />
  <!-- 功能新手引导弹窗（首次进入核心功能页时展示） -->
  <FeatureIntroModal :intro="featureIntro" :visible="introVisible" />
  <!-- 已看过引导后，可随时点击右下角帮助按钮重新查看 -->
  <button
    v-if="pageHasIntro && !introVisible"
    class="fixed bottom-6 right-6 z-40 w-10 h-10 rounded-full btn btn-ghost bg-base-100 border border-base-300 shadow-lg hover:shadow-xl transition-shadow"
    title="查看功能引导"
    @click="reopenIntro"
  >
    <SvgIcon name="question" :size="18" />
  </button>
</template>

<script setup lang="ts">
import SvgIcon from '@/components/ui/SvgIcon.vue'
import PageFind from '@/components/PageFind.vue'
import TabBar from '@/components/TabBar.vue'
import FeatureIntroModal from '@/components/FeatureIntroModal.vue'
import { useFeatureIntro } from '@/composables/useFeatureIntro'
import { getIntroForPath } from '@/features/featureIntro'
import { navChipStyle, navIconStyle } from '@/features/navIconColors'
import { ref, computed, watch, onMounted, onUnmounted } from 'vue'
import { useRouter, useRoute } from 'vue-router'
import { getTauriAPI, isTauri } from '@/utils/tauri-api'
import { useAppStore } from '@/stores/appStore'
import { useLanStore } from '@/stores/lanStore'
import { useTabStore } from '@/stores/tabStore'
import { useSettingsStore, isDarkTheme } from '@/utils/settings'
import { useTheme } from '@/utils/theme'
import { useKeyboardShortcuts } from '@/composables/useKeyboardShortcuts'
import { useI18n } from 'vue-i18n'
import LanUsers from '@/views/lan/LanUsers.vue'
import ChatPanel from '@/views/lan/ChatPanel.vue'

import {
  IconLayoutDashboard,
  IconChecklist,
  IconCalendarWeek,
  IconFolder,
  IconCoin,
  IconServer,
  IconRocket,
  IconFileText,
  IconWorld,
  IconDatabase,
  IconTool,
  IconNotebook,
  IconGitBranch,
  IconLock,
  IconShieldLock,
  IconCloudDownload,
  IconTrash,
  IconNetwork,
  IconBell,
  IconRobot,
  IconUsers,
  IconPhoto,
  IconBrain,
  IconCpu,
  IconKey,
  IconMessage2,
  IconTools,
  IconClock,
  IconBuildingStore,
} from '@tabler/icons-vue'

const iconMap: Record<string, any> = {
  'dashboard': IconLayoutDashboard,
  'todo': IconChecklist,
  'weekly-report': IconCalendarWeek,
  'projects': IconFolder,
  'accounting': IconCoin,
  'servers': IconServer,
  'cicd': IconRocket,
  'log-aggregator': IconFileText,
  'nginx': IconWorld,
  'database': IconDatabase,
  'alert': IconBell,
  'devtools': IconTool,
  'notes': IconNotebook,
  'git': IconGitBranch,
  'mfa': IconLock,
  'vpn': IconShieldLock,
  'data-backup': IconCloudDownload,
  'disk-cleaner': IconTrash,
  'skills': IconBrain,
  'memory': IconCpu,
  'tools': IconTools,
  'cron': IconClock,
  'providers': IconBuildingStore,
  'models': IconBrain,
  'image-processor': IconPhoto,
  'assistant': IconRobot,
  'im': IconMessage2,
}

const router = useRouter()
const route = useRoute()
const appStore = useAppStore()

// stool CLI 版本检测与一键更新（dmg 安装场景的 CLI 分发入口）
const cliUpdate = ref<{ installed: string; bundled: string; needUpdate: boolean }>({ installed: '', bundled: '', needUpdate: false })
const cliInstalling = ref(false)

async function checkCliVersion() {
  try {
    const api = getTauriAPI()
    const res = await api.checkCliVersion()
    if (res?.success && res.data?.needUpdate) {
      cliUpdate.value = res.data
    }
    // 静默同步内置 skills 到用户技能目录（失败忽略，不影响启动）
    api.syncUserSkills().catch(() => {})
  } catch { /* 非 Tauri 环境（浏览器预览）忽略 */ }
}

async function updateCli() {
  cliInstalling.value = true
  try {
    const api = getTauriAPI()
    const res = await api.installCli()
    if (res?.success) {
      cliUpdate.value = { ...cliUpdate.value, needUpdate: false, installed: res.data?.installed || cliUpdate.value.bundled }
    } else {
      console.warn('CLI 更新失败:', res?.error)
    }
  } catch (e: any) {
    console.warn('CLI 更新失败:', e?.message || e)
  } finally {
    cliInstalling.value = false
  }
}
const tabStore = useTabStore()
const lanStore = useLanStore()

/** 当前路由是否为 Agent 相关 */

// ⚠️ 侧栏折叠状态**必须走 appStore**（2026-10-16 浏览器实测）。
//
// 原先这里是组件局部的 `ref(false)` —— 折叠后**刷新即弹回展开**：
// 实测折叠到 64px、重载后回到 192px，且 localStorage / settings 表里
// 没有任何记录（说明从未持久化过）。
//
// 而 `appStore` 里其实**早就备好了** `restoreState` / `saveState`，
// 只是两个函数**从未被任何地方调用**（全项目 grep 无调用点）——
// 于是 `appStore.sidebarCollapsed` 永远是默认值 false，
// 「设置没保存住」的用户体感来源于此。
//
// 改用 store 的 `sidebarCollapsed`，并在挂载时 restore、卸载/隐藏时 save。
const sidebarCollapsed = computed({
  get: () => appStore.sidebarCollapsed,
  set: (v: boolean) => { appStore.sidebarCollapsed = v },
})
const showLan = ref(false)
const settingsStore = useSettingsStore()

// ===== 移动端适配 =====
// 底部滚动 Tab 与桌面侧栏共用同一份 navGroups（拍平），菜单集合/顺序/命名零差异。
const flatNavItems = computed(() =>
  (Object.values(navGroups.value) as Array<Array<{ path: string; label: string; viewId: string }>>).flat()
)

// 同样走 i18n（`en.ts` 里已有 nav.business / nav.ops / nav.devToolsGroup / nav.security）
const groupLabels = computed<Record<string, string>>(() => ({
  business: t('nav.business'),
  ops: t('nav.ops'),
  dev: t('nav.devToolsGroup'),
  security: t('nav.security'),
}))

// 侧栏分组（模板单循环渲染，避免四段重复标记）
const navGroupList = computed(() => [
  { id: 'business', label: groupLabels.value.business, items: navGroups.value.business },
  { id: 'ops', label: groupLabels.value.ops, items: navGroups.value.ops },
  { id: 'dev', label: groupLabels.value.dev, items: navGroups.value.dev },
  { id: 'security', label: groupLabels.value.security, items: navGroups.value.security },
])

function onMobileNavClick(viewId: string, path: string) {
  router.push(path)
  appStore.recordNavClick(viewId)
}
const { toggleTheme: toggleThemeSetting, applyTheme } = useTheme()
// 统一主题系统：settingsStore.theme 为 supertool（科技/深色，默认）/ cupcake（浅色）/ sunset（深色）
// 侧栏文案必须走 i18n —— 硬编码中文会让切到 English 后导航仍是中文
// （2026-10-15 浏览器实测：正文已英文化，侧栏/分组标题仍为中文）。
const { t } = useI18n()

// 除浅色 cupcake 外都是深色底（科技风 supertool 也是深色）
const isDark = computed(() => isDarkTheme(settingsStore.theme))
const chatPeer = ref<{ id: string; name: string; avatar?: string; version?: string } | null>(null)
const lanStarted = ref(false)

// label 用 **computed** 才能跟随语言切换实时更新；
// 写成静态字符串的话切换语言后要刷新页面才变。
const navGroups = computed(() => ({
  business: [
    { path: '/', icon: '📊', label: t('nav.dashboard'), viewId: 'dashboard' },
    { path: '/todo', icon: '📝', label: t('nav.tasks'), viewId: 'todo' },
    { path: '/messages', icon: '💬', label: t('nav.messages'), viewId: 'im' },
  ],
  ops: [
    { path: '/servers', icon: '🖥️', label: t('nav.servers'), viewId: 'servers' },
    { path: '/cicd', icon: '🚀', label: t('nav.cicd'), viewId: 'cicd' },
    { path: '/logs', icon: '📋', label: t('nav.logs'), viewId: 'log-aggregator' },
    { path: '/nginx', icon: '🌐', label: t('nav.nginx'), viewId: 'nginx' },
  ],
  dev: [
    { path: '/database', icon: '🗄️', label: t('nav.database'), viewId: 'database' },
    { path: '/devtools', icon: '🛠️', label: t('nav.devTools'), viewId: 'devtools' },
    { path: '/notes', icon: '📓', label: t('nav.notes'), viewId: 'notes' },
    { path: '/git', icon: '🔀', label: t('nav.git'), viewId: 'git' },
  ],
  security: [
    { path: '/mfa', icon: '🔐', label: 'MFA', viewId: 'mfa' },
    { path: '/vpn', icon: '🌐', label: 'VPN', viewId: 'vpn' },
  ],
}))

function onNavClick(viewId: string, path: string) {
  appStore.recordNavClick(viewId)
  tabStore.openOrActivate(path)
}

// 监听路由变化 → 同步到 tabStore
watch(() => route.fullPath, (fullPath) => {
  const path = fullPath.split('?')[0].split('#')[0]
  tabStore.syncRoute(path)
}, { immediate: true })

// ── 功能新手引导：首次进入核心功能页弹窗，帮助按钮随时重看 ──
const { currentIntro: featureIntro, visible: introVisible, maybeShowForPath, showIntro } = useFeatureIntro()
const pageHasIntro = computed(() => !!getIntroForPath(route.path))
watch(() => route.path, (path) => {
  maybeShowForPath(path)
}, { immediate: true })

function reopenIntro() {
  const intro = getIntroForPath(route.path)
  if (intro) {showIntro(intro)}
}

async function toggleLan() {
  if (!showLan.value && !lanStarted.value) {
    try {
      const api = getTauriAPI()
      const userInfo = await api.lanGetUserInfo().catch(() => ({ id: '', name: '' }))
      const userId = userInfo.id || `user_${crypto.randomUUID().slice(0, 8)}`
      const userName = userInfo.name || 'User'
      await api.startLan(userId, userName)
      lanStarted.value = true
    } catch (e) {
      console.error('[Layout] Failed to start LAN:', e)
    }
  }
  showLan.value = !showLan.value
  if (!showLan.value) {chatPeer.value = null}
}

function onOpenChat(peer: { id: string; name: string; avatar?: string; version?: string }) {
  chatPeer.value = peer
}

async function toggleTheme() {
  await toggleThemeSetting()
}

function openGlobalSearch() {
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true }))
}

let unlistenFns: (() => void)[] = []

// 刷新 / 关闭标签页走的是 visibilitychange（onUnmounted 不会触发），
// 侧栏折叠这类状态若只在卸载时保存，用户"折叠后刷新"仍会丢失。
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState === 'hidden') {
    appStore.saveState().catch(() => {})
  }
})

onMounted(async () => {
  const api = getTauriAPI()
  // 恢复上次的应用状态（侧栏折叠 / 过滤 / 排序 等）——
  // `restoreState` 此前**从未被调用**，导致侧栏折叠刷新即丢失（实测）。
  appStore.restoreState().catch(() => {})
  // 启动时检测 CLI 版本差异（dmg 用户也能拿到新 CLI）
  checkCliVersion()
  // 统一主题初始化：从 settings.json 加载（cupcake/sunset），替代旧 getSetting('theme') dark/light
  try {
    await settingsStore.initializeSettings()
    applyTheme(settingsStore.theme)
  } catch {}

  // 全局键盘快捷键接线（Ctrl+1~8 导航 / Ctrl+N / Ctrl+F / Ctrl+B / Ctrl+D）
  useKeyboardShortcuts({
    focusNewTask: () => { router.push('/todo') },
    focusSearch: () => openGlobalSearch(),
    toggleSidebar: () => { sidebarCollapsed.value = !sidebarCollapsed.value },
    toggleTheme: () => { toggleThemeSetting() },
    setViewMode: (mode) => {
      const routeMap: Record<string, string> = {
        'todo': '/todo', 'weekly-report': '/weekly', 'projects': '/projects',
        'servers': '/servers', 'cicd': '/cicd', 'database': '/database',
        'notes': '/notes', 'devtools': '/devtools',
      }
      const target = routeMap[mode]
      if (target && route.path !== target) {router.push(target)}
    },
  })

  const unlistenNav = await api.onMenuNav((view: string) => {
    const routeMap: Record<string, string> = {
      'dashboard': '/', 'todo': '/todo', 'weekly-report': '/weekly', 'projects': '/projects',
      'accounting': '/accounting', 'servers': '/servers', 'cicd': '/cicd',
      'log-aggregator': '/logs', 'nginx': '/nginx', 'database': '/database', 'alert': '/alert', 'devtools': '/devtools',
      'notes': '/notes', 'git': '/git', 'mfa': '/mfa', 'vpn': '/vpn',
      'data-backup': '/settings?tab=data', 'disk-cleaner': '/settings?tab=data', 'report': '/report', 'settings': '/settings',
      'image-processor': '/image',
      'sessions': '/terminal',
    }
    const path = routeMap[view]
    if (path) {router.push(path)}
  }).catch(() => () => {})
  unlistenFns.push(unlistenNav as () => void)
})

onUnmounted(async () => {
  // 保存当前应用状态（此前 saveState 也从未被调用）——
  // 只在真正离开界面时写库，避免每次折叠都往返一次。
  appStore.saveState().catch(() => {})
  for (const unlisten of unlistenFns) {
    try { unlisten() } catch {}
  }
})
</script>

<style scoped>
.sidebar-scrollbar {
  scrollbar-width: thin;
  scrollbar-color: transparent transparent;
}

.sidebar-scrollbar:hover {
  scrollbar-color: oklch(0.75 0 0) oklch(0.97 0 0);
}

.sidebar-scrollbar::-webkit-scrollbar {
  width: 6px;
}

.sidebar-scrollbar::-webkit-scrollbar-track {
  background: transparent;
}

.sidebar-scrollbar::-webkit-scrollbar-thumb {
  background-color: transparent;
  border-radius: 3px;
  transition: background-color 0.2s;
}

.sidebar-scrollbar:hover::-webkit-scrollbar-thumb {
  background-color: oklch(0.75 0 0);
}

/* ===== 侧栏导航项（2026-11-12 重构：激活 pill + 左侧光线） ===== */
.nav-item {
  position: relative;
  display: flex;
  align-items: center;
  gap: 0.6rem;
  height: 2.25rem;
  padding: 0 0.55rem;
  border-radius: 0.6rem;
  color: var(--color-base-content);
  transition: background 0.15s ease, color 0.15s ease;
}
.nav-item:hover {
  background: color-mix(in oklab, var(--color-base-content) 6%, transparent);
}
.nav-item-active {
  background: color-mix(in oklab, var(--color-primary) 13%, transparent);
}
.nav-item-active::before {
  content: "";
  position: absolute;
  left: 0;
  top: 26%;
  bottom: 26%;
  width: 3px;
  border-radius: 999px;
  background: var(--color-primary);
}
</style>
