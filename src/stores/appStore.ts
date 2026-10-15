import { getTauriAPI } from '../utils/tauri-api'
import { defineStore } from 'pinia';
import { ref } from 'vue';
import { useErrorHandler } from '../composables/useErrorHandler';
import type { ViewMode } from '../types';
import { getSetting, setSetting } from '../services/database';
import { tauriCall } from '@/utils/tauri-api';

// 需要持久化的状态键
const STATE_KEYS = {
  viewMode: 'app_viewMode',
  filter: 'app_filter',
  tagFilter: 'app_tagFilter',
  priorityFilter: 'app_priorityFilter',
  sortBy: 'app_sortBy',
  sidebarCollapsed: 'app_sidebarCollapsed',
} as const;

/**
 * appStore - 应用状态管理
 * 管理暗黑模式、视图模式、侧边栏状态、语言等 UI 状态
 */
export const useAppStore = defineStore('app', () => {
  const { handleError } = useErrorHandler();

  // ============ 状态 ============
  const isDark = ref(false);
  const viewMode = ref<ViewMode>('todo');
  const showLan = ref(false);
  const sidebarCollapsed = ref(false);

  // 导航点击计数（持久化到 localStorage）
  const NAV_CLICK_KEY = 'nav_click_counts'
  const navClickCounts = ref<Record<string, number>>(loadNavClickCounts())

  function loadNavClickCounts(): Record<string, number> {
    try {
      const raw = localStorage.getItem(NAV_CLICK_KEY)
      return raw ? JSON.parse(raw) : {}
    } catch { return {} }
  }

  function saveNavClickCounts() {
    try {
      localStorage.setItem(NAV_CLICK_KEY, JSON.stringify(navClickCounts.value))
    } catch {}
  }

  function recordNavClick(viewId: string) {
    navClickCounts.value[viewId] = (navClickCounts.value[viewId] || 0) + 1
    saveNavClickCounts()
    updateNativeFrequentMenu()
  }

  const NAV_TITLES: Record<string, string> = {
    'todo': '任务', 'weekly-report': '周报', 'projects': '项目',
    'accounting': '记账本', 'servers': '服务器', 'cicd': 'CI/CD',
    'log-aggregator': '日志聚合', 'database': '数据库', 'devtools': '开发工具',
    'notes': '笔记', 'git': 'Git仓库', 'mfa': 'MFA验证码',
    'vpn': 'VPN', 'data-backup': '数据备份',
  }

  let menuUpdateTimer: ReturnType<typeof setTimeout> | null = null
  function updateNativeFrequentMenu() {
    if (menuUpdateTimer) {clearTimeout(menuUpdateTimer)}
    menuUpdateTimer = setTimeout(async () => {
      try {
        const topNavs = getFrequentNavs(6)
        const items = topNavs
          .map(n => {
            const title = NAV_TITLES[n.viewId]
            return title ? `nav_${n.viewId}|${title}` : ''
          })
          .filter(Boolean)
        if (items.length > 0) {
          await tauriCall('update_frequent_menu', { items })
        }
      } catch {}
    }, 500) // throttle: 500ms debounce
  }

  function getFrequentNavs(limit = 6): { viewId: string; count: number }[] {
    return Object.entries(navClickCounts.value)
      .map(([viewId, count]) => ({ viewId, count }))
      .sort((a, b) => b.count - a.count)
      .slice(0, limit)
  }
  // i18n locale access — use safe getter to avoid tree-shaking issues
function getLocale(): string {
  try {
    const saved = localStorage.getItem('locale');
    if (saved && ['zh-CN', 'en'].includes(saved)) {return saved;}
  } catch {}
  const lang = typeof navigator !== 'undefined' ? navigator.language : 'zh-CN';
  return lang.startsWith('zh') ? 'zh-CN' : 'en';
}
const locale = ref(getLocale());

  // ============ 操作 ============

  const initTheme = async (): Promise<void> => {
    try {
      if (getTauriAPI()) {
        const savedTheme = await getTauriAPI().getSetting('theme');
        if (savedTheme === 'dark') {
          setDark(true);
          return;
        } else if (savedTheme === 'light') {
          setDark(false);
          return;
        }
      }
      // 降级到 localStorage
      const localTheme = localStorage.getItem('theme');
      if (localTheme === 'dark') {
        setDark(true);
      }
    } catch (err) {
      handleError(err, { context: 'initTheme', showToast: false });
    }
  };

  /**
   * 初始化时从 Tauri API/localStorage 恢复上次的应用状态
   * 包括：viewMode, filter, tagFilter, priorityFilter, sortBy, sidebarCollapsed, locale
   */
  const restoreState = async (): Promise<void> => {
    // ⚠️ 这些设置**彼此完全独立**，原先却是「7 个串行 await + 同一个 try」：
    //
    //   1. **一损俱损**：任意一个 `getSetting` 抛错，后面全部不执行。
    //      例如 `app_viewMode` 读失败 → 侧栏折叠、语言、过滤/排序状态
    //      **一个都恢复不了**，用户以为"设置没保存住"，实际是首项读取失败。
    //   2. **7 次串行往返**：彼此无依赖却排队等待，冷启动白等 6 个 RTT。
    //
    // 改用 `Promise.allSettled` 一次并发取回，再**逐项**只在自己的结果
    // fulfilled 时应用 —— 既消除耦合降级，也把 7 个 RTT 压成 1 批。
    const keys = {
      viewMode: STATE_KEYS.viewMode,
      sidebarCollapsed: STATE_KEYS.sidebarCollapsed,
      locale: 'locale',
      filter: STATE_KEYS.filter,
      tagFilter: STATE_KEYS.tagFilter,
      priorityFilter: STATE_KEYS.priorityFilter,
      sortBy: STATE_KEYS.sortBy,
    } as const;
    const names = Object.keys(keys) as (keyof typeof keys)[];
    const settled = await Promise.allSettled(names.map((n) => getSetting(keys[n])));
    // 取单项：读取失败与"没保存过"同等处理（都返回 null），
    // 但失败要能被记录 —— 原先被同一个 catch 吞掉，且连带跳过后续所有项。
    const val = (n: keyof typeof keys): string | null => {
      const r = settled[names.indexOf(n)];
      if (r.status !== 'fulfilled') {
        handleError(r.reason, { context: `restoreState:${n}`, showToast: false });
        return null;
      }
      return (r.value ?? null) as string | null;
    };

    const savedViewMode = val('viewMode');
    if (savedViewMode) {
      viewMode.value = savedViewMode as ViewMode;
    }

    const savedSidebar = val('sidebarCollapsed');
    if (savedSidebar !== null) {
      sidebarCollapsed.value = savedSidebar === 'true';
    }

    const savedLocale = val('locale');
    if (savedLocale) {
      setLocale(savedLocale);
    }

    // 通过 localStorage 桥接给 TodoList（todoStore 此时可能尚未加载完）
    const filterVal = val('filter');
    const tagFilterVal = val('tagFilter');
    const priorityFilterVal = val('priorityFilter');
    const sortByVal = val('sortBy');
    if (filterVal) {localStorage.setItem('restore_filter', filterVal);}
    if (tagFilterVal) {localStorage.setItem('restore_tagFilter', tagFilterVal);}
    if (priorityFilterVal) {localStorage.setItem('restore_priorityFilter', priorityFilterVal);}
    if (sortByVal) {localStorage.setItem('restore_sortBy', sortByVal);}
  };

  /**
   * 退出时保存当前应用状态
   */
  const saveState = async (): Promise<void> => {
    try {
      const promises = [
        setSetting(STATE_KEYS.viewMode, viewMode.value),
        setSetting(STATE_KEYS.sidebarCollapsed, String(sidebarCollapsed.value)),
        setSetting('locale', locale.value),
      ];

      // 保存 todoStore 的过滤/排序状态
      try {
        const todoStore = (window as any).__todoStore;
        if (todoStore) {
          promises.push(setSetting(STATE_KEYS.filter, todoStore.filter || 'all'));
          promises.push(setSetting(STATE_KEYS.tagFilter, todoStore.tagFilter || 'all'));
          promises.push(setSetting(STATE_KEYS.priorityFilter, todoStore.priorityFilter || 'all'));
          promises.push(setSetting(STATE_KEYS.sortBy, todoStore.sortBy || ''));
        }
      } catch {}

      await Promise.allSettled(promises);
    } catch (err) {
      handleError(err, { context: 'saveState', showToast: false });
    }
  };

  const toggleTheme = async (): Promise<void> => {
    const newDark = !isDark.value;
    setDark(newDark);
    try {
      if (getTauriAPI()) {
        await getTauriAPI().setSetting('theme', newDark ? 'dark' : 'light');
      }
    } catch (err) {
      handleError(err, { context: 'toggleTheme', showToast: false });
    }
  };

  const setDark = (dark: boolean): void => {
    isDark.value = dark;
    if (dark) {
      document.documentElement.setAttribute('data-theme', 'dark');
    } else {
      document.documentElement.setAttribute('data-theme', 'light');
    }
  };

  const setViewMode = async (mode: ViewMode): Promise<void> => {
    viewMode.value = mode;
    // 实时保存 viewMode
    try {
      await setSetting(STATE_KEYS.viewMode, mode);
    } catch (err) {
      handleError(err, { context: 'setViewMode', showToast: false });
    }
  };

  const toggleLan = (): void => {
    showLan.value = !showLan.value;
  };

  const setLan = (show: boolean): void => {
    showLan.value = show;
  };

  const toggleSidebar = async (): Promise<void> => {
    sidebarCollapsed.value = !sidebarCollapsed.value;
    try {
      await setSetting(STATE_KEYS.sidebarCollapsed, String(sidebarCollapsed.value));
    } catch (err) {
      handleError(err, { context: 'toggleSidebar', showToast: false });
    }
  };

  const setLocale = (loc: string): void => {
    locale.value = loc;
    localStorage.setItem('locale', loc);
    locale.value = loc;
    // Notify Vue components to re-render with new locale
    window.dispatchEvent(new CustomEvent('locale-changed', { detail: loc }));
    try {
      setSetting('locale', loc);
    } catch {}
  };

  const toggleLocale = (): void => {
    setLocale(locale.value === 'zh-CN' ? 'en' : 'zh-CN');
  };

  return {
    // 状态
    isDark,
    viewMode,
    showLan,
    sidebarCollapsed,
    locale,
    navClickCounts,
    // 操作
    initTheme,
    restoreState,
    saveState,
    toggleTheme,
    setDark,
    setViewMode,
    toggleLan,
    setLan,
    toggleSidebar,
    setLocale,
    toggleLocale,
    recordNavClick,
    getFrequentNavs,
    updateNativeFrequentMenu,
  };
});
