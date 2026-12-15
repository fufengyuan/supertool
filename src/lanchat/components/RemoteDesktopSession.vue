<script setup lang="ts">
/**
 * 远程控制会话窗口。
 *
 * 一个全屏遮罩 + 顶部工具条 + 画面区 + 状态提示层。
 * 负责把浏览器输入事件翻译成引擎调用，画面渲染交给 `RemoteDesktopCanvas`。
 *
 * # 坐标
 * 鼠标事件的 `clientX/clientY` 交给画布组件换算成对端坐标（它知道缩放比与留白）。
 *
 * # 键盘
 * 可打印字符走 `rd_send_text`（一次调用，快且不会丢字符），控制键走 `rd_send_key`。
 * 这是有意的取舍：逐键模拟中文输入法会出错，而引擎的输入框语义走 text 通道。
 */

import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue'
import { NButton, NSpin, NTag, NText } from 'naive-ui'
import RemoteDesktopCanvas from './RemoteDesktopCanvas.vue'
import SvgIcon from '../../components/ui/SvgIcon.vue'
import { isTauri } from '../../utils/tauri-api'
import {
  RdSession,
  mapKeyboardEvent,
  setImageQuality,
  wheelSteps,
  type RdDisplay,
  type RdImageQualityTier,
  type RdPrivacyModeStatus,
  type RdSessionState,
} from '../services/remoteDesktop'
import { peerDisplayName } from '../utils/peerPresentation'
import type { Peer } from '../types/lanchat'

const props = defineProps<{
  peer: Peer
}>()

const emit = defineEmits<{
  (e: 'close'): void
}>()

const canvas = ref<InstanceType<typeof RemoteDesktopCanvas> | null>(null)
/** 会话窗口根节点：判断键盘焦点是否落在会话内（见 keyDownHandler）。 */
const overlayRef = ref<HTMLElement | null>(null)
/** 键盘中转框：真正接收 beforeinput / 输入法 / 粘贴的可编辑元素。 */
const sinkRef = ref<HTMLTextAreaElement | null>(null)

/**
 * 输入法组合状态机（最小修复，2026-12-14）。
 *
 * 根因：有的输入法在拼音组合的 keydown 上既不设 isComposing 也不是 keyCode 229，
 * 老代码只靠这两个标志判断组合期，于是 n/i/h/a/o 被当英文 keydown 发走，
 * 输入法组合串被破坏，中文永远上不了屏。
 * 修法：监听 compositionstart/end 自维护 composing，keydown/keyup 组合期直接拦截。
 * 英文 keydown 发送路径保持不变（否则又退回「字母打不出来」）。
 */
let composing = false
function onCompositionStart() {
  composing = true
}
/** 画面缩放比，由画布组件算出（对端分辨率先进容器）。 */
const canvasScale = ref(0)
/** 对端分辨率，用于底栏角标。 */
const peerResolution = ref<{ width: number; height: number } | null>(null)

const state = ref<RdSessionState>({ kind: 'idle' })
const displays = ref<RdDisplay[]>([])
const activeDisplay = ref(0)
const lastMessage = ref<string>('')

/**
 * 画质档位。
 *
 * 默认 `best` 而不是引擎的 `balanced`：`balanced` 的码率系数只有 0.67，1920×1080 下喂不满
 * 编码器，画面是块的（用户报的「糊」）。切档立即生效，不需要重连。
 */
const quality = ref<RdImageQualityTier>('best')
const qualityOptions: { label: string; value: RdImageQualityTier; hint: string }[] = [
  { label: '高清', value: 'best', hint: '码率 1.5 倍，画面最清楚，占用带宽最高' },
  { label: '标准', value: 'balanced', hint: '码率 0.67 倍，画质与带宽折中' },
  { label: '流畅', value: 'low', hint: '码率 0.5 倍，弱网优先保证不卡' },
]
const qualityBusy = ref(false)
const privacyStatus = ref<RdPrivacyModeStatus | null>(null)
const privacyBusy = ref(false)
const privacyError = ref('')

/**
 * 1:1 原始像素显示。
 *
 * 缩放显示无论采样多好都是有损的，小字一定变软。这个开关让画面按对端真实像素显示，
 * 容器出现滚动条——「想看清细节」时用，日常浏览用缩放视图更省眼。
 */
const oneToOne = ref(false)

/**
 * 缩成悬浮小窗。
 *
 * 为什么要这个：远控是 `position: fixed; inset: 0` 的全屏遮罩，用户在远控期间没法去用
 * SuperTool 其它功能。但不能真的卸载这个组件（会话跟着死），所以只是把遮罩缩小并保留渲染。
 */
const minimized = ref(false)
/** 小窗位置。用 inline style 控制，因为 CSS 的 `inset` 和 left/bottom 混用会互相打架。 */
const minimizedPos = ref({ left: 20, bottom: 20 })
let dragging = false
let dragStart = { x: 0, y: 0, left: 0, bottom: 0 }

const toolbarVisible = ref(false)
const toolbarRef = ref<HTMLElement | null>(null)
let toolbarHovered = false
let toolbarHideTimer: ReturnType<typeof setTimeout> | null = null
const TOOLBAR_AUTO_HIDE_MS = 3000

function clearToolbarHideTimer() {
  if (toolbarHideTimer) {
    clearTimeout(toolbarHideTimer)
    toolbarHideTimer = null
  }
}

function scheduleToolbarHide() {
  clearToolbarHideTimer()
  if (minimized.value || !toolbarVisible.value || toolbarHovered) return
  toolbarHideTimer = setTimeout(() => {
    toolbarHideTimer = null
    if (minimized.value || toolbarHovered) return
    if (toolbarRef.value?.contains(document.activeElement)) {
      scheduleToolbarHide()
      return
    }
    toolbarVisible.value = false
  }, TOOLBAR_AUTO_HIDE_MS)
}

function showToolbar() {
  toolbarVisible.value = true
  scheduleToolbarHide()
}

function toggleToolbar() {
  if (toolbarVisible.value) {
    clearToolbarHideTimer()
    toolbarVisible.value = false
    return
  }
  showToolbar()
}

function onToolbarEnter() {
  toolbarHovered = true
  clearToolbarHideTimer()
}

function onToolbarLeave() {
  toolbarHovered = false
  scheduleToolbarHide()
}

let maximizedBeforeSession: boolean | null = null

async function maximizeForSession() {
  if (!isTauri()) return
  try {
    const { getCurrentWindow } = await import('@tauri-apps/api/window')
    const win = getCurrentWindow()
    if (maximizedBeforeSession === null) {
      maximizedBeforeSession = await win.isMaximized()
    }
    if (!(await win.isMaximized())) {
      await win.maximize()
    }
  } catch {
    // 最大化失败不影响远控会话本身。
  }
}

async function restoreWindowMaximizedState() {
  if (!isTauri() || maximizedBeforeSession === null) return
  const target = maximizedBeforeSession
  maximizedBeforeSession = null
  try {
    const { getCurrentWindow } = await import('@tauri-apps/api/window')
    const win = getCurrentWindow()
    if ((await win.isMaximized()) !== target) {
      if (target) {
        await win.maximize()
      } else {
        await win.unmaximize()
      }
    }
  } catch {
    // 恢复失败不阻断会话清理。
  }
}

watch(minimized, (isMinimized) => {
  if (isMinimized) {
    clearToolbarHideTimer()
    toolbarHovered = false
    return
  }
  showToolbar()
})
const passwordDraft = ref('')
const showPasswordPrompt = ref(false)
const twoFactorDraft = ref('')
/** 已连上但对方还没点「接受」（点击确认模式）。 */
const waitingAccept = ref(false)
const show2faPrompt = ref(false)
const errorText = ref('')
/** 本次会话是否已经收到过至少一帧画面。 */
const hasReceivedFrame = ref(false)
/**
 * 连上之后等首帧的秒数。
 *
 * 这个计数的存在理由：**「连上了但没画面」是一条完全静默的失败路径**。
 * 对端没有屏幕录制授权时，引擎那边 `Capturer::new` 直接失败、不会有错误传到主控端，
 * 状态一直是 `connected`，于是用户对着黑屏干等，没有任何线索。
 * 超过这个时间还没帧，就按「对方权限问题」指路——这是 macOS 上最常见的原因。
 */
const FIRST_FRAME_TIMEOUT_SEC = 8
const firstFrameWaited = ref(0)
/** 等首帧超时后的提示（null 表示还没超时或已有画面）。 */
const firstFrameStalled = ref(false)
let firstFrameTimer: ReturnType<typeof setInterval> | null = null

function startFirstFrameWatch() {
  stopFirstFrameWatch()
  if (hasReceivedFrame.value) return
  firstFrameWaited.value = 0
  firstFrameStalled.value = false
  firstFrameTimer = setInterval(() => {
    if (hasReceivedFrame.value) {
      stopFirstFrameWatch()
      return
    }
    // 等对方点「接受」的这段时间不算超时：不是链路坏了，是人在那边还没点。
    if (waitingAccept.value) {
      firstFrameWaited.value = 0
      return
    }
    firstFrameWaited.value += 1
    if (firstFrameWaited.value >= FIRST_FRAME_TIMEOUT_SEC) {
      firstFrameStalled.value = true
      stopFirstFrameWatch()
    }
  }, 1000)
}

function stopFirstFrameWatch() {
  if (firstFrameTimer) {
    clearInterval(firstFrameTimer)
    firstFrameTimer = null
  }
}

let session: RdSession | null = null
let keyDownHandler: ((e: KeyboardEvent) => void) | null = null
/**
 * 挂到 window 上的输入转发监听。
 *
 * 必须有：按键事件只沿有焦点的那条链冒泡，焦点一旦离开会话窗口（双击选词、
 * 右键系统菜单、弹窗关闭），绑在会话内部的监听就收不到任何键。
 * 这两个是「焦点丢了也还能打字」的兜底。
 */
let winKeyDownHandler: ((e: KeyboardEvent) => void) | null = null
let winKeyUpHandler: ((e: KeyboardEvent) => void) | null = null
/** 焦点自愈：焦点掉到 body 时把中转框抢回来。 */
let focusGuard: ((ev: Event) => void) | null = null
/**
 * 指针最后一次是否落在会话窗口内。
 *
 * 会话常驻（挂在 App.vue，路由切换不卸载），所以「焦点在 body」不能单独作为
 * 「用户正在操作远控」的证据：用户在消息页点空白、焦点也会落到 body。
 * 用指针位置区分两种情况——刚在远控画面上点过，才是真的要操作远端。
 */
let pointerInSession = false
/** 用于把 pointerdown 记进 pointerInSession，卸载时摘掉。 */
let pointerTracker: ((ev: PointerEvent) => void) | null = null

/** 意外断开后自动重连的尝试次数。设计稿建议 5 次，间隔递增。 */
const RECONNECT_LIMIT = 5
const reconnectAttempt = ref(0)
let reconnectTimer: ReturnType<typeof setTimeout> | null = null
const reconnecting = ref(false)

function scheduleReconnect() {
  if (reconnectAttempt.value >= RECONNECT_LIMIT) {
    reconnecting.value = false
    return
  }
  reconnectAttempt.value += 1
  reconnecting.value = true
  // 1s, 2s, 4s, 8s, 16s —— 抖动通常是瞬时的，指数退避比固定间隔更容易命中。
  const delay = Math.min(1000 * 2 ** (reconnectAttempt.value - 1), 16000)
  reconnectTimer = setTimeout(async () => {
    reconnectTimer = null
    await connect()
  }, delay)
}

function cancelReconnect() {
  if (reconnectTimer) {
    clearTimeout(reconnectTimer)
    reconnectTimer = null
  }
  reconnectAttempt.value = 0
  reconnecting.value = false
}

const isConnected = computed(() => state.value.kind === 'connected')
/**
 * 「正在连接…」遮罩。
 *
 * 弹出密码/验证码框时不再显示：那一刻连接已经通了，只是等用户输入。
 * 继续盖着遮罩会让用户以为「还在转圈」，而他其实该去填密码。
 */
const busy = computed(() =>
  state.value.kind === 'connecting' && !showPasswordPrompt.value && !show2faPrompt.value,
)

/** 状态栏文字。用大白话，不要出现内部术语。 */
const statusText = computed(() => {
  switch (state.value.kind) {
    case 'idle': return '准备连接'
    case 'connecting': return `正在连接 ${props.peer.nickname || state.value.peerId}…`
    case 'awaiting-credential': return '对方需要密码'
    case 'connected': return '已连接'
    case 'closed': return '对方结束了这次远程控制'
    case 'failed': return state.value.error
  }
})

const statusType = computed<'default' | 'info' | 'success' | 'error' | 'warning'>(() => {
  switch (state.value.kind) {
    case 'connected': return 'success'
    case 'connecting': return 'info'
    case 'awaiting-credential': return 'warning'
    case 'closed': return 'default'
    case 'failed': return 'error'
    default: return 'default'
  }
})

/**
 * 失败时的标题。
 *
 * 设计稿点出的关键：最常见的真实故障不是「网络问题」，而是对方没给 macOS 的
 * 屏幕录制权限。那种情况下引擎收不到帧，错误信息里通常带 capture / permission
 * 字样。要单独识别出来，因为解法完全不同（去对方电脑授权，不是重试）。
 */
const needsScreenPermission = computed(() =>
  /screen.?record|capture|permission|denied|辅助|录制/i.test(errorText.value),
)

const failureTitle = computed(() =>
  needsScreenPermission.value ? '对方需要开启「屏幕录制」权限' : '没能连上这台设备',
)

/**
 * 画面缩放比。
 *
 * 设计稿强调这必须常驻显示：1080p 的对端屏幕在 1440px 窗口里必然是缩放的，
 * 用户看到鼠标位置和视觉位置有偏差时，会以为是 bug。明确告知「不是 1:1」
 * 比事后解释便宜得多。
 */
const zoomPercent = computed(() => {
  const s = canvasScale.value
  if (!s || s <= 0) return null
  // 必须是**真实**缩放比。2026-12-15 这里一度被写死成 100，
  // 而画面当时正好被拉伸铺满窗口——角标、提示文案和实际渲染三者互相印证，
  // 用户因此以为「100% 就是真实比例」，看不出来画面其实变形了。
  // 现在画面等比缩放（可能是 63%），角标必须如实反映。
  return Math.round(s * 100)
})

/**
 * 画面显示方式的一句话说明（左下角角标用）。
 *
 * 必须区分这两种情况，因为它们的视觉后果完全不同：
 * - 等比缩放：宽高比正确，但四周可能有黑边，100% 之外的百分比都**不是**原始像素；
 * - 1:1：一个对端像素对应一个屏幕像素，画面可能超出窗口需要滚动。
 *
 * 原来的文案写死成「100% 铺满窗口」，在画面被拉伸时也是这句话，
 * 等于用角标替错误的渲染背书——所以这里按真实状态生成。
 */
const displayModeLabel = computed(() => {
  if (oneToOne.value) return '1:1 原始像素 · 可滚动'
  const percent = zoomPercent.value
  if (!percent) return '等比缩放 · 保持宽高比'
  return `等比缩放 ${percent}% · 保持宽高比`
})

const privacyButtonTitle = computed(() => {
  if (privacyError.value) return privacyError.value
  const st = privacyStatus.value
  if (!st) return '查询被控端隐私模式'
  if (!st.allowed) return '对方未允许开启隐私模式'
  return st.enabled
    ? '被控端屏幕已隐藏，点此恢复显示（断开后也会自动恢复）'
    : '隐藏被控端本地屏幕，远控仍在继续（断开后自动恢复显示）'
})

function onState(next: RdSessionState) {
  state.value = next
  if (next.kind !== 'connected') stopFirstFrameWatch()
  if (next.kind === 'failed') {
    errorText.value = next.error
    // 权限问题重连也没用——要人去对方电脑点授权，别做无意义的指数退避。
    if (!/screen.?record|capture|permission|denied|辅助|录制/i.test(next.error) && reconnectAttempt.value < RECONNECT_LIMIT) {
      scheduleReconnect()
    }
  }
  if (next.kind === 'connected') {
    // 连上了就重置计数，下次断了重新从第 1 次算。
    cancelReconnect()
    // 连上不等于有画面：开始等首帧，超时就明确指路而不是让用户对着黑屏干等。
    startFirstFrameWatch()
    // 画质选项只能在会话建立后下发（`save_image_quality` 走会话消息）。
    void syncQualityOnConnect()
    void syncPrivacyModeOnConnect()
  }  // 有些引擎版本只发 "Password Required" 消息、不切状态；反过来也有。
  // 两个入口都收口到同一个弹框，避免漏掉其中一条路径。
  if (next.kind === 'awaiting-credential') {
    openPasswordPrompt()
  }
}

function onFrame(frame: Parameters<NonNullable<InstanceType<typeof RemoteDesktopCanvas>['pushFrame']>>[0]) {
  // 首帧到达即视为这条链路真的通了；等帧计时可以收工。
  if (!hasReceivedFrame.value) {
    hasReceivedFrame.value = true
    firstFrameStalled.value = false
    waitingAccept.value = false
    stopFirstFrameWatch()
  }
  if (frame.display !== activeDisplay.value && displays.value.length > 1) return
  canvas.value?.pushFrame(frame)
  // 画布内部会在首帧时确定尺寸并算出缩放比，这里同步过来给底栏角标用。
  const f = canvas.value?.frameSize
  if (f && (f.width !== peerResolution.value?.width || f.height !== peerResolution.value?.height)) {
    peerResolution.value = { width: f.width, height: f.height }
  }
  canvasScale.value = canvas.value?.scale ?? 0
}

function onMessage(level: string, text: string) {
  lastMessage.value = text
  // 引擎用 level='event' 传内部事件 JSON，界面上不展示原始 JSON。
  if (level === 'event') return
  // 点击确认模式：对方要先点「接受」，这期间主控端收到的是一条普通消息
  // （LOGIN_MSG_NO_PASSWORD_ACCESS → "Prompt: Please wait for the remote side to accept..."）。
  // 不单独识别的话，界面会一直停在「正在连接」，用户以为卡死了。
  if (/wait.*accept|等待.*接受|accept your session/i.test(text)) {
    waitingAccept.value = true
    return
  }
  if (/password/i.test(text)) {
    openPasswordPrompt()
  }
  if (/2fa|two.?factor|verification code/i.test(text)) {
    show2faPrompt.value = true
  }
}

/**
 * 显示密码框并聚焦输入。
 *
 * 引擎的提示文案是英文的 "Password Required"，顶栏用户未必读到；
 * 弹出来就自动聚焦，用户能直接开始输入，省一次点击。
 */
function openPasswordPrompt() {
  showPasswordPrompt.value = true
  // 等一帧让 v-if 渲染出 input 再聚焦。
  void nextTick(() => {
    const el = document.querySelector<HTMLInputElement>('.rd-prompt .rd-input')
    el?.focus()
    el?.select()
  })
}

function onDisplays(list: RdDisplay[]) {
  displays.value = list
  if (list.length > 0 && !list.some((d) => d.id === activeDisplay.value)) {
    activeDisplay.value = list[0].id
  }
  syncDisplayOrigin()
}

/**
 * 把当前显示器的原点告诉画布。
 *
 * 引擎的鼠标坐标是全局桌面坐标（见画布组件里 toPeerCoords 的说明），
 * 不加上这块屏的原点，连副屏时鼠标会落到主屏。
 */
function syncDisplayOrigin() {
  const d = displays.value.find((x) => x.id === activeDisplay.value)
  canvas.value?.setDisplayOrigin(d?.x ?? 0, d?.y ?? 0)
}

async function connect() {
  errorText.value = ''
  privacyStatus.value = null
  privacyBusy.value = false
  privacyError.value = ''
  // 重连时上一个会话可能还挂着；先清干净再建新的，否则会同时收两路帧。
  if (session) {
    await session.close().catch(() => {})
    session = null
  }
  canvas.value?.clear()
  hasReceivedFrame.value = false
  waitingAccept.value = false
  stopFirstFrameWatch()
  session = new RdSession({
    onFrame,
    onState,
    onMessage,
    onDisplays,
    onPrivacyMode: applyPrivacyStatus,
  })
  try {
    await session.start(props.peer.address)
  } catch (e) {
    const msg = String(e)
    state.value = { kind: 'failed', peerId: props.peer.address, error: msg }
    errorText.value = msg
    if (!/screen.?record|capture|permission|denied|辅助|录制/i.test(msg)) {
      scheduleReconnect()
    }
  }
}

async function disconnect() {
  cancelReconnect()
  stopFirstFrameWatch()
  await session?.close()
  session = null
  canvas.value?.clear()
}

function close() {
  void disconnect()
  emit('close')
}

async function submitPassword() {
  if (!session) return
  await session.login(passwordDraft.value)
  passwordDraft.value = ''
  showPasswordPrompt.value = false
  restoreInputFocus()
}

async function submit2fa() {
  if (!session) return
  await session.send2fa(twoFactorDraft.value)
  twoFactorDraft.value = ''
  show2faPrompt.value = false
  restoreInputFocus()
}

/**
 * 弹窗关掉后把焦点还给键盘中转框。
 *
 * 不还的话焦点落在被移除的元素上，浏览器会把它交给 body——键盘从此又静默失效，
 * 用户会以为「刚才还能打字，怎么突然不行了」。
 */
function restoreInputFocus() {
  void nextTick(() => sinkRef.value?.focus())
}

/** 用户在密码框点「取消」：关掉弹窗并把焦点还给中转框。 */
function dismissPasswordPrompt() {
  showPasswordPrompt.value = false
  restoreInputFocus()
}

async function switchDisplay(id: number) {
  activeDisplay.value = id
  canvas.value?.clear()
  syncDisplayOrigin()
  await session?.switchDisplay(id)
}

// ── 画质 ────────────────────────────────────────────────────────────────

/**
 * 把画质切到指定档位。
 *
 * 用引擎返回值回填，不假设它一定接受入参：`custom:<n>` 在公网会话上会被夹到 50，
 * 界面必须显示真实生效的档位，否则用户会以为设了 100 却还是糊。
 */
async function applyQuality(tier: RdImageQualityTier) {
  const sid = session?.sessionId
  if (!sid) return
  qualityBusy.value = true
  try {
    quality.value = await setImageQuality(sid, tier)
    // 记住用户这次的选择，下次连上沿用。写失败（隐私模式）只影响记忆，不影响本次会话。
    try {
      localStorage.setItem(QUALITY_STORAGE_KEY, quality.value)
    } catch { /* 忽略 */ }
  } catch (e) {
    // 画质是体验优化，失败不该打断会话——记日志，保持 UI 的旧值。
    console.warn('[rd] 画质切换失败', tier, e)
  } finally {
    qualityBusy.value = false
  }
}

/**
 * 连上后把画质档位推到引擎。
 *
 * 为什么连上才推：`save_image_quality` 要把选项发给对端，会话没建立时无处可发。
 *
 * 为什么用本地记住的偏好、而不是读引擎的当前值：引擎那边「未设置」和「显式设成标准」
 * 都是 `balanced`，分不出来。读回来再判断就会每次都把用户主动选的「标准」改回「高清」。
 * 本地记一份用户的显式选择，没记过才用默认高清。
 */
const QUALITY_STORAGE_KEY = 'rd.imageQuality'

async function syncQualityOnConnect() {
  const sid = session?.sessionId
  if (!sid) return
  let saved: RdImageQualityTier = 'best'
  try {
    const raw = localStorage.getItem(QUALITY_STORAGE_KEY)
    if (raw && (raw === 'best' || raw === 'balanced' || raw === 'low' || raw.startsWith('custom:'))) {
      saved = raw as RdImageQualityTier
    }
  } catch {
    // 隐私模式下 localStorage 可能抛，用默认值即可，不影响会话。
  }
  await applyQuality(saved)
}

/**
 * 把引擎回报的隐私模式状态落到界面。
 *
 * 这里**只同步状态，绝不主动开启**（2026-12-15 修）。
 *
 * 曾经的写法是「连上后只要对端支持且允许，就自动 setPrivacyMode(true)」，
 * 结果被控端一连上就被强制黑屏：macOS 侧的实现是
 * `CGSetDisplayTransferByTable` 把显示器 gamma 全置 0，是**显示器物理变黑**，
 * 不是应用层的遮罩。于是被控端本机全黑，连系统截图都只能截到黑屏，
 * 只剩截图工具自己的选择框（系统叠加层不受 gamma 影响）。
 * 用户的原话是「远控截屏整个画面都是黑的，只看得到截图工具的选择框」。
 *
 * 隐私屏是用来保护被控端物理屏幕的，开不开必须由用户在这一侧按按钮决定，
 * 绝不能在建立连接时替用户做主。所以这里只回填状态。
 */
function applyPrivacyStatus(status: RdPrivacyModeStatus) {
  privacyStatus.value = status
  privacyBusy.value = false
  if (status.enabled) privacyError.value = ''
}

async function syncPrivacyModeOnConnect() {
  const current = session
  const sid = current?.sessionId
  if (!current || !sid) return
  try {
    const status = await current.getPrivacyMode()
    if (session !== current || !current.sessionId) return
    applyPrivacyStatus(status)
  } catch (e) {
    privacyError.value = String(e)
  }
}

async function togglePrivacyMode() {
  const status = privacyStatus.value
  if (!status || !status.supported || !status.allowed || privacyBusy.value || !session?.sessionId) return
  privacyBusy.value = true
  privacyError.value = ''
  try {
    await session.setPrivacyMode(!status.enabled)
  } catch (e) {
    privacyBusy.value = false
    privacyError.value = String(e)
  }
}

// ── 1:1 原始像素 ─────────────────────────────────────────────────────────

/**
 * 切换 1:1 原始像素显示。
 *
 * 切换时清空画布并重置缩放比缓存：尺寸变了，画布的 ResizeObserver 要重新量一遍，
 * 不清的话角标会在下一帧前显示上一次的缩放比。
 */
function toggleOneToOne() {
  oneToOne.value = !oneToOne.value
  canvas.value?.clear()
  canvasScale.value = 0
  void nextTick(() => {
    const f = canvas.value?.frameSize
    if (f) peerResolution.value = { width: f.width, height: f.height }
    canvasScale.value = canvas.value?.scale ?? 0
  })
}

// ── 悬浮小窗拖拽 ─────────────────────────────────────────────────────────
//
// 顶栏同时是拖拽把手和按钮容器（还原 / 断开）。在按钮上按下时**不能**当成拖拽：
// 拖拽会 `preventDefault()`，而 pointerdown 的默认行为被取消后，浏览器不再派发
// 与之配对的 click，按钮就彻底点不动了——小窗里唯一能把画面还原回去的按钮失效，
// 用户只能强退。所以命中可交互元素时直接放行，交给元素自己的 click。
function isInteractiveTarget(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null
  if (!el || typeof el.closest !== 'function') return false
  return el.closest('button, a, input, select, textarea, [role="button"]') !== null
}

function startDrag(e: PointerEvent) {
  if (!minimized.value) return
  if (isInteractiveTarget(e.target)) return
  dragging = true
  dragStart = {
    x: e.clientX,
    y: e.clientY,
    left: minimizedPos.value.left,
    bottom: minimizedPos.value.bottom,
  }
  e.preventDefault()
  window.addEventListener('pointermove', onDragMove)
  window.addEventListener('pointerup', stopDrag)
}

function onDragMove(e: PointerEvent) {
  if (!dragging) return
  const dx = e.clientX - dragStart.x
  // 屏幕坐标向下为正，而 bottom 向上增大，所以要取反。
  const dy = e.clientY - dragStart.y
  const maxLeft = Math.max(0, window.innerWidth - 420)
  const maxBottom = Math.max(0, window.innerHeight - 300)
  minimizedPos.value = {
    left: Math.min(maxLeft, Math.max(0, dragStart.left + dx)),
    bottom: Math.min(maxBottom, Math.max(0, dragStart.bottom - dy)),
  }
}

function stopDrag() {
  dragging = false
  window.removeEventListener('pointermove', onDragMove)
  window.removeEventListener('pointerup', stopDrag)
}

// ── 输入转发 ────────────────────────────────────────────────────────────
//
// 小窗状态下**全部输入都要挡掉**：小窗的用途是切去用 SuperTool 自己的功能，如果还在把
// 鼠标键盘转发给对端，用户点自己的界面就会误操作远端电脑。这不是可选的防御，是功能前提。

/**
 * 是否应当把本机的输入转发给对端。
 *
 * 除了「小窗」和「未连接」，还必须排除**密码框/验证码框打开期间**：
 * 那时键盘输入的是本机的访问密码，转给对端等于把密码打到别人屏幕上。
 * 这个判断集中在一处，避免将来加新输入通道时漏掉其中一种。
 */
function shouldForwardInput(): boolean {
  return !minimized.value && isConnected.value && !showPasswordPrompt.value && !show2faPrompt.value
}

/**
 * 实时修饰键状态。
 *
 * `ClipboardEvent` 不带修饰键信息（它继承 Event，不是 MouseEvent），但粘贴需要知道
 * 用户按的是 Cmd 还是 Ctrl。这里靠 keydown/keyup 自己记一份，比猜平台更准：
 * Windows 键盘插在 macOS 上、或用户改过系统快捷键时，按实际按下的那个才是对的。
 */
const liveMods = reactive({ alt: false, ctrl: false, shift: false, command: false })
const isMac = computed(() => navigator.platform.toUpperCase().includes('MAC'))

function syncLiveMods(e: KeyboardEvent) {
  liveMods.alt = e.altKey
  liveMods.ctrl = e.ctrlKey
  liveMods.shift = e.shiftKey
  liveMods.command = e.metaKey
}

/**
 * 鼠标移动的发送节流。
 *
 * 为什么必须做（用户反馈「卡顿严重」的真实来源之一）：`mousemove` 在 macOS 上
 * 每秒可达 100~150 次（触控板更高），而每一次都要走一遍
 * `Tauri IPC → Rust → 引擎 → 编码 → 网络`，而引擎在处理每个鼠标事件时都会唤回主循环。
 * 指针一动，键盘和画面的帧就被这些事件挤在后面，表现出来就是「鼠标一动就卡」。
 *
 * 节流到一帧一次（约 60Hz）：人眼和远端指针都不需要更高频率，坐标仍是最新的那个，
 * 不会让指针落后。用时间戳而不是 `requestAnimationFrame`，因为这里只需要限速，
 * 不需要与绘制同步；后者在最小化窗口时会被浏览器冻结，反而会让指针卡住。
 */
const MOUSE_MOVE_INTERVAL_MS = 16
let lastMouseMoveAt = 0
/** 节流窗口内被丢掉的那个坐标：窗口结束后补发最后位置，避免指针停在旧位置。 */
let pendingMouseMove: { x: number; y: number } | null = null
let mouseMoveTimer: ReturnType<typeof setTimeout> | null = null

function flushPendingMouseMove() {
  mouseMoveTimer = null
  const p = pendingMouseMove
  pendingMouseMove = null
  if (!p) return
  lastMouseMoveAt = Date.now()
  void session?.sendMouseMove(p.x, p.y)
}

function sendMouseMoveThrottled(x: number, y: number) {
  // 小窗 / 未连接 / 弹窗期间不转发，和其它输入通道保持同一判据。
  if (!shouldForwardInput()) return
  const now = Date.now()
  const elapsed = now - lastMouseMoveAt
  if (elapsed >= MOUSE_MOVE_INTERVAL_MS) {
    lastMouseMoveAt = now
    void session?.sendMouseMove(x, y)
    return
  }
  // 被节流掉：只记最后位置，等窗口结束补发。补发是必须的——
  // 否则用户快速移动后停下，远端指针会停在倒数第二个位置，看起来像「指针不准」。
  pendingMouseMove = { x, y }
  if (!mouseMoveTimer) {
    mouseMoveTimer = setTimeout(flushPendingMouseMove, MOUSE_MOVE_INTERVAL_MS - elapsed)
  }
}

function onMouseMove(e: MouseEvent) {
  pointerInSession = true
  const p = canvas.value?.toPeerCoords(e.clientX, e.clientY)
  if (p) sendMouseMoveThrottled(p.x, p.y)
}

function onMouseDown(e: MouseEvent) {
  pointerInSession = true
  if (!shouldForwardInput()) return
  // 点击画面即认为「接下来要操作远端」：把焦点收回中转框。
  //
  // 必须 preventDefault，理由和「双击选词」不冲突：
  // 1) 画面区 `tabindex="0"` 是可聚焦的，mousedown 的**默认动作**会在事件派发
  //    结束后把焦点交给它（或交给 body）。我们的 `focus()` 在派发期间执行，
  //    紧接着就被默认动作覆盖掉——中转框当场失焦，之后字母类字符（走 `input`）
  //    全部落空。用户看到的是「点了一下就再也打不了字」。
  // 2) 曾经担心 preventDefault 会连带吃掉双击选词，所以去掉过；结果选词倒是能用了，
  //    但它选中的是**本机页面的文字**，对操作远端毫无用处，反而把焦点带走。
  //    现在整体禁选（`.rd-overlay { user-select: none }`），选词这条路本来就不需要。
  // 3) mousedown 的 preventDefault 不影响 click 的派发，顶栏按钮照常可点。
  e.preventDefault()
  sinkRef.value?.focus()
  const sel = window.getSelection()
  if (sel && sel.rangeCount > 0) sel.removeAllRanges()
  const p = canvas.value?.toPeerCoords(e.clientX, e.clientY)
  if (!p) return
  const button = e.button === 2 ? 'right' : e.button === 1 ? 'wheel' : 'left'
  void session?.sendMouseButton(button, true, p.x, p.y)
}

function onMouseUp(e: MouseEvent) {
  if (!shouldForwardInput()) return
  const p = canvas.value?.toPeerCoords(e.clientX, e.clientY)
  if (!p) return
  const button = e.button === 2 ? 'right' : e.button === 1 ? 'wheel' : 'left'
  void session?.sendMouseButton(button, false, p.x, p.y)
}

/**
 * 右键。
 *
 * 默认菜单一弹出来，焦点就离开会话进入系统菜单，关掉菜单后浏览器把焦点交给 body：
 * 按键从此全部落空，用户看到的是「右键点了一下就再也打不了字」。
 * 所以必须自己接管，并且把右键本身作为一次远端点击发过去——
 * 用户按右键就是要在**对端**弹菜单，不是在本机弹。
 */
function onContextMenu(e: MouseEvent) {
  e.preventDefault()
}

function onWheel(e: WheelEvent) {
  if (!shouldForwardInput()) return
  // 1:1 原始像素模式下，画面比容器大，滚轮用来**本地平移画面**。
  // 这里不能 preventDefault，否则滚轮被吃掉、视口动不了，而该模式的意义正是
  // 「不缩放、靠滚动看细节」。此时也不转发给对端：一个滚轮不能既是本地平移又是远端滚动。
  if (oneToOne.value) return
  e.preventDefault()
  // 浏览器的 delta 是像素量级且可能是小数，引擎要的是「步数」。
  // 直接原样传会因 i32 反序列化失败被整条丢掉（触控板），或因量级过大滚过头（鼠标）。
  const { x, y } = wheelSteps(e.deltaX, e.deltaY, e.deltaMode)
  if (x === 0 && y === 0) return
  void session?.sendWheel(x, y)
}


/**
 * 按键是否落在远控会话内。
 *
 * 为什么需要这个：输入转发现在挂在 window 上（理由见 onMounted 里的说明）。
 * 挂 window 之后，用户在**别的页面**打字也会进到这两个函数，所以必须自己判断
 * 「这个键是不是该由远控处理」，不能靠事件冒泡天然过滤。
 *
 * 命中任一即算在会话内：
 * - 焦点在整个会话窗口里（中转框、顶栏按钮都算）；
 * - 焦点在 body / 空，**且**指针最后落在会话窗口内（双击选词、右键系统菜单、
 *   弹窗关闭后浏览器会把焦点丢给 body，这些情况焦点离开了窗口但用户仍在操作远控）。
 *
 * 两条排除：
 * - 焦点在别的可交互元素上：用户真的去点别的地方了；
 * - 焦点在 body 但指针不在会话内：会话常驻（挂在 App.vue），用户在**别的页面**
 *   点空白也会让焦点落到 body，那显然不该把按键转发到远端。
 */
/**
 * 回显去重：keydown 已经把字符发走了，浏览器随后会把它插进中转框并触发 `input`。
 *
 * 为什么需要这层：为了不破坏输入法，keydown 里**不能** `preventDefault()`
 * （实测见 onKeyDown 里的注释）。而不拦默认动作就意味着字符会真的进框，
 * `input` 必然再来一次。如果 `input` 也发一遍，用户每敲一个字母对端就收到两个。
 *
 * 所以：keydown 发字符时登记一次「应当到来的回显」，`input` 来了就消费掉。
 * 用队列而不是单个变量，是因为快速连打时 keydown/input 可能交错；
 * 用 200ms 窗口是因为回显一定紧跟按键，超过这个时间就不是回显了。
 */
const echoQueue: { value: string; at: number }[] = []
const ECHO_WINDOW_MS = 200

function noteEchoExpected(value: string) {
  const now = Date.now()
  echoQueue.push({ value, at: now })
  // 队列只用于短窗口内的配对，过期项没有任何价值，顺手清掉防止无限增长。
  while (echoQueue.length > 0 && now - echoQueue[0].at > ECHO_WINDOW_MS) echoQueue.shift()
}

/**
 * 这条 `input` 是不是刚才 keydown 发出去的那个字符的回显。
 *
 * 命中的是**最早一条**匹配项：如果键序是 a→b，回显也一定是 a→b，
 * 只删掉命中的那一条才不会把后面 b 的回显也一起吞掉。
 */
function claimEchoOfKeydown(value: string): boolean {
  const now = Date.now()
  while (echoQueue.length > 0 && now - echoQueue[0].at > ECHO_WINDOW_MS) echoQueue.shift()
  const i = echoQueue.findIndex((e) => e.value === value)
  if (i < 0) return false
  echoQueue.splice(i, 1)
  return true
}

const reportedInputModes = new Set<'key-tap' | 'text'>()

function reportInputMode(mode: 'key-tap' | 'text') {
  if (reportedInputModes.has(mode)) return
  reportedInputModes.add(mode)
  console.info(`[rd] input route=${mode}`)
}

function isSessionInputActive(): boolean {
  const overlay = overlayRef.value
  if (!overlay) return false
  const active = document.activeElement
  // 焦点在会话窗口里：正常路径。
  if (active && overlay.contains(active)) return true
  // 焦点在别的可交互元素上：用户真的去点别的地方了，不劫持。
  if (active && active !== document.body && active !== document.documentElement) return false
  // 焦点在 body / 空（双击选词、右键系统菜单、点空白之后）。
  // 会话常驻，单凭「焦点在 body」分不清用户是在操作远控还是别的页面，
  // 所以再看指针最后一次落在哪：刚点过画面才算。
  return pointerInSession
}

function isLocalScreenshotShortcut(e: KeyboardEvent): boolean {
  return (
    isMac.value &&
    e.metaKey &&
    e.shiftKey &&
    !e.ctrlKey &&
    !e.altKey &&
    /^Digit[3-6]$/.test(e.code)
  )
}

function onKeyDown(e: KeyboardEvent, fromWindow = false) {
  syncLiveMods(e)
  // 从 window 收到的事件要自己判断是否属于本次会话。
  // 组件内绑定的那条路径已经由 DOM 结构限定范围，不需要再判断。
  if (fromWindow && !isSessionInputActive()) return
  if (!shouldForwardInput()) return
  if (isLocalScreenshotShortcut(e)) return
  // 输入法组合期间的键不能转发：中文输入时按回车是「确认候选词」，
  // 转发出去等于在对端凭空敲一次回车。keyCode 229 是 Safari/Chrome 的组合期标记。
  if (composing || e.isComposing || e.keyCode === 229) return
  // 单独的修饰键：值已经记进 liveMods 了，但键本身不发给对端
  // （修饰位随每次按键作为标志位带上，单独发一份会和对方状态互相打结）。
  // 顺序很关键：必须放在 syncLiveMods **之后**，否则粘贴时判断不出是 Cmd 还是 Ctrl。
  if (isBareModifierKey(e)) {
    e.preventDefault()
    return
  }
  const name = mapKeyboardEvent(e)
  if (name) {
    e.preventDefault()
    void session?.sendKey(name, true, false, {
      alt: e.altKey, ctrl: e.ctrlKey, shift: e.shiftKey, command: e.metaKey,
    })
    return
  }
  // 可打印字符：在 keydown 里发一次，**并且绝不 preventDefault**。
  //
  // ── 为什么必须在 keydown 里发 ────────────────────────────────────────────
  // 只靠中转框的 `input` 事件是脆弱的：一旦焦点不在中转框（双击选词、右键系统
  // 菜单、输入法抢焦点），`input` 就永远不触发，而回车/退格/粘贴走 `sendKey`
  // 键码通道照常工作——现象正好是「只有字母数字符号打不出来」。
  //
  // ── 为什么绝不能 preventDefault（这是我 7.110.3 引入的回归）─────────────
  // 本机 WKWebView 实测（微信拼音 weType）：
  //   不 preventDefault → keydown/229 → compositionstart → ... → compositionend
  //                       → 提交 "nihao"，正常上屏
  //   preventDefault   → **同一个 keydown 被派发两次**（`keydown:i` ×2），
  //                      组合串被搅乱，compositionend 拿不到内容，中文彻底打不进去。
  // 也就是说：`preventDefault()` 只对「英文按键默认插入文字」这一件事有效，
  // 代价却是把输入法弄坏。而「防止重复」这件事有更好的解法：回显去重。
  //
  // 所以这里只发送、不拦截：字符仍会进中转框并触发 `input`，
  // 由 `claimEchoOfKeydown` 认作回显并消费掉，保证同一个字符只到对端一次。
  //
  // 中文输入法组合期间的键在函数开头已经 return（`isComposing || keyCode === 229`），
  // 不会走进这里；中文走 compositionend / input 那条通道（实测可正常上屏）。
  const printable = e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey
  if (!printable) return
  noteEchoExpected(e.key)
  if (!e.shiftKey && /^[a-z0-9 ']+$/.test(e.key)) {
    reportInputMode('key-tap')
    void session?.sendKey(e.key, false, true)
    return
  }
  reportInputMode('text')
  void session?.sendText(e.key)
}

function onKeyUp(e: KeyboardEvent, fromWindow = false) {
  syncLiveMods(e)
  if (fromWindow && !isSessionInputActive()) return
  if (!shouldForwardInput()) return
  if (isLocalScreenshotShortcut(e)) return
  if (isBareModifierKey(e)) {
    e.preventDefault()
    return
  }
  if (composing || e.isComposing || e.keyCode === 229) return
  const name = mapKeyboardEvent(e)
  if (!name) return
  e.preventDefault()
  void session?.sendKey(name, false, false, {
    alt: e.altKey, ctrl: e.ctrlKey, shift: e.shiftKey, command: e.metaKey,
  })
}

/**
 * 单独的修饰键（按下 Cmd / Shift / Alt / Ctrl 本身）。
 *
 * 这些键不发给对端：修饰位随每次按键作为标志位带上，单独发一份会和对端状态互相打结。
 * 但仍然要 `preventDefault`，否则浏览器会拿它们触发宿主窗口的快捷键
 * （比如单独按 Cmd 之后松手，某些情况下会激活菜单栏），把焦点从会话里扯走。
 */
function isBareModifierKey(e: KeyboardEvent): boolean {
  return (
    e.code === 'MetaLeft' || e.code === 'MetaRight' ||
    e.code === 'ControlLeft' || e.code === 'ControlRight' ||
    e.code === 'AltLeft' || e.code === 'AltRight' ||
    e.code === 'ShiftLeft' || e.code === 'ShiftRight'
  )
}

/**
 * 隐藏输入框的输入事件。
 *
 * 为什么必须有一个真的输入框：`beforeinput` / 输入法 / 粘贴只对可编辑元素派发。
 * 之前直接把这些绑在画面区的 `div`（`tabindex=0` 但不是可编辑元素）上，
 * 浏览器永远不会发这些事件，于是「打字没反应」——这和键名映射错是两处独立故障。
 *
 * 用 textarea 而不是 contenteditable：textarea 原生支持中文输入法与 Cmd+V，
 * 且不会把富文本（样式/图片）混进来。
 */
function onTextareaInput(e: Event) {
  const el = e.target as HTMLTextAreaElement | null
  if (!el) return
  // 中文输入法组合期间**不能**取走内容。
  //
  // 实测踩到：拼音还没上屏时浏览器也会派发 input，此时把 value 清空等于把
  // 输入法的组合串抹掉，接下来打什么都被吃掉，用户看到的是「中文根本打不进去」。
  // `isComposing` 期间直接返回，等 compositionend 之后再统一取。
  if (e instanceof InputEvent && e.isComposing) return
  const value = el.value
  // 立刻清空：这个框只是中转站，留着内容会让下一次输入带上旧文字。
  el.value = ''
  if (!shouldForwardInput() || !value) return
  // 英文字符已经由 keydown 发走了（见 onKeyDown：为了不破坏输入法，
  // 那里不能 preventDefault，所以这里一定会收到回显），认领掉，别发第二遍。
  // 中文上屏走的是 compositionend，不经过这里。
  if (claimEchoOfKeydown(value)) return
  reportInputMode('text')
  void session?.sendText(value)
}

/**
 * 中文输入法上屏。
 *
 * 有些浏览器在 compositionend 之后才更新 value，且不再补发 input——只靠 input 会漏字。
 * 这里补一次，顺手清空中转框。
 *
 * 注意寄存器要登记：`compositionend` 之后浏览器**通常还会**再派发一次 `input`
 * （带同一个最终字符串）。登记之后那一次 `input` 会被认领，
 * 否则中文每上屏一次对端就收到两份。
 */
function onCompositionEnd(e: CompositionEvent) {
  composing = false
  const el = sinkRef.value
  // data 是规范保证的本次上屏文本；value 可能尚未同步，取更可信的那个。
  const value = (e && e.data) || (el && el.value) || ''
  if (el) el.value = ''
  if (!shouldForwardInput() || !value) return
  noteEchoExpected(value)
  reportInputMode('text')
  void session?.sendText(value)
}

/**
 * 粘贴。
 *
 * 这里**不**把本地文本推过去，而是显式下发一次「Cmd/Ctrl + V」，让对端用它自己的
 * 剪贴板粘贴。理由：
 *
 * - 剪贴板是双向同步的（我们已把 `server_clipboard_enabled` 打开），本机复制的
 *   内容会同步到对端，对端自己粘出来的就是正确内容；
 * - 推文本会丢掉格式（富文本、表格、图片全都变成纯文字），而且遇到「远端复制的
 *   内容再粘到远端」这种场景，推本地文本反而是错的。
 *
 * 之所以不靠 keydown 转发 V 键：`mapKeyboardEvent` 对 KeyV 有意返回 null
 * （否则会和对端自己的粘贴叠成两份）。两条路只能留一条，这里留显式的这一条，
 * 时序也更可控——paste 事件先于 keyup 到达，不会出现「粘完才松开修饰键」。
 */
function onPaste(e: ClipboardEvent) {
  if (!shouldForwardInput()) return
  // 阻止浏览器把内容塞进中转框；否则 input 事件会再走一次 sendText，变成粘两份。
  e.preventDefault()
  // `ClipboardEvent` 不带修饰键信息（它继承的是 Event，不是 MouseEvent），
  // 所以用 keydown/keyup 记下来的实时状态；两者都没按住时（例如从右键菜单选粘贴）
  // 退回平台默认：macOS 是 Cmd，其他是 Ctrl。
  const held = liveMods
  const noneHeld = !held.alt && !held.ctrl && !held.shift && !held.command
  const mods = noneHeld
    ? { alt: false, shift: false, command: isMac.value, ctrl: !isMac.value }
    : { alt: held.alt, shift: held.shift, command: held.command, ctrl: held.ctrl }
  void session?.sendKey('VK_V', true, false, mods)
  void session?.sendKey('VK_V', false, false, mods)
}

onMounted(async () => {
  void maximizeForSession()
  keyDownHandler = (e: KeyboardEvent) => {
    if (e.key !== 'Escape' || showPasswordPrompt.value || show2faPrompt.value) return
    if (!isSessionInputActive()) return
    // 小窗时 Escape 先还原；正常会话中 Escape 属于远端，不能拿来断开连接。
    if (minimized.value) {
      e.preventDefault()
      minimized.value = false
    }
  }
  window.addEventListener('keydown', keyDownHandler)

  // ── 键盘转发挂在 window 上 ────────────────────────────────────────────
  //
  // 为什么不绑在画面区的 div / textarea 上：按键事件只沿着**有焦点的那条链**冒泡。
  // 只要焦点一离开会话窗口（双击选中文本、右键弹系统菜单、弹窗关闭），
  // 绑在会话内部的监听就一个事件都收不到——表现是「刚才还能打字，突然全没了」。
  // 而焦点丢失在浏览器里防不住（系统菜单、选词、输入法都可能把焦点挪走），
  // 所以监听必须在 window 上，再用 isSessionInputActive() 判断该不该处理。
  winKeyDownHandler = (e: KeyboardEvent) => onKeyDown(e, true)
  winKeyUpHandler = (e: KeyboardEvent) => onKeyUp(e, true)
  window.addEventListener('keydown', winKeyDownHandler)
  window.addEventListener('keyup', winKeyUpHandler)

  // 焦点一旦跑到 body（不是任何元素），说明用户可能正要打字，立刻收回中转框。
  // 这是「自愈」：即使系统菜单、选词、点空白把焦点弄丢了，下一次点/敲就补回来。
  focusGuard = (ev: Event) => {
    if (!shouldForwardInput()) return
    // 只在真实用户输入（按下鼠标 / 按下普通键）时抢焦点。
    // 双击选词、右键系统菜单都会先把焦点丢给 body，这里立刻收回，
    // 下一次按键（含输入法与粘贴，它们只对可编辑元素生效）才有落点。
    if (ev.type === 'keydown') {
      const ke = ev as KeyboardEvent
      // 纯修饰键不抢：用户可能正在用 Cmd+Tab 之类切走。
      if (isBareModifierKey(ke)) return
    }
    const active = document.activeElement
    if (active && active !== document.body && active !== document.documentElement) return
    // 焦点在 body 但指针不在会话里（用户在别的页面点空白）：不要抢。
    // 会话常驻，抢了会把用户正在用的页面变成「打字进远端」。
    if (!pointerInSession) return
    sinkRef.value?.focus()
  }
  window.addEventListener('mousedown', focusGuard, true)
  window.addEventListener('keydown', focusGuard, true)

  // 指针离开会话窗口就清掉标记：用户在别的页面操作时，键盘不该再被劫持。
  pointerTracker = (ev: PointerEvent) => {
    const overlay = overlayRef.value
    if (!overlay) return
    const t = ev.target as Node | null
    pointerInSession = !!t && overlay.contains(t)
  }
  window.addEventListener('pointerdown', pointerTracker, true)

  // 打开会话就把焦点交给中转框：键盘事件（含输入法）只会落到可编辑元素上。
  // 它铺满画面区且不可见，用户感知不到，但打字、粘贴、Esc 都因此才有反应。
  void nextTick(() => sinkRef.value?.focus())
  await connect()
})

onBeforeUnmount(() => {
  clearToolbarHideTimer()
  void restoreWindowMaximizedState()
  window.removeEventListener('keydown', keyDownHandler!)
  if (winKeyDownHandler) window.removeEventListener('keydown', winKeyDownHandler)
  if (winKeyUpHandler) window.removeEventListener('keyup', winKeyUpHandler)
  if (focusGuard) {
    window.removeEventListener('mousedown', focusGuard, true)
    window.removeEventListener('keydown', focusGuard, true)
  }
  if (pointerTracker) window.removeEventListener('pointerdown', pointerTracker, true)
  // 拖拽中卸载（用户拖着小窗时退出会话）会把 window 上的监听留到页面结束。
  stopDrag()
  // 节流的补发定时器同样要清：会话已关，回调里再发鼠标只会命中已失效的会话。
  if (mouseMoveTimer) {
    clearTimeout(mouseMoveTimer)
    mouseMoveTimer = null
  }
  pendingMouseMove = null
  stopFirstFrameWatch()
  void disconnect()
})
</script>

<template>
  <div
    ref="overlayRef"
    class="rd-overlay"
    :class="{ 'rd-overlay-minimized': minimized }"
    :style="minimized ? { left: `${minimizedPos.left}px`, bottom: `${minimizedPos.bottom}px` } : undefined"
  >
    <header
      v-show="minimized || toolbarVisible"
      ref="toolbarRef"
      class="rd-toolbar"
      :class="{ 'rd-toolbar-drag': minimized }"
      @pointerdown="startDrag"
      @pointerenter="onToolbarEnter"
      @pointerleave="onToolbarLeave"
    >
      <div class="rd-title">
        <strong>{{ peerDisplayName(peer) }}</strong>
        <NTag size="small" :type="statusType" round>{{ statusText }}</NTag>
        <NText
          v-if="!minimized && lastMessage && state.kind !== 'failed'"
          depth="3"
          class="rd-last-msg"
        >
          {{ lastMessage }}
        </NText>
      </div>

      <div class="rd-actions">
        <template v-if="!minimized">
          <NButton
            v-if="privacyStatus?.supported"
            size="small"
            secondary
            class="rd-q rd-privacy-btn"
            :class="{ 'rd-q-active': privacyStatus.enabled }"
            :disabled="!isConnected || !privacyStatus.allowed || privacyBusy"
            :title="privacyButtonTitle"
            @click="togglePrivacyMode"
          >
            <SvgIcon :name="privacyStatus.enabled ? 'eyeOff' : 'eye'" size="14" />
            {{ privacyBusy ? '处理中…' : privacyStatus.enabled ? '隐私屏已开（本屏全黑）' : '开隐私屏' }}
          </NButton>
          <template v-if="displays.length > 1">
            <NButton
              v-for="d in displays"
              :key="d.id"
              size="small"
              :secondary="d.id !== activeDisplay"
              :type="d.id === activeDisplay ? 'primary' : 'default'"
              :title="`切换到 ${d.width}×${d.height} 这块屏`"
              @click="switchDisplay(d.id)"
            >
              {{ d.width }}×{{ d.height }}
            </NButton>
          </template>
          <!-- 画质档位：写成平铺按钮，不用 NSelect。
               原因（实测）：naive-ui 的 Select 菜单由 VFollower 渲染到 body，
               而 VFollower 默认**不挂 z-index**；本遮罩 `.rd-overlay` 是 z-index:3000，
               于是下拉菜单整个被压在遮罩下面——点得到、看不见，表现就是「点了没反应」。
               三个档位平铺出来既躲开层级问题，也让用户一眼看到有哪些选择。 -->
          <div class="rd-quality-group" role="group" aria-label="画质">
            <NButton
              v-for="opt in qualityOptions"
              :key="opt.value"
              size="small"
              secondary
              class="rd-q"
              :class="{ 'rd-q-active': quality === opt.value }"
              :disabled="!isConnected || qualityBusy"
              :title="opt.hint"
              @click="applyQuality(opt.value)"
            >{{ opt.label }}</NButton>
          </div>
          <!-- 1:1 原始像素：彻底消除缩放带来的模糊，代价是要滚动。 -->
          <NButton
            size="small"
            :secondary="!oneToOne"
            :type="oneToOne ? 'primary' : 'default'"
            :title="oneToOne ? '当前按原始像素显示（可滚动），点此改为整屏缩放' : '按原始像素显示，不缩放，画面可滚动，细节最清楚'"
            :disabled="!isConnected"
            @click="toggleOneToOne"
          >1:1</NButton>
          <span v-if="zoomPercent" class="rd-zoom">{{ zoomPercent }}%</span>
        </template>
        <!-- 顶栏按钮统一「图标 + 文字 + 实心配色」。
             纯文字 secondary 按钮压在深色顶栏上对比度太低，实测被用户漏看
             （原话：只有缩小看得清，断开、还原都看不清）。三个按钮同一套规格：
             icon 负责「一眼看到」，文字负责「看懂」，实心色负责「在深色上跳出来」。 -->
        <NButton
          v-if="minimized"
          size="small"
          class="rd-btn rd-btn-restore"
          title="还原成完整会话窗口"
          @click="minimized = false"
        ><SvgIcon name="maximize" size="15" /> 还原</NButton>
        <NButton
          v-else
          size="small"
          class="rd-btn rd-btn-shrink"
          title="收成小窗，继续用 SuperTool 的其他功能（Esc 也可以还原）"
          @click="minimized = true"
        ><SvgIcon name="shrinkWindow" size="15" /> 缩小</NButton>
        <NButton
          size="small"
          class="rd-btn rd-btn-disconnect"
          title="断开这次远程控制"
          @click="close"
        ><SvgIcon name="x" size="15" /> 断开</NButton>
      </div>
    </header>

    <button
      v-if="!minimized"
      type="button"
      class="rd-toolbar-toggle"
      :class="{ 'rd-toolbar-toggle-open': toolbarVisible }"
      :title="toolbarVisible ? '隐藏控制栏' : '显示控制栏'"
      :aria-label="toolbarVisible ? '隐藏控制栏' : '显示控制栏'"
      :aria-expanded="toolbarVisible"
      @click="toggleToolbar"
    >
      <SvgIcon :name="toolbarVisible ? 'chevronUp' : 'chevronDown'" size="15" />
      <span>控制栏</span>
    </button>

    <!-- 断线重连：顶部条而不是模态框，因为用户可能只是网络抖一下，
         不应该被打断操作。见设计稿「⑥ 中途断线」。 -->
    <div v-if="reconnecting" class="rd-reconnect-bar">
      <span class="rd-reconnect-dot"></span>
      连接中断，正在重连…（第 {{ reconnectAttempt }} / {{ RECONNECT_LIMIT }} 次）
      <button type="button" class="rd-reconnect-cancel" @click="cancelReconnect">停止重连</button>
    </div>

    <div
      class="rd-stage"
      @mousemove="onMouseMove"
      @mousedown="onMouseDown"
      @mouseup="onMouseUp"
      @wheel="onWheel"
      @contextmenu="onContextMenu"
    >
      <!-- 键盘中转框：不可见、但真实可编辑。
           `beforeinput` / 中文输入法 / 粘贴都只对可编辑元素生效，绑在 div 上收不到任何事件。
           用户点击画面时把焦点交给它（见 onMouseDown），键盘事件随即落到这里。

           注意外层 `.rd-stage` 故意**没有** tabindex：带 tabindex 的 div 是可聚焦的，
           浏览器会把「点击」的默认动作解释成「把焦点给这个 div」，我们刚 focus() 的中转框
           立刻被顶掉，字母类字符（走 input 事件）从此全部落空。 -->
      <textarea
        ref="sinkRef"
        class="rd-input-sink"
        tabindex="-1"
        autocomplete="off"
        autocorrect="off"
        autocapitalize="off"
        spellcheck="false"
        aria-hidden="true"
        @input="onTextareaInput"
        @compositionstart="onCompositionStart"
        @compositionend="onCompositionEnd"
        @paste="onPaste"
      ></textarea>

      <RemoteDesktopCanvas ref="canvas" :one-to-one="oneToOne" />

      <!-- 已连接但还没收到第一帧：先说「在等画面」，超时后再明确指路。
           这一条覆盖的是**完全静默的失败路径**——对端没有屏幕录制授权时，
           引擎不会把错误传过来，状态一直是「已连接」，用户只看到黑屏。
           所以这里既不是遮蔽式 loading（会挡住可能刚到的一帧），
           也不是模态框（用户可能想先等等看）。 -->
      <div v-if="state.kind === 'connected' && !hasReceivedFrame && !firstFrameStalled" class="rd-wait-frame">
        <NSpin size="small" />
        <span v-if="waitingAccept">
          已连上，等待对方在电脑上点「接受」…（对方可以在设置 → 远程控制里同意）
        </span>
        <span v-else>已连接，正在等待对方画面…（{{ firstFrameWaited }}s）</span>
      </div>

      <div v-else-if="state.kind === 'connected' && firstFrameStalled" class="rd-wait-frame rd-wait-frame-stalled">
        <strong>连上了，但 {{ FIRST_FRAME_TIMEOUT_SEC }} 秒没有收到任何画面</strong>
        <span class="rd-wait-frame-detail">
          最常见的原因是对方电脑没有给 SuperTool「屏幕录制」权限。这种情况下对方界面上
          可能显示已授权，但实际抓不到画面。
        </span>
        <span class="rd-wait-frame-hint">
          让对方打开「设置 → 基本 → 远程控制（被控端）」，看权限检测那一栏；
          没有授予就点里面的按钮去开，然后重启 SuperTool 再重试。
        </span>
        <div class="rd-wait-frame-actions">
          <NButton size="small" type="primary" @click="connect">重新连接</NButton>
          <NButton size="small" secondary @click="firstFrameStalled = false">继续等待</NButton>
        </div>
      </div>

      <div v-if="busy" class="rd-mask">
        <NSpin size="large" />
        <span>正在连接…</span>
      </div>

      <div v-else-if="state.kind === 'failed'" class="rd-mask rd-mask-error">
        <strong>{{ failureTitle }}</strong>
        <span class="rd-mask-detail">{{ errorText }}</span>
        <span v-if="needsScreenPermission" class="rd-mask-hint">
          请在对方电脑上打开「系统设置 → 隐私与安全性 → 屏幕录制」，勾选 SuperTool，然后点重试。
        </span>
        <div class="rd-mask-actions">
          <NButton size="small" type="primary" @click="connect">重试</NButton>
          <NButton size="small" secondary @click="close">返回设备列表</NButton>
        </div>
      </div>

      <div v-else-if="state.kind === 'closed'" class="rd-mask">
        <strong>对方结束了这次远程控制</strong>
        <span class="rd-mask-detail">
          {{ peer.nickname || peer.address }} 的使用者点了断开，你的鼠标键盘操作已停止发送。
        </span>
        <div class="rd-mask-actions">
          <NButton size="small" type="primary" @click="connect">重新连接</NButton>
          <NButton size="small" secondary @click="close">返回设备列表</NButton>
        </div>
      </div>

      <div v-if="showPasswordPrompt" class="rd-prompt">
        <div class="rd-prompt-text">
          <strong>{{ peer.nickname || peer.address }} 需要访问密码</strong>
          <small>在对方电脑的「设置 → 基本 → 远程控制（被控端）」里能看到这个一次性密码。</small>
        </div>
        <input
          v-model="passwordDraft"
          type="password"
          class="rd-input"
          placeholder="输入对方的一次性密码"
          autocomplete="off"
          @keyup.enter="submitPassword"
        >
        <NButton size="small" type="primary" :disabled="!passwordDraft" @click="submitPassword">确定</NButton>
        <NButton size="small" secondary @click="dismissPasswordPrompt">取消</NButton>
      </div>

      <div v-if="show2faPrompt" class="rd-prompt">
        <strong>需要两步验证码</strong>
        <input
          v-model="twoFactorDraft"
          type="text"
          class="rd-input"
          placeholder="6 位验证码"
          @keyup.enter="submit2fa"
        >
        <NButton size="small" type="primary" @click="submit2fa">确定</NButton>
      </div>

      <!-- 左下角角标：明确告诉用户画面不是 1:1，鼠标位置会按比例换算。
           设计稿强调这一条——不写清楚，用户会把正常的坐标缩放当成 bug。 -->
      <div v-if="!minimized && isConnected && peerResolution && zoomPercent" class="rd-corner-badge">
        {{ peerResolution.width }}×{{ peerResolution.height }} · {{ displayModeLabel }} · 鼠标自动换算
      </div>
    </div>
  </div>
</template>

<style scoped>
.rd-overlay {
  position: fixed;
  inset: 0;
  z-index: 3000;
  display: flex;
  flex-direction: column;
  background: #0b1220;
  /* 远控画面里双击、拖拽是用来操作对端的，不该在本机选出文字来。
     选中还会连带把键盘焦点从中转框带走（浏览器把选区当作「用户想操作这段文本」），
     表现是「双击之后打不了字」。这里整体禁选，需要选文本请在**对端**选。 */
  user-select: none;
  -webkit-user-select: none;
}

/* 但密码 / 2FA 输入框要能正常选中、拖选、双击取词——
   禁选是为了画面区，不是为了这些真正的输入框。 */
.rd-overlay :is(input, textarea):not(.rd-input-sink) {
  user-select: text;
  -webkit-user-select: text;
}

/* 为什么用 flex 而不是 grid-template-rows:
   重连条是 v-if 条件渲染，grid 写死 3 行时，它不显示就只剩 2 个子元素，
   画面被塞进 `auto` 那行 → 高度塌成 0，用户看到的是一片空白，
   密码框（absolute bottom）也就跑到顶栏上面去了。
   flex 下 stage 用 `flex: 1` 自动吃掉剩余高度，有没有重连条都成立。 */
.rd-toolbar {
  position: absolute;
  top: 0;
  right: 0;
  left: 0;
  z-index: 7;
  height: 48px;
}

.rd-reconnect-bar {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 7px 14px;
  border-bottom: 1px solid #ffffff1a;
  color: #ffd8a3;
  background: #3a2a0f;
  font-size: 12px;
}

.rd-reconnect-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: #ffb020;
  animation: rd-pulse 1.1s ease-in-out infinite;
}

.rd-reconnect-cancel {
  margin-left: auto;
  padding: 3px 9px;
  border: 1px solid #ffffff2e;
  border-radius: 5px;
  color: inherit;
  background: transparent;
  font-size: 11px;
  cursor: pointer;
}

.rd-reconnect-cancel:hover {
  background: #ffffff14;
}

@keyframes rd-pulse {
  0%, 100% { opacity: 0.45; }
  50% { opacity: 1; }
}

.rd-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  padding: 0 14px;
  border-bottom: 1px solid #ffffff1f;
  color: #e5edff;
  background: #111a2c;
}

.rd-title {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
}

.rd-title strong {
  font-size: 14px;
  font-weight: 700;
}

.rd-last-msg {
  overflow: hidden;
  max-width: 420px;
  font-size: 12px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.rd-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex: 0 0 auto;
}

/* 顶栏三个按钮（缩小 / 还原 / 断开）自带配色，不依赖主题。
   本组件已搬到 App.vue（router-view 之外），离开了 LanChatApp 的 NConfigProvider，
   `type="primary"` 会退回 naive-ui 默认绿。

   为什么不用 secondary 的默认灰：深色顶栏（#111a2c）配半透明灰底，实测对比度太低，
   用户原话是「只有缩小看得清，断开、还原都看不清」——那三处正是纯文字 + 默认灰。

   为什么用 background !important 而不是改 --n-color：naive-ui 把配色以 inline
   CSS 变量下发（见 Button.mjs 的 colorProps），类选择器赢不了 inline 样式。
   直接压 background-color 并显式补 :hover，行为可预测，也不受主题变量语义影响。 */
.rd-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-weight: 600;
  border: 1px solid #ffffff26;
  color: #f2f7ff !important;
}

.rd-btn-shrink {
  background-color: #3b82f6 !important;
  border-color: #3b82f6 !important;
}

.rd-btn-shrink:hover {
  background-color: #60a5fa !important;
  border-color: #60a5fa !important;
}

.rd-btn-restore {
  background-color: #1f9d63 !important;
  border-color: #1f9d63 !important;
}

.rd-btn-restore:hover {
  background-color: #26b673 !important;
  border-color: #26b673 !important;
}

/* 断开会结束会话，给一个明确的危险色，但不是刺眼的鲜红。 */
.rd-btn-disconnect {
  background-color: #b93843 !important;
  border-color: #b93843 !important;
}

.rd-btn-disconnect:hover {
  background-color: #d24551 !important;
  border-color: #d24551 !important;
}

/* 画质档位：当前档实心高亮，其余描边。同样不依赖主题。 */
.rd-q {
  color: #c8d7f0;
  border-color: #ffffff33;
}

.rd-q-active,
.rd-q-active:hover {
  color: #0b1220;
  background: #7db4ff;
  border-color: #7db4ff;
  font-weight: 600;
}

.rd-privacy-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
}

/* 画质按钮组：三档平铺，当前档高亮。
   不用下拉框是因为 naive-ui 的菜单挂在 body 且默认无 z-index，会被本遮罩压住
   （见模板里的说明）。 */
.rd-quality-group {
  display: flex;
  align-items: center;
  gap: 4px;
}

/* 键盘中转框。
   必须「完全看不见」但「真实可聚焦可编辑」：
   - opacity:0 + 1px 尺寸会被某些浏览器跳过输入法，所以用 inset 铺满画面区；
   - 透明、无边框、无背景，用户看不到；
   - caret-color 透明，避免出现一根闪烁光标；
   - pointer-events: none 让鼠标事件照常落到下面的画布（点击由 onMouseDown 主动 focus 它）。
   这样 beforeinput / 输入法 / 粘贴都能工作，而观感和交互和之前一模一样。 */
.rd-input-sink {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  margin: 0;
  padding: 0;
  border: none;
  outline: none;
  resize: none;
  overflow: hidden;
  opacity: 0;
  pointer-events: none;
  background: transparent;
  color: transparent;
  caret-color: transparent;
  font-size: 16px;
  z-index: 1;
}

/* 缩放比例常驻顶栏：让用户随时知道画面不是 1:1。 */
.rd-zoom {
  padding: 2px 8px;
  border: 1px solid #ffffff26;
  border-radius: 999px;
  color: #c8d7f0;
  font-size: 11px;
  font-variant-numeric: tabular-nums;
}

/* ── 悬浮小窗 ────────────────────────────────────────────────────────────
   必须写在小窗类规则之前说的那样，靠后写才能覆盖 .rd-overlay 的 inset。
   位置交给 inline style（left/bottom），这里只写尺寸与外观：
   CSS 的 inset 与 inline 的 left 同时存在时，具体值会互相打架，分工会更清楚。 */
.rd-overlay-minimized {
  inset: auto;
  width: 420px;
  height: 300px;
  overflow: hidden;
  border: 1px solid #ffffff26;
  border-radius: 10px;
  box-shadow: 0 12px 40px #000a;
}

.rd-toolbar-toggle {
  position: absolute;
  top: 0;
  left: 50%;
  z-index: 8;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 4px 12px 6px;
  transform: translateX(-50%);
  border: 1px solid #ffffff33;
  border-top: none;
  border-radius: 0 0 9px 9px;
  color: #dbe7fb;
  background: #111a2ce6;
  font-size: 12px;
  font-weight: 600;
  cursor: pointer;
  box-shadow: 0 4px 14px #00000066;
  backdrop-filter: blur(6px);
}

.rd-toolbar-toggle:hover,
.rd-toolbar-toggle-open {
  color: #ffffff;
  background: #223a60f2;
  border-color: #7db4ff80;
}

.rd-overlay-minimized .rd-toolbar {
  position: relative;
  flex: 0 0 36px;
  height: 36px;
  padding: 0 10px;
  gap: 8px;
}

.rd-overlay-minimized .rd-title strong {
  overflow: hidden;
  max-width: 130px;
  font-size: 12px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* 小窗顶栏是拖拽把手：用 grab 光标告诉用户可以拖。 */
.rd-toolbar-drag {
  cursor: grab;
  user-select: none;
  touch-action: none;
}

.rd-toolbar-drag:active {
  cursor: grabbing;
}

/* 顶栏里的按钮不是把手：保持普通箭头光标，否则用户以为按下就会拖动，不敢点。 */
.rd-toolbar-drag :is(button, a, input, select, textarea, [role='button']) {
  cursor: default;
}

.rd-overlay-minimized .rd-stage {
  cursor: default;
}

/* 左下角角标，说明分辨率与缩放关系。 */
.rd-corner-badge {
  position: absolute;
  bottom: 12px;
  left: 12px;
  padding: 5px 10px;
  border-radius: 6px;
  color: #b9cbe6;
  background: #0b1220b8;
  font-size: 11px;
  pointer-events: none;
  user-select: none;
}

.rd-stage {
  position: relative;
  outline: none;
  /* 关键：flex 容器里必须让它吃掉剩余高度，否则高度塌成 0。
     画面、遮罩、密码框全部相对它定位，它没有高度就什么都看不见。 */
  flex: 1 1 auto;
  min-height: 0;
}

.rd-mask {
  position: absolute;
  inset: 0;
  display: grid;
  place-content: center;
  justify-items: center;
  gap: 10px;
  color: #c8d7f0;
  background: #0b1220cc;
  backdrop-filter: blur(2px);
}

/* 已连接但没画面：贴在画面区上方居中，不用 inset:0 全屏遮罩。
   全屏遮罩会让用户以为「还在连」，而事实是连接已通、只是没帧；
   而且用户还要能看见自己是在对着黑屏等,而不是在连。 */
.rd-wait-frame {
  position: absolute;
  top: 16px;
  left: 50%;
  z-index: 3;
  display: flex;
  align-items: center;
  gap: 8px;
  max-width: min(92%, 620px);
  padding: 10px 14px;
  transform: translateX(-50%);
  border: 1px solid #ffffff26;
  border-radius: 10px;
  color: #c8d7f0;
  background: #0b1220e6;
  font-size: 13px;
  box-shadow: 0 8px 24px #00000059;
}

.rd-wait-frame-stalled {
  display: grid;
  justify-items: start;
  gap: 8px;
  border-color: #f0a0204d;
  background: #1a1206f2;
}

.rd-wait-frame-stalled strong {
  color: #ffd08a;
  font-size: 14px;
}

.rd-wait-frame-detail {
  color: #c8d7f0;
  font-size: 12.5px;
  line-height: 1.6;
}

.rd-wait-frame-hint {
  color: #93a7c9;
  font-size: 12px;
  line-height: 1.6;
}

.rd-wait-frame-actions {
  display: flex;
  gap: 8px;
  margin-top: 2px;
}

.rd-mask strong {
  font-size: 16px;
}

.rd-mask-detail {
  max-width: 520px;
  color: #93a7c9;
  font-size: 13px;
  line-height: 1.6;
  text-align: center;
}

.rd-mask-hint {
  max-width: 520px;
  padding: 8px 12px;
  border: 1px solid #ffffff1f;
  border-radius: 8px;
  color: #c8d7f0;
  background: #ffffff0d;
  font-size: 12px;
  line-height: 1.6;
  text-align: left;
}

.rd-mask-error strong {
  color: #ffb4b4;
}

.rd-mask-actions {
  display: flex;
  gap: 8px;
  margin-top: 4px;
}

.rd-prompt {
  position: absolute;
  /* 居中而不是贴底：贴底时一旦 stage 高度异常就会顶出可视区（用户实测踩过），
     而且密码是必须回答的阻塞操作，应该在画面正中最显眼的位置。 */
  top: 50%;
  left: 50%;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 12px 14px;
  transform: translate(-50%, -50%);
  border: 1px solid #ffffff26;
  border-radius: 10px;
  color: #e5edff;
  background: #1a2437;
  box-shadow: 0 16px 40px #00000059;
  /* 必须盖过连接遮罩（同一层级的 mask），否则密码框会被「正在连接…」挡住。 */
  z-index: 5;
}

.rd-prompt strong {
  font-size: 13px;
}

.rd-prompt-text {
  display: grid;
  gap: 2px;
}

.rd-prompt-text small {
  color: #93a7c9;
  font-size: 11px;
}

.rd-input {
  width: 200px;
  padding: 6px 9px;
  border: 1px solid #ffffff2e;
  border-radius: 6px;
  color: #e5edff;
  background: #0b1220;
  font-size: 13px;
}

.rd-input::placeholder {
  color: #6b7c99;
}
</style>
