/**
 * 移动端竖屏触控适配层。
 *
 * 设计原则（对照 dsh-remote-web-ui 的适配层）：
 * - **不引入第二套界面**：手机访问的就是官方 Web 界面本身，这里只在运行时注入
 *   一组 CSS 变量与工具类，避免功能漂移。
 * - **命中条件保守**：竖屏 + 粗指针（触控）+ 宽度不足 1100px 才激活；横屏、桌面、
 *   宽视口永不触碰。
 * - **可手动退出**：`sessionStorage.supertool-remote-force-desktop = '1'` 关闭整个
 *   适配层，方便手机上需要桌面布局时使用。
 *
 * 适配内容：
 * - 竖屏安全区（刘海 / Home Indicator）内边距
 * - 触控目标 ≥ 44px（Apple HIG / Material 的最小可点区域）
 * - 输入框字号 16px（**防 iOS 聚焦自动缩放**）
 */

/** 关闭适配层的手动开关键。 */
export const FORCE_DESKTOP_KEY = 'supertool-remote-force-desktop'

/** 适配层激活时挂在 `<html>` 上的标记类。 */
export const ADAPT_CLASS = 'supertool-mobile-adapt'

/** 触控目标最小尺寸（px）。 */
const MIN_TOUCH_TARGET = 44

/** iOS 聚焦缩放的临界值：输入框字号低于 16px 会触发页面自动放大。 */
const MIN_INPUT_FONT_SIZE = 16

/** 适配层激活的最大视口宽度（px）。 */
const MAX_ADAPT_WIDTH = 1100

/** 是否为竖屏触控设备（适配层命中条件）。 */
export function isPortraitTouchDevice(): boolean {
  if (typeof window === 'undefined' || typeof document === 'undefined') return false
  if (sessionStorage.getItem(FORCE_DESKTOP_KEY) === '1') return false
  // 粗指针 = 触控（手机/平板）；桌面鼠标为 fine
  const coarse = window.matchMedia?.('(pointer: coarse)')?.matches ?? false
  if (!coarse) return false
  // 竖屏（含方向未定时不激活，避免误伤）
  if (!window.matchMedia?.('(orientation: portrait)')?.matches) return false
  // 宽视口（平板横放/大屏）不激活
  return window.innerWidth < MAX_ADAPT_WIDTH
}

/** 生成适配层样式表。 */
export function adaptationCss(): string {
  return `
/* ===== SuperTool 移动端竖屏触控适配层 ===== */
html.${ADAPT_CLASS} {
  /* 安全区变量：刘海屏 / Home Indicator */
  --st-safe-top: env(safe-area-inset-top, 0px);
  --st-safe-bottom: env(safe-area-inset-bottom, 0px);
  --st-safe-left: env(safe-area-inset-left, 0px);
  --st-safe-right: env(safe-area-inset-right, 0px);
  --st-touch: ${MIN_TOUCH_TARGET}px;
}

/* 竖屏时主内容区避开 Home Indicator，顶部避开刘海 */
html.${ADAPT_CLASS} body {
  padding-left: var(--st-safe-left);
  padding-right: var(--st-safe-right);
  /* 防横滑：触控设备上误触横向滚动很常见 */
  overscroll-behavior-x: none;
}

html.${ADAPT_CLASS} main {
  padding-bottom: calc(1rem + var(--st-safe-bottom)) !important;
}

/* 触控目标 ≥44px：按钮、链接、可点行统一抬高可点区域 */
html.${ADAPT_CLASS} button,
html.${ADAPT_CLASS} [role='button'],
html.${ADAPT_CLASS} .btn {
  min-height: var(--st-touch);
}
html.${ADAPT_CLASS} .btn-xs,
html.${ADAPT_CLASS} .btn-sm {
  /* 小按钮同样保证可点区域（视觉可小，命中区不可小） */
  min-height: var(--st-touch);
  min-width: var(--st-touch);
}

/* 输入框 16px：低于 16px 时 iOS Safari 聚焦会强制缩放页面 */
html.${ADAPT_CLASS} input,
html.${ADAPT_CLASS} textarea,
html.${ADAPT_CLASS} select,
html.${ADAPT_CLASS} .input,
html.${ADAPT_CLASS} .select,
html.${ADAPT_CLASS} .textarea {
  font-size: ${MIN_INPUT_FONT_SIZE}px !important;
}

/* 触控设备上 tooltip 会残留，隐藏掉 */
html.${ADAPT_CLASS} [data-tip]:hover::after,
html.${ADAPT_CLASS} [title]:hover::after {
  display: none;
}

/* 模态 / 抽屉全宽：小屏上留边浪费空间 */
html.${ADAPT_CLASS} .modal-box {
  max-width: calc(100vw - 2 * var(--st-safe-left));
  padding-bottom: calc(1rem + var(--st-safe-bottom));
}
`
}

/** 适配层样式表 `<style>` 元素 id（幂等注入用）。 */
const STYLE_ID = 'supertool-mobile-adapt-style'

/**
 * 应用移动端适配层（幂等）。
 *
 * 重复调用不会重复注入样式或重复挂类。
 * @returns 是否处于激活状态
 */
export function applyMobileAdaptation(): boolean {
  if (typeof document === 'undefined') return false
  if (!isPortraitTouchDevice()) {
    removeMobileAdaptation()
    return false
  }
  document.documentElement.classList.add(ADAPT_CLASS)
  if (!document.getElementById(STYLE_ID)) {
    const style = document.createElement('style')
    style.id = STYLE_ID
    style.textContent = adaptationCss()
    document.head.appendChild(style)
  }
  return true
}

/** 卸载适配层（横屏 / 手动退出 / 宽视口时调用）。 */
export function removeMobileAdaptation(): void {
  if (typeof document === 'undefined') return
  document.documentElement.classList.remove(ADAPT_CLASS)
  document.getElementById(STYLE_ID)?.remove()
}

/**
 * 安装适配层的视口监听：方向 / 尺寸变化时自动应用或卸载。
 *
 * 幂等：重复调用只注册一份监听。
 * @returns 卸载函数
 */
let installed = false
let teardown: (() => void) | null = null

export function installMobileAdaptation(): () => void {
  if (typeof window === 'undefined') return () => {}
  applyMobileAdaptation()
  if (installed && teardown) return teardown
  installed = true
  const handler = () => {
    applyMobileAdaptation()
  }
  window.addEventListener('orientationchange', handler)
  window.addEventListener('resize', handler)
  teardown = () => {
    window.removeEventListener('orientationchange', handler)
    window.removeEventListener('resize', handler)
    removeMobileAdaptation()
    installed = false
    teardown = null
  }
  return teardown
}
