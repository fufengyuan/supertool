import { createRouter, createWebHistory } from 'vue-router';
import MainLayout from '../layouts/MainLayout.vue';
import { isTauri, getToken } from '../utils/tauri-api';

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
        path: 'messages',
        name: 'Messages',
        component: () => import('../views/im/ImView.vue'),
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
        path: 'kanban',
        name: 'Kanban',
        component: () => import('../components/kanban/KanbanBoard.vue'),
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
    ],
  },
];

const router = createRouter({
  history: createWebHistory(import.meta.env.BASE_URL),
  routes,
});

// Web 模式下的鉴权守卫
router.beforeEach((to, _from, next) => {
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

  // 检查 token
  const token = getToken()
  if (!token) {
    next({ path: '/login', query: { redirect: to.fullPath } })
    return
  }

  next()
})

export default router;
