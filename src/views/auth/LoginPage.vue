<template>
  <div class="auth-page">
    <!-- 背景装饰光斑（daisyUI v5 主题色，tailwind 类） -->
    <div class="auth-blob auth-blob-1" aria-hidden="true"></div>
    <div class="auth-blob auth-blob-2" aria-hidden="true"></div>

    <div class="auth-card">
      <!-- 品牌区 -->
      <div class="flex items-center gap-3.5 mb-6">
        <div class="auth-logo">
          <SvgIcon name="server" :size="28" stroke-width="1.9" />
        </div>
        <div>
          <h1 class="text-xl font-bold leading-tight m-0">SuperTool</h1>
          <p class="text-[13px] opacity-60 mt-0.5">登录以继续</p>
        </div>
      </div>

      <form class="flex flex-col gap-4" @submit.prevent="handleSubmit">
        <div>
          <label class="block text-[12.5px] font-medium opacity-75 mb-1.5">用户名</label>
          <label class="auth-field">
            <SvgIcon name="user" :size="16" class="shrink-0 opacity-45" />
            <input
              v-model="form.username"
              type="text"
              placeholder="请输入用户名"
              autocomplete="username"
              class="auth-input"
            />
          </label>
        </div>

        <div>
          <label class="block text-[12.5px] font-medium opacity-75 mb-1.5">密码</label>
          <label class="auth-field">
            <SvgIcon name="key" :size="16" class="shrink-0 opacity-45" />
            <input
              v-model="form.password"
              :type="showPassword ? 'text' : 'password'"
              placeholder="请输入密码"
              autocomplete="current-password"
              class="auth-input"
            />
            <button
              type="button"
              class="auth-eye"
              :title="showPassword ? '隐藏密码' : '显示密码'"
              @click="showPassword = !showPassword"
            >
              <SvgIcon :name="showPassword ? 'eyeOff' : 'eye'" :size="16" />
            </button>
          </label>
        </div>

        <!-- 二次验证码：仅当服务端回复 totp-required 时出现，
             避免给未启用 TOTP 的用户增加视觉负担 -->
        <div v-if="totpRequired">
          <label class="block text-[12.5px] font-medium opacity-75 mb-1.5">
            二次验证码
            <span class="opacity-60 font-normal">（认证器 App 中的 6 位数字）</span>
          </label>
          <label class="auth-field">
            <SvgIcon name="lock" :size="16" class="shrink-0 opacity-45" />
            <input
              v-model="form.totpCode"
              type="text"
              inputmode="numeric"
              maxlength="12"
              placeholder="6 位动态码，或恢复码"
              autocomplete="one-time-code"
              class="auth-input font-mono tracking-[0.15em]"
              @keyup.enter="handleSubmit"
            />
          </label>
          <p class="text-[11px] opacity-55 mt-1.5">
            手机丢失？直接输入之前保存的恢复码（8 位字母数字）即可登录。
          </p>
        </div>

        <div v-if="error" class="alert alert-error text-[13px] py-2.5 rounded-lg">
          <SvgIcon name="x" :size="15" class="shrink-0" />
          <span>{{ error }}</span>
        </div>

        <button type="submit" class="btn btn-primary w-full h-12 text-[15px] tracking-wide mt-1" :disabled="loading">
          <span v-if="loading" class="loading loading-spinner loading-sm"></span>
          <span>{{ loading ? '请稍候…' : '登 录' }}</span>
        </button>
      </form>

      <div class="mt-5 pt-4 border-t border-base-content/8 text-center text-[13px] opacity-60">
        账号由管理员在「设置 → 账号管理」中创建
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { nextTick, ref, onMounted } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import { setToken, isTauri } from '@/utils/tauri-api'
import { useToast } from '../../composables/useToast'
import { resetSessionProbe } from '@/router'

const toast = useToast()

const router = useRouter()
const route = useRoute()
const loading = ref(false)
const error = ref('')
const showPassword = ref(false)

const form = ref({
  username: '',
  password: '',
  /** 二次验证码（仅在服务端要求时使用）。 */
  totpCode: '',
})

/** 服务端是否要求二次验证（由登录响应里的 `code: "totp-required"` 决定）。 */
const totpRequired = ref(false)

onMounted(async () => {
  if (isTauri()) {
    router.replace('/')
    return
  }
  if (localStorage.getItem('supertool_token')) {
    router.replace('/')
    return
  }
  // Cookie 模式下 JS 读不到凭据，只能问后端是否已登录；
  // 否则已登录用户仍会停在登录页（点进去才发现本来就登录着）。
  try {
    const res = await fetch('/api/auth/me', { credentials: 'same-origin' })
    if (res.ok) {
      router.replace('/')
      return
    }
  } catch {
    // 网络异常不阻断：让用户手动登录，失败时上方会给出提示
  }
})

/** 登录（**没有注册**：HTTP 注册端点已删除，账号由管理员在设置页维护） */
/**
 * 组装二次验证字段。
 *
 * **自动区分动态码与恢复码**：两者都是让用户直接粘贴的短串，不该让用户先选类型。
 * 判定规则：**纯 6 位数字 → 动态码；否则 → 恢复码**。
 * （恢复码是 8 位 Base32 字母数字，含字母，天然与 6 位数字区分开。）
 *
 * 之前只发 `totpCode`：用户输恢复码会被当成动态码校验而必然失败 ——
 * 那等于把"手机丢失时的救命通道"做成了死路。
 */
function totpPayload(): Record<string, string> {
  if (!totpRequired.value) { return {} }
  const raw = form.value.totpCode.trim()
  if (!raw) { return {} }
  return /^\d{6}$/.test(raw) ? { totpCode: raw } : { recoveryCode: raw }
}

async function handleSubmit() {
  error.value = ''
  if (!form.value.username || !form.value.password) {
    error.value = '请填写用户名和密码'
    return
  }

  loading.value = true
  try {
    const res = await fetch('/api/auth/login', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      // 认证 Cookie 由响应下发，浏览器自动存储（JS 读不到 → 防 XSS 窃取）
      credentials: 'same-origin',
      body: JSON.stringify({
        username: form.value.username,
        password: form.value.password,
        // 未要求二次验证时不发送该字段（保持与旧后端兼容）
        ...totpPayload(),
      }),
    })
    // 非 JSON 响应（网关 502/HTML 错误页等）不吞异常，给出明确提示
    let data: any
    try {
      data = await res.json()
    } catch {
      throw new Error(`服务响应异常（HTTP ${res.status}）`)
    }
    // HTTP 层失败（如 401「用户名或密码错误」）：错误提示优先取后端文案，
    // 且**必须带真实状态码** —— 后端返回 JSON 时 res.json() 是成功的，
    // 只靠 try/catch 兜底会把非 2xx 静默当作成功解析继续往下走，文案变得不可信。
    if (!res.ok) {
      // 服务端要求二次验证：切换到验证码输入态而不是抛错 ——
      // 这不是"失败"，是登录流程的第二阶段。同时把密码框里已输入的密码保留，
      // 用户只需补验证码再提交。
      if (data?.code === 'totp-required') {
        totpRequired.value = true
        error.value = data?.error || '请输入二次验证码'
        // 聚焦到刚出现的输入框（下一个 tick 等 DOM 渲染完）
        await nextTick()
        ;(document.querySelector('input[autocomplete="one-time-code"]') as HTMLInputElement | null)?.focus()
        return
      }
      throw new Error(data?.error || `请求失败（HTTP ${res.status}）`)
    }

    if (data.success) {
      // 认证已由后端写入 httpOnly Cookie（浏览器自动保管，JS 无法读取）。
      // **绝不把响应体里的 token 写进 localStorage** —— 那是 XSS 的主要窃取目标，
      // 存进去等于让本次改造白做（Cookie 防住的，localStorage 又漏出来）。
      setToken(null)
      resetSessionProbe()
      // 版本错配兜底：若连的是**未升级的旧后端**（不下发 Cookie），此时没有任何
      // 可用凭据，界面会立刻 401。探测一次，实在没有才退回 localStorage 方案
      // （旧后端下这是唯一能用的认证方式，安全收益让位于可用性）。
      const cookieWorks = await fetch('/api/auth/me', { credentials: 'same-origin' })
        .then((r) => r.ok)
        .catch(() => false)
      if (!cookieWorks && data.data?.token) {
        setToken(data.data.token)
      }
      router.replace(typeof route.query.redirect === 'string' ? route.query.redirect : '/')
    } else {
      const msg = data.error || '登录失败'
      error.value = msg
      // 行内 alert + toast 双通道，10s 不至于一闪而过看不到
      toast.error(msg, 10000)
    }
  } catch (e: any) {
    const msg = e.message || '网络错误'
    error.value = msg
    toast.error(msg, 10000)
  } finally {
    loading.value = false
  }
}
</script>

<style scoped>
.auth-page {
  position: relative;
  min-height: 100vh;
  min-height: 100dvh;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 24px 20px;
  padding-bottom: calc(24px + env(safe-area-inset-bottom, 0px));
  background: linear-gradient(160deg,
    color-mix(in oklab, var(--color-primary) 8%, var(--color-base-100)),
    var(--color-base-100) 42%);
  overflow: hidden;
}

/* 背景装饰光斑 */
.auth-blob {
  position: absolute;
  border-radius: 50%;
  filter: blur(72px);
  pointer-events: none;
}
.auth-blob-1 {
  width: 300px;
  height: 300px;
  top: -110px;
  right: -70px;
  background: var(--color-primary);
  opacity: 0.22;
}
.auth-blob-2 {
  width: 260px;
  height: 260px;
  bottom: -90px;
  left: -80px;
  background: var(--color-secondary, var(--color-primary));
  opacity: 0.14;
}

.auth-card {
  position: relative;
  z-index: 1;
  width: 100%;
  max-width: 400px;
  padding: 30px 26px 22px;
  border-radius: 20px;
  background: var(--color-base-100);
  border: 1px solid color-mix(in oklab, var(--color-base-content) 8%, transparent);
  box-shadow: 0 16px 44px -14px rgba(0, 0, 0, 0.22), 0 2px 8px -3px rgba(0, 0, 0, 0.08);
}

/* 品牌 logo */
.auth-logo {
  flex-shrink: 0;
  width: 50px;
  height: 50px;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 14px;
  color: var(--color-primary-content);
  background: linear-gradient(135deg, var(--color-primary), color-mix(in oklab, var(--color-primary) 68%, black));
  box-shadow: 0 8px 18px -6px color-mix(in oklab, var(--color-primary) 60%, transparent);
}

/* 输入框容器 */
.auth-field {
  display: flex;
  align-items: center;
  gap: 9px;
  height: 46px;
  padding: 0 13px;
  border-radius: 11px;
  background: var(--color-base-200);
  border: 1.5px solid transparent;
  transition: border-color 0.16s, background 0.16s;
  cursor: text;
}
.auth-field:focus-within {
  border-color: var(--color-primary);
  background: var(--color-base-100);
}
.auth-input {
  flex: 1;
  min-width: 0;
  height: 100%;
  border: none;
  outline: none;
  background: transparent;
  font-size: 16px; /* iOS 聚焦防缩放 */
  color: var(--color-base-content);
}
.auth-input::placeholder {
  color: color-mix(in oklab, var(--color-base-content) 42%, transparent);
}

/* 密码可见切换 */
.auth-eye {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 30px;
  height: 30px;
  border-radius: 8px;
  opacity: 0.5;
  background: transparent;
  border: none;
  cursor: pointer;
  color: inherit;
  transition: opacity 0.15s, background 0.15s;
}
.auth-eye:hover {
  opacity: 0.9;
  background: color-mix(in oklab, var(--color-base-content) 10%, transparent);
}

/* 移动端微调 */
@media (max-width: 420px) {
  .auth-card {
    padding: 26px 20px 20px;
    border-radius: 18px;
  }
  .auth-logo {
    width: 46px;
    height: 46px;
    border-radius: 12px;
  }
}
</style>
