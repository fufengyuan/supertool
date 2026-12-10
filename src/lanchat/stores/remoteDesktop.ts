import { defineStore } from "pinia";
import { ref } from "vue";
import type { Peer } from "../types/lanchat";

/**
 * 远程控制会话的全局状态。
 *
 * 为什么必须放在 store 而不是聊天页的局部 ref：
 * `RemoteDesktopSession` 原来渲染在 `LanChatApp` 里，而那个组件挂在 router-view 上，
 * 没有被 keep-alive 缓存（`tabStore.includeList` 里只有 ImView/ChatWindow 这些旧名字）。
 * 于是「切到其他功能」= 路由变化 = LanChatApp 卸载 = 会话组件卸载 = 连接被 onBeforeUnmount 断掉。
 * 用户看到的现象就是：缩成小窗后点别的页面，小窗消失，回到消息页也没有了，只能重连。
 *
 * 会话归 store 管、由 App.vue 渲染在 router-view 之外，路由怎么切都不影响它。
 */
export const useRemoteDesktopStore = defineStore("remote-desktop", () => {
  /** 正在远控的设备。null 表示没有会话。 */
  const peer = ref<Peer | null>(null);

  function open(next: Peer) {
    // 离线设备连不上，入口层已经拦过一次，这里再兜一层：
    // store 是全局的，将来可能有别的入口直接调 open。
    if (!next.online) return;
    peer.value = next;
  }

  function close() {
    peer.value = null;
  }

  return { peer, open, close };
});
