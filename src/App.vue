<template>
  <div class="app-root">
    <FloatingTodoPanel v-if="isFloatingTodo" />
    <FloatingAssistantPanel v-else-if="isFloatingAssistant" />
    <template v-else>
      <router-view />
      <!-- 全局组件 -->
      <ToastContainer />
      <GlobalSearch ref="globalSearchRef" />
      <AboutDialog v-model="showAboutDialog" />
      <QuickSwitch ref="quickSwitchRef" @select="onQuickSwitchSelect" />
      <ToolCommandPalette ref="toolPaletteRef" />
      <!-- 首次启动：未配置 AI 模型时全屏引导 -->
      <FirstRunWizard v-if="showFirstRun" @done="onFirstRunDone" />
      <!-- 远控会话：必须渲染在 router-view 之外。
           会话原先挂在 /messages 页面里，而那个页面没有 keep-alive，切到其他功能
           就被卸载 → onBeforeUnmount 里 disconnect() → 小窗消失、连接断开，回到
           消息页也找不回来。放在这里，路由怎么切都不影响正在进行的远控。 -->
      <RemoteDesktopSession
        v-if="remoteDesktopPeer"
        :peer="remoteDesktopPeer"
        @close="remoteDesktopStore.close()"
      />
    </template>
    <!-- 启动过渡页：等 webview 初始化（菜单监听器注册等）完成后淡出 -->
    <Transition name="splash-fade">
      <div v-if="showSplash" class="app-splash">
        <div class="app-splash__icon"><SvgIcon name="zap" :size="56" /></div>
        <div class="app-splash__title">SuperTool</div>
        <div class="app-splash__loader">
          <span></span><span></span><span></span>
        </div>
      </div>
    </Transition>
  </div>
</template>

<script setup lang="ts">
import { computed, ref, onMounted, onUnmounted } from 'vue'
import { useRouter } from 'vue-router'
import { getTauriAPI } from '@/utils/tauri-api'
import ToastContainer from '@/components/ui/ToastContainer.vue'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import GlobalSearch from '@/components/GlobalSearch.vue'
import AboutDialog from '@/components/AboutDialog.vue'
import QuickSwitch from '@/components/QuickSwitch.vue'
import ToolCommandPalette from '@/components/ToolCommandPalette.vue'
import FloatingTodoPanel from '@/components/FloatingTodoPanel.vue'
import FloatingAssistantPanel from '@/components/FloatingAssistantPanel.vue'
import FirstRunWizard from '@/components/FirstRunWizard.vue'
import RemoteDesktopSession from '@/lanchat/components/RemoteDesktopSession.vue'
import { useRemoteDesktopStore } from '@/lanchat/stores/remoteDesktop'
import { useAppStore } from '@/stores/appStore'
import { useTheme } from '@/utils/theme'

const isFloatingTodo = ref(false)
const isFloatingAssistant = ref(false)
// 远控会话：窗口渲染在 router-view 之外，路由切换不会拆掉正在进行的会话。
const remoteDesktopStore = useRemoteDesktopStore()
const remoteDesktopPeer = computed(() => remoteDesktopStore.peer)
const { toggleTheme: toggleThemeSetting } = useTheme()
const showAboutDialog = ref(false)
// 启动引导：未配置 AI 模型时全屏弹出，帮助用户快速接入助手。
// 注意：只要模型未配置就**每次启动都弹**，不写 localStorage「已看过」标记 ——
// 避免用户跳过后再也找不到配置入口（模型配置是助手可用性的前提）。
const showFirstRun = ref(false)
// 启动过渡页：floating-todo 窗口不显示
const showSplash = ref(true)
const quickSwitchRef = ref<InstanceType<typeof QuickSwitch> | null>(null)
const globalSearchRef = ref<InstanceType<typeof GlobalSearch> | null>(null)
const toolPaletteRef = ref<InstanceType<typeof ToolCommandPalette> | null>(null)
const router = useRouter()
const appStore = useAppStore()

async function onQuickSwitchSelect(viewId: string) {
  // Navigate via router
  const routeMap: Record<string, string> = {
    'todo': '/',
    'weekly-report': '/weekly',
    'projects': '/projects',
    'accounting': '/accounting',
    'servers': '/servers',
    'cicd': '/cicd',
    'log-aggregator': '/logs',
    'nginx': '/nginx',
    'database': '/database',
    'devtools': '/devtools',
    'notes': '/notes',
    'git': '/git',
    'mfa': '/mfa',
    'vpn': '/vpn',
    'data-backup': '/backup',
    'report': '/report',
    'settings': '/settings',
    'assistant': '/assistant',
  }
  const path = routeMap[viewId]
  if (path) {
    router.push(path)
  }
}

let unlistenFns: (() => void)[] = []

// 阻止双击选中文本（桌面应用风格），但保留滑动选中功能
function onDoubleClick(e: MouseEvent) {
  // 排除输入框、编辑器、代码块等需要双击选中的元素
  const target = e.target as HTMLElement
  const isEditable = target.tagName === 'INPUT' || 
                     target.tagName === 'TEXTAREA' || 
                     target.isContentEditable ||
                     target.closest('[contenteditable]') ||
                     target.closest('.allow-select') ||
                     target.closest('code') ||
                     target.closest('pre') ||
                     target.closest('.monaco-editor')
  if (!isEditable) {
    // 清除双击产生的选中
    const sel = window.getSelection()
    if (sel) {sel.removeAllRanges()}
  }
}

onMounted(async () => {
  // Detect if this is the floating-todo window
  try {
    const { getCurrentWebviewWindow } = await import('@tauri-apps/api/webviewWindow')
    const label = getCurrentWebviewWindow().label
    isFloatingTodo.value = label === 'floating-todo'
    isFloatingAssistant.value = label === 'floating-assistant'
    if (isFloatingTodo.value || isFloatingAssistant.value) {
      // 悬浮窗是透明无边框窗口：daisyUI 会把主题 base-100（浅色主题≈白）应用到 :root，
      // 必须在 JS 层再压一遍（URL query 在 dev 模式下不可靠），否则圆球外露出白色方块。
      document.documentElement.setAttribute('data-transparent', '')
      document.documentElement.style.background = 'transparent'
      document.documentElement.style.backgroundColor = 'transparent'
      document.body.style.background = 'transparent'
      document.body.style.backgroundColor = 'transparent'
      showSplash.value = false // 悬浮窗不需要启动过渡页与全局监听
      return
    }
  } catch {} // not in Tauri, or webview not available

  // 添加全局双击事件监听
  document.addEventListener('dblclick', onDoubleClick)

  // Cmd+K / Ctrl+K 唤起开发工具搜索弹窗
  function onCmdK(e: KeyboardEvent) {
    const isMac = navigator.platform.toUpperCase().indexOf('MAC') >= 0
    const mod = isMac ? e.metaKey : e.ctrlKey
    if (mod && e.key === 'k') {
      e.preventDefault()
      toolPaletteRef.value?.open()
    }
  }
  document.addEventListener('keydown', onCmdK)
  unlistenFns.push(() => document.removeEventListener('keydown', onCmdK))

  const api = getTauriAPI()

  // Check theme — 统一主题由 MainLayout 初始化（settingsStore → 多套主题，默认科技风）

  // Menu shortcuts — 等这些监听器注册完成，菜单点击才会响应
  const unlistenAbout = await api.onMenuAbout(() => {
    showAboutDialog.value = true
  }).catch(() => () => {})
  unlistenFns.push(unlistenAbout as () => void)

  const unlistenToggleTheme = await api.onMenuToggleTheme(async () => {
    await toggleThemeSetting()
  }).catch(() => () => {})
  unlistenFns.push(unlistenToggleTheme as () => void)

  const unlistenSearch = await api.onMenuSearch(() => {
    (globalSearchRef.value as any)?.open()
  }).catch(() => () => {})
  unlistenFns.push(unlistenSearch as () => void)

  // 监听器已注册完成，淡出 splash
  // 保留最小显示时间避免闪烁
  setTimeout(() => { showSplash.value = false }, 300)

  // 启动引导：只要未配置 AI 模型（configured=false）就全屏弹向导。
  // 每次启动都检查当前配置状态，配好模型后自然不再弹出。
  try {
    const state = await api.assistantGetState()
    if (state?.configured === false) {
      showFirstRun.value = true
    }
  } catch { /* 非 Tauri 或读取失败时静默，不阻塞启动 */ }

  // Initialize frequent menu with stored click data
  setTimeout(() => appStore.updateNativeFrequentMenu(), 500)
})

function onFirstRunDone() {
  showFirstRun.value = false
}

onUnmounted(async () => {
  document.removeEventListener('dblclick', onDoubleClick)
  for (const unlisten of unlistenFns) {
    try { unlisten() } catch {}
  }
})
</script>

<style scoped>
.app-splash {
  position: fixed;
  inset: 0;
  z-index: 9999;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  /* 跟随当前主题：7 套风格切换时启动页不再固定深色 */
  background: var(--color-base-100);
  color: var(--color-base-content);
  user-select: none;
  pointer-events: all;
}
.app-splash__icon {
  font-size: 64px;
  line-height: 1;
  margin-bottom: 16px;
  animation: app-splash-pulse 1.4s ease-in-out infinite;
}
.app-splash__title {
  font-size: 22px;
  font-weight: 700;
  letter-spacing: 1px;
  margin-bottom: 18px;
}
.app-splash__loader {
  display: flex;
  gap: 6px;
}
.app-splash__loader span {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: currentColor;
  opacity: 0.4;
  animation: app-splash-bounce 1.2s ease-in-out infinite;
}
.app-splash__loader span:nth-child(2) { animation-delay: 0.15s; }
.app-splash__loader span:nth-child(3) { animation-delay: 0.3s; }

@keyframes app-splash-pulse {
  0%, 100% { transform: scale(1); opacity: 0.85; }
  50% { transform: scale(1.12); opacity: 1; }
}
@keyframes app-splash-bounce {
  0%, 100% { transform: translateY(0); opacity: 0.4; }
  50% { transform: translateY(-6px); opacity: 1; }
}

.splash-fade-leave-active {
  transition: opacity 0.4s ease, visibility 0.4s ease;
}
.splash-fade-leave-to {
  opacity: 0;
  visibility: hidden;
}
</style>
