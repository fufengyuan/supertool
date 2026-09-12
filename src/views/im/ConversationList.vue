<template>
  <div class="flex flex-col h-full bg-base-100 border-r border-base-200 min-w-0">
    <!-- 顶部：标题 + 全部用户按钮 -->
    <div class="flex items-center justify-between px-3 py-2.5 border-b border-base-200 shrink-0">
      <h3 class="text-sm font-semibold text-base-content m-0 flex items-center gap-1.5">
        <SvgIcon name="message" size="14" class="text-primary" />
        消息
      </h3>
      <button class="btn btn-ghost btn-xs gap-1" title="发起新会话" @click="$emit('open-users')">
        <SvgIcon name="plus" size="13" /> 全部用户
      </button>
    </div>

    <!-- 会话列表 -->
    <div class="flex-1 overflow-y-auto" v-if="conversations.length > 0">
      <button
        v-for="c in conversations"
        :key="c.id"
        class="w-full text-left px-3 py-2.5 flex items-center gap-2.5 transition-colors border-0 cursor-pointer hover:bg-base-200/70"
        :class="activeId === c.id ? 'bg-primary/10 border-l-[3px] border-l-primary' : 'border-l-[3px] border-l-transparent'"
        @click="$emit('select', c)"
      >
        <!-- 头像 -->
        <div class="w-10 h-10 rounded-full shrink-0 flex items-center justify-center text-sm font-semibold"
          :class="c.otherOnline ? 'bg-success/15 text-success' : 'bg-base-200 text-base-content/60'">
          {{ (c.otherUserName || '?')[0]?.toUpperCase() }}
        </div>
        <div class="flex-1 min-w-0">
          <div class="flex items-center justify-between gap-2">
            <span class="text-sm font-medium text-base-content truncate">{{ c.otherUserName || '未知用户' }}</span>
            <span class="text-[10px] text-base-content/40 shrink-0 whitespace-nowrap">{{ formatTime(c.lastMsgAt) }}</span>
          </div>
          <div class="flex items-center justify-between gap-2 mt-0.5">
            <span class="text-xs text-base-content/50 truncate">{{ lastSummary(c) }}</span>
            <span v-if="c.unreadCount > 0" class="badge badge-error badge-xs shrink-0 min-w-[18px] h-[18px] text-[10px]">
              {{ c.unreadCount > 99 ? '99+' : c.unreadCount }}
            </span>
          </div>
        </div>
        <!-- 在线绿点 -->
        <span v-if="c.otherOnline" class="w-2 h-2 rounded-full bg-success shrink-0" title="在线"></span>
      </button>
    </div>

    <div v-else class="flex-1 flex flex-col items-center justify-center text-base-content/40 gap-2 p-6 text-center">
      <SvgIcon name="message" size="30" class="opacity-40" />
      <p class="text-xs m-0">暂无会话</p>
      <p class="text-[11px] m-0 text-base-content/30">点击「全部用户」开始聊天</p>
    </div>
  </div>
</template>

<script setup lang="ts">
import SvgIcon from '@/components/ui/SvgIcon.vue'

defineProps<{
  conversations: any[]
  activeId: string
  onlineUsers: string[]
}>()
defineEmits<{ (e: 'select', c: any): void; (e: 'open-users'): void }>()

function formatTime(iso?: string): string {
  if (!iso) return ''
  const d = new Date(iso)
  if (isNaN(d.getTime())) return ''
  const now = new Date()
  const sameDay = d.toDateString() === now.toDateString()
  return sameDay
    ? d.toLocaleTimeString('zh-CN', { hour: '2-digit', minute: '2-digit' })
    : d.toLocaleDateString('zh-CN', { month: 'short', day: 'numeric' })
}

function lastSummary(c: any): string {
  const lm = c.lastMessage
  if (!lm) return '暂无消息'
  const prefix = lm.senderId !== undefined && c.otherUserId && lm.senderId === c.otherUserId ? '' : ''
  if (lm.type === 'file') {
    const m = lm.content?.match(/\[文件\]\s*([^\s(]+)/)
    return `[文件] ${m ? m[1] : lm.content || ''}`
  }
  return `${prefix}${lm.content || ''}`
}
</script>