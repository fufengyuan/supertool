<template>
  <div class="flex h-full min-h-0 bg-base-200 overflow-hidden max-md:flex-col">
    <!-- ===== 桌面端身份初始化向导（首次用 IM 时设置身份）===== -->
    <div v-if="identitySetup" class="flex-1 flex items-center justify-center p-6 overflow-y-auto">
      <div class="w-full max-w-sm bg-base-100 rounded-2xl border border-base-content/10 shadow-lg p-7">
        <div class="flex items-center gap-3 mb-2">
          <div class="w-11 h-11 rounded-xl bg-primary/15 text-primary flex items-center justify-center shrink-0">
            <SvgIcon name="user" size="22" />
          </div>
          <div>
            <h2 class="text-lg font-bold m-0">设置你的身份</h2>
            <p class="text-xs text-base-content/55 m-0">用于消息与文件互通（手机/电脑/网页）</p>
          </div>
        </div>
        <p class="text-xs text-base-content/50 leading-relaxed mb-4">
          这台机器已内置消息服务。登录一个已有身份后，你就可以和其他登录了 SuperTool 的设备互发消息与文件。
          账号由管理员在「设置 → 账号管理」中创建。
        </p>

        <form class="flex flex-col gap-3" @submit.prevent="submitIdentity">
          <div>
            <label class="block text-[12px] font-medium opacity-70 mb-1">用户名</label>
            <input v-model="idForm.username" type="text" placeholder="例如：zhangsan"
              class="input input-bordered w-full h-10 text-[15px]" autocomplete="username" />
          </div>
          <div>
            <label class="block text-[12px] font-medium opacity-70 mb-1">密码</label>
            <input v-model="idForm.password" type="password" placeholder="至少 6 位"
              class="input input-bordered w-full h-10 text-[15px]" autocomplete="current-password" />
          </div>
          <div v-if="idError" class="alert alert-error text-[12.5px] py-2 rounded-lg">{{ idError }}</div>
          <button type="submit" class="btn btn-primary w-full h-11 font-semibold" :disabled="idLoading">
            <span v-if="idLoading" class="loading loading-spinner loading-sm"></span>
            {{ idLoading ? '请稍候…' : '登录并进入' }}
          </button>
        </form>
      </div>
    </div>

    <template v-else>
    <!-- 左侧会话列表：移动端选中会话后隐藏（只留聊天窗） -->
    <div
      class="w-64 md:w-72 shrink-0 max-md:w-full max-md:h-full"
      :class="activeConversation ? 'max-md:hidden' : ''"
    >
      <!-- 列表加载失败：显示原因 + 重试，不伪装成「没有会话」 -->
      <div v-if="listError" class="mx-2 mt-2 rounded-lg border border-warning/40 bg-warning/10 px-2.5 py-2">
        <p class="text-[11px] m-0 text-warning font-medium">会话列表加载失败</p>
        <p class="text-[10px] m-0 text-base-content/50 break-all mt-0.5">{{ listError }}</p>
        <button class="btn btn-xs btn-ghost mt-1" @click="loadConversations()">重试</button>
      </div>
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
    </template>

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
  // 统一从当前身份的 JWT sub 解析：Web=主 token，桌面=IM token（本机服务签发）
  const token = isTauri() ? localStorage.getItem('supertool_im_token') : getToken()
  if (token) {
    try {
      const payload = JSON.parse(atob(token.split('.')[1]))
      if (payload.sub) return payload.sub
    } catch { /* ignore */ }
  }
  return ''
}

// ===== 身份初始化（桌面端方案A：首次用 IM 时登录已有身份，本机功能不拦）=====
// 注意：没有"创建身份"——注册端点已删除，账号由管理员在设置页维护。
const identitySetup = ref(false)
const idLoading = ref(false)
const idError = ref('')
const idForm = ref({ username: '', password: '' })

async function submitIdentity() {
  idError.value = ''
  const { username, password } = idForm.value
  if (!username || !password) { idError.value = '请填写用户名和密码'; return }

  idLoading.value = true
  try {
    const r = await api.imLogin(username, password)
    if (!r.success) { idError.value = r.error || '操作失败'; return }
    // 成功：解析新身份并进入消息列表
    identitySetup.value = false
    currentUserId.value = await api.imCurrentUserId()
    await Promise.all([loadConversations(), loadOnlineUsers(), loadUsers()])
    toast.success(`身份已就绪：${username}`)
  } catch (e: any) {
    idError.value = e?.message || '操作失败'
  } finally {
    idLoading.value = false
  }
}

// ===== 数据加载 =====
/** 会话列表加载失败原因（非空时在列表顶部提示） */
const listError = ref('')
async function loadConversations() {
  listError.value = ''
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
    // 不能只 console.error：用户看到的是「空白会话列表」，无法区分
    // 「连接失败」和「确实没有会话」。用列表顶部的提示条显示原因。
    console.error('[IM] loadConversations failed', e)
    listError.value = e?.message || String(e)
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

  // 桌面端：先自动确保默认身份（开箱即用）；失败才落向导让用户手动登录
  if (isTauri()) {
    const ok = await api.imHasIdentity()
    if (!ok) {
      identitySetup.value = true
      return
    }
    currentUserId.value = resolveCurrentUserId()
  }

  await initImSession()
})

/** 身份就绪后的会话/事件初始化（onMounted 与向导提交共用） */
async function initImSession() {
  await Promise.all([loadConversations(), loadOnlineUsers(), loadUsers()])

  const unsubMsg = await api.imOnMessage(() => { loadConversations() })
  const unsubFile = await api.imOnFile(() => { loadConversations() })
  const unsubRead = await api.imOnRead(() => { /* 已读态由 ChatWindow 局部更新 */ })
  unsubs = [unsubMsg, unsubFile, unsubRead]

  // 周期性刷新在线状态（30s）
  const timer = window.setInterval(loadOnlineUsers, 30000)
  ;(window as any).__imTimer = timer
}

onUnmounted(() => {
  unsubs.forEach(u => u())
  if ((window as any).__imTimer) { window.clearInterval((window as any).__imTimer); (window as any).__imTimer = null }
})
</script>