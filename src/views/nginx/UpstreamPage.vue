<template>
  <div>
    <!-- 工具栏 -->
    <div class="flex items-center justify-between mb-3">
      <h3 class="text-base font-semibold m-0">Upstream 配置</h3>
      <button @click="openAddDialog" class="btn btn-primary btn-sm">
        <SvgIcon name="plus" size="14" /> 新增 Upstream
      </button>
    </div>

    <!-- 加载中 -->
    <div v-if="loading" class="flex items-center justify-center py-8 text-base-content/50">
      <SvgIcon name="clock" size="14" /> 加载中...
    </div>

    <!-- 空状态 -->
    <div v-else-if="upstreams.length === 0" class="flex flex-col items-center justify-center py-8 text-base-content/50">
      <SvgIcon name="layers" size="24" class="mb-2 opacity-50" />
      <p class="text-sm">暂无 Upstream 配置</p>
    </div>

    <!-- 表格 -->
    <div v-else class="overflow-x-auto">
      <table class="table table-zebra table-xs">
        <thead>
          <tr>
            <th>代理类型</th>
            <th>名称</th>
            <th>策略</th>
            <th>描述</th>
            <th class="text-center">节点监控</th>
            <th class="w-28 text-center">操作</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="upstream in upstreams" :key="upstream.id">
            <td>
              <span class="badge badge-sm" :class="upstream.proxyType === 1 ? 'badge-info' : upstream.proxyType === 2 ? 'badge-warning' : 'badge-ghost'">
                {{ upstream.proxyType === 1 ? 'TCP' : upstream.proxyType === 2 ? 'UDP' : 'HTTP' }}
              </span>
            </td>
            <td class="font-medium">{{ upstream.name }}</td>
            <td>
              <span class="badge badge-sm badge-ghost">{{ strategyLabel(upstream.strategy) }}</span>
            </td>
            <td class="text-base-content/60 text-sm">{{ upstream.descr || '-' }}</td>
            <td class="text-center">
              <!-- 节点监控开关：开启后周期 TCP 探测节点，状态变化发告警邮件 -->
              <input
                type="checkbox"
                class="toggle toggle-xs"
                :checked="upstream.monitor === true || upstream.monitor === 1"
                @change="toggleMonitor(upstream, ($event.target as HTMLInputElement).checked)"
                title="开启后周期探测该 upstream 的节点，异常时发告警邮件"
              />
            </td>
            <td class="text-center">
              <div class="flex items-center justify-center gap-0.5">
                <button @click="openEditDialog(upstream)" class="btn btn-ghost btn-xs btn-square" title="编辑">
                  <SvgIcon name="pencil" size="14" />
                </button>
                <button @click="onCloneUpstream(upstream)" class="btn btn-ghost btn-xs btn-square" title="克隆">
                  <SvgIcon name="clipboard" size="14" />
                </button>
                <button @click="onDeleteUpstream(upstream.id)" class="btn btn-ghost btn-xs btn-square text-error" title="删除">
                  <SvgIcon name="trash" size="14" />
                </button>
              </div>
            </td>
          </tr>
        </tbody>
      </table>
    </div>

    <!-- 新增/编辑弹窗 - 抽屉式 -->
    <div v-if="showDialog" class="fixed inset-0 z-50">
      <div class="fixed inset-0 bg-black/50" @click="closeDialog"></div>
      <div class="fixed inset-y-0 right-0 w-[88%] bg-base-100 shadow-2xl flex flex-col">
        <!-- 标题栏 -->
        <div class="flex items-center justify-between px-6 py-4 border-b border-base-content/10 shrink-0">
          <h3 class="font-bold text-lg">{{ editingUpstream ? '编辑 Upstream' : '新增 Upstream' }}</h3>
          <button @click="closeDialog" class="btn btn-ghost btn-sm btn-square">
            <SvgIcon name="x" size="18" />
          </button>
        </div>
        <!-- 内容区 -->
        <div class="flex-1 overflow-y-auto px-6 py-5 space-y-5">
          <!-- 基本配置 -->
          <div class="border border-base-content/10 rounded-xl bg-base-200/20">
            <div class="px-5 py-2.5 border-b border-base-content/10">
              <h4 class="text-sm font-semibold">基本配置</h4>
            </div>
            <div class="p-5">
              <div class="grid grid-cols-3 gap-x-5 gap-y-3">
                <div class="flex flex-col gap-1">
                  <label class="text-xs text-base-content/70">名称 <span class="text-error">*</span></label>
                  <input v-model="form.name" placeholder="例如：backend-api" class="input input-sm input-bordered w-full" />
                </div>
                <div class="flex flex-col gap-1">
                  <label class="text-xs text-base-content/70">代理类型</label>
                  <select v-model="form.proxyType" class="select select-sm select-bordered">
                    <option :value="0">HTTP</option>
                    <option :value="1">TCP</option>
                    <option :value="2">UDP</option>
                  </select>
                </div>
                <div class="flex flex-col gap-1">
                  <label class="text-xs text-base-content/70">负载均衡策略</label>
                  <select v-model="form.strategy" class="select select-sm select-bordered w-full">
                    <option value="polling">轮询 (polling)</option>
                    <option value="ip_hash">IP Hash</option>
                    <option value="least_conn">最小连接</option>
                    <option value="random">随机</option>
                  </select>
                </div>
                <div class="flex flex-col gap-1 col-span-3">
                  <label class="text-xs text-base-content/70">描述</label>
                  <input v-model="form.descr" placeholder="可选描述" class="input input-sm input-bordered w-full" />
                </div>
              </div>
            </div>
          </div>

          <textarea v-model="form.paramJson" class="hidden"></textarea>

          <!-- 上游服务器列表 -->
          <div class="border border-base-content/10 rounded-xl bg-base-200/20">
            <div class="px-5 py-2.5 border-b border-base-content/10">
              <div class="flex items-center justify-between">
                <h4 class="text-sm font-semibold">上游服务器</h4>
                <div class="flex items-center gap-2">
                  <button @click="showBatchAdd = true" class="btn btn-ghost btn-xs">
                    <SvgIcon name="menu" size="12" /> 批添加
                  </button>
                  <button @click="onAddUpstreamServer" class="btn btn-primary btn-xs">
                    <SvgIcon name="plus" size="12" /> 新增
                  </button>
                </div>
              </div>
            </div>
            <div class="p-4">
            <div v-if="upstreamServers.length === 0" class="text-center py-4 text-base-content/50 text-sm">
              暂无上游服务器，请点击上方按钮添加
            </div>
            <div v-else class="overflow-x-auto">
              <table class="table table-zebra table-xs">
                <thead>
                  <tr>
                    <th>地址</th>
                    <th>端口</th>
                    <th>权重</th>
                    <th>最大失败</th>
                    <th>超时</th>
                    <th>最大连接</th>
                    <th class="text-center">状态</th>
                    <th class="text-center">节点健康</th>
                    <th class="w-16 text-center">操作</th>
                  </tr>
                </thead>
                <tbody>
                  <tr v-for="(svr, idx) in upstreamServers" :key="svr._key || idx">
                    <td><input v-model="svr.address" placeholder="127.0.0.1" class="input input-bordered input-xs w-28" /></td>
                    <td><input v-model.number="svr.port" type="number" placeholder="80" class="input input-bordered input-xs w-16" /></td>
                    <td><input v-model.number="svr.weight" type="number" placeholder="1" class="input input-bordered input-xs w-14" @input="markExplicit(svr, 'weightExplicit')" /></td>
                    <td><input v-model.number="svr.maxFails" type="number" placeholder="3" class="input input-bordered input-xs w-14" @input="markExplicit(svr, 'maxFailsExplicit')" /></td>
                    <td><input v-model="svr.failTimeout" placeholder="10s" class="input input-bordered input-xs w-16" @input="markExplicit(svr, 'failTimeoutExplicit')" /></td>
                    <td><input v-model.number="svr.maxConns" type="number" placeholder="0" class="input input-bordered input-xs w-14" @input="markExplicit(svr, 'maxConnsExplicit')" /></td>
                    <td class="text-center">
                      <!-- 与参考端一致：状态为 3 值互斥（无/备用/下线）。
                           原用两个独立 checkbox，可勾出语义矛盾的 backup+down。 -->
                      <select
                        :value="serverStatus(svr)"
                        @change="setServerStatus(svr, ($event.target as HTMLSelectElement).value)"
                        class="select select-bordered select-xs w-20"
                      >
                        <option value="none">无</option>
                        <option value="backup">备用</option>
                        <option value="down">下线</option>
                      </select>
                    </td>
                    <td class="text-center">
                      <!-- 节点健康：-1 未检测 / 0 不可达 / 1 可达（由监控探测回写） -->
                      <span
                        v-if="svr.monitorStatus === 1"
                        class="badge badge-xs badge-success"
                        title="最近一次探测可达"
                      >可达</span>
                      <span
                        v-else-if="svr.monitorStatus === 0"
                        class="badge badge-xs badge-error"
                        title="最近一次探测不可达"
                      >不可达</span>
                      <span v-else class="text-base-content/40 text-xs" title="尚未探测（需开启节点监控）">—</span>
                    </td>
                    <td class="text-center">
                      <button @click="removeUpstreamServer(idx)" class="btn btn-ghost btn-xs btn-square text-error" title="删除">
                        <SvgIcon name="x" size="12" />
                      </button>
                    </td>
                  </tr>
                </tbody>
              </table>
            </div>
            </div>
          </div>

          <!-- 批添加弹窗 -->
          <div v-if="showBatchAdd" class="modal modal-open">
            <div class="modal-box relative max-w-lg">
              <button @click="showBatchAdd = false" class="absolute top-3 right-3 btn btn-ghost btn-sm btn-square rounded-full" title="关闭"><SvgIcon name="x" size="16" /></button>
              <h3 class="font-bold text-lg">批添加上游服务器</h3>
              <p class="text-xs text-base-content/60 mt-1">每行一个服务器，格式：<code>ip:port</code>，可选 <code>weight=N max_fails=N fail_timeout=T max_conns=N backup down</code></p>
              <textarea v-model="batchAddText" class="textarea textarea-bordered w-full font-mono text-xs mt-3" rows="10"
                placeholder="127.0.0.1:8080 weight=5 max_fails=2&#10;192.168.1.10:9090 weight=3 backup&#10;10.0.0.1:3000 down"
              ></textarea>
              <div class="modal-action">
                <button @click="showBatchAdd = false" class="btn btn-ghost btn-sm">取消</button>
                <button @click="onBatchAddServers" class="btn btn-primary btn-sm" :disabled="!batchAddText.trim()">确认添加</button>
              </div>
            </div>
          </div>
        </div>
        <!-- 底部操作栏 -->
        <div class="flex items-center justify-end gap-2 px-6 py-4 border-t border-base-content/10 shrink-0">
          <button @click="closeDialog" class="btn btn-ghost btn-sm">取消</button>
          <button @click="onSave" class="btn btn-primary btn-sm" :disabled="!form.name">保存</button>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, watch } from 'vue'
import { getTauriAPI } from '../../utils/tauri-api'
import { useToast } from '../../composables/useToast'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import { confirmDialog } from '@/utils/confirmDialog'

const props = defineProps<{ presetId: string }>()

const toast = useToast()
const loading = ref(false)
const showDialog = ref(false)
const showBatchAdd = ref(false)
const batchAddText = ref('')
const editingUpstream = ref<any>(null)
const api = getTauriAPI()

// 主数据
const upstreams = ref<any[]>([])

// 表单
const form = ref({
  id: '',
  presetId: '',
  name: '',
  proxyType: 0,
  strategy: 'polling',
  descr: '',
  paramJson: '',
  monitor: false,
  createdAt: '',
  updatedAt: '',
})

// 子表 - 上游服务器
const upstreamServers = ref<any[]>([])

function strategyLabel(strategy: string) {
  const map: Record<string, string> = {
    polling: '轮询',
    ip_hash: 'IP Hash',
    least_conn: '最小连接',
    random: '随机',
  }
  return map[strategy] || strategy || '轮询'
}

async function loadUpstreams() {
  if (!props.presetId) {return}
  loading.value = true
  try {
    const result = await api.getUpstreamsByPreset(props.presetId)
    upstreams.value = result?.data ?? result ?? []
  } catch (err: any) {
    toast.error('加载 Upstream 失败: ' + (err?.message || err))
  } finally {
    loading.value = false
  }
}

watch(() => props.presetId, () => { loadUpstreams() }, { immediate: true })

function resetForm() {
  form.value = {
    id: crypto.randomUUID(),
    presetId: props.presetId,
    name: '',
    proxyType: 0,
    strategy: 'polling',
    descr: '',
    paramJson: '',
    monitor: false,
    createdAt: new Date().toISOString(),
    updatedAt: new Date().toISOString(),
  }
  upstreamServers.value = []
}

function openAddDialog() {
  editingUpstream.value = null
  resetForm()
  showDialog.value = true
}

async function openEditDialog(upstream: any) {
  editingUpstream.value = upstream
  form.value = { ...upstream }
  showDialog.value = true
  // 加载关联的上游服务器
  try {
    const result = await api.getUpstreamServers(upstream.id)
    upstreamServers.value = (result?.data ?? result ?? []).map((s: any) => ({ ...s, _key: crypto.randomUUID() }))
  } catch (err: any) {
    toast.error('加载上游服务器失败: ' + (err?.message || err))
    upstreamServers.value = []
  }
}

function closeDialog() {
  showDialog.value = false
  editingUpstream.value = null
}

function onAddUpstreamServer() {
  upstreamServers.value.push({
    upstreamId: form.value.id,
    address: '',
    port: 80,
    weight: 1,
    maxFails: 3,
    failTimeout: '10s',
    maxConns: 0,
    backup: false,
    down: false,
    _key: crypto.randomUUID(),
    _isNew: true,
  })
}

/// P0-4: 用户手动改过该字段后标记为显式填写，后端据此原样输出
/// （否则 max_fails=3 这类「恰好等于默认值」的写法会被静默丢弃）
function markExplicit(svr: any, flag: string) {
  svr[flag] = true
}

/// 由两个布尔派生 3 值状态（与参考端 'none'/'backup'/'down' 对齐）
function serverStatus(svr: any): string {
  if (svr.backup) return 'backup'
  if (svr.down) return 'down'
  return 'none'
}

/// 设置状态：3 值互斥，避免出现语义矛盾的 backup+down
function setServerStatus(svr: any, status: string) {
  svr.backup = status === 'backup'
  svr.down = status === 'down'
}

function onBatchAddServers() {
  const lines = batchAddText.value.trim().split('\n').filter(l => l.trim())
  let added = 0
  for (const line of lines) {
    const parsed = parseServerLine(line.trim())
    if (parsed) {
      upstreamServers.value.push({
        upstreamId: form.value.id,
        address: parsed.address,
        port: parsed.port,
        weight: parsed.weight ?? 1,
        maxFails: parsed.maxFails ?? 3,
        failTimeout: parsed.failTimeout ?? '10s',
        maxConns: parsed.maxConns ?? 0,
        // 状态互斥：backup 优先（与参考端 3 值 select 语义一致，
        // 源文本同时出现 backup/down 时不会产生矛盾组合）
        backup: parsed.backup ?? false,
        down: !parsed.backup && (parsed.down ?? false),
        // 批量粘贴时，源文本里出现过的参数即为显式填写
        weightExplicit: parsed.weight !== undefined,
        maxFailsExplicit: parsed.maxFails !== undefined,
        failTimeoutExplicit: parsed.failTimeout !== undefined,
        maxConnsExplicit: parsed.maxConns !== undefined,
        _key: crypto.randomUUID(),
        _isNew: true,
      })
      added++
    }
  }
  showBatchAdd.value = false
  batchAddText.value = ''
  toast.success(`已添加 ${added} 个上游服务器`)
}

function removeUpstreamServer(idx: number) {
  const svr = upstreamServers.value[idx]
  if (svr._isNew) {
    // 新增项未持久化，直接移除
    upstreamServers.value.splice(idx, 1)
  } else {
    // 已持久化的标记删除，保存时统一提交
    svr._deleted = true
  }
}

function parseServerLine(line: string): { address: string; port: number; weight?: number; maxFails?: number; failTimeout?: string; maxConns?: number; backup?: boolean; down?: boolean } | null {
  // Remove comments
  line = line.replace(/#.*$/, '').trim()
  if (!line) {return null}

  let address = ''
  let port = 80
  let weight: number | undefined
  let maxFails: number | undefined
  let failTimeout: string | undefined
  let maxConns: number | undefined
  let backup: boolean | undefined
  let down: boolean | undefined

  // Parse flags
  const backupMatch = line.match(/\bbackup\b/i)
  if (backupMatch) { backup = true; line = line.replace(/\bbackup\b/gi, '') }

  const downMatch = line.match(/\bdown\b/i)
  if (downMatch) { down = true; line = line.replace(/\bdown\b/gi, '') }

  // Parse key=value params
  const weightMatch = line.match(/weight\s*=\s*(\d+)/i)
  if (weightMatch) { weight = parseInt(weightMatch[1]); line = line.replace(/weight\s*=\s*\d+/gi, '') }

  const maxFailsMatch = line.match(/max_fails\s*=\s*(\d+)/i)
  if (maxFailsMatch) { maxFails = parseInt(maxFailsMatch[1]); line = line.replace(/max_fails\s*=\s*\d+/gi, '') }

  const failTimeoutMatch = line.match(/fail_timeout\s*=\s*(\S+)/i)
  if (failTimeoutMatch) { failTimeout = failTimeoutMatch[1]; line = line.replace(/fail_timeout\s*=\s*\S+/gi, '') }

  const maxConnsMatch = line.match(/max_conns\s*=\s*(\d+)/i)
  if (maxConnsMatch) { maxConns = parseInt(maxConnsMatch[1]); line = line.replace(/max_conns\s*=\s*\d+/gi, '') }

  // Clean and parse address:port
  line = line.trim()
  const parts = line.split(':')
  if (parts.length >= 2) {
    address = parts[0].trim()
    port = parseInt(parts[1].trim()) || 80
  } else {
    address = parts[0].trim()
  }

  if (!address) {return null}
  return { address, port, weight, maxFails, failTimeout, maxConns, backup, down }
}

/// 切换节点监控开关（开启后周期探测该 upstream 的节点并发告警邮件）
async function toggleMonitor(upstream: any, enabled: boolean) {
  try {
    const updated = {
      ...upstream,
      monitor: enabled,
      updatedAt: new Date().toISOString(),
    }
    await api.updateNginxUpstream(updated)
    const idx = upstreams.value.findIndex(u => u.id === updated.id)
    if (idx !== -1) { upstreams.value[idx] = updated }
    toast.success(enabled ? '已开启节点监控' : '已关闭节点监控')
  } catch (err: any) {
    toast.error('切换节点监控失败: ' + (err?.message || err))
  }
}

async function onSave() {
  try {
    if (editingUpstream.value) {
      // 更新
      const updated = { ...form.value, updatedAt: new Date().toISOString() }
      await api.updateNginxUpstream(updated)
      // 替换列表中的记录
      const idx = upstreams.value.findIndex(u => u.id === updated.id)
      if (idx !== -1) {upstreams.value[idx] = updated}
      toast.success('Upstream 已更新')
    } else {
      // 新增
      const result = await api.addNginxUpstream(form.value)
      const saved = result?.data ?? result
      upstreams.value.push({ ...form.value, ...saved })
      toast.success('Upstream 已添加')
    }

    // 保存上游服务器
    for (const svr of upstreamServers.value) {
      svr.upstreamId = form.value.id
      if (svr._isNew) {
        // 新增：不预设 id，由后端生成
        const { _key, _isNew, ...payload } = svr
        void _key; void _isNew
        try {
          const result = await api.addNginxUpstreamServer(payload)
          const saved = result?.data ?? result
          if (saved?.id) { svr.id = saved.id }
          svr._isNew = false
        } catch (err: any) {
          toast.error(`保存上游服务器 ${svr.address} 失败: ` + (err?.message || err))
        }
      } else if (svr.id && !svr._deleted) {
        try {
          await api.updateNginxUpstreamServer(svr)
        } catch (err: any) {
          toast.error(`更新上游服务器 ${svr.address} 失败: ` + (err?.message || err))
        }
      }
    }
    // 删除标记为 _deleted 的服务器
    for (const svr of upstreamServers.value) {
      if (svr._deleted && svr.id) {
        try {
          await api.deleteNginxUpstreamServer(svr.id)
        } catch (err: any) {
          toast.error(`删除上游服务器 ${svr.address} 失败: ` + (err?.message || err))
        }
      }
    }

    closeDialog()
    await loadUpstreams()
  } catch (err: any) {
    toast.error('保存失败: ' + (err?.message || err))
  }
}

async function onCloneUpstream(upstream: any) {
  const clone = {
    ...upstream,
    id: crypto.randomUUID(),
    name: upstream.name + ' (副本)',
    createdAt: new Date().toISOString(),
    updatedAt: new Date().toISOString(),
  }
  try {
    await api.addNginxUpstream(clone)
    toast.success('Upstream 已克隆')
    await loadUpstreams()
  } catch (err: any) {
    toast.error('克隆失败: ' + (err?.message || err))
  }
}

async function onDeleteUpstream(id: string) {
  if (!(await confirmDialog('确定删除此 Upstream？其下所有上游服务器也会被删除。', { title: '确认', kind: 'warning' }))) {return}
  try {
    await api.deleteNginxUpstream(id)
    upstreams.value = upstreams.value.filter(u => u.id !== id)
    toast.success('Upstream 已删除')
  } catch (err: any) {
    toast.error('删除失败: ' + (err?.message || err))
  }
}
</script>
