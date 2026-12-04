import { createRouter, createWebHistory } from 'vue-router';
import MainLayout from '../layouts/MainLayout.vue';
import { isTauri, getToken } from '../utils/tauri-api';
import { setCurrentRole } from '../utils/userRole';

const routes = [
  {
    path: '/login',
    name: 'Login',
    component: () => import('../views/auth/LoginPage.vue'),
    meta: { requiresAuth: false },
  },
  {
    // 远程访问拦截页：未配对设备（或服务端交付的兜底页转到此）的配对指引。
    // 免鉴权——未配对设备本就没有 JWT，必须能看到这一页。
    path: '/pair',
    name: 'RemotePair',
    component: () => import('../views/RemotePair.vue'),
    meta: { requiresAuth: false },
  },
  {
    path: '/',
    component: MainLayout,
    children: [
      {
        path: '',
        name: 'Dashboard',
        component: () => import('../views/dashboard/Dashboard.vue'),
      },
      {
        path: 'todo',
        name: 'Todo',
        component: () => import('../views/todo/TodoList.vue'),
      },
      {
        path: 'lanshare',
        name: 'LanShare',
        // LocalSend 协议兼容（与手机上的 LocalSend App 互通）。
        // 独立于「消息」（lanchat）与旧 LAN 实现，互不影响。
        component: () => import('../views/lanshare/LocalSendPanel.vue'),
      },
      {
        path: 'messages',
        name: 'Messages',
        // 局域网聊天：移植自 DumKing/lanchat（Tauri 2 + Vue 3 + Rust）。
        // 旧实现（views/im + views/lan + core/lan.rs + lan_* 命令）已于
        // 2026-12-04 全部删除，由 lanchat 的 mDNS 发现 + TCP/UDP 传输替代。
        component: () => import('../lanchat/LanChatApp.vue'),
      },
      {
        path: 'weekly',
        name: 'WeeklyReport',
        component: () => import('../views/weekly/WeeklyReport.vue'),
      },
      {
        path: 'projects',
        name: 'Projects',
        component: () => import('../views/projects/ProjectList.vue'),
      },
      {
        path: 'project/:id',
        name: 'ProjectDetail',
        component: () => import('../views/projects/ProjectDetail.vue'),
        props: true,
      },
      {
        path: 'servers',
        name: 'Servers',
        component: () => import('../views/server/ServerManager.vue'),
      },
      {
        path: 'database',
        name: 'Database',
        component: () => import('../views/db/DBManager.vue'),
      },
      {
        path: 'alert',
        name: 'Alert',
        component: () => import('../views/alert/AlertView.vue'),
      },
      {
        path: 'cicd',
        name: 'CICD',
        component: () => import('../views/cicd/CiCdConfig.vue'),
      },
      {
        path: 'git',
        name: 'Git',
        component: () => import('../views/git/GitRepoList.vue'),
      },
      {
        path: 'notes',
        name: 'Notes',
        component: () => import('../views/notes/NoteManager.vue'),
      },
      {
        path: 'logs',
        name: 'Logs',
        component: () => import('../views/logs/LogAggregator.vue'),
      },
      {
        path: 'audit',
        name: 'Audit',
        component: () => import('../views/audit/AuditView.vue'),
      },
      {
        path: 'nginx',
        name: 'Nginx',
        component: () => import('../views/nginx/NginxManager.vue'),
      },
      {
        path: 'vpn',
        name: 'VPN',
        component: () => import('../views/vpn/VPNManager.vue'),
      },
      {
        path: 'backup',
        name: 'Backup',
        component: () => import('../views/backup/DataBackup.vue'),
      },
      {
        path: 'disk-cleaner',
        name: 'DiskCleaner',
        component: () => import('../components/DiskCleaner.vue'),
      },
      {
        path: 'mfa',
        name: 'MFA',
        component: () => import('../views/mfa/MfaManager.vue'),
      },
      {
        path: 'accounting',
        name: 'Accounting',
        component: () => import('../views/accounting/AccountingBook.vue'),
      },
      {
        path: 'report',
        name: 'Report',
        component: () => import('../views/reports/TodoReport.vue'),
      },
      {
        path: 'devtools',
        name: 'DevTools',
        component: () => import('../views/devtools/DevTools.vue'),
      },
      {
        path: 'image',
        name: 'ImageProcessor',
        meta: { title: '图像处理' },
        component: () => import('../views/image/ImageProcessor.vue'),
      },
      {
        path: 'assistant',
        name: 'AssistantPage',
        meta: { title: 'AI 配置助手' },
        component: () => import('../views/assistant/AssistantPage.vue'),
      },
      {
        path: 'more',
        name: 'MoreToolsHub',
        meta: { title: '更多功能' },
        component: () => import('../views/misc/MoreToolsHub.vue'),
      },
      {
        path: 'settings',
        name: 'Settings',
        component: () => import('../views/settings/SettingsView.vue'),
      },
      {
        // 兜底：未匹配的路径渲染 404 页。
        //
        // 为什么必须挂在 MainLayout 的 children 里而非顶层：
        // 顶层 catch-all 会脱离布局，用户看到的是**没有导航的全屏空白**，
        // 等于把「打错链接」变成「无路可走」。挂布局内可保证侧栏/底栏仍在。
        //
        // 修复前实测（web 版）：访问任一未知路径（/server、/this-does-not-exist）
        // 渲染为纯黑空白页，无提示、无返回入口。
        path: ':pathMatch(.*)*',
        name: 'NotFound',
        component: () => import('../views/misc/NotFound.vue'),
      },
    ],
  },
];

const router = createRouter({
  history: createWebHistory(import.meta.env.BASE_URL),
  routes,
});

// Web 模式下的鉴权守卫（async：需探测 httpOnly Cookie 会话，JS 无法同步读取）
router.beforeEach(async (to, _from, next) => {
  // Tauri 模式不需要鉴权
  if (isTauri()) {
    next()
    return
  }

  // 登录页放行
  if (to.path === '/login') {
    next()
    return
  }

  // 远程访问拦截页放行：未配对设备没有 JWT，必须能进入配对指引
  if (to.path === '/pair') {
    next()
    return
  }

  // 登录态判定：优先本地 token（兼容旧后端 / 桌面 IM），否则**探测 Cookie**。
  //
  // 为什么不能只看本地 token：认证已改走 httpOnly Cookie，JS 读不到它 ——
  // 只看 `getToken()` 会把已登录用户反复弹回登录页（死循环）。
  const token = getToken()
  if (token) {
    next()
    return
  }
  if (await hasSessionCookie()) {
    next()
    return
  }
  next({ path: '/login', query: { redirect: to.fullPath } })
})

/**
 * 探测服务端是否认可当前会话（httpOnly Cookie 对 JS 不可见，只能问后端）。
 *
 * 用 `/api/auth/me`：它挂在 auth 中间件后，401 即未登录。
 * 结果**缓存到本次页面生命周期**，避免每次路由跳转都打一次请求。
 */
let sessionProbe: Promise<boolean> | null = null
function hasSessionCookie(): Promise<boolean> {
  if (!sessionProbe) {
    sessionProbe = fetch('/api/auth/me', { credentials: 'same-origin' })
      .then(async (r) => {
        if (!r.ok) return false
        // 顺带取回角色：该请求本来就要发，不增加网络开销。
        // 解析失败不影响登录判定（仍返回 true），只是入口弱化会退化成
        // 「不禁用」——真正的拦截始终由后端 requires_admin 负责。
        try {
          const body = await r.json()
          setCurrentRole(body?.data?.role)
        } catch {
          /* 忽略：角色仅用于弱化入口 */
        }
        return true
      })
      .catch(() => false)
  }
  return sessionProbe
}

/** 登录/登出后需重置探测缓存（否则状态会停留在旧结论）。 */
export function resetSessionProbe() {
  sessionProbe = null
}

export default router;
