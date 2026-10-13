<template>
  <div class="flex flex-col gap-3">
    <!-- 工具栏 -->
    <div class="flex items-center justify-between">
      <div class="text-xs text-base-content/60">
        共 {{ dirs.length }} 个静态站点目录
        <span class="ml-2 text-base-content/40">上传会将本地目录打包后解压到目标 webroot</span>
      </div>
      <button @click="openAddDialog" class="btn btn-primary btn-sm">
        <SvgIcon name="plus" size="12" /> 新增站点目录
      </button>
    </div>

    <!-- 列表 -->
    <div v-if="loading" class="py-8 text-center text-sm text-base-content/50">加载中…</div>
    <div v-else-if="dirs.length === 0" class="py-12 text-center text-sm text-base-content/40">
      <SvgIcon name="globe" size="32" class="mx-auto mb-2 opacity-40" />
      <div>暂无静态站点目录</div>
      <div class="mt-1 text-xs">添加后可把本地目录一键上传到服务器的 webroot</div>
    </div>
    <div v-else class="overflow-x-auto rounded-lg border border-base-content/10">
      <table class="table table-zebra table-xs">
        <thead>
          <tr>
            <th>名称</th>
            <th>目标目录</th>
            <th>服务器</th>
            <th>描述</th>
            <th class="text-center">最近上传</th>
            <th class="w-28 text-center">操作</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="d in dirs" :key="d.id">
            <td class="font-medium">{{ d.name }}</td>
            <td class="text-xs font-mono text-base-content/70 truncate max-w-[200px]" :title="d.dir">{{ d.dir }}</td>
            <td class="text-xs">
              <span v-if="d.serverId" class="font-mono">{{ serverLabel(d.serverId) }}</span>
              <span v-else class="text-base-content/40">跟随预设</span>
            </td>
            <td class="text-xs text-base-content/60">{{ d.descr || '-' }}</td>
            <td class="text-center text-xs text-base-content/50">{{ d.lastUploadAt || '-' }}</td>
            <td class="text-center">
              <div class="flex items-center justify-center gap-0.5">
                <button
                  @click="onUpload(d)"
                  :disabled="busyId === d.id"
                  class="btn btn-ghost btn-xs btn-square text-primary"
                  title="上传本地目录到该 webroot"
                >
                  <SvgIcon :name="busyId === d.id ? 'clock' : 'upload'" size="12" />
                </button>
                <button
                  @click="onClean(d)"
                  :disabled="busyId === d.id"
                  class="btn btn-ghost btn-xs btn-square"
                  title="清空该目录内容（保留目录）"
                >
                  <SvgIcon name="trash" size="12" />
                </button>
                <button @click="openEditDialog(d)" class="btn btn-ghost btn-xs btn-square" title="编辑">
                  <SvgIcon name="pencil" size="12" />
                </button>
                <button @click="onDelete(d.id)" class="btn btn-ghost btn-xs btn-square text-error" title="删除记录">
                  <SvgIcon name="x" size="12" />
                </button>
              </div>
            </td>
          </tr>
        </tbody>
      </table>
    </div>

    <!-- 新增/编辑弹窗 -->
    <div v-if="showDialog" class="modal modal-open">
      <div class="modal-box relative max-w-lg">
        <button @click="closeDialog" class="absolute top-3 right-3 btn btn-ghost btn-sm btn-square rounded-full" title="关闭"><SvgIcon name="x" size="16" /></button>
        <h3 class="font-bold text-lg">{{ editing ? '编辑站点目录' : '新增站点目录' }}</h3>

        <div class="flex flex-col gap-2 mt-3">
          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">名称</label>
            <input v-model="form.name" placeholder="例如：官网静态站" class="input input-sm input-bordered w-full" />
          </div>
          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">目标目录（webroot）</label>
            <input v-model="form.dir" placeholder="/var/www/example.com" class="input input-sm input-bordered w-full font-mono" />
            <span class="text-xs text-base-content/50">上传时会把本地目录内容解压到此路径</span>
          </div>
          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">服务器</label>
            <select v-model="form.serverId" class="select select-sm select-bordered w-full">
              <option value="">跟随预设绑定的服务器</option>
              <option v-for="s in servers" :key="s.id" :value="s.id">{{ s.name || s.host }}</option>
            </select>
          </div>
          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">描述</label>
            <textarea v-model="form.descr" rows="2" placeholder="可选" class="textarea textarea-bordered w-full text-xs"></textarea>
          </div>
        </div>

        <div class="modal-action">
          <button @click="closeDialog" class="btn btn-ghost btn-sm">取消</button>
          <button @click="onSave" :disabled="!form.name || !form.dir || saving" class="btn btn-primary btn-sm">
            {{ saving ? '保存中…' : '保存' }}
          </button>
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
// confirm 走跨端封装：Web 端没有 Tauri 运行时，直接用 plugin-dialog
// 会静默失败（点了没反应）—— 详见 src/utils/confirmDialog.ts 的注释。
import { openDialog } from '@/utils/confirmDialog'
import { confirmDialog } from '@/utils/confirmDialog'

const props = defineProps<{ presetId: string }>()

const toast = useToast()
const api = getTauriAPI()
const loading = ref(false)
const saving = ref(false)
const showDialog = ref(false)
const editing = ref<any>(null)
const busyId = ref('')

const dirs = ref<any[]>([])
const servers = ref<any[]>([])

const form = ref({
  id: '',
  presetId: '',
  name: '',
  dir: '',
  descr: '',
  serverId: '',
  lastUploadAt: '',
  createdAt: '',
})

function serverLabel(id: string) {
  const s = servers.value.find(x => x.id === id)
  return s ? (s.name || s.host) : id
}

async function loadDirs() {
  if (!props.presetId) { return }
  loading.value = true
  try {
    const result = await api.getWwwDirsByPreset(props.presetId)
    const list = result?.data ?? result ?? []
    dirs.value = Array.isArray(list) ? list : []
  } catch (e: any) {
    toast.error('加载静态站点目录失败: ' + (e?.message || e))
  } finally {
    loading.value = false
  }
}

async function loadServers() {
  try {
    const list = await api.getAllServers()
    servers.value = Array.isArray(list) ? list : []
  } catch {
    servers.value = []
  }
}

function resetForm() {
  form.value = {
    id: crypto.randomUUID(),
    presetId: props.presetId,
    name: '',
    dir: '',
    descr: '',
    serverId: '',
    lastUploadAt: '',
    createdAt: new Date().toISOString(),
  }
}

function openAddDialog() {
  editing.value = null
  resetForm()
  showDialog.value = true
}

function openEditDialog(d: any) {
  editing.value = d
  form.value = { ...d }
  showDialog.value = true
}

function closeDialog() {
  showDialog.value = false
  editing.value = null
}

async function onSave() {
  saving.value = true
  try {
    // 白名单重建 payload
    const payload = {
      id: form.value.id,
      presetId: props.presetId,
      name: form.value.name,
      dir: form.value.dir,
      descr: form.value.descr,
      serverId: form.value.serverId,
      lastUploadAt: form.value.lastUploadAt || '',
      createdAt: form.value.createdAt,
    }
    if (editing.value) {
      await api.updateNginxWwwDir(payload)
      toast.success('已更新')
    } else {
      await api.addNginxWwwDir(payload)
      toast.success('已添加')
    }
    closeDialog()
    await loadDirs()
  } catch (e: any) {
    toast.error('保存失败: ' + (e?.message || e))
  } finally {
    saving.value = false
  }
}

async function onDelete(id: string) {
  const proceed = await confirmDialog(
    '确定删除该站点目录记录？\n（仅删除记录，不会删除服务器上的文件）',
    { title: '删除确认', kind: 'warning' },
  )
  if (!proceed) { return }
  try {
    await api.deleteNginxWwwDir(id)
    toast.success('已删除')
    await loadDirs()
  } catch (e: any) {
    toast.error('删除失败: ' + (e?.message || e))
  }
}

async function onUpload(d: any) {
  // 选择本地目录（Tauri 下必须用 plugin-dialog，原生 input 不可用）
  const picked = await openDialog({ directory: true, multiple: false, title: '选择要上传的本地目录' })
  if (!picked || typeof picked !== 'string') { return }

  const proceed = await confirmDialog(
    `将把本地目录：\n${picked}\n\n打包上传并解压到服务器：\n${d.dir}\n\n同名文件会被覆盖，继续？`,
    { title: '上传确认', kind: 'warning' },
  )
  if (!proceed) { return }

  busyId.value = d.id
  try {
    const result = await api.uploadNginxWwwDir(d.id, picked)
    if (result?.success === false || result?.data?.success === false) {
      toast.error((result?.error || result?.data?.error || '上传失败') as string, 8000)
    } else {
      toast.success('上传完成')
      await loadDirs()
    }
  } catch (e: any) {
    toast.error('上传失败: ' + (e?.message || e))
  } finally {
    busyId.value = ''
  }
}

async function onClean(d: any) {
  const proceed = await confirmDialog(
    `将清空服务器目录 ${d.dir} 下的全部内容（保留目录本身）。\n此操作不可撤销，继续？`,
    { title: '清空确认', kind: 'warning' },
  )
  if (!proceed) { return }
  busyId.value = d.id
  try {
    const result = await api.cleanNginxWwwDir(d.id)
    if (result?.success === false) {
      toast.error((result?.error || '清理失败') as string)
    } else {
      toast.success('已清空')
    }
  } catch (e: any) {
    toast.error('清理失败: ' + (e?.message || e))
  } finally {
    busyId.value = ''
  }
}

watch(() => props.presetId, () => { loadDirs() }, { immediate: true })
watch(() => props.presetId, () => { loadServers() }, { immediate: true })
</script>
