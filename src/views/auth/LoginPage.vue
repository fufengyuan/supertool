<template>
  <div class="auth-page">
    <div class="auth-card">
      <div class="auth-logo">⚡</div>
      <h1 class="auth-title">SuperTool</h1>
      <p class="auth-subtitle">{{ isLogin ? '登录你的账号' : '创建管理员账号' }}</p>

      <form class="auth-form" @submit.prevent="handleSubmit">
        <div class="form-group">
          <label class="form-label">用户名</label>
          <input
            v-model="form.username"
            type="text"
            class="input input-bordered w-full"
            placeholder="请输入用户名"
            autocomplete="username"
          />
        </div>

        <div class="form-group">
          <label class="form-label">密码</label>
          <input
            v-model="form.password"
            type="password"
            class="input input-bordered w-full"
            placeholder="请输入密码"
            autocomplete="current-password"
          />
        </div>

        <div v-if="!isLogin" class="form-group">
          <label class="form-label">确认密码</label>
          <input
            v-model="form.confirmPassword"
            type="password"
            class="input input-bordered w-full"
            placeholder="请再次输入密码"
            autocomplete="new-password"
          />
        </div>

        <div v-if="error" class="alert alert-error text-sm">
          {{ error }}
        </div>

        <button
          type="submit"
          class="btn btn-primary w-full"
          :disabled="loading"
        >
          <span v-if="loading" class="loading loading-spinner"></span>
          {{ isLogin ? '登录' : '注册' }}
        </button>
      </form>

      <div class="auth-footer">
        <button class="link text-sm" @click="toggleMode">
          {{ isLogin ? '没有账号？注册' : '已有账号？登录' }}
        </button>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, onMounted } from 'vue'
import { useRouter } from 'vue-router'
import { setToken, isTauri } from '@/utils/tauri-api'

const router = useRouter()
const isLogin = ref(true)
const loading = ref(false)
const error = ref('')

const form = ref({
  username: '',
  password: '',
  confirmPassword: '',
})

onMounted(() => {
  // Tauri 模式下不需要登录
  if (isTauri()) {
    router.replace('/')
    return
  }
  // 已登录直接跳首页
  if (localStorage.getItem('supertool_token')) {
    router.replace('/')
  }
  // 检查是否有用户注册过，决定默认显示登录还是注册
  checkHasUsers()
})

async function checkHasUsers() {
  try {
    const res = await fetch('/api/auth/has-users')
    const data = await res.json()
    if (data.hasUsers === false) {
      isLogin.value = false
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
    const data = await res.json()

    if (data.success && data.data?.token) {
      setToken(data.data.token)
      router.replace('/')
    } else {
      error.value = data.error || (isLogin.value ? '登录失败' : '注册失败')
    }
  } catch (e: any) {
    error.value = e.message || '网络错误'
  } finally {
    loading.value = false
  }
}

function toggleMode() {
  isLogin.value = !isLogin.value
  error.value = ''
}
</script>

<style scoped>
.auth-page {
  min-height: 100vh;
  display: flex;
  align-items: center;
  justify-content: center;
  background: linear-gradient(135deg, #667eea 0%, #764ba2 100%);
  padding: 20px;
}

.auth-card {
  background: var(--fallback-b1, oklch(var(--b1)));
  border-radius: 16px;
  padding: 40px 32px;
  width: 100%;
  max-width: 400px;
  box-shadow: 0 20px 60px rgba(0, 0, 0, 0.3);
}

.auth-logo {
  font-size: 48px;
  text-align: center;
  margin-bottom: 8px;
}

.auth-title {
  text-align: center;
  font-size: 24px;
  font-weight: 700;
  margin-bottom: 4px;
}

.auth-subtitle {
  text-align: center;
  font-size: 14px;
  opacity: 0.7;
  margin-bottom: 24px;
}

.auth-form {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.form-group {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.form-label {
  font-size: 13px;
  font-weight: 500;
}

.auth-footer {
  margin-top: 20px;
  text-align: center;
}
</style>
