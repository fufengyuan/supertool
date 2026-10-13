<template>
  <div class="bg-base-100 border border-base-content/10 rounded-xl p-5">
    <div class="flex items-center justify-between mb-2 flex-wrap gap-2">
      <h2 class="flex items-center gap-2 text-base font-semibold text-base-content m-0">
        <SvgIcon name="layers" size="16" /> 助手技能
      </h2>
      <div class="flex items-center gap-1.5">
        <button class="btn btn-ghost btn-xs border border-base-content/10" @click="resetBuiltin" :disabled="loading">
          恢复默认
        </button>
        <button class="btn btn-primary btn-sm gap-1" @click="openForm(null)">
          <SvgIcon name="plus" size="13" /> 新增技能
        </button>
      </div>
    </div>
    <p class="text-sm text-base-content/60 m-0 mb-3 leading-relaxed">
      技能 = 按功能拆分的提示词指导。助手每轮会按用户话题自动加载命中的技能（其余只留目录，
      模型可用 load_skill 主动拉取）。改文案立即生效，无需重启。
    </p>

    <div v-if="!skills.length && !loading" class="text-sm text-base-content/50">还没有技能，点「恢复默认」找回内置技能。</div>

    <div class="flex flex-col gap-1.5">
      <div
        v-for="s in skills"
        :key="s.id"
        class="flex items-center gap-3 px-3 py-2 rounded-lg border border-base-content/10 bg-base-200/50"
        :class="{ 'opacity-50': !s.enabled }"
      >
        <input
          type="checkbox"
          class="toggle toggle-sm toggle-primary shrink-0"
          :checked="s.enabled"
          title="启用 / 停用"
          @change="toggle(s)"
        />
        <div class="min-w-0 flex-1">
          <div class="flex items-center gap-2 flex-wrap">
            <span class="text-sm font-semibold text-base-content">{{ s.name }}</span>
            <span class="font-mono text-[10px] text-base-content/45">{{ s.id }}</span>
            <span v-if="s.builtin" class="text-[10px] px-1.5 py-0.5 rounded-full bg-primary/10 text-primary">内置</span>
            <span v-if="!s.enabled" class="text-[10px] px-1.5 py-0.5 rounded-full bg-base-content/10 text-base-content/50">已停用</span>
          </div>
          <div class="text-[11px] text-base-content/50 mt-0.5 truncate">{{ s.description || s.prompt }}</div>
        </div>
        <div class="flex items-center gap-1 shrink-0">
          <button class="btn btn-ghost btn-xs border border-base-content/10" @click="openForm(s)">编辑</button>
          <button class="btn btn-ghost btn-xs text-error hover:bg-error/10" @click="remove(s)">删除</button>
        </div>
      </div>
    </div>

    <!-- 编辑弹层 -->
    <div v-if="form" class="fixed inset-0 bg-black/60 flex items-center justify-center z-[10000]" @click.self="form = null">
      <div class="bg-base-200 border border-base-content/10 rounded-xl p-5 w-[640px] max-w-[92vw] max-h-[86vh] overflow-y-auto shadow-[0_20px_60px_rgba(0,0,0,0.5)]">
        <h4 class="m-0 mb-3 text-base text-base-content">{{ form.id ? '编辑技能' : '新增技能' }}</h4>

        <div class="grid grid-cols-2 gap-3 mb-3">
          <label class="form-control">
            <span class="label-text text-xs text-base-content/60 mb-1 block">名称 *</span>
            <input v-model="form.name" class="input input-bordered input-sm w-full bg-base-100" placeholder="如：CICD 部署配置" />
          </label>
          <label class="form-control">
            <span class="label-text text-xs text-base-content/60 mb-1 block">ID（留空自动生成）</span>
            <input v-model="form.id" class="input input-bordered input-sm w-full bg-base-100 font-mono" :disabled="!!form.builtin" placeholder="如：cicd" />
          </label>
        </div>
        <label class="form-control mb-3">
          <span class="label-text text-xs text-base-content/60 mb-1 block">描述（目录里展示的一句话）</span>
          <input v-model="form.description" class="input input-bordered input-sm w-full bg-base-100" />
        </label>
        <label class="form-control mb-3">
          <span class="label-text text-xs text-base-content/60 mb-1 block">触发关键词（逗号分隔，命中即自动注入；不区分大小写）</span>
          <input v-model="keywordsText" class="input input-bordered input-sm w-full bg-base-100 font-mono text-xs" placeholder="部署配置, maven, 产物" />
        </label>
        <label class="form-control mb-3">
          <span class="label-text text-xs text-base-content/60 mb-1 block">提示词全文 *（注入系统提示词的操作指导）</span>
          <textarea v-model="form.prompt" rows="10" class="textarea textarea-bordered w-full bg-base-100 text-xs leading-relaxed font-mono"></textarea>
        </label>
        <div class="grid grid-cols-2 gap-3 mb-3">
          <label class="form-control">
            <span class="label-text text-xs text-base-content/60 mb-1 block">关联工具（逗号分隔，仅提示用）</span>
            <input v-model="toolsText" class="input input-bordered input-sm w-full bg-base-100 font-mono text-xs" placeholder="list_cicd_configs, get_cicd_config" />
          </label>
          <label class="form-control">
            <span class="label-text text-xs text-base-content/60 mb-1 block">关联知识条目 id（load_skill 时附带正文）</span>
            <input v-model="guideIdsText" class="input input-bordered input-sm w-full bg-base-100 font-mono text-xs" placeholder="cicd-build-vs-output-dir" />
          </label>
        </div>
        <label class="flex items-center gap-2 mb-4 text-xs text-base-content/70 cursor-pointer">
          <input type="checkbox" v-model="form.enabled" class="toggle toggle-sm toggle-primary" /> 启用
        </label>

        <div v-if="saveError" class="text-error text-xs mb-3">{{ saveError }}</div>
        <div class="flex justify-end gap-2">
          <button class="btn btn-ghost btn-sm" @click="form = null">取消</button>
          <button class="btn btn-primary btn-sm" :disabled="saving" @click="save">{{ saving ? '保存中…' : '保存' }}</button>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { onMounted, ref } from 'vue'
import SvgIcon from '../../components/ui/SvgIcon.vue'
import { getTauriAPI } from '../../utils/tauri-api'
import { useToast } from '../../composables/useToast'
import { confirmDialog } from '@/utils/confirmDialog'

interface SkillRow {
  id: string
  name: string
  description: string
  keywords: string
  tools: string
  guideIds?: string
  prompt: string
  enabled: boolean
  builtin: boolean
  sortOrder?: number
}

const toast = useToast()
const skills = ref<SkillRow[]>([])
const loading = ref(false)
const saving = ref(false)
const saveError = ref('')
const form = ref<Partial<SkillRow> | null>(null)

const keywordsText = ref('')
const toolsText = ref('')
const guideIdsText = ref('')

function api() {
  return getTauriAPI() as any
}

function splitList(text: string): string[] {
  return text.split(/[,，]/).map(s => s.trim()).filter(Boolean)
}

function joinList(json: unknown): string {
  try {
    const arr = typeof json === 'string' ? JSON.parse(json || '[]') : json
    return Array.isArray(arr) ? arr.join(', ') : ''
  } catch { return '' }
}

async function load() {
  loading.value = true
  try {
    skills.value = ((await api().assistantListSkills()) || []) as SkillRow[]
  } catch (e) {
    toast.error(`读取技能失败：${String((e as Error)?.message || e)}`)
  } finally {
    loading.value = false
  }
}

function openForm(s: SkillRow | null) {
  saveError.value = ''
  keywordsText.value = s ? joinList(s.keywords) : ''
  toolsText.value = s ? joinList(s.tools) : ''
  guideIdsText.value = s ? joinList(s.guideIds) : ''
  form.value = s
    ? { ...JSON.parse(JSON.stringify(s)) }
    : { id: '', name: '', description: '', prompt: '', enabled: true, builtin: false }
}

async function save() {
  if (!form.value) {return}
  if (!String(form.value.name || '').trim()) { saveError.value = '名称不能为空'; return }
  if (!String(form.value.prompt || '').trim()) { saveError.value = '提示词全文不能为空'; return }
  saving.value = true
  saveError.value = ''
  try {
    await api().assistantSaveSkill({
      id: form.value.id || '',
      name: form.value.name,
      description: form.value.description || '',
      keywords: JSON.stringify(splitList(keywordsText.value)),
      tools: JSON.stringify(splitList(toolsText.value).map(t => t.toLowerCase())),
      guideIds: JSON.stringify(splitList(guideIdsText.value)),
      prompt: form.value.prompt,
      enabled: form.value.enabled !== false,
      sortOrder: form.value.sortOrder ?? 500,
    })
    toast.success('技能已保存')
    form.value = null
    await load()
  } catch (e) {
    saveError.value = String((e as Error)?.message || e)
  } finally {
    saving.value = false
  }
}

async function toggle(s: SkillRow) {
  try {
    // 走独立命令而非 saveSkill：启停属状态变更，不能把内置技能标记成「用户已改动」，
    // 否则后续版本升级不会刷新这条内置技能文案
    await api().assistantSetSkillEnabled(s.id, !s.enabled)
    s.enabled = !s.enabled
  } catch (e) {
    toast.error(`操作失败：${String((e as Error)?.message || e)}`)
  }
}

async function remove(s: SkillRow) {
  if (!(await confirmDialog(`确定删除技能「${s.name}」吗？${s.builtin ? '内置技能删除后可用「恢复默认」找回。' : ''}`, { title: '确认', kind: 'warning' }))) {return}
  try {
    await api().assistantDeleteSkill(s.id)
    toast.info('已删除')
    await load()
  } catch (e) {
    toast.error(`删除失败：${String((e as Error)?.message || e)}`)
  }
}

async function resetBuiltin() {
  if (!(await confirmDialog('恢复全部内置技能的默认文案？你自己写的技能不受影响。', { title: '确认', kind: 'warning' }))) {return}
  try {
    skills.value = ((await api().assistantResetBuiltinSkills()) || []) as SkillRow[]
    toast.success('已恢复默认技能')
  } catch (e) {
    toast.error(`恢复失败：${String((e as Error)?.message || e)}`)
  }
}

onMounted(load)
</script>
