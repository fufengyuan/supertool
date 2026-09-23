<template>
  <div class="min-h-screen flex items-center justify-center bg-base-200 p-6">
    <div class="w-full max-w-md bg-base-100 border border-base-content/10 rounded-2xl p-7 shadow-xl">
      <div class="flex items-center gap-2 mb-3">
        <SvgIcon name="shield" size="20" />
        <h1 class="text-lg font-bold m-0">此设备尚未配对</h1>
      </div>

      <p class="text-sm text-base-content/70 leading-relaxed mb-4">
        SuperTool 未在本设备上配对，因此看不到任何数据。请在已登录的<b>本机 SuperTool</b> 中打开
        「设置 → 远程访问」，扫描二维码，或手动粘贴配对令牌。
      </p>

      <ol class="text-sm text-base-content/70 leading-loose mb-5 pl-5 list-decimal">
        <li>在本机打开 SuperTool → 设置 → 远程访问</li>
        <li>点击「生成二维码」</li>
        <li>用本设备扫码，或复制配对链接在本设备打开</li>
      </ol>

      <!-- 手动粘贴令牌入口 -->
      <label for="pair-token" class="block text-xs font-semibold text-base-content/70 mb-1">
        配对令牌
      </label>
      <input
        id="pair-token"
        v-model="token"
        type="text"
        inputmode="text"
        autocomplete="off"
        autocapitalize="off"
        spellcheck="false"
        class="input input-bordered w-full font-mono text-base"
        placeholder="粘贴配对令牌"
        @keyup.enter="submit"
      />
      <button
        class="btn btn-primary w-full min-h-11 mt-3"
        :disabled="!token.trim()"
        @click="submit"
      >
        配对
      </button>

      <div
        v-if="error"
        class="mt-3 px-3 py-2 rounded-md text-xs border bg-error/10 text-error border-error/30"
      >
        {{ error }}
      </div>

      <!-- 从二维码链接进入时自动配对（携带 ?t= 参数） -->
      <div v-if="autoPairing" class="mt-3 text-xs text-base-content/60 text-center">
        正在配对，请稍候...
      </div>

      <div class="mt-5 pt-4 border-t border-base-content/10 text-[11px] text-base-content/50 leading-relaxed">
        <b class="text-warning">配对设备拥有完全控制权。</b>只配对你自己的设备。
        <br />
        <span class="opacity-80">
          This device is not paired yet. Scan the QR code in SuperTool → Settings → Remote Access,
          or paste a pairing token above.
        </span>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import SvgIcon from '@/components/ui/SvgIcon.vue'
import { onMounted, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'

const route = useRoute()
const router = useRouter()
const token = ref('')
const error = ref('')
const autoPairing = ref(false)

/**
 * 跳转到配对接受端点（服务端换设备会话 Cookie），成功后 303 回到 `/`。
 *
 * 注意：这里是**整页导航**而不是 SPA 路由跳转——配对链路需要服务端下发
 * Set-Cookie 并交付应用壳，走前端路由拿不到这些。
 */
function accept(t: string) {
  location.href = `/pair/accept?t=${encodeURIComponent(t)}`
}

function submit() {
  const t = token.value.trim()
  if (!t) {
    error.value = '请输入配对令牌'
    return
  }
  error.value = ''
  accept(t)
}

onMounted(() => {
  // 二维码链接形如 /pair/accept?t=xxx，会被服务端直接处理；
  // 但若用户把 `?t=` 带到了前端路由（如手动刷新到 /pair 带参），这里兜底自动配对。
  const t = (route.query.t || route.query.pair || route.query.token) as string | undefined
  if (t && t.trim()) {
    autoPairing.value = true
    accept(t.trim())
    return
  }
  // 完全无 token：留在本页展示指引
  void router
})
</script>
