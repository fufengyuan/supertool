<template>
  <div class="flex flex-col h-full bg-base-200 overflow-hidden">
    <!-- Header -->
    <div class="flex items-center justify-between px-5 py-4 bg-base-100 border-b border-base-200">
      <div class="flex items-center gap-2.5">
        <span class="text-2xl"><SvgIcon name="lock" size="14" class="inline-block align-text-bottom" /></span>
        <h2 class="text-lg font-semibold m-0 text-base-content">VPN 管理</h2>
        <span class="badge badge-sm badge-ghost">WireGuard</span>
      </div>
    </div>

    <!-- WireGuard Status Bar（点击展开连接详情） -->
    <div v-if="wgStatus.connected" class="flex items-center justify-between px-5 py-2.5 mx-5 mt-3 rounded-box text-sm bg-success/10 border border-success/30 text-success cursor-pointer select-none hover:bg-success/15 transition-colors" @click="showWgDetails = !showWgDetails">
      <div class="flex items-center gap-2">
        <span class="w-2.5 h-2.5 rounded-full bg-success"></span>
        <span class="font-medium"><SvgIcon name="check" size="14" />  已连接 — {{ wgStatus.configName }}</span>
        <span class="text-[13px] font-medium opacity-70 font-mono">{{ wgDuration }}</span>
        <SvgIcon :name="showWgDetails ? 'chevronUp' : 'chevronDown'" size="14" class="opacity-70" />
      </div>
      <div class="flex items-center gap-4">
        <span class="text-[13px] font-medium opacity-80 whitespace-nowrap">↑ {{ formatBytes(wgStatus.bytesSent) }} ↓ {{ formatBytes(wgStatus.bytesReceived) }}</span>
        <button class="btn btn-sm btn-error" @click.stop="wgDisconnect"><SvgIcon name="power" size="14" class="inline-block" /> 断开</button>
      </div>
    </div>
    <!-- 连接详情面板（对齐官方客户端连接信息） -->
    <div v-if="wgStatus.connected && showWgDetails" class="px-5 py-3.5 mx-5 mt-1.5 rounded-box text-sm bg-base-100 border border-base-300">
      <div class="grid grid-cols-1 sm:grid-cols-2 gap-x-8 gap-y-3 text-xs">
        <div class="flex flex-col gap-0.5">
          <span class="text-base-content/50">隧道地址（配置值）</span>
          <span class="font-mono text-base-content break-all">{{ wgStatus.tunIp || '-' }}</span>
          <span class="text-[10px] text-base-content/40">
            实际生效地址以系统接口为准{{ wgStatus.tunInterface ? `（${wgStatus.tunInterface}）` : '' }}
          </span>
        </div>
        <div class="flex flex-col gap-0.5">
          <span class="text-base-content/50">远程地址</span>
          <span class="font-mono text-base-content break-all">{{ wgStatus.peerEndpoint || '-' }}</span>
        </div>
        <div class="flex flex-col gap-0.5">
          <span class="text-base-content/50">允许 IP</span>
          <span class="font-mono text-base-content break-all">{{ activeWgConfig()?.peerAllowedIPs || '-' }}</span>
        </div>
        <div class="flex flex-col gap-0.5 sm:col-span-2">
          <span class="text-base-content/50">路由状态</span>
          <template v-if="wgStatus.routeWarnings && wgStatus.routeWarnings.length">
            <span v-for="(w, i) in wgStatus.routeWarnings" :key="i" class="text-warning text-[11px] break-all">⚠️ {{ w }}</span>
          </template>
          <span v-else class="text-base-content/60 text-[11px]">已按 AllowedIPs 下发路由（未检测到冲突告警）</span>
        </div>
        <div class="flex flex-col gap-0.5">
          <span class="text-base-content/50">DNS</span>
          <span class="font-mono text-base-content break-all">{{ activeWgConfig()?.dns || '系统默认' }}</span>
        </div>
        <div class="flex flex-col gap-0.5">
          <span class="text-base-content/50">Keepalive</span>
          <span class="font-mono text-base-content">{{ activeWgConfig()?.peerPersistentKeepalive ?? 25 }}s</span>
        </div>
        <div class="flex flex-col gap-0.5">
          <span class="text-base-content/50">最近握手</span>
          <span class="font-mono text-base-content">{{ fmtAgo(wgStatus.latestHandshake) }}</span>
        </div>
        <div class="flex flex-col gap-0.5">
          <span class="text-base-content/50">链路状态</span>
          <span class="font-mono text-base-content" :class="linkStateClass()">
            {{ linkStateText() }}<span v-if="(wgStatus.retryCount || 0) > 0"> · 重试 {{ wgStatus.retryCount }} 次</span>
          </span>
        </div>
        <div class="flex flex-col gap-0.5">
          <span class="text-base-content/50">收发流量</span>
          <span class="font-mono text-base-content">↑ {{ formatBytes(wgStatus.bytesSent) }} ↓ {{ formatBytes(wgStatus.bytesReceived) }}</span>
        </div>
        <div class="flex flex-col gap-0.5">
          <span class="text-base-content/50">连接时长</span>
          <span class="font-mono text-base-content">{{ wgDuration || '-' }}</span>
        </div>
      </div>
    </div>
    <div v-if="wgStatus.state === 'connecting'" class="flex items-center px-5 py-2.5 mx-5 mt-3 rounded-box text-sm bg-info/10 border border-info/30 text-info">
      <div class="flex items-center gap-2">
        <span class="w-2.5 h-2.5 rounded-full bg-info animate-pulse"></span>
        <span class="font-medium"><SvgIcon name="plug" size="14" class="inline-block align-text-bottom" /> 正在连接 {{ wgStatus.configName }}…（已建隧道接口，等待与对端握手）</span>
      </div>
    </div>
    <div v-if="wgStatus.state === 'error'" class="flex flex-col gap-1 px-5 py-2.5 mx-5 mt-3 rounded-box text-sm bg-error/10 border border-error/30 text-error">
      <div class="flex items-center gap-2">
        <span class="w-2.5 h-2.5 rounded-full bg-error"></span>
        <span class="font-medium"><SvgIcon name="x" size="14" />  握手失败 — 未能与对端建立连接（{{ wgStatus.configName }}）</span>
      </div>
      <span class="text-[11px] opacity-80">请查看下方「连接日志」获取可执行排查提示（常见：VPS 云安全组未放行 UDP 端口 / WG 服务未运行 / 公钥不匹配）</span>
    </div>

    <!-- Config List + Log -->
    <div class="flex flex-1 overflow-hidden gap-4 mx-5 mb-5 mt-3 min-h-0 max-md:flex-col max-md:mx-3 max-md:mb-3">
      <div class="w-[420px] shrink-0 flex flex-col bg-base-100 rounded-box overflow-hidden max-md:w-full max-md:max-h-[45vh]">
        <div class="flex items-center justify-between px-4 py-2.5 text-xs font-semibold text-base-content/60 border-b border-base-200">
          <div class="flex items-center gap-2">
            <span>WireGuard 配置 ({{ wgConfigs.length }})</span>
            <span v-if="wgPasswordless === true" class="flex items-center gap-1 text-[11px] font-normal text-success/80" title="已配置免密 sudo，连接时无需输入系统密码">
              <span class="w-1.5 h-1.5 rounded-full bg-success"></span> 免密授权已启用
            </span>
          </div>
          <div class="flex gap-1">
            <button class="btn btn-xs btn-primary" @click="showWgForm = true; editingWg = null"><SvgIcon name="download" size="14" />  添加</button>
          </div>
        </div>
        <!-- 免密授权提示（仅桌面端；未安装时展示琥珀色提示条） -->
        <div v-if="wgPasswordless === false" class="flex items-center justify-between gap-2 mx-2 mt-2 px-3 py-2 rounded-box bg-warning/10 border border-warning/30 text-warning text-xs">
          <span class="flex items-center gap-1.5 min-w-0"><SvgIcon name="key" size="14" class="shrink-0" /><span class="truncate">未配置免密授权，每次连接需输入系统密码</span></span>
          <button class="btn btn-xs btn-warning shrink-0" :disabled="wgPasswordlessLoading" @click="installWgPasswordless">
            <span v-if="wgPasswordlessLoading" class="loading loading-spinner loading-xs"></span>
            一键配置免密
          </button>
        </div>
        <div class="flex-1 overflow-y-auto p-2">
          <div v-for="cfg in wgConfigs" :key="cfg.id" 
               class="flex items-center justify-between px-3 py-2.5 mb-1 rounded-box cursor-pointer transition-all border-l-[3px] hover:bg-base-200"
               :class="{
                 'bg-primary/10 border-l-primary': wgStatus.configId === cfg.id && wgStatus.connected,
                 'bg-info/20 border-l-info': wgStatus.state === 'connecting' && wgStatus.configId === cfg.id
               }"
               :title="isActiveWg(cfg) ? (wgStatus.connected ? '点击断开' : '点击连接') : '点击连接'"
               @click="toggleWg(cfg)">
            <div class="flex-1 min-w-0">
              <div class="flex items-center gap-2">
                <span class="w-1.5 h-1.5 rounded-full shrink-0" :class="wgStateDot(cfg)"></span>
                <span class="block text-sm font-medium text-base-content truncate">{{ cfg.name }}</span>
                <span v-if="isActiveWg(cfg) && wgStatus.connected" class="badge badge-xs badge-success shrink-0">已连接</span>
                <span v-else-if="isActiveWg(cfg) && wgStatus.state === 'connecting'" class="badge badge-xs badge-info shrink-0">连接中</span>
              </div>
              <span class="block text-[11px] text-base-content/60 truncate mt-0.5">{{ cfg.peerEndpoint }}</span>
            </div>
            <div class="flex gap-1 shrink-0">
              <button v-if="isActiveWg(cfg) && wgStatus.connected" class="btn btn-xs btn-error" @click.stop="wgDisconnect"><SvgIcon name="power" size="12" /> 断开</button>
              <button v-else-if="isActiveWg(cfg) && wgStatus.state === 'connecting'" class="btn btn-xs btn-info opacity-60" disabled><SvgIcon name="clock" size="12" /> 连接中...</button>
              <button v-else class="btn btn-xs btn-primary" @click.stop="wgConnect(cfg)"><SvgIcon name="play" size="12" /> 连接</button>
              <button class="btn btn-ghost btn-xs px-1" @click.stop="editWgConfig(cfg)" title="编辑"><SvgIcon name="pencil" size="14" /> </button>
              <button class="btn btn-ghost btn-xs px-1" @click.stop="wgDelete(cfg)" title="删除"><SvgIcon name="trash" size="14" /> </button>
            </div>
          </div>
          <div v-if="wgConfigs.length === 0" class="flex flex-col items-center justify-center py-10 px-5 text-center text-base-content/60">
            <SvgIcon name="file" size="40" stroke-width="1.5" />
            <p class="my-3">暂无 WireGuard 配置</p>
            <button class="btn btn-sm btn-primary" @click="showWgForm = true; editingWg = null">添加 WireGuard 配置</button>
          </div>
        </div>
      </div>
      <div class="flex-1 flex flex-col bg-base-100 rounded-box overflow-hidden min-w-0 relative">
        <div class="flex items-center justify-between px-4 py-2.5 text-xs font-semibold text-base-content/60 border-b border-base-200">
          <span>连接日志</span>
          <button class="btn btn-xs btn-ghost" @click="wgUserScrolledUp = false; wgLogs = []">清空</button>
        </div>
        <div class="flex-1 overflow-y-auto p-3 font-mono text-xs leading-relaxed bg-[#1e1e2e] text-[#cdd6f4]" ref="wgLogRef" @scroll="onWgLogScroll">
          <div v-for="(line, i) in wgLogs" :key="i" class="whitespace-pre-wrap break-all" :class="getLogClass(line)">{{ line }}</div>
          <div v-if="wgLogs.length === 0" class="flex items-center justify-center h-full text-[#6c7086] text-[13px]">等待连接...</div>
        </div>
        <button
          v-if="wgUserScrolledUp"
          @click="scrollWgToBottom"
          class="btn btn-primary btn-sm rounded-full absolute bottom-2 right-2 z-10 shadow-lg hover:scale-105 transition-all"
          title="回到底部"
        >
          <SvgIcon name="arrowDown" size="14" /> 回到底部
        </button>
      </div>
    </div>

    <!-- WireGuard Add/Edit Dialog -->
    <div v-if="showWgForm" class="modal modal-open">
      <div class="modal-box relative max-w-[600px] max-h-[90vh] overflow-y-auto">
        <button @click="showWgForm = false" class="absolute top-3 right-3 btn btn-ghost btn-sm btn-square rounded-full" title="关闭"><SvgIcon name="x" size="16" /></button>
        <div class="text-lg font-semibold text-base-content mb-3"><SvgIcon name="zap" size="14" />  {{ editingWg ? '编辑' : '添加' }} WireGuard 配置</div>
        <div class="flex gap-2 mb-3">
          <button class="btn btn-sm btn-outline" @click="importWgConf" :disabled="importingWg"><SvgIcon name="fileText" size="14" /> 导入配置文件</button>
          <button class="btn btn-sm btn-outline" @click="importWgQr" :disabled="importingWg"><SvgIcon name="camera" size="14" /> 从二维码导入</button>
          <span v-if="importingWg" class="self-center text-xs text-base-content/60">导入中...</span>
        </div>
        <div class="flex flex-col gap-2.5 text-sm text-base-content mb-4">
          <div class="flex flex-col gap-1">
            <label class="text-xs font-semibold text-base-content/60">名称</label>
            <input v-model="wgForm.name" class="input input-bordered" placeholder="我的 WireGuard" />
          </div>
          <div class="flex flex-col gap-1">
            <label class="text-xs font-semibold text-base-content/60">私钥</label>
            <div class="flex gap-1">
              <input v-model="wgForm.privateKey" class="input input-bordered flex-1" placeholder="Base64 私钥" />
              <button class="btn btn-xs btn-ghost" @click="generateKeypair" :disabled="generatingKeys"><template v-if="generatingKeys">生成中...</template><template v-else><SvgIcon name="key" size="14" />  生成</template></button>
            </div>
          </div>
          <div class="flex flex-col gap-1">
            <label class="text-xs font-semibold text-base-content/60">公钥</label>
            <input v-model="wgForm.publicKey" class="input input-bordered" placeholder="自动派生或手动填写" />
          </div>
          <div class="flex flex-col gap-1">
            <label class="text-xs font-semibold text-base-content/60">接口地址</label>
            <input v-model="wgForm.address" class="input input-bordered" placeholder="10.0.0.2/32" />
          </div>
          <div class="flex flex-col gap-1">
            <label class="text-xs font-semibold text-base-content/60">DNS (可选)</label>
            <input v-model="wgForm.dns" class="input input-bordered" placeholder="1.1.1.1" />
          </div>
          <div class="flex flex-col gap-1">
            <label class="text-xs font-semibold text-base-content/60">MTU (可选)</label>
            <input v-model="wgForm.mtu" type="number" class="input input-bordered" placeholder="1420" />
          </div>
          <hr class="border-base-200 my-1" />
          <div class="flex flex-col gap-1">
            <label class="text-xs font-semibold text-base-content/60">对端公钥 *</label>
            <input v-model="wgForm.peerPublicKey" class="input input-bordered" placeholder="Base64 公钥" />
          </div>
          <div class="flex flex-col gap-1">
            <label class="text-xs font-semibold text-base-content/60">对端地址 *</label>
            <input v-model="wgForm.peerEndpoint" class="input input-bordered" placeholder="server.com:51820" />
          </div>
          <div class="flex flex-col gap-1">
            <label class="text-xs font-semibold text-base-content/60">允许 IP</label>
            <input v-model="wgForm.peerAllowedIPs" class="input input-bordered" placeholder="0.0.0.0/0" />
          </div>
          <div class="flex flex-col gap-1">
            <label class="text-xs font-semibold text-base-content/60">Keepalive (秒)</label>
            <input v-model="wgForm.peerPersistentKeepalive" type="number" class="input input-bordered" placeholder="25" />
          </div>
          <div class="flex flex-col gap-1">
            <label class="text-xs font-semibold text-base-content/60">PSK (可选)</label>
            <input v-model="wgForm.presharedKey" class="input input-bordered" placeholder="Base64 预共享密钥" />
          </div>
        </div>
        <div class="flex justify-end gap-2 mt-3">
          <button class="btn btn-sm btn-ghost" @click="showWgForm = false">取消</button>
          <button class="btn btn-sm btn-primary" @click="saveWgConfig" :disabled="!wgForm.name || !wgForm.peerPublicKey || !wgForm.peerEndpoint">{{ editingWg ? '保存' : '添加' }}</button>
        </div>
      </div>
    </div>

    <!-- 删除确认弹层（替代 window.confirm——Tauri 中原生 confirm 不弹窗） -->
    <div v-if="wgDeleteTarget" class="modal modal-open">
      <div class="modal-box">
        <div class="text-lg font-semibold text-base-content mb-3"><SvgIcon name="alertTriangle" size="14" /> 确认删除</div>
        <p class="text-sm text-base-content/70 mb-4">确定要删除 WireGuard 配置「{{ wgDeleteTarget.name }}」吗？此操作不可撤销。</p>
        <div class="flex justify-end gap-2">
          <button class="btn btn-sm btn-ghost" @click="wgDeleteTarget = null">取消</button>
          <button class="btn btn-sm btn-error" @click="confirmWgDelete">删除</button>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'VPNManager' })
import { ref, onMounted, onUnmounted, nextTick, watch } from 'vue'
import { getTauriAPI, isTauri } from '../../utils/tauri-api'
import { useToast } from '../../composables/useToast'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import { open } from '@tauri-apps/plugin-dialog'
import { readTextFile, readFile } from '@tauri-apps/plugin-fs'
import jsQR from 'jsqr'

const toast = useToast()

// ============ WireGuard State ============
interface WgConfig { id: string; name: string; privateKey: string; publicKey: string; address: string; dns?: string; mtu?: number; peerPublicKey: string; peerEndpoint: string; peerAllowedIPs: string; peerPersistentKeepalive?: number; presharedKey?: string; createdAt: string; updatedAt: string }
interface WgStatus { connected: boolean; configId: string | null; configName: string | null; state: string; log: string[]; connectedSince?: string; bytesSent: number; bytesReceived: number; latestHandshake?: string; tunIp?: string | null; peerEndpoint?: string | null; tunInterface?: string | null; routeWarnings?: string[]; endpointRoutes?: string[]; handshaking?: boolean; handshakeFailed?: boolean; retryCount?: number; linkState?: string }

const wgConfigs = ref<WgConfig[]>([])
const wgStatus = ref<WgStatus>({ connected: false, configId: null, configName: null, state: 'disconnected', log: [], bytesSent: 0, bytesReceived: 0 })
const wgLogs = ref<string[]>([])
const wgDuration = ref('')
const wgLogRef = ref<HTMLElement | null>(null)
const wgUserScrolledUp = ref(false)
function onWgLogScroll() {
  const el = wgLogRef.value
  if (!el) {return}
  const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 50
  wgUserScrolledUp.value = !atBottom
}
function scrollWgToBottom() {
  wgUserScrolledUp.value = false
  if (wgLogRef.value) {wgLogRef.value.scrollTop = wgLogRef.value.scrollHeight}
}
let wgPolling: any = null
let wgDurationTimer: any = null

// 连接详情面板展开状态 + 免密授权状态（仅桌面端查询，Web 保持 null 不渲染）
const showWgDetails = ref(false)
const wgPasswordless = ref<boolean | null>(null)
const wgPasswordlessLoading = ref(false)

// WireGuard form
const showWgForm = ref(false)
const editingWg = ref<WgConfig | null>(null)
const generatingKeys = ref(false)
const importingWg = ref(false)
const wgForm = ref<Record<string, any>>({ name: '', privateKey: '', publicKey: '', address: '10.0.0.2/32', dns: '', mtu: 1420, peerPublicKey: '', peerEndpoint: '', peerAllowedIPs: '0.0.0.0/0', peerPersistentKeepalive: 25, presharedKey: '' })

// ─── WireGuard 导入（配置文件 / 二维码） ───
// 解析结果回填表单（ParsedWgConfig 字段 → wgForm 字段）
function fillWgFormFromParsed(p: any, name: string) {
  wgForm.value.name = name;
  wgForm.value.privateKey = p.private_key || '';
  wgForm.value.publicKey = p.public_key || '';
  wgForm.value.address = p.address || '';
  wgForm.value.dns = p.dns || '';
  wgForm.value.mtu = p.mtu ?? 1420;
  wgForm.value.peerPublicKey = p.peer_public_key || '';
  wgForm.value.peerEndpoint = p.peer_endpoint || '';
  wgForm.value.peerAllowedIPs = p.peer_allowed_ips || '';
  wgForm.value.peerPersistentKeepalive = p.peer_persistent_keepalive ?? 25;
  wgForm.value.presharedKey = p.preshared_key || '';
  toast.success(`已导入「${name}」配置，核对后点击添加`);
}

// wgquick:// URI 解码（base64 或明文）
function decodeQrPayload(payload: string): string {
  const raw = payload.replace(/-/g, '+').replace(/_/g, '/');
  try {
    const dec = atob(raw);
    if (dec.includes('[Interface]') || dec.includes('[Peer]')) {return dec}
  } catch { /* 非 base64，按明文处理 */ }
  return payload;
}

// 导入 .conf 配置文件
async function importWgConf() {
  if (importingWg.value) {return}
  // Web 端拿不到本地绝对路径（plugin-dialog 未实现，浏览器沙箱本身也不给路径），
  // 而下面整条链路是按路径 readTextFile —— 故必须**明确告知**。
  // 修复前这里直接 await open() 且无 catch：Web 端表现为「点了没反应」。
  if (!isTauri()) {
    toast.warning('浏览器模式不支持按路径导入配置文件，请在桌面端使用，或手动粘贴配置内容')
    return
  }
  const file = await open({
    title: '选择 WireGuard 配置文件',
    multiple: false,
    filters: [{ name: 'WireGuard 配置', extensions: ['conf', 'txt', 'ini'] }],
  });
  if (!file || Array.isArray(file)) {return}
  importingWg.value = true;
  try {
    const content = await readTextFile(file);
    const baseName = file.split('/').pop()?.replace(/\.(conf|txt|ini)$/i, '') || 'WireGuard';
    const parsed = await getTauriAPI().wireguardParseConf(content, baseName);
    fillWgFormFromParsed(parsed, baseName);
  } catch (e: any) {
    toast.error('配置文件解析失败: ' + (e?.message || String(e)));
  } finally {
    importingWg.value = false;
  }
}

// 从二维码图片导入（官方 app 分享的二维码：内容为配置文件文本或 wgquick:// URI）
async function importWgQr() {
  if (importingWg.value) {return}
  // 同 importWgConf：Web 端无本地路径，明确告知而非静默无反应
  if (!isTauri()) {
    toast.warning('浏览器模式不支持按路径导入二维码图片，请在桌面端使用')
    return
  }
  const file = await open({
    title: '选择二维码图片',
    multiple: false,
    filters: [{ name: '二维码图片', extensions: ['png', 'jpg', 'jpeg', 'webp', 'bmp'] }],
  });
  if (!file || Array.isArray(file)) {return}
  importingWg.value = true;
  try {
    const bytes = await readFile(file);
    const blob = new Blob([bytes]);
    const bitmap = await createImageBitmap(blob);
    const canvas = document.createElement('canvas');
    canvas.width = bitmap.width;
    canvas.height = bitmap.height;
    const ctx = canvas.getContext('2d');
    if (!ctx) {throw new Error('无法创建画布上下文')}
    ctx.drawImage(bitmap, 0, 0);
    const imageData = ctx.getImageData(0, 0, bitmap.width, bitmap.height);
    const qr = jsQR(imageData.data, imageData.width, imageData.height);
    if (!qr?.data) {throw new Error('未识别到二维码，请换一张清晰的图片')}
    let content = qr.data.trim();
    if (content.startsWith('wgquick://')) {
      content = decodeQrPayload(content.slice('wgquick://'.length));
    }
    const baseName = file.split('/').pop()?.replace(/\.[^.]+$/, '') || 'WireGuard';
    const parsed = await getTauriAPI().wireguardParseConf(content, baseName);
    fillWgFormFromParsed(parsed, baseName);
  } catch (e: any) {
    toast.error('二维码导入失败: ' + (e?.message || String(e)));
  } finally {
    importingWg.value = false;
  }
}

// ============ Lifecycle ============
onMounted(async () => {
  await loadWgAll()
  await loadWgStatus()
  wgPolling = setInterval(loadWgStatus, 2000)
  wgDurationTimer = setInterval(updateWgDuration, 1000)
  if (isTauri()) { loadWgPasswordless() }
})

onUnmounted(() => {
  if (wgPolling) {clearInterval(wgPolling)}
  if (wgDurationTimer) {clearInterval(wgDurationTimer)}
})

watch(wgLogs, () => { nextTick(() => { if (wgLogRef.value && !wgUserScrolledUp.value) {wgLogRef.value.scrollTop = wgLogRef.value.scrollHeight} }) })

// ============ WireGuard Methods ============
async function loadWgAll() { try { wgConfigs.value = await getTauriAPI().wireguardGetAll() } catch(e:any) { console.error(e) } }
let wgStatusLoading = false
async function loadWgStatus() {
  // 防重入：2 秒轮询 + 手动触发可能重叠，慢响应时跳过本次
  if (wgStatusLoading) {return}
  wgStatusLoading = true
  try { const s = await getTauriAPI().wireguardGetStatus(); if (s) { wgStatus.value = s; if (s.log?.length) {wgLogs.value = s.log} } } catch {} finally { wgStatusLoading = false }
}
function updateWgDuration() { if (!wgStatus.value.connected || !wgStatus.value.connectedSince) { wgDuration.value = ''; return }; const s = (Date.now() - new Date(wgStatus.value.connectedSince).getTime()) / 1000; const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), sec = Math.floor(s % 60); wgDuration.value = h > 0 ? `${h}:${String(m).padStart(2, '0')}:${String(sec).padStart(2, '0')}` : `${m}:${String(sec).padStart(2, '0')}` }

async function generateKeypair() { generatingKeys.value = true; try { const r = await getTauriAPI().wireguardGenerateKeypair(); if (r) { wgForm.value.privateKey = r.privateKey; wgForm.value.publicKey = r.publicKey; toast.success('密钥对已生成') } } catch(e:any) { toast.error('生成失败: ' + e.message) } finally { generatingKeys.value = false } }

function editWgConfig(cfg: WgConfig) { editingWg.value = cfg; wgForm.value = { name: cfg.name, privateKey: cfg.privateKey || '', publicKey: cfg.publicKey || '', address: cfg.address || '10.0.0.2/32', dns: cfg.dns || '', mtu: cfg.mtu, peerPublicKey: cfg.peerPublicKey, peerEndpoint: cfg.peerEndpoint, peerAllowedIPs: cfg.peerAllowedIPs || '0.0.0.0/0', peerPersistentKeepalive: cfg.peerPersistentKeepalive, presharedKey: cfg.presharedKey || '' }; showWgForm.value = true }

async function saveWgConfig() { try { const data = { ...wgForm.value, mtu: wgForm.value.mtu !== '' && wgForm.value.mtu != null ? Number(wgForm.value.mtu) : null, peerPersistentKeepalive: wgForm.value.peerPersistentKeepalive !== '' && wgForm.value.peerPersistentKeepalive != null ? Number(wgForm.value.peerPersistentKeepalive) : null }; if (editingWg.value) { await getTauriAPI().wireguardUpdate({ ...data, id: editingWg.value.id }) } else { await getTauriAPI().wireguardAdd(data)    }; const wasEditing = !!editingWg.value; showWgForm.value = false; editingWg.value = null; await loadWgAll(); toast.success(wasEditing ? '已更新' : '已添加')} catch(e:any) { toast.error('保存失败: ' + e.message) } }

async function wgConnect(cfg: WgConfig) {
  // 已在连接/重连中：幂等忽略（重复点击不应打断握手）
  if (wgStatus.value.configId === cfg.id && wgStatus.value.state === 'connecting' && !wgStatus.value.connected) {
    toast.info(`正在连接 ${cfg.name}…请稍候`)
    return
  }
  if (wgStatus.value.connected) { await wgDisconnect(); await new Promise(r => setTimeout(r, 500)) }
  // 立即显示「正在连接」状态（connect 最长等 30s UDS，避免期间无反馈）
  wgStatus.value = { ...wgStatus.value, state: 'connecting', connected: false, configId: cfg.id, configName: cfg.name }
  try {
    await getTauriAPI().wireguardConnect(cfg.id, cfg.name, cfg.privateKey, cfg.peerPublicKey, cfg.peerEndpoint, cfg.presharedKey || undefined, cfg.address, cfg.mtu, cfg.peerAllowedIPs, cfg.dns)
    await loadWgStatus()
  } catch(e:any) {
    // 10s toast（默认 3s 一闪而过看不到报错内容）+ 日志面板自动滚到最新错误行
    toast.error(`连接失败（${cfg.name}）: ${e.message}`, 10000)
    await loadWgStatus()
    wgUserScrolledUp.value = false
    scrollWgToBottom()
  }
}

async function wgDisconnect() { try { await getTauriAPI().wireguardDisconnect(); await loadWgStatus(); toast.info('已断开') } catch(e:any) { toast.error('断开失败: ' + e.message, 10000) } }

// ============ 免密授权（仅桌面端） ============
async function loadWgPasswordless() {
  try { const r = await getTauriAPI().wireguardPasswordlessStatus(); wgPasswordless.value = !!r?.installed } catch { wgPasswordless.value = null }
}
async function installWgPasswordless() {
  if (wgPasswordlessLoading.value) {return}
  wgPasswordlessLoading.value = true
  try {
    await getTauriAPI().wireguardPasswordlessInstall()
    await loadWgPasswordless()
    if (wgPasswordless.value) { toast.success('免密授权已配置') } else { toast.error('未完成配置，请重试') }
  } catch (e: any) {
    toast.error('免密配置失败: ' + (e?.message || String(e)))
  } finally {
    wgPasswordlessLoading.value = false
  }
}

// 列表项状态辅助
function isActiveWg(cfg: WgConfig): boolean { return wgStatus.value.configId === cfg.id }
function wgStateDot(cfg: WgConfig): string {
  if (wgStatus.value.configId === cfg.id && wgStatus.value.connected) {return 'bg-success'}
  if (wgStatus.value.state === 'connecting' && wgStatus.value.configId === cfg.id) {return 'bg-info animate-pulse'}
  return 'bg-base-content/20'
}
// 点击列表项：当前项已连接/连接中则断开，否则连接（IDEA/VPN 客户端直觉交互）
function toggleWg(cfg: WgConfig) {
  // connecting 期间点击当前项：**不断开**（会打断正在进行/重试中的握手）。
  // 仅给出明确反馈；断开请用「断开」按钮（仅在已连接时出现）。
  if (wgStatus.value.configId === cfg.id && wgStatus.value.state === 'connecting' && !wgStatus.value.connected) {
    toast.info(`正在连接 ${cfg.name}…请稍候`)
    return
  }
  if (wgStatus.value.configId === cfg.id && wgStatus.value.connected) {
    wgDisconnect()
  } else {
    wgConnect(cfg)
  }
}
function selectWgConfig(cfg: WgConfig) {
  // 点击配置项：回填表单打开编辑（此前为空函数，点了没反应）
  editingWg.value = cfg
  wgForm.value = {
    name: cfg.name,
    privateKey: cfg.privateKey || '',
    publicKey: cfg.publicKey || '',
    address: cfg.address || '10.0.0.2/32',
    dns: cfg.dns || '',
    mtu: cfg.mtu ?? 1420,
    peerPublicKey: cfg.peerPublicKey || '',
    peerEndpoint: cfg.peerEndpoint || '',
    peerAllowedIPs: cfg.peerAllowedIPs || '0.0.0.0/0',
    peerPersistentKeepalive: cfg.peerPersistentKeepalive ?? 25,
    presharedKey: cfg.presharedKey || '',
  }
  showWgForm.value = true
}

// 待删除的 WireGuard 配置（替代 window.confirm——Tauri 中原生 confirm 不弹窗）
const wgDeleteTarget = ref<WgConfig | null>(null)

async function wgDelete(cfg: WgConfig) {
  wgDeleteTarget.value = cfg
}

async function confirmWgDelete() {
  if (!wgDeleteTarget.value) {return}
  const cfg = wgDeleteTarget.value
  wgDeleteTarget.value = null
  try {
    await getTauriAPI().wireguardDelete(cfg.id)
    await loadWgAll()
    toast.success('已删除')
  } catch (e: any) { toast.error('删除失败: ' + e.message) }
}

function formatBytes(bytes: number): string { if (bytes < 1024) {return bytes + ' B';} if (bytes < 1048576) {return (bytes / 1024).toFixed(1) + ' KB';} return (bytes / 1048576).toFixed(1) + ' MB' }

// 当前活动（连接中/已连接）的配置，供详情面板取 peerAllowedIPs/DNS/Keepalive
function activeWgConfig(): WgConfig | undefined { return wgConfigs.value.find(c => c.id === wgStatus.value.configId) }

// 最近握手相对时间（RFC3339 → "12秒前"/"3分钟前"），空/无法解析显示"未握手"
function fmtAgo(iso?: string | null): string {
  if (!iso) {return '未握手'}
  const t = new Date(iso).getTime()
  if (Number.isNaN(t)) {return '未握手'}
  const s = Math.max(0, Math.floor((Date.now() - t) / 1000))
  if (s < 60) {return `${s}秒前`}
  if (s < 3600) {return `${Math.floor(s / 60)}分钟前`}
  if (s < 86400) {return `${Math.floor(s / 3600)}小时前`}
  return `${Math.floor(s / 86400)}天前`
}

// 链路状态文案（P2）：由后端 linkState 映射（up / reconnecting / connecting / down）
function linkStateText(): string {
  const ls = wgStatus.value.linkState
  if (wgStatus.value.connected) {return '正常'}
  if (ls === 'reconnecting') {return '重连中…'}
  if (ls === 'connecting') {return '握手中…'}
  if (ls === 'up') {return '正常'}
  return '未连接'
}
function linkStateClass(): string {
  if (wgStatus.value.connected) {return 'text-success'}
  if (wgStatus.value.linkState === 'reconnecting' || wgStatus.value.linkState === 'connecting') {return 'text-warning'}
  return 'text-base-content/60'
}

function getLogClass(line: string): string {
  if (line.includes('✅') || line.includes('成功') || line.includes('Completed')) {return 'text-[#a6e3a1]'}
  if (line.includes('❌') || line.includes('⚠️') || line.includes('错误') || line.includes('Error') || line.includes('FAILED')) {return 'text-[#f38ba8]'}
  if (line.includes('⏳') || line.includes('连接中')) {return 'text-[#f9e2af]'}
  return ''
}
</script>
