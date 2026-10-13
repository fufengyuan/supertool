<template>
  <div>
    <!-- 工具栏 -->
    <div class="flex items-center justify-between mb-3">
      <h3 class="text-base font-semibold m-0">Stream 配置</h3>
      <button @click="openAddDialog" class="btn btn-primary btn-sm">
        <SvgIcon name="plus" size="14" /> 新增 Stream
      </button>
    </div>

    <!-- 加载中 -->
    <div v-if="loading" class="flex items-center justify-center py-8 text-base-content/50">
      <SvgIcon name="clock" size="14" /> 加载中...
    </div>

    <!-- 空状态 -->
    <div v-else-if="streams.length === 0" class="flex flex-col items-center justify-center py-8 text-base-content/50">
      <SvgIcon name="zap" size="24" class="mb-2 opacity-50" />
      <p class="text-sm">暂无 Stream 配置</p>
    </div>

    <!-- 表格 -->
    <div v-else class="overflow-x-auto">
      <table class="table table-zebra table-xs">
        <thead>
          <tr>
            <th>监听</th>
            <th>协议</th>
            <th>代理目标</th>
            <th class="text-center">SSL</th>
            <th class="w-16 text-center">启用</th>
            <th class="w-24 text-center">操作</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="stream in streams" :key="stream.id">
            <td class="font-mono text-xs">{{ stream.listen || '-' }}</td>
            <td>
              <span class="badge badge-xs" :class="stream.protocol === 'UDP' ? 'badge-warning' : 'badge-info'">
                {{ stream.protocol || 'TCP' }}
              </span>
            </td>
            <td class="text-xs">{{ stream.proxyPass || stream.proxyUpstreamId || '-' }}</td>
            <td class="text-center">
              <span v-if="stream.ssl" class="badge badge-xs badge-success">SSL</span>
              <span v-else class="badge badge-xs badge-ghost">否</span>
            </td>
            <td class="text-center">
              <input
                type="checkbox"
                :checked="stream.enabled !== false"
                @change="toggleEnabled(stream)"
                class="checkbox checkbox-xs"
              />
            </td>
            <td class="text-center">
              <div class="flex items-center justify-center gap-0.5">
                <button @click="openEditDialog(stream)" class="btn btn-ghost btn-xs btn-square" title="编辑">
                  <SvgIcon name="pencil" size="12" />
                </button>
                <button @click="onDeleteStream(stream.id)" class="btn btn-ghost btn-xs btn-square text-error" title="删除">
                  <SvgIcon name="trash" size="12" />
                </button>
              </div>
            </td>
          </tr>
        </tbody>
      </table>
    </div>

    <!-- 新增/编辑弹窗 -->
    <div v-if="showDialog" class="modal modal-open">
      <div class="modal-box relative max-w-xl">
        <button @click="closeDialog" class="absolute top-3 right-3 btn btn-ghost btn-sm btn-square rounded-full" title="关闭"><SvgIcon name="x" size="16" /></button>
        <h3 class="font-bold text-lg">{{ editingStream ? '编辑 Stream' : '新增 Stream' }}</h3>

        <div class="grid grid-cols-2 gap-x-4 gap-y-2 mt-3">
          <!-- 监听地址 -->
          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">监听地址</label>
            <input v-model="form.listen" placeholder="0.0.0.0:80" class="input input-sm input-bordered w-full" />
          </div>

          <!-- 协议 -->
          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">协议</label>
            <select v-model="form.protocol" class="select select-sm select-bordered w-28">
              <option value="TCP">TCP</option>
              <option value="UDP">UDP</option>
            </select>
          </div>

          <!-- 代理目标 -->
          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">代理目标 (proxyPass)</label>
            <input v-model="form.proxyPass" placeholder="例如：127.0.0.1:3000" class="input input-sm input-bordered w-full" />
          </div>

          <!-- 代理 Upstream -->
          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">代理 Upstream</label>
            <select v-model="form.proxyUpstreamId" class="select select-sm select-bordered w-full">
              <option value="">无</option>
              <option v-for="up in upstreams" :key="up.id" :value="up.id">{{ up.name }} ({{ up.proxyType === 1 ? 'TCP' : up.proxyType === 2 ? 'UDP' : 'HTTP' }})</option>
            </select>
          </div>

          <!-- SSL -->
          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">SSL</label>
            <label class="flex items-center gap-2 text-xs cursor-pointer mt-0.5">
              <input type="checkbox" v-model="form.ssl" class="checkbox checkbox-xs" />
              开启 SSL
            </label>
          </div>

          <!-- certId (仅 SSL 开启时显示) -->
          <div v-if="form.ssl" class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">证书 ID</label>
            <input v-model="form.certId" placeholder="证书 ID" class="input input-sm input-bordered w-full" />
          </div>

          <!-- 描述 -->
          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">描述</label>
            <input v-model="form.descr" placeholder="可选描述" class="input input-sm input-bordered w-full" />
          </div>

          <!-- 启用 -->
          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">启用</label>
            <label class="flex items-center gap-2 text-xs cursor-pointer mt-0.5">
              <input type="checkbox" v-model="form.enabled" class="checkbox checkbox-xs" />
              启用
            </label>
          </div>
        </div>

        <!-- 隐藏 paramJson -->
        <textarea v-model="form.paramJson" class="hidden"></textarea>

        <div class="modal-action">
          <button @click="closeDialog" class="btn btn-ghost btn-sm">取消</button>
          <button @click="onSave" class="btn btn-primary btn-sm" :disabled="!form.listen">保存</button>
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
const editingStream = ref<any>(null)
const api = getTauriAPI()
const upstreams = ref<any[]>([])

// 主数据
const streams = ref<any[]>([])

// 表单
const form = ref({
  id: '',
  presetId: '',
  listen: '0.0.0.0:80',
  protocol: 'TCP',
  proxyPass: '',
  proxyUpstreamId: '',
  ssl: false,
  certId: '',
  descr: '',
  enabled: true,
  paramJson: '',
  createdAt: '',
  updatedAt: '',
})

async function loadStreams() {
  if (!props.presetId) {return}
  loading.value = true
  try {
    const [strResult, upResult] = await Promise.all([
      api.getStreamsByPreset(props.presetId),
      api.getUpstreamsByPreset(props.presetId),
    ])
    streams.value = strResult?.data ?? strResult ?? []
    upstreams.value = upResult?.data ?? upResult ?? []
  } catch (err: any) {
    toast.error('加载 Stream 失败: ' + (err?.message || err))
  } finally {
    loading.value = false
  }
}

watch(() => props.presetId, () => { loadStreams() }, { immediate: true })

function resetForm() {
  form.value = {
    id: crypto.randomUUID(),
    presetId: props.presetId,
    listen: '0.0.0.0:80',
    protocol: 'TCP',
    proxyPass: '',
    proxyUpstreamId: '',
    ssl: false,
    certId: '',
    descr: '',
    enabled: true,
    paramJson: '',
    createdAt: new Date().toISOString(),
    updatedAt: new Date().toISOString(),
  }
}

function openAddDialog() {
  editingStream.value = null
  resetForm()
  showDialog.value = true
}

function openEditDialog(stream: any) {
  editingStream.value = stream
  form.value = { ...stream }
  showDialog.value = true
}

function closeDialog() {
  showDialog.value = false
  editingStream.value = null
}

async function onSave() {
  try {
    const data = {
      ...form.value,
      updatedAt: new Date().toISOString(),
    }

    if (editingStream.value) {
      await api.updateNginxStream(data)
      const idx = streams.value.findIndex((s) => s.id === data.id)
      if (idx !== -1) {streams.value[idx] = data}
      toast.success('Stream 已更新')
    } else {
      const result = await api.addNginxStream(data)
      const saved = result?.data ?? result
      streams.value.push({ ...data, ...saved })
      toast.success('Stream 已添加')
    }

    closeDialog()
    await loadStreams()
  } catch (err: any) {
    toast.error('保存失败: ' + (err?.message || err))
  }
}

async function onDeleteStream(id: string) {
  if (!(await confirmDialog('确定删除此 Stream？', { title: '确认', kind: 'warning' }))) {return}
  try {
    await api.deleteNginxStream(id)
    streams.value = streams.value.filter((s) => s.id !== id)
    toast.success('Stream 已删除')
  } catch (err: any) {
    toast.error('删除失败: ' + (err?.message || err))
  }
}

async function toggleEnabled(stream: any) {
  stream.enabled = !stream.enabled
  stream.updatedAt = new Date().toISOString()
  try {
    await api.updateNginxStream(stream)
  } catch (err: any) {
    toast.error('更新失败: ' + (err?.message || err))
    stream.enabled = !stream.enabled
  }
}
</script>
