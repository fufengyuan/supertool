<template>
  <div class="flex h-full min-h-0 bg-base-200 overflow-hidden max-md:flex-col">
    <!-- 左侧会话列表：移动端选中会话后隐藏（只留聊天窗） -->
    <div
      class="w-64 md:w-72 shrink-0 max-md:w-full max-md:h-full"
      :class="activeConversation ? 'max-md:hidden' : ''"
    >
      <ConversationList
        :conversations="conversations"
        :active-id="activeConversation?.id ?? ''"
        :online-users="onlineUsers"
        @select="selectConversation"
        @open-users="showUsersModal = true"
      />
    </div>

    <!-- 右侧聊天窗：移动端未选会话时隐藏 -->
    <div class="flex-1 min-w-0" :class="activeConversation ? '' : 'max-md:hidden'">
      <ChatWindow
        :peer="activeConversation"
        :current-user-id="currentUserId"
        :online-users="onlineUsers"
        @refresh-conversations="loadConversations"
        @mark-read="markRead"
        @back="activeConversation = null"
      />
    </div>

    <!-- 全部用户弹窗 -->
    <Modal v-model="showUsersModal" title="全部用户" width="480px">
      <div class="flex items-center gap-2 mb-2">
        <div class="relative flex-1">
          <SvgIcon name="search" size="13" class="absolute left-2.5 top-1/2 -translate-y-1/2 text-base-content/40 pointer-events-none" />
          <input v-model="userSearch" class="input input-sm input-bordered w-full pl-8" placeholder="搜索用户…" />
        </div>
      </div>
      <div class="max-h-[50vh] overflow-y-auto flex flex-col gap-1">
        <button
          v-for="u in filteredUsers"
          :key="u.id"
          class="w-full flex items-center gap-2.5 px-3 py-2 rounded-xl text-left hover:bg-base-200/70 transition-colors cursor-pointer"
          :class="u.id === currentUserId ? 'opacity-50 pointer-events-none' : ''"
          @click="startConversation(u)"
        >
          <div class="w-9 h-9 rounded-full shrink-0 flex items-center justify-center text-xs font-semibold"
            :class="u.online ? 'bg-success/15 text-success' : 'bg-base-200 text-base-content/60'">
            {{ (u.username || '?')[0]?.toUpperCase() }}
          </div>
          <div class="flex-1 min-w-0">
            <div class="text-sm font-medium text-base-content truncate">{{ u.username }}</div>
            <div class="text-[10px]" :class="u.online ? 'text-success' : 'text-base-content/40'">
              {{ u.id === currentUserId ? '（我）' : (u.online ? '在线' : '离线') }}
            </div>
          </div>
          <SvgIcon v-if="u.id !== currentUserId" name="plus" size="14" class="text-base-content/30 shrink-0" />
        </button>
        <div v-if="filteredUsers.length === 0" class="text-center py-8 text-base-content/40 text-xs">没有匹配的用户</div>
      </div>
    </Modal>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, onMounted, onUnmounted } from 'vue'
import Modal from '@/components/ui/Modal.vue'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import ConversationList from './ConversationList.vue'
import ChatWindow from './ChatWindow.vue'
import { getTauriAPI, getToken, isTauri } from '../../utils/tauri-api'
import { useToast } from '../../composables/useToast'

defineOptions({ name: 'ImView' })

const toast = useToast()
const api = getTauriAPI()

const conversations = ref<any[]>([])
const activeConversation = ref<any | null>(null)
const onlineUsers = ref<string[]>([])
const currentUserId = ref('')
const showUsersModal = ref(false)
const userSearch = ref('')
const allUsers = ref<any[]>([])

// ===== 当前用户 id =====
function resolveCurrentUserId(): string {
  // Web 模式：从 JWT payload 的 sub 取
  if (!isTauri()) {
    const token = getToken()
    if (token) {
      try {
        const payload = JSON.parse(atob(token.split('.')[1]))
        if (payload.sub) return payload.sub
      } catch { /* ignore */ }
    }
  }
  return ''
}

// ===== 数据加载 =====
async function loadConversations() {
  try {
    const list = await api.imGetConversations()
    conversations.value = (list ?? []).map(c => enrichConversation(c))
    // 合并在线状态
    applyOnline()
    // 保持当前会话选中
    if (activeConversation.value) {
      const found = conversations.value.find(c => c.id === activeConversation.value.id)
      if (found) activeConversation.value = found
    }
  } catch (e: any) {
    console.error('[IM] loadConversations failed', e)
  }
}

async function loadOnlineUsers() {
  try {
    onlineUsers.value = await api.imGetOnlineUsers() ?? []
    applyOnline()
  } catch (e: any) {
    console.error('[IM] loadOnlineUsers failed', e)
  }
}

function applyOnline() {
  const online = new Set(onlineUsers.value)
  conversations.value = conversations.value.map(c => ({ ...c, otherOnline: online.has(c.otherUserId) }))
}

async function loadUsers() {
  try {
    allUsers.value = await api.imGetUsers() ?? []
    usernameMap = new Map()
    for (const u of allUsers.value) usernameMap.set(u.id, u.username || '')
  } catch (e: any) {
    console.error('[IM] loadUsers failed', e)
  }
}

/** 用户 id → 用户名 映射（后端会话存的名字可能为空，前端用它补全展示） */
let usernameMap = new Map<string, string>()

function enrichConversation(c: any): any {
  const otherName = c.otherUserName || usernameMap.get(c.otherUserId) || '未知用户'
  const lm = c.lastMessage
  if (lm && !lm.senderName) {
    lm.senderName = usernameMap.get(lm.senderId) || ''
  }
  return { ...c, otherUserName: otherName }
}

// ===== 会话操作 =====
function selectConversation(c: any) {
  activeConversation.value = { ...c, otherOnline: onlineUsers.value.includes(c.otherUserId) }
}

function startConversation(u: any) {
  // 已有会话则切换
  const existing = conversations.value.find(c => c.otherUserId === u.id)
  if (existing) {
    activeConversation.value = { ...existing, otherOnline: u.online }
  } else {
    // 构造一个临时会话对象（ChatWindow 发消息时会自动建会话）
    activeConversation.value = {
      id: `im_conv_${[currentUserId.value, u.id].sort().join('_')}`,
      otherUserId: u.id,
      otherUserName: u.username,
      otherOnline: u.online,
      lastMsgAt: null,
      lastMessage: null,
      unreadCount: 0,
    }
  }
  showUsersModal.value = false
  userSearch.value = ''
}

async function markRead(convId: string, upToMessageId: string) {
  try {
    await api.imMarkRead(convId, upToMessageId)
    const c = conversations.value.find(x => x.id === convId)
    if (c) { c.unreadCount = 0 }
  } catch { /* ignore */ }
}

const filteredUsers = computed(() => {
  const q = userSearch.value.trim().toLowerCase()
  let list = allUsers.value
  if (q) list = list.filter(u => (u.username || '').toLowerCase().includes(q))
  return [...list].sort((a, b) => (b.online ? 1 : 0) - (a.online ? 1 : 0))
})

// ===== 事件 =====
let unsubs: Array<() => void> = []
onMounted(async () => {
  currentUserId.value = resolveCurrentUserId()
  // 若 JWT 解析不出（Tauri 模式 IM 后端不可用），提示
  if (!currentUserId.value) {
    toast.info('IM 需 Web 登录后使用（桌面端暂未接入 IM 后端）')
  }
  await Promise.all([loadConversations(), loadOnlineUsers(), loadUsers()])

  const unsubMsg = await api.imOnMessage(() => { loadConversations() })
  const unsubFile = await api.imOnFile(() => { loadConversations() })
  const unsubRead = await api.imOnRead(() => { /* 已读态由 ChatWindow 局部更新 */ })
  unsubs = [unsubMsg, unsubFile, unsubRead]

  // 周期性刷新在线状态（30s）
  const timer = window.setInterval(loadOnlineUsers, 30000)
  ;(window as any).__imTimer = timer
})

onUnmounted(() => {
  unsubs.forEach(u => u())
  if ((window as any).__imTimer) { window.clearInterval((window as any).__imTimer); (window as any).__imTimer = null }
})
</script>