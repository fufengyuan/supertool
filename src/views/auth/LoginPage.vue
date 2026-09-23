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
          <p class="text-[13px] opacity-60 mt-0.5">{{ isLogin ? '登录以继续' : '创建管理员账号' }}</p>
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

        <div v-if="!isLogin">
          <label class="block text-[12.5px] font-medium opacity-75 mb-1.5">确认密码</label>
          <label class="auth-field">
            <SvgIcon name="key" :size="16" class="shrink-0 opacity-45" />
            <input
              v-model="form.confirmPassword"
              :type="showPassword ? 'text' : 'password'"
              placeholder="请再次输入密码"
              autocomplete="new-password"
              class="auth-input"
            />
          </label>
        </div>

        <div v-if="error" class="alert alert-error text-[13px] py-2.5 rounded-lg">
          <SvgIcon name="x" :size="15" class="shrink-0" />
          <span>{{ error }}</span>
        </div>

        <button type="submit" class="btn btn-primary w-full h-12 text-[15px] tracking-wide mt-1" :disabled="loading">
          <span v-if="loading" class="loading loading-spinner loading-sm"></span>
          <span>{{ loading ? '请稍候…' : (isLogin ? '登 录' : '注 册') }}</span>
        </button>
      </form>

      <div class="mt-5 pt-4 border-t border-base-content/8 text-center text-[13.5px]">
        <template v-if="registerAllowed">
          <span class="opacity-60">{{ isLogin ? '还没有账号？' : '已经有账号了？' }}</span>
          <button class="link link-primary font-semibold no-underline ml-1" @click="toggleMode">
            {{ isLogin ? '立即注册' : '去登录' }}
          </button>
        </template>
        <span v-else class="opacity-60 text-[12.5px]">账号只能在桌面端本机创建</span>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, onMounted } from 'vue'
import { useRouter } from 'vue-router'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import { setToken, isTauri, isLoopbackHost } from '@/utils/tauri-api'
import { useToast } from '../../composables/useToast'

const toast = useToast()

const router = useRouter()
const isLogin = ref(true)
const loading = ref(false)
const error = ref('')
const showPassword = ref(false)
// 注册仅限桌面端本机：非本机环境隐藏注册入口（后端同样会 403 兜底）
const registerAllowed = ref(isLoopbackHost())

const form = ref({
  username: '',
  password: '',
  confirmPassword: '',
})

onMounted(() => {
  if (isTauri()) {
    router.replace('/')
    return
  }
  if (localStorage.getItem('supertool_token')) {
    router.replace('/')
  }
  checkHasUsers()
})

async function checkHasUsers() {
  try {
    const res = await fetch('/api/auth/has-users')
    const data = await res.json()
    const hasUsers = data?.data?.hasUsers ?? data?.hasUsers
    // 后端按真实来源 IP 判定的权威结果（缺失时退回本机 hostname 判定）
    const allowed = data?.data?.registerAllowed
    if (typeof allowed === 'boolean') registerAllowed.value = allowed
    if (hasUsers === false && registerAllowed.value) {
      isLogin.value = false
    }
    // 非本机环境若停在注册态（后端通知不允许注册），回落到登录
    if (!registerAllowed.value && !isLogin.value) {
      isLogin.value = true
    }
  } catch {
    // 接口不通时默认显示登录
  }
}

async function handleSubmit() {
  error.value = ''
  if (!form.value.username || !form.value.password) {
    error.value = '请填写用户名和密码'
    return
  }
  if (!isLogin.value && form.value.password !== form.value.confirmPassword) {
    error.value = '两次密码不一致'
    return
  }

  loading.value = true
  try {
    const endpoint = isLogin.value ? '/api/auth/login' : '/api/auth/register'
    const res = await fetch(endpoint, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        username: form.value.username,
        password: form.value.password,
      }),
    })
    // 非 JSON 响应（网关 502/HTML 错误页等）不吞异常，给出明确提示
    let data: any
    try {
      data = await res.json()
    } catch {
      throw new Error(`服务响应异常（HTTP ${res.status}）`)
    }

    if (data.success && data.data?.token) {
      // 与登录成功同一路径：写 token → 跳主界面（注册接口本身返回 token，自动登录）
      setToken(data.data.token)
      if (!isLogin.value) {
        toast.success('注册成功，已自动登录', 5000)
      }
      router.replace('/')
    } else {
      const msg = data.error || (isLogin.value ? '登录失败' : '注册失败')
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

function toggleMode() {
  if (!registerAllowed.value) return
  isLogin.value = !isLogin.value
  error.value = ''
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
