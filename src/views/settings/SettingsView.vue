<template>
  <div class="w-full">
    <!-- Header -->
    <PageHeader :title="t('settings.title')" eyebrow="偏好" :subtitle="t('settings.description')" />

    <!-- Tabs -->
    <div class="tabs tabs-bordered mb-6">
      <button class="tab tab-bordered tab-sm flex items-center gap-1"
        :class="tab === 'general' ? 'tab-active' : ''"
        @click="tab = 'general'">
        <SvgIcon name="settings" size="16" />
        <span>{{ t('settings.tabs.general') }}</span>
      </button>
      <button class="tab tab-bordered tab-sm flex items-center gap-1"
        :class="tab === 'notifications' ? 'tab-active' : ''"
        @click="tab = 'notifications'">
        <SvgIcon name="bell" size="16" />
        <span>{{ t('settings.tabs.notifications') }}</span>
      </button>
      <button class="tab tab-bordered tab-sm flex items-center gap-1"
        :class="tab === 'shortcuts' ? 'tab-active' : ''"
        @click="tab = 'shortcuts'">
        <SvgIcon name="keyboard" size="16" />
        <span>{{ t('settings.tabs.shortcuts') }}</span>
      </button>
      <button class="tab tab-bordered tab-sm flex items-center gap-1"
        :class="tab === 'ai' ? 'tab-active' : ''"
        @click="tab = 'ai'">
        <SvgIcon name="sparkles" size="16" />
        <span>AI 模型</span>
      </button>
      <!-- 数据与维护：【桌面端独占】。其面板依赖的命令在 web dispatch 里都没有
           （备份 export_data / import_json / set_auto_backup、密钥 get_encryption_key /
           rotate_encryption_key、审计 audit_list、数据目录 get/set_data_dir）。
           Web 端渲染出来会挂满内部错误（如「读取密钥失败: Web 端暂未实现命令:
           get_encryption_key」），故整块不渲染。 -->
      <button v-if="isDesktop" class="tab tab-bordered tab-sm flex items-center gap-1"
        :class="tab === 'data' ? 'tab-active' : ''"
        @click="tab = 'data'">
        <SvgIcon name="download" size="16" />
        <span>数据与维护</span>
      </button>
      <button class="tab tab-bordered tab-sm flex items-center gap-1"
        :class="tab === 'remote' ? 'tab-active' : ''"
        @click="tab = 'remote'">
        <SvgIcon name="globe" size="16" />
        <span>远程访问</span>
      </button>
      <!-- 账号管理：【桌面端独占】功能，Web 端（浏览器/公网）完全不渲染（后端 API 另有来源校验兜底） -->
      <button v-if="canManageAccounts" class="tab tab-bordered tab-sm flex items-center gap-1"
        :class="tab === 'accounts' ? 'tab-active' : ''"
        @click="tab = 'accounts'">
        <SvgIcon name="user" size="16" />
        <span>账号管理</span>
      </button>
      <button class="tab tab-bordered tab-sm flex items-center gap-1"
        :class="tab === 'about' ? 'tab-active' : ''"
        @click="tab = 'about'">
        <SvgIcon name="info" size="16" />
        <span>{{ t('settings.tabs.about') }}</span>
      </button>
    </div>

    <!-- ==================== AI Model Tab ==================== -->
    <AiModelSettings v-if="tab === 'ai'" />

    <!-- ==================== General Tab ==================== -->
    <div v-if="tab === 'general'" class="space-y-4">
      <!-- Theme -->
      <div class="bg-base-100 border border-base-content/10 rounded-xl p-5">
        <h2 class="flex items-center gap-2 text-base font-semibold text-base-content m-0 mb-4">
          <SvgIcon name="sun" size="16" />
          {{ t('settings.theme') }}
        </h2>
        <div class="flex flex-col gap-3">
          <span class="text-sm font-medium text-base-content/70">{{ t('settings.currentTheme') }}</span>
          <!-- 主题选择器：色板 + 名称，点选即生效（7 套风格） -->
          <div class="grid grid-cols-2 sm:grid-cols-3 xl:grid-cols-4 gap-2.5">
            <button
              v-for="opt in themeOptions"
              :key="opt.value"
              class="flex items-center gap-2.5 rounded-lg border p-2 text-left transition-all duration-150"
              :class="settingsStore.theme === opt.value
                ? 'border-primary bg-primary/10 shadow-[0_0_0_1px_var(--color-primary)]'
                : 'border-base-content/10 hover:border-primary/40 hover:bg-base-content/5'"
              :title="t(opt.label)"
              @click="setTheme(opt.value)"
            >
              <span class="flex h-9 w-12 shrink-0 overflow-hidden rounded-md border border-base-content/15">
                <span class="flex-1" :style="{ background: opt.colors[0] }"></span>
                <span class="w-2.5" :style="{ background: opt.colors[1] }"></span>
                <span class="w-2.5" :style="{ background: opt.colors[2] }"></span>
              </span>
              <span class="min-w-0 flex-1 text-xs font-medium truncate">{{ t(opt.label) }}</span>
              <SvgIcon v-if="settingsStore.theme === opt.value" name="check" :size="13" class="shrink-0 text-primary" />
            </button>
          </div>
        </div>
      </div>

      <!-- Language -->
      <div class="bg-base-100 border border-base-content/10 rounded-xl p-5">
        <h2 class="flex items-center gap-2 text-base font-semibold text-base-content m-0 mb-4">
          <SvgIcon name="globe" size="16" />
          {{ t('settings.language') }}
        </h2>
        <div class="flex items-center justify-between">
          <span class="text-sm font-medium text-base-content/70">{{ t('settings.selectLanguage') }}</span>
          <select class="select select-bordered select-sm w-40" :value="settingsStore.language" @change="handleLanguageChange">
            <option value="zh-CN">中文</option>
            <option value="en-US">English</option>
          </select>
        </div>
      </div>

      <!-- Account（Web 模式：登录用户信息 + 退出登录） -->
      <div v-if="webUser" class="bg-base-100 border border-base-content/10 rounded-xl p-5">
        <h2 class="flex items-center gap-2 text-base font-semibold text-base-content m-0 mb-4">
          <SvgIcon name="user" size="16" />
          账户
        </h2>
        <div class="flex items-center justify-between">
          <div class="flex items-center gap-3 min-w-0">
            <div class="w-9 h-9 rounded-full bg-primary/20 flex items-center justify-center text-primary font-bold shrink-0">
              {{ webUser.username?.[0]?.toUpperCase() || 'U' }}
            </div>
            <div class="min-w-0">
              <div class="text-sm font-medium truncate">{{ webUser.username }}</div>
              <div class="text-xs text-base-content/60">{{ webUser.role === 'admin' ? '管理员' : '普通用户' }}</div>
            </div>
          </div>
          <button class="btn btn-ghost btn-sm text-error" @click="webLogout">退出登录</button>
        </div>
      </div>
    </div>

    <!-- ==================== Notifications Tab ==================== -->
    <div v-if="tab === 'notifications'">
      <NotificationSettings compact />
    </div>

    <!-- ==================== Shortcuts Tab ==================== -->
    <div v-if="tab === 'shortcuts'">
      <ShortcutSettings />
    </div>

    <!-- ==================== 数据与维护 Tab（原独立菜单页合并：备份/磁盘清理/审计） ==================== -->
    <div v-if="tab === 'data' && isDesktop" class="space-y-4">
      <div class="bg-base-100 border border-base-content/10 rounded-xl p-5">
        <DataBackup />
      </div>
      <EncryptionKeyCard />
      <!-- 磁盘清理**只在桌面端展示**，但它的原因已经变了，别照旧注释理解：

           · 旧事实（写这段注释时）：这 8 个命令在 web dispatch 里**一个都没有**，
             所以"后端不可达"天然成立，隐藏只是防止顶部挂红色内部错误
             （「…Web 端暂未实现命令: get_cache_paths」会泄露内部命令名）。

           · 现在的状态（2026-10-15）：为做能力对齐，这些命令**已全部注册进 Web**，
             所以「未实现的命令不会被执行」这句**不再成立**。
             继续隐藏 UI 的理由也变了 —— 不是因为不可达，而是因为：
             **磁盘清理操作的是「运行 webserver 的那台机器」的磁盘**，
             不是浏览器用户自己的机器；把它暴露给 Web 用户等于让他们
             去清理服务器宿主的磁盘，语义上就不该出现在远程界面里。

           · ★ 因此真正的边界现在必须在后端：
             `webserver/src/security.rs::requires_admin` 已把
             `delete_items` / `clean_temp_dir` 纳入 admin-only
             （只读的 scan_*/get_* 与作用于用户自己远程服务器的
             delete_sftp_file / clean_nginx_www_dir 刻意不拦，避免过度拦截）。
             **UI 隐藏 ≠ 访问控制** —— 非管理员仍可直接 POST /api/invoke，
             所以不要靠 `v-if` 当安全手段。 -->
      <!-- 局域网/消息文件占用：同样**只在桌面端**展示。
           理由与下面 DiskCleaner 一致：操作的是「这台机器」的磁盘。
           而且这两个命令（lan_get_storage_usage / lan_cleanup_storage）
           **刻意没有注册进 Web dispatch**（见 webserver/src/security.rs 的
           `lan_storage_commands_stay_unreachable_from_web` 反向断言）——
           远程请求不能触发本机文件删除。 -->
      <div v-if="isDesktop" class="bg-base-100 border border-base-content/10 rounded-xl p-5">
        <LanStorageSettings />
      </div>
      <div v-if="isDesktop" class="bg-base-100 border border-base-content/10 rounded-xl p-5">
        <DiskCleaner />
      </div>
      <div class="bg-base-100 border border-base-content/10 rounded-xl p-0 overflow-hidden">
        <AuditView />
      </div>
    </div>

    <!-- ==================== 远程访问 Tab ==================== -->
    <div v-if="tab === 'remote'" class="space-y-4">
      <RemoteAccessCard />
      <!-- 登录二次验证：与远程访问同属「公网暴露面」的安全加固，放同页便于一起配置 -->
      <TotpCard />
    </div>

    <!-- ==================== 账号管理 Tab（桌面端独占；Web 端不渲染） ==================== -->
    <AccountManagementCard v-if="tab === 'accounts' && canManageAccounts" />

    <!-- ==================== About Tab ==================== -->
    <div v-if="tab === 'about'" class="space-y-4">
      <div class="bg-base-100 border border-base-content/10 rounded-xl p-5">
        <h2 class="flex items-center gap-2 text-base font-semibold text-base-content m-0 mb-4">
          <SvgIcon name="info" size="16" />
          {{ t('settings.aboutTitle') }}
        </h2>
        <div class="flex flex-col gap-3 text-sm">
          <div class="flex items-center justify-between">
            <span class="text-base-content/70">{{ t('settings.appVersion') }}</span>
            <span class="font-mono text-xs">{{ appVersion || '-' }}</span>
          </div>
          <div class="flex items-center justify-between">
            <span class="text-base-content/70">{{ t('settings.dataDirectory') }}</span>
            <code class="text-xs bg-base-200 px-2 py-1 rounded truncate max-w-[280px]">{{ dataDir || '-' }}</code>
          </div>
        </div>
      </div>

      <!-- Tech Stack -->
      <div class="bg-base-100 border border-base-content/10 rounded-xl p-5">
        <h2 class="flex items-center gap-2 text-base font-semibold text-base-content m-0 mb-3">
          <SvgIcon name="code" size="16" />
          {{ t('settings.techStack') }}
        </h2>
        <div class="flex flex-wrap gap-2">
          <span class="badge badge-outline badge-sm">Tauri</span>
          <span class="badge badge-outline badge-sm">Rust</span>
          <span class="badge badge-outline badge-sm">Vue 3</span>
          <span class="badge badge-outline badge-sm">TypeScript</span>
          <span class="badge badge-outline badge-sm">SQLite</span>
          <span class="badge badge-outline badge-sm">Tailwind CSS</span>
          <span class="badge badge-outline badge-sm">daisyUI</span>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'SettingsView' })
import SvgIcon from '@/components/ui/SvgIcon.vue'
import PageHeader from '@/components/ui/PageHeader.vue'
import NotificationSettings from './NotificationSettings.vue'
import ShortcutSettings from './ShortcutSettings.vue'
import AiModelSettings from './AiModelSettings.vue'
import DataBackup from '@/views/backup/DataBackup.vue'
import EncryptionKeyCard from './EncryptionKeyCard.vue'
import RemoteAccessCard from './RemoteAccessCard.vue'
import TotpCard from './TotpCard.vue'
import AccountManagementCard from './AccountManagementCard.vue'
import DiskCleaner from '@/components/DiskCleaner.vue'
import LanStorageSettings from '@/views/settings/LanStorageSettings.vue'
import AuditView from '@/views/audit/AuditView.vue'
import { ref, computed, watch, onMounted } from 'vue'
import { useI18n } from 'vue-i18n'
import { useSettingsStore, type ThemeName } from '@/utils/settings'
import { useRoute, useRouter } from 'vue-router'
import { useTheme } from '@/utils/theme'
import { useLanguage } from '@/utils/i18n'
import { getTauriAPI, isTauri, setToken } from '@/utils/tauri-api'
import { appConfigDir } from '@tauri-apps/api/path'

const route = useRoute()

const { t } = useI18n()
const settingsStore = useSettingsStore()
const { setTheme } = useTheme()
// 主题清单：与 src/styles.css 的 daisyUI 主题声明、ThemeName 必须一致。
// colors = [底色, 主色, 辅色]，仅用于选择器色板预览，不做运行时取色。
const themeOptions: {
  value: ThemeName
  label: string
  colors: [string, string, string]
}[] = [
  { value: 'supertool', label: 'settings.themes.supertool', colors: ['#0b1220', '#4f9cf9', '#8b5cf6'] },
  { value: 'cyber', label: 'settings.themes.cyber', colors: ['#0b0614', '#ff2ea6', '#22d3ee'] },
  { value: 'obsidian', label: 'settings.themes.obsidian', colors: ['#0b0b0d', '#f5b942', '#f97316'] },
  { value: 'ocean', label: 'settings.themes.ocean', colors: ['#0a1a1f', '#2dd4bf', '#38bdf8'] },
  { value: 'aurora', label: 'settings.themes.aurora', colors: ['#f5f8fc', '#0ea5e9', '#7c3aed'] },
  { value: 'daylight', label: 'settings.themes.daylight', colors: ['#fcfdff', '#4f46e5', '#0ea5e9'] },
  { value: 'sand', label: 'settings.themes.sand', colors: ['#faf6ee', '#b45309', '#0f766e'] },
  { value: 'mist', label: 'settings.themes.mist', colors: ['#f6fbf9', '#0f766e', '#2563eb'] },
  { value: 'cupcake', label: 'settings.themes.cupcake', colors: ['#faf7f5', '#65c3c8', '#ef9fbc'] },
  { value: 'sunset', label: 'settings.themes.sunset', colors: ['#1f1a2e', '#ff865b', '#ffd166'] },
]
const { switchLanguage } = useLanguage()

type SettingsTab = 'general' | 'notifications' | 'shortcuts' | 'about' | 'ai' | 'data' | 'remote' | 'accounts'
/**
 * 可切换的 Tab 全集。**桌面端独占**的 Tab 不列入（当前 `data` / `accounts`），
 * 否则 Web 端可用 `?tab=data` 直接进入，看到满屏「暂未实现命令」的内部错误。
 */
const ALL_TABS: SettingsTab[] = ['general', 'notifications', 'shortcuts', 'about', 'ai', 'remote']
// 支持 /settings?tab=ai 直达（AI 助手的「去配置模型」按钮会带这个参数过来）
const initialTab = (route.query?.tab as SettingsTab) || 'general'
const tab = ref<SettingsTab>(ALL_TABS.includes(initialTab) ? initialTab : 'general')
const appVersion = ref(__APP_VERSION__ || '')
const dataDir = ref('')

// ===== 能否管理账号 =====
// 账号管理是【桌面端独占】功能：**只有桌面端 App 显示该 Tab**。
// Web 端（浏览器 / 局域网 / 公网隧道）一律不渲染，**与角色无关** ——
// 不再有 `isAdmin` 这个维度（历史实现曾让 Web 端管理员看到该 Tab，那不是产品形态）。
// 前端隐藏只是体验优化，真正的边界在后端：非回环来源一律 403（webserver/src/admin.rs）。
const canManageAccounts = computed(() => isTauri())

/**
 * 是否运行在桌面端（Tauri）。
 *
 * 用于隐藏**桌面端独占**的功能块（当前：磁盘清理 —— 它依赖的 8 个命令
 * 在 Web 端一个都没实现，见模板处注释）。与 `canManageAccounts` 同源。
 */
const isDesktop = computed(() => isTauri())

// ===== Web 模式账户（登录用户信息 + 退出登录；桌面端无登录概念，不渲染）=====
const router = useRouter()
const webUser = computed(() => {
  if (isTauri()) return null
  try {
    const token = localStorage.getItem('supertool_token')
    if (!token) return null
    const payload = JSON.parse(atob(token.split('.')[1]))
    return { username: payload.username as string, role: payload.role as string }
  } catch {
    return null
  }
})
function webLogout() {
  setToken(null)
  router.push('/login')
}

async function loadAppInfo() {
  // ⚠️ 两个**互不相关**的取值原先挤在同一个 try 里（2026-10-16 实测）：
  //   `getAppVersion()` 一旦抛错，下面 `appConfigDir()` 就**根本不会执行**，
  //   `dataDir` 被 catch 一并置成 '-' —— 用户看到"数据目录 -"，
  //   而实际上数据目录是能读到的。
  //
  //   Web 版当前的表现恰好是对的（getAppVersion 成功、appConfigDir 失败），
  //   所以只从界面上看不出来；但这是**顺序耦合**：任何一次版本读取的
  //   瞬时失败都会连带把数据目录显示成空，且无法从界面分辨。
  //
  //   拆成各自独立的 try，让"读不到"精确对应到"哪一项读不到"。
  try {
    const v = await getTauriAPI().getAppVersion()
    if (v) {appVersion.value = v}
  } catch {
    // 版本读不到就保留空串（界面显示占位），不影响数据目录
  }
  try {
    dataDir.value = await appConfigDir()
  } catch {
    // Web 版没有 Tauri 的 appConfigDir，属预期降级
    dataDir.value = '-'
  }
}

const handleLanguageChange = async (event: Event) => {
  const target = event.target as HTMLSelectElement
  await switchLanguage(target.value as 'zh-CN' | 'en-US')
}

watch(
  () => route.query?.tab,
  value => {
    const next = value as SettingsTab | undefined
    if (next && ALL_TABS.includes(next)) {tab.value = next}
  },
)

onMounted(async () => {
  // Web 端停留 / 手动切到 ?tab=accounts 也不渲染（该 Tab 是桌面端独占）。
  // 桌面端无此限制，故只在 Web 端回落。
  if (!isTauri() && (tab.value === 'accounts' || tab.value === 'data')) tab.value = 'general'
  await loadAppInfo()
})
</script>
