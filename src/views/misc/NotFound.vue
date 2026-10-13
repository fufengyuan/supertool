<template>
  <div class="h-full flex items-center justify-center px-6">
    <div class="text-center max-w-md">
      <div class="text-6xl mb-4 text-base-content/20">404</div>
      <h1 class="text-xl font-semibold mb-2">页面不存在</h1>
      <p class="text-sm text-base-content/60 mb-6 break-all">
        找不到路径
        <code class="px-1.5 py-0.5 rounded bg-base-content/10 font-mono text-xs">{{ path }}</code>
      </p>

      <div class="flex items-center justify-center gap-3">
        <button class="btn btn-primary btn-sm" @click="goHome">返回综合看板</button>
        <button class="btn btn-ghost btn-sm" @click="goBack">返回上一页</button>
      </div>

      <p class="mt-6 text-xs text-base-content/40">
        如果这是从旧书签或旧链接进来的，对应功能可能已改址或下线。
      </p>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import { useRoute, useRouter } from 'vue-router'

// 显示**未匹配的真实路径**，便于用户核对是不是自己打错了
// （显示到路由里的 `:pathMatch(.*)*` 参数，比只写死 "404" 更有用）
const route = useRoute()
const router = useRouter()

const path = computed(() => {
  const p = route.params.pathMatch
  if (Array.isArray(p)) return '/' + p.join('/')
  if (typeof p === 'string' && p) return '/' + p
  return route.fullPath
})

function goHome() {
  router.push('/')
}

function goBack() {
  // 直接进本页时没有历史记录，退回首页而不是留在原地
  if (window.history.length > 1) router.back()
  else router.push('/')
}
</script>
