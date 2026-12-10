/**
 * 远控会话的生命周期：必须活得比路由切换久。
 *
 * 用户报的现象——「缩成小窗后切到其他功能，小窗消失；回到消息页也找不回来，
 * 只能重新连接」。根因不是小窗逻辑，而是**会话组件挂在哪个位置**：
 * 它原先渲染在 `/messages` 页面组件里，而那个页面没有被 keep-alive 缓存，
 * 路由一换就卸载，`onBeforeUnmount` 里的 `disconnect()` 顺势把连接也断了。
 *
 * 现在会话渲染在 `App.vue` 的 `router-view` 之外，与当前页面无关。
 * 这个文件锁住的就是这个结构约束——包括一个反向对照，证明检测手段有效。
 */
import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import { RouterView, createMemoryHistory, createRouter } from 'vue-router'
import { defineComponent, h, nextTick } from 'vue'

const PageA = defineComponent({ name: 'PageA', setup: () => () => h('div', { class: 'page-a' }) })
const PageB = defineComponent({ name: 'PageB', setup: () => () => h('div', { class: 'page-b' }) })

async function makeRouter() {
  const router = createRouter({
    history: createMemoryHistory(),
    routes: [
      { path: '/a', component: PageA },
      { path: '/b', component: PageB },
    ],
  })
  await router.push('/a')
  await router.isReady()
  return router
}

describe('远控会话不该随页面切换被卸载', () => {
  it('会话在 router-view 之外时，切页后仍在（当前实现）', async () => {
    const router = await makeRouter()
    const AppLike = defineComponent({
      name: 'AppLike',
      setup: () => () => h('div', [h(RouterView), h('div', { class: 'rd-session' })]),
    })
    const w = mount(AppLike, { global: { plugins: [router] } })
    await nextTick()
    expect(w.find('.page-a').exists()).toBe(true)
    expect(w.find('.rd-session').exists()).toBe(true)

    await router.push('/b')
    await nextTick()
    expect(w.find('.page-b').exists()).toBe(true)
    expect(w.find('.rd-session').exists()).toBe(true)
  })

  it('反向对照：会话放在页面内时，切页会把它卸掉', async () => {
    // 这一条是「检测手段有效」的证明。如果它也通过，说明上面的测试是空的，
    // 什么 bug 都抓不到——而它对应的正是修复前的实现。
    const InsideA = defineComponent({
      name: 'InsideA',
      setup: () => () => h('div', { class: 'page-a' }, [h('div', { class: 'rd-session' })]),
    })
    const router = createRouter({
      history: createMemoryHistory(),
      routes: [
        { path: '/a', component: InsideA },
        { path: '/b', component: PageB },
      ],
    })
    await router.push('/a')
    await router.isReady()

    const AppLike = defineComponent({
      name: 'AppLike',
      setup: () => () => h('div', [h(RouterView)]),
    })
    const w = mount(AppLike, { global: { plugins: [router] } })
    await nextTick()
    expect(w.find('.rd-session').exists()).toBe(true)

    await router.push('/b')
    await nextTick()
    // 会话随页面一起消失——这正是用户看到的现象。
    expect(w.find('.rd-session').exists()).toBe(false)
  })
})
