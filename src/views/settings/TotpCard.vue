<template>
  <div class="bg-base-100 border border-base-content/10 rounded-xl p-5">
    <h3 class="flex items-center gap-2 text-sm font-semibold text-base-content m-0 mb-1">
      <SvgIcon name="lock" size="16" class="text-primary" />
      登录二次验证（TOTP）
      <span v-if="status?.enabled" class="badge badge-success badge-xs ml-1">已启用</span>
    </h3>
    <p class="text-xs text-base-content/50 mb-4 leading-relaxed">
      启用后，登录时需要额外输入认证器 App（如 Google Authenticator、1Password）生成的 6 位动态码。
      即使密码泄露，攻击者也无法登录。公网暴露的运维工具强烈建议开启。
    </p>

    <!-- 未启用：绑定流程 -->
    <template v-if="!status?.enabled">
      <div v-if="!setupData" class="flex flex-col gap-3">
        <button class="btn btn-primary btn-sm self-start" :disabled="busy" @click="startSetup">
          启用二次验证
        </button>
        <p v-if="status?.recoveryCodesLeft" class="text-[11px] text-base-content/40">
          上次绑定的恢复码还剩 {{ status.recoveryCodesLeft }} 个
        </p>
      </div>

      <!-- 扫码 + 确认 -->
      <div v-else class="flex flex-col gap-4">
        <div class="flex flex-col md:flex-row gap-4">
          <!-- 二维码：用 otpauth 链接生成（不依赖外部服务） -->
          <div class="shrink-0">
            <canvas ref="qrCanvas" class="w-[160px] h-[160px] rounded-lg border border-base-content/10"></canvas>
          </div>
          <div class="flex flex-col gap-2 text-xs">
            <p class="font-medium">1. 用认证器 App 扫描左侧二维码</p>
            <p class="text-base-content/60">或手动输入以下密钥：</p>
            <code class="px-2 py-1 bg-base-200 rounded font-mono text-[11px] break-all select-all">{{ setupData.secret }}</code>
            <p class="font-medium mt-1">2. 输入 App 显示的 6 位动态码完成绑定</p>
            <div class="flex items-center gap-2">
              <input
                v-model="confirmCode"
                class="input input-bordered input-sm w-[130px] font-mono text-center tracking-[0.2em]"
                placeholder="000000"
                maxlength="6"
                inputmode="numeric"
                @keyup.enter="confirmEnable"
              />
              <button class="btn btn-primary btn-sm" :disabled="busy || confirmCode.length !== 6" @click="confirmEnable">
                确认绑定
              </button>
              <button class="btn btn-ghost btn-sm" :disabled="busy" @click="cancelSetup">取消</button>
            </div>
          </div>
        </div>
      </div>
    </template>

    <!-- 已启用：状态 + 恢复码 + 关闭 -->
    <template v-else>
      <div class="flex flex-col gap-3">
        <div class="flex flex-wrap items-center gap-3 text-xs text-base-content/70">
          <span>绑定时间：{{ status?.createdAt || '—' }}</span>
          <span>最近使用：{{ status?.lastUsedAt || '从未' }}</span>
          <span :class="status?.recoveryCodesLeft ? '' : 'text-warning'">
            恢复码剩余：{{ status?.recoveryCodesLeft ?? 0 }}
          </span>
        </div>

        <!-- 恢复码展示（生成后仅此一次可见） -->
        <div v-if="newRecoveryCodes.length" class="border border-warning/40 bg-warning/5 rounded-lg p-3">
          <p class="text-xs font-medium text-warning mb-2">
            请立即抄录这些恢复码 —— 仅显示这一次。手机丢失时用它登录。
          </p>
          <div class="grid grid-cols-2 md:grid-cols-4 gap-1.5 font-mono text-[11px]">
            <code v-for="c in newRecoveryCodes" :key="c" class="px-2 py-1 bg-base-100 rounded select-all">{{ c }}</code>
          </div>
        </div>

        <div class="flex flex-wrap gap-2">
          <button class="btn btn-ghost btn-xs" :disabled="busy" @click="regenRecovery">
            重新生成恢复码
          </button>
          <button class="btn btn-ghost btn-xs text-error" :disabled="busy" @click="showDisable = !showDisable">
            {{ showDisable ? '取消' : '关闭二次验证' }}
          </button>
        </div>

        <!-- 关闭需要密码 + 验证码 -->
        <div v-if="showDisable" class="border border-error/30 rounded-lg p-3 flex flex-col gap-2">
          <p class="text-xs text-base-content/60">
            关闭会降低账号安全性。需验证身份：
          </p>
          <!-- 用户**自己**的账号密码：给 current-password，密码管理器可正常填充 -->
          <input
            v-model="disablePassword"
            type="password"
            name="current-password"
            autocomplete="current-password"
            class="input input-bordered input-sm w-full max-w-[240px]"
            placeholder="当前密码"
          />
          <!-- 一次性验证码：one-time-code 让系统自动读取短信/验证器；
               inputmode=numeric 在移动端弹数字键盘 -->
          <input
            v-model="disableCode"
            name="totp-code"
            autocomplete="one-time-code"
            inputmode="numeric"
            class="input input-bordered input-sm w-full max-w-[240px] font-mono"
            placeholder="动态码或恢复码"
          />
          <button
            class="btn btn-error btn-sm self-start"
            :disabled="busy || !disablePassword || !disableCode"
            @click="doDisable"
          >
            确认关闭
          </button>
        </div>
      </div>
    </template>

    <!-- 统一消息条 -->
    <p v-if="message" class="mt-3 text-xs" :class="messageType === 'error' ? 'text-error' : 'text-success'">
      {{ message }}
    </p>
  </div>
</template>

<script setup lang="ts">
/**
 * 登录二次验证（TOTP）绑定卡片。
 *
 * 交互要点：
 * - 两步绑定（生成密钥 → 验证一次动态码才启用）：避免用户扫了个坏码后
 *   直接进入「已启用但进不去」的死状态
 * - 恢复码生成后**仅显示一次**，界面明确要求抄录
 * - 关闭需密码 + 动态码/恢复码：防止会话被劫持后永久移除二次保护
 */
import { nextTick, onMounted, ref } from 'vue'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import { getTauriAPI } from '../../utils/tauri-api'
import qrcode from 'qrcode-generator'

interface TotpStatus {
  enabled: boolean
  createdAt?: string | null
  lastUsedAt?: string | null
  recoveryCodesLeft: number
}

const status = ref<TotpStatus | null>(null)
const busy = ref(false)
const message = ref('')
const messageType = ref<'success' | 'error'>('success')

/** setup 阶段的待绑定数据（密钥 + otpauth 链接）。 */
const setupData = ref<{ secret: string; otpauthUrl: string } | null>(null)
const confirmCode = ref('')
const qrCanvas = ref<HTMLCanvasElement | null>(null)

/** 新生成的恢复码（仅本次可见）。 */
const newRecoveryCodes = ref<string[]>([])

const showDisable = ref(false)
const disablePassword = ref('')
const disableCode = ref('')

function notify(msg: string, type: 'success' | 'error' = 'success') {
  message.value = msg
  messageType.value = type
}

async function loadStatus() {
  try {
    const res = await getTauriAPI().totpStatus()
    if (res?.success && res.data) {
      status.value = res.data as TotpStatus
    }
  } catch (e) {
    console.warn('[TOTP] 读取状态失败:', e)
  }
}

async function startSetup() {
  busy.value = true
  message.value = ''
  try {
    const res = await getTauriAPI().totpSetup()
    if (!res?.success || !res.data) {
      notify(res?.error || '生成失败', 'error')
      return
    }
    setupData.value = res.data
    confirmCode.value = ''
    // 本地渲染二维码：**绝不把 otpauth 链接发给第三方服务**（那等于泄露 TOTP 密钥）。
    // 用项目已内置的 qrcode-generator（配对二维码也用它，无新依赖）。
    await nextTick()
    renderQr(res.data.otpauthUrl)
  } catch (e) {
    notify(`生成失败：${e instanceof Error ? e.message : String(e)}`, 'error')
  } finally {
    busy.value = false
  }
}

/** 把 otpauth 链接画到 canvas（纯本地，不联网）。 */
function renderQr(text: string) {
  const canvas = qrCanvas.value
  if (!canvas) { return }
  const size = 160
  const margin = 8
  // 字号自适应：链接较长时用低纠错等级换取更少的模块数（仍可扫）
  const code = qrcode(0, 'M')
  code.addData(text)
  code.make()
  const count = code.getModuleCount()
  const cell = Math.max(1, Math.floor((size - margin * 2) / count))
  const realSize = cell * count + margin * 2
  canvas.width = realSize
  canvas.height = realSize
  const ctx = canvas.getContext('2d')
  if (!ctx) { return }
  ctx.fillStyle = '#ffffff'
  ctx.fillRect(0, 0, realSize, realSize)
  ctx.fillStyle = '#000000'
  for (let r = 0; r < count; r++) {
    for (let c = 0; c < count; c++) {
      if (code.isDark(r, c)) {
        ctx.fillRect(margin + c * cell, margin + r * cell, cell, cell)
      }
    }
  }
}

async function confirmEnable() {
  if (!setupData.value || confirmCode.value.length !== 6) { return }
  busy.value = true
  message.value = ''
  try {
    const res = await getTauriAPI().totpEnable(confirmCode.value.trim())
    if (!res?.success) {
      notify(res?.error || '验证码不正确', 'error')
      return
    }
    newRecoveryCodes.value = res.data?.recoveryCodes ?? []
    setupData.value = null
    confirmCode.value = ''
    notify('二次验证已启用')
    await loadStatus()
  } catch (e) {
    notify(`启用失败：${e instanceof Error ? e.message : String(e)}`, 'error')
  } finally {
    busy.value = false
  }
}

function cancelSetup() {
  setupData.value = null
  confirmCode.value = ''
  message.value = ''
}

async function regenRecovery() {
  busy.value = true
  message.value = ''
  try {
    const res = await getTauriAPI().totpRegenRecovery(disablePassword.value, disableCode.value)
    if (!res?.success) {
      notify(res?.error || '操作失败（需先填写下方密码与验证码）', 'error')
      showDisable.value = true
      return
    }
    newRecoveryCodes.value = res.data?.recoveryCodes ?? []
    notify('恢复码已重新生成')
    await loadStatus()
  } catch (e) {
    notify(`操作失败：${e instanceof Error ? e.message : String(e)}`, 'error')
  } finally {
    busy.value = false
  }
}

async function doDisable() {
  busy.value = true
  message.value = ''
  try {
    const res = await getTauriAPI().totpDisable(disablePassword.value, disableCode.value)
    if (!res?.success) {
      notify(res?.error || '关闭失败', 'error')
      return
    }
    showDisable.value = false
    disablePassword.value = ''
    disableCode.value = ''
    newRecoveryCodes.value = []
    notify('二次验证已关闭')
    await loadStatus()
  } catch (e) {
    notify(`关闭失败：${e instanceof Error ? e.message : String(e)}`, 'error')
  } finally {
    busy.value = false
  }
}

onMounted(loadStatus)
</script>
