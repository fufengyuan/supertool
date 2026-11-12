<template>
  <div class="tabbar flex items-center gap-1 px-2 h-10 bg-base-200/60 border-b border-base-300 overflow-x-auto tab-scrollbar select-none shrink-0">
    <div
      v-for="tab in tabStore.tabs"
      :key="tab.id"
      class="tab-pill group flex items-center gap-1.5 shrink-0 cursor-pointer"
      :class="tab.id === tabStore.activeTabId ? 'tab-pill-active' : ''"
      @click="onTabClick(tab)"
      @mousedown.middle.prevent="onCloseTab(tab.id)"
    >
      <component
        :is="iconMap[tab.viewId]"
        v-if="tab.viewId && iconMap[tab.viewId]"
        :size="14"
        class="shrink-0"
        :style="navIconStyle(tab.viewId)"
        stroke-width="2"
      />
      <span class="text-xs truncate max-w-[120px]">{{ tab.label }}</span>
      <button
        class="tab-close"
        @click.stop="onCloseTab(tab.id)"
        title="关闭"
      >
        <SvgIcon name="x" :size="10" />
      </button>
    </div>
  </div>
</template>

<script setup lang="ts">
import { useRouter, useRoute } from 'vue-router'
import { useTabStore, type Tab } from '@/stores/tabStore'
import { navIconStyle } from '@/features/navIconColors'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import {
  IconDashboard, IconList, IconCalendarWeek, IconFolders, IconCoin,
  IconServer, IconRocket, IconNotes, IconWorld, IconDatabase,
  IconMessage, IconTool, IconClock, IconUser, IconRobot,
  IconBrain, IconHistory, IconSettings, IconAlertTriangle,
  IconTerminal, IconNotebook, IconGitBranch, IconLock, IconPlug,
  IconCloud, IconTrash, IconChartBar, IconPhoto,
} from '@tabler/icons-vue'

const router = useRouter()
const route = useRoute()
const tabStore = useTabStore()

// viewId → icon component map
const iconMap: Record<string, any> = {
  'dashboard': IconDashboard, 'todo': IconList, 'weekly-report': IconCalendarWeek,
  'projects': IconFolders, 'accounting': IconCoin, 'servers': IconServer,
  'cicd': IconRocket, 'log-aggregator': IconNotes, nginx: IconWorld,
  'database': IconDatabase, alert: IconAlertTriangle,
  devtools: IconTerminal, notes: IconNotebook, git: IconGitBranch,
  mfa: IconLock, vpn: IconPlug, 'data-backup': IconCloud,
  'disk-cleaner': IconTrash, report: IconChartBar, settings: IconSettings,
  'image-processor': IconPhoto, tools: IconTool, cron: IconClock, providers: IconServer,
  models: IconRobot, skills: IconBrain, memory: IconBrain,

}

function onTabClick(tab: Tab) {
  if (tab.id === tabStore.activeTabId) {return}
  tabStore.activate(tab.id)
  if (route.fullPath !== tab.currentPath) {
    router.push(tab.currentPath)
  }
}

// 关闭标签页：closeTab 返回需跳转的新路径（关闭当前 tab 时），路由必须同步跳转，
// 否则 keep-alive 的 include 虽已移除组件名，但 router-view 仍在渲染旧组件 -> 页面"没关"
function onCloseTab(id: string) {
  const newPath = tabStore.closeTab(id)
  if (newPath && route.fullPath !== newPath) {
    router.push(newPath)
  }
}
</script>

<style scoped>
.tab-scrollbar::-webkit-scrollbar { height: 0; }

/* 激活标签底部高亮条：scaleX 展开动画（主题令牌派生，深浅色自适应） */
.tab-item {
  position: relative;
}
.tab-item::after {
  content: '';
  position: absolute;
  left: 0;
  right: 0;
  bottom: 0;
  height: 2px;
  background: var(--color-primary);
  border-radius: 2px 2px 0 0;
  transform: scaleX(0);
  transform-origin: center;
  transition: transform 0.22s cubic-bezier(0.32, 0.72, 0.35, 1);
}
.tab-item.tab-active::after {
  transform: scaleX(1);
}

@media (prefers-reduced-motion: reduce) {
  .tab-item::after { transition: none; }
}

/* ===== 标签页 pill（2026-11-12 重构） ===== */
.tab-pill {
  height: 30px;
  padding: 0 10px;
  border-radius: 8px;
  color: color-mix(in oklab, var(--color-base-content) 58%, transparent);
  transition: background 0.15s ease, color 0.15s ease, box-shadow 0.15s ease;
}
.tab-pill:hover {
  background: color-mix(in oklab, var(--color-base-content) 6%, transparent);
  color: var(--color-base-content);
}
.tab-pill-active {
  background: var(--color-base-100);
  color: var(--color-base-content);
  box-shadow:
    0 1px 2px color-mix(in oklab, #000 6%, transparent),
    inset 0 0 0 1px color-mix(in oklab, var(--color-base-content) 10%, transparent);
}
.tab-close {
  margin-left: 2px;
  width: 16px;
  height: 16px;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 5px;
  opacity: 0;
  transition: opacity 0.12s ease, background 0.12s ease;
}
.tab-pill:hover .tab-close,
.tab-pill-active .tab-close {
  opacity: 1;
}
.tab-close:hover {
  background: color-mix(in oklab, var(--color-base-content) 12%, transparent);
}
</style>
