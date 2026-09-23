<template>
  <div class="flex flex-col gap-4">
    <!-- ===== 账号列表 ===== -->
    <div class="bg-base-100 border border-base-content/10 rounded-xl p-5">
      <div class="flex items-center justify-between mb-4">
        <h2 class="flex items-center gap-2 text-base font-semibold text-base-content m-0">
          <SvgIcon name="user" size="16" />
          账号管理
          <span class="badge badge-ghost badge-sm">仅桌面端可用</span>
        </h2>
        <button class="btn btn-primary btn-sm" @click="openCreate">新建账号</button>
      </div>

      <p class="text-xs text-base-content/60 mb-4 leading-relaxed">
        账号管理是桌面端独占功能，Web 端不提供。内置
        <code class="bg-base-200 px-1 rounded">desktop</code>
        账号供桌面端 IM 使用，不可删除。
      </p>

      <div v-if="loading" class="flex justify-center py-8">
        <span class="loading loading-spinner loading-md"></span>
      </div>

      <div v-else-if="loadError" class="alert alert-error text-sm">
        <SvgIcon name="x" size="15" />
        <span>{{ loadError }}</span>
        <button class="btn btn-ghost btn-xs" @click="load">重试</button>
      </div>

      <div v-else-if="!users.length" class="text-sm text-base-content/50 py-6 text-center">
        暂无账号
      </div>

      <div v-else class="overflow-x-auto">
        <table class="table table-sm">
          <thead>
            <tr>
              <th>用户名</th>
              <th>角色</th>
              <th class="max-md:hidden">创建时间</th>
              <th class="text-right">操作</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="u in users" :key="u.id" class="hover">
              <td>
                <div class="flex items-center gap-2">
                  <span class="font-medium">{{ u.username }}</span>
                  <span v-if="u.username === 'desktop'" class="badge badge-ghost badge-xs">内置</span>
                  <span v-if="u.id === currentUserId" class="badge badge-info badge-xs">当前</span>
                </div>
              </td>
              <td>
                <select
                  class="select select-bordered select-xs w-24"
                  :value="u.role"
                  :disabled="busyId === u.id"
                  @change="onRoleChange(u, ($event.target as HTMLSelectElement).value)"
                >
                  <option value="admin">管理员</option>
                  <option value="user">普通用户</option>
                </select>
              </td>
              <td class="max-md:hidden text-xs text-base-content/50">{{ formatTime(u.created_at) }}</td>
              <td class="text-right">
                <div class="flex justify-end gap-1">
                  <button class="btn btn-ghost btn-xs" @click="openResetPassword(u)">改密</button>
                  <button
                    class="btn btn-ghost btn-xs text-error"
                    :disabled="u.id === currentUserId || u.username === 'desktop'"
                    @click="confirmDelete(u)"
                  >
                    删除
                  </button>
                </div>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>

    <!-- ===== 新建 / 改密弹窗 ===== -->
    <dialog ref="dialogRef" class="modal">
      <div class="modal-box max-w-sm">
        <h3 class="font-bold text-base mb-4">
          {{ mode === 'create' ? '新建账号' : `重置「${target?.username}」的密码` }}
        </h3>

        <div class="flex flex-col gap-3">
          <div v-if="mode === 'create'">
            <label class="block text-xs font-medium opacity-70 mb-1">用户名</label>
            <input
              v-model="form.username"
              type="text"
              class="input input-bordered input-sm w-full"
              placeholder="例如：zhangsan"
              autocomplete="off"
            />
          </div>

          <div>
            <label class="block text-xs font-medium opacity-70 mb-1">
              密码<span class="opacity-50">（至少 6 位）</span>
            </label>
            <div class="flex gap-2">
              <input
                v-model="form.password"
                :type="showPassword ? 'text' : 'password'"
                class="input input-bordered input-sm w-full"
                placeholder="至少 6 位"
                autocomplete="new-password"
              />
              <button class="btn btn-ghost btn-sm" @click="showPassword = !showPassword">
                {{ showPassword ? '隐藏' : '显示' }}
              </button>
            </div>
          </div>

          <div v-if="mode === 'create'">
            <label class="block text-xs font-medium opacity-70 mb-1">角色</label>
            <select v-model="form.role" class="select select-bordered select-sm w-full">
              <option value="user">普通用户</option>
              <option value="admin">管理员</option>
            </select>
          </div>

          <div v-if="formError" class="alert alert-error text-xs py-2">
            <SvgIcon name="x" size="14" />
            <span>{{ formError }}</span>
          </div>
        </div>

        <div class="modal-action">
          <button class="btn btn-ghost btn-sm" @click="closeDialog">取消</button>
          <button class="btn btn-primary btn-sm" :disabled="submitting" @click="submit">
            <span v-if="submitting" class="loading loading-spinner loading-xs"></span>
            {{ mode === 'create' ? '创建' : '重置密码' }}
          </button>
        </div>
      </div>
      <form method="dialog" class="modal-backdrop"><button @click="closeDialog">close</button></form>
    </dialog>

    <!-- ===== 删除确认弹窗 ===== -->
    <dialog ref="deleteDialogRef" class="modal">
      <div class="modal-box max-w-sm">
        <h3 class="font-bold text-base mb-2">删除账号</h3>
        <p class="text-sm text-base-content/70">
          确定要删除账号 <b>{{ target?.username }}</b> 吗？该操作不可撤销。
        </p>
        <div v-if="formError" class="alert alert-error text-xs py-2 mt-3">
          <SvgIcon name="x" size="14" />
          <span>{{ formError }}</span>
        </div>
        <div class="modal-action">
          <button class="btn btn-ghost btn-sm" @click="closeDialog">取消</button>
          <button class="btn btn-error btn-sm" :disabled="submitting" @click="doDelete">
            <span v-if="submitting" class="loading loading-spinner loading-xs"></span>
            删除
          </button>
        </div>
      </div>
      <form method="dialog" class="modal-backdrop"><button @click="closeDialog">close</button></form>
    </dialog>
  </div>
</template>

<script setup lang="ts">
defineOptions({ name: 'AccountManagementCard' })
import { ref, onMounted } from 'vue'
import SvgIcon from '@/components/ui/SvgIcon.vue'
import { adminApi, getToken, getImToken, isTauri, type AdminUser } from '@/utils/tauri-api'
import { useToast } from '@/composables/useToast'

const toast = useToast()

const users = ref<AdminUser[]>([])
const loading = ref(true)
const loadError = ref('')
const busyId = ref('')

const dialogRef = ref<HTMLDialogElement | null>(null)
const deleteDialogRef = ref<HTMLDialogElement | null>(null)
const mode = ref<'create' | 'reset'>('create')
const target = ref<AdminUser | null>(null)
const submitting = ref(false)
const formError = ref('')
const showPassword = ref(false)
const form = ref({ username: '', password: '', role: 'user' })

/** 当前登录账号 id（用于禁用"删除自己"）。
 *  token 口径必须与 `adminApi` 一致：桌面端用 IM token（desktop 身份），
 *  Web 端用主 token —— 否则桌面端解析出空 id，「删除」按钮对自己的行不会禁用。 */
const currentUserId = ref('')
function readCurrentUserId() {
  try {
    const token = isTauri() ? getImToken() : getToken()
    if (token) currentUserId.value = JSON.parse(atob(token.split('.')[1]))?.sub || ''
  } catch { /* ignore */ }
}

function formatTime(iso: string): string {
  if (!iso) return '-'
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return iso
  return d.toLocaleString('zh-CN', { hour12: false })
}

async function load() {
  loading.value = true
  loadError.value = ''
  try {
    // token 已由 adminApi 内部按端解析（桌面端 IM token / Web 端主 token），
    // 但 IM token 可能是本次调用才自动登录拿到的 → 列表回来后同步一次当前账号 id。
    const res = await adminApi.listUsers()
    users.value = res?.users ?? []
    readCurrentUserId()
  } catch (e: any) {
    loadError.value = e?.message || '加载账号失败'
  } finally {
    loading.value = false
  }
}

function resetForm() {
  form.value = { username: '', password: '', role: 'user' }
  formError.value = ''
  showPassword.value = false
}

function openCreate() {
  mode.value = 'create'
  target.value = null
  resetForm()
  dialogRef.value?.showModal()
}

function openResetPassword(u: AdminUser) {
  mode.value = 'reset'
  target.value = u
  resetForm()
  dialogRef.value?.showModal()
}

function confirmDelete(u: AdminUser) {
  target.value = u
  formError.value = ''
  deleteDialogRef.value?.showModal()
}

function closeDialog() {
  dialogRef.value?.close()
  deleteDialogRef.value?.close()
  submitting.value = false
}

async function submit() {
  formError.value = ''
  if (form.value.password.length < 6) { formError.value = '密码至少 6 位'; return }
  if (mode.value === 'create' && !form.value.username.trim()) { formError.value = '请填写用户名'; return }

  submitting.value = true
  try {
    if (mode.value === 'create') {
      await adminApi.createUser(form.value.username.trim(), form.value.password, form.value.role)
      toast.success(`账号 ${form.value.username.trim()} 已创建`)
    } else if (target.value) {
      await adminApi.updateUser(target.value.id, { password: form.value.password })
      toast.success(`已重置 ${target.value.username} 的密码`)
    }
    closeDialog()
    await load()
  } catch (e: any) {
    formError.value = e?.message || '操作失败'
  } finally {
    submitting.value = false
  }
}

async function onRoleChange(u: AdminUser, role: string) {
  if (role === u.role) return
  busyId.value = u.id
  try {
    await adminApi.updateUser(u.id, { role })
    toast.success(`${u.username} 的角色已改为${role === 'admin' ? '管理员' : '普通用户'}`)
    await load()
  } catch (e: any) {
    toast.error(e?.message || '修改角色失败')
    // 回滚：重新拉取，避免 UI 与后端不一致
    await load()
  } finally {
    busyId.value = ''
  }
}

async function doDelete() {
  if (!target.value) return
  formError.value = ''
  submitting.value = true
  try {
    await adminApi.deleteUser(target.value.id)
    toast.success(`账号 ${target.value.username} 已删除`)
    closeDialog()
    await load()
  } catch (e: any) {
    formError.value = e?.message || '删除失败'
  } finally {
    submitting.value = false
  }
}

onMounted(load)
</script>
