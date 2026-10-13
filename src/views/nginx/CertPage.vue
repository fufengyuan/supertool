<template>
  <div class="flex flex-col gap-3">
    <!-- 工具栏 -->
    <div class="flex items-center justify-between">
      <div class="text-xs text-base-content/60">
        共 {{ certs.length }} 个证书
        <span v-if="acmeCount > 0" class="ml-2 text-primary">（ACME 自动签发 {{ acmeCount }} 个）</span>
      </div>
      <button @click="openAddDialog" class="btn btn-primary btn-sm">
        <SvgIcon name="plus" size="12" /> 新增证书
      </button>
    </div>

    <!-- 列表 -->
    <div v-if="loading" class="py-8 text-center text-sm text-base-content/50">加载中…</div>
    <div v-else-if="certs.length === 0" class="py-12 text-center text-sm text-base-content/40">
      <SvgIcon name="shield" size="32" class="mx-auto mb-2 opacity-40" />
      <div>暂无证书</div>
    </div>
    <div v-else class="overflow-x-auto rounded-lg border border-base-content/10">
      <table class="table table-zebra table-xs">
        <thead>
          <tr>
            <th>名称</th>
            <th>域名</th>
            <th class="text-center">获取方式</th>
            <th>PEM 路径</th>
            <th>Key 路径</th>
            <th class="text-center">上次签发</th>
            <th class="w-24 text-center">操作</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="cert in certs" :key="cert.id">
            <td class="font-medium">{{ cert.name }}</td>
            <td class="text-xs font-mono">{{ cert.domain || '-' }}</td>
            <td class="text-center">
              <span v-if="cert.certType === 1" class="badge badge-sm badge-info">ACME</span>
              <span v-else class="badge badge-sm badge-ghost">手动</span>
            </td>
            <td class="text-xs font-mono text-base-content/70 truncate max-w-[160px]" :title="cert.pem">{{ cert.pem || '-' }}</td>
            <td class="text-xs font-mono text-base-content/70 truncate max-w-[160px]" :title="cert.key">{{ cert.key || '-' }}</td>
            <td class="text-center text-xs">
              <span v-if="cert.makeTime" class="text-base-content/60">{{ formatTs(cert.makeTime) }}</span>
              <span v-else class="text-base-content/40">-</span>
            </td>
            <td class="text-center">
              <div class="flex items-center justify-center gap-0.5">
                <button
                  v-if="cert.certType === 1"
                  @click="onIssue(cert)"
                  :disabled="busyCertId === cert.id"
                  class="btn btn-ghost btn-xs btn-square text-primary"
                  title="申请证书（ACME DNS 验证）"
                >
                  <SvgIcon :name="busyCertId === cert.id ? 'clock' : 'play'" size="12" />
                </button>
                <button
                  v-if="cert.certType === 1"
                  @click="onRenew(cert)"
                  :disabled="busyCertId === cert.id"
                  class="btn btn-ghost btn-xs btn-square"
                  title="立即续签"
                >
                  <SvgIcon name="refresh" size="12" />
                </button>
                <button @click="openEditDialog(cert)" class="btn btn-ghost btn-xs btn-square" title="编辑">
                  <SvgIcon name="pencil" size="12" />
                </button>
                <button @click="onDeleteCert(cert.id)" class="btn btn-ghost btn-xs btn-square text-error" title="删除">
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
      <div class="modal-box relative max-w-lg max-h-[90vh] overflow-y-auto">
        <button @click="closeDialog" class="absolute top-3 right-3 btn btn-ghost btn-sm btn-square rounded-full" title="关闭"><SvgIcon name="x" size="16" /></button>
        <h3 class="font-bold text-lg">{{ editingCert ? '编辑证书' : '新增证书' }}</h3>

        <div class="flex flex-col gap-2 mt-3">
          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">名称</label>
            <input v-model="form.name" placeholder="例如：example-com-cert" class="input input-sm input-bordered w-full" />
          </div>

          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">获取方式</label>
            <select v-model.number="form.certType" class="select select-sm select-bordered w-full">
              <option :value="0">手动/上传（自行填写 PEM 与 Key 路径）</option>
              <option :value="1">ACME 自动签发（DNS 验证）</option>
            </select>
          </div>

          <div class="flex flex-col gap-1">
            <label class="text-xs font-medium text-base-content/80">
              域名 <span class="text-base-content/50 font-normal">（多域名用英文逗号分隔；首个为主域名）</span>
            </label>
            <input v-model="form.domain" placeholder="example.com,www.example.com" class="input input-sm input-bordered w-full font-mono" />
          </div>

          <!-- ACME 配置 -->
          <template v-if="form.certType === 1">
            <div class="flex flex-col gap-1">
              <label class="text-xs font-medium text-base-content/80">目标服务器</label>
              <select v-model="form.serverId" class="select select-sm select-bordered w-full">
                <option value="">跟随预设绑定的服务器</option>
                <option v-for="s in servers" :key="s.id" :value="s.id">{{ s.name || s.host }}</option>
              </select>
            </div>

            <div class="flex flex-col gap-1">
              <label class="text-xs font-medium text-base-content/80">DNS 服务商</label>
              <select v-model="form.dnsType" class="select select-sm select-bordered w-full" @change="onProviderChange">
                <option value="">请选择</option>
                <option v-for="p in providers" :key="p.key" :value="p.key">{{ p.label }}</option>
              </select>
            </div>

            <div class="flex flex-col gap-1">
              <label class="text-xs font-medium text-base-content/80">密钥算法</label>
              <select v-model="form.encryption" class="select select-sm select-bordered w-full">
                <option value="RSA">RSA（2048 位）</option>
                <option value="ECC">ECC（ec-256，更快、更短）</option>
              </select>
            </div>

            <div class="flex items-center gap-2">
              <input v-model="form.autoRenew" type="checkbox" class="toggle toggle-sm" id="acme-auto-renew" />
              <label for="acme-auto-renew" class="text-xs font-medium text-base-content/80">
                自动续签（签发满 60 天后由后台任务续签）
              </label>
            </div>

            <!-- 凭据字段（按服务商变化） -->
            <template v-if="currentProvider">
              <div class="divider my-1 text-xs opacity-60">{{ currentProvider.label }} 凭据</div>
              <div v-for="f in currentProvider.fields" :key="f.key" class="flex flex-col gap-1">
                <label class="text-xs font-medium text-base-content/80">
                  {{ f.label }}
                  <span v-if="!f.optional" class="text-error normal-case">*</span>
                </label>
                <input
                  v-model="(form as any)[f.key]"
                  :type="f.secret ? 'password' : 'text'"
                  :placeholder="f.placeholder || ''"
                  autocomplete="new-password"
                  class="input input-sm input-bordered w-full font-mono"
                />
              </div>
              <p class="text-[11px] leading-relaxed text-base-content/50">
                凭据以 AES-256-GCM 加密存储；签发时经 stdin 注入临时文件（不进入命令行，避免泄露到目标机 ps/审计日志），执行后即删。
              </p>
            </template>
          </template>

          <!-- 手动模式才让填路径 -->
          <template v-else>
            <div class="flex flex-col gap-1">
              <label class="text-xs font-medium text-base-content/80">PEM 路径</label>
              <input v-model="form.pem" placeholder="/etc/nginx/ssl/cert.pem" class="input input-sm input-bordered w-full font-mono" />
            </div>
            <div class="flex flex-col gap-1">
              <label class="text-xs font-medium text-base-content/80">Key 路径</label>
              <input v-model="form.key" placeholder="/etc/nginx/ssl/cert.key" class="input input-sm input-bordered w-full font-mono" />
            </div>
          </template>
        </div>

        <div class="modal-action">
          <button @click="closeDialog" class="btn btn-ghost btn-sm">取消</button>
          <button @click="onSave" :disabled="!form.name || saving" class="btn btn-primary btn-sm">
            {{ saving ? '保存中…' : '保存' }}
          </button>
        </div>
      </div>
    </div>

    <!-- 执行日志弹窗 -->
    <div v-if="showLog" class="modal modal-open">
      <div class="modal-box relative max-w-3xl max-h-[85vh] overflow-y-auto">
        <button @click="showLog = false" class="absolute top-3 right-3 btn btn-ghost btn-sm btn-square rounded-full" title="关闭"><SvgIcon name="x" size="16" /></button>
        <h3 class="font-bold text-lg">{{ logTitle }}</h3>
        <div class="mt-3 rounded-lg bg-base-200/60 p-3">
          <pre class="text-xs font-mono whitespace-pre-wrap break-all max-h-[55vh] overflow-y-auto">{{ logContent }}</pre>
        </div>
        <div class="modal-action">
          <button @click="showLog = false" class="btn btn-ghost btn-sm">关闭</button>
        </div>
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch } from 'vue'
import { getTauriAPI } from '../../utils/tauri-api'
import { useToast } from '../../composables/useToast'
import SvgIcon from '@/components/ui/SvgIcon.vue'
// confirm 走跨端封装：Web 端没有 Tauri 运行时，直接用 plugin-dialog
// 会静默失败（点了没反应）—— 详见 src/utils/confirmDialog.ts 的注释。
import { confirmDialog } from '@/utils/confirmDialog'

const props = defineProps<{ presetId: string }>()

const toast = useToast()
const loading = ref(false)
const saving = ref(false)
const showDialog = ref(false)
const editingCert = ref<any>(null)
const api = getTauriAPI()

const certs = ref<any[]>([])
const servers = ref<any[]>([])
const busyCertId = ref('')
const showLog = ref(false)
const logTitle = ref('')
const logContent = ref('')

const acmeCount = computed(() => certs.value.filter(c => c.certType === 1).length)

/// DNS 服务商与凭据字段（与后端 DNS_PROVIDERS 一一对应）
interface CredField { key: string; label: string; secret?: boolean; optional?: boolean; placeholder?: string }
interface ProviderDef { key: string; label: string; fields: CredField[] }

const providers: ProviderDef[] = [
  { key: 'ali', label: '阿里云 DNS', fields: [
    { key: 'aliKey', label: 'AccessKey ID', secret: true },
    { key: 'aliSecret', label: 'AccessKey Secret', secret: true },
  ]},
  { key: 'dp', label: 'DNSPod', fields: [
    { key: 'dpId', label: 'DP_Id', secret: true },
    { key: 'dpKey', label: 'DP_Key', secret: true },
  ]},
  { key: 'tencent', label: '腾讯云 DNSPod（新版）', fields: [
    { key: 'tencentSecretId', label: 'SecretId', secret: true },
    { key: 'tencentSecretKey', label: 'SecretKey', secret: true },
  ]},
  { key: 'aws', label: 'AWS Route 53', fields: [
    { key: 'awsAccessKeyId', label: 'Access Key ID', secret: true },
    { key: 'awsSecretAccessKey', label: 'Secret Access Key', secret: true },
  ]},
  { key: 'ipv64', label: 'IPv64', fields: [
    { key: 'ipv64Token', label: 'API Token', secret: true },
  ]},
  { key: 'cf', label: 'Cloudflare（Email + API Key）', fields: [
    { key: 'cfEmail', label: 'CF 账号邮箱' },
    { key: 'cfKey', label: 'Global API Key', secret: true },
  ]},
  { key: 'cfToken', label: 'Cloudflare（API Token）', fields: [
    { key: 'cfToken', label: 'API Token', secret: true },
    { key: 'cfAccountId', label: 'Account ID（可选）', optional: true },
    { key: 'cfZoneId', label: 'Zone ID（可选）', optional: true },
  ]},
  { key: 'gd', label: 'GoDaddy', fields: [
    { key: 'gdKey', label: 'API Key', secret: true },
    { key: 'gdSecret', label: 'API Secret', secret: true },
  ]},
  { key: 'hw', label: '华为云 DNS', fields: [
    { key: 'hwUsername', label: '用户名' },
    { key: 'hwPassword', label: '密码', secret: true },
    { key: 'hwDomainName', label: '欠费/项目所属账号名（DomainName）' },
  ]},
]

const currentProvider = computed(() => providers.find(p => p.key === form.value.dnsType) || null)

const form = ref<Record<string, any>>({
  id: '',
  presetId: '',
  name: '',
  domain: '',
  pem: '',
  key: '',
  createdAt: '',
  certType: 0,
  serverId: '',
  dnsType: '',
  encryption: 'RSA',
  autoRenew: false,
  makeTime: 0,
  endTime: '',
})

/// 所有凭据字段名（保存时白名单用）
const ALL_CRED_KEYS = providers.flatMap(p => p.fields.map(f => f.key))

function resetForm() {
  form.value = {
    id: crypto.randomUUID(),
    presetId: props.presetId,
    name: '',
    domain: '',
    pem: '',
    key: '',
    createdAt: new Date().toISOString(),
    certType: 0,
    serverId: '',
    dnsType: '',
    encryption: 'RSA',
    autoRenew: false,
    makeTime: 0,
    endTime: '',
  }
}

async function loadServers() {
  try {
    // getAllServers 直接返回 Server[]（非 ApiResponse 包装）
    const list = await api.getAllServers()
    servers.value = Array.isArray(list) ? list : []
  } catch {
    servers.value = []
  }
}

async function loadCerts() {
  if (!props.presetId) {return}
  loading.value = true
  try {
    const result = await api.getCertsByPreset(props.presetId)
    const list = result?.data ?? result ?? []
    certs.value = Array.isArray(list) ? list : []
  } catch (e: any) {
    toast.error('加载证书失败: ' + (e?.message || e))
  } finally {
    loading.value = false
  }
}

function openAddDialog() {
  editingCert.value = null
  resetForm()
  showDialog.value = true
}

function openEditDialog(cert: any) {
  editingCert.value = cert
  form.value = { ...cert }
  showDialog.value = true
}

function closeDialog() {
  showDialog.value = false
  editingCert.value = null
}

function onProviderChange() {
  // 切换服务商时清掉其他服务商的凭据，避免残留脏数据
  const keep = new Set((currentProvider.value?.fields || []).map(f => f.key))
  for (const key of ALL_CRED_KEYS) {
    if (!keep.has(key)) { form.value[key] = '' }
  }
}

async function onSave() {
  if (!form.value.name) { return }
  saving.value = true
  try {
    // 白名单重建：避免把 UI 辅助字段/其他服务商残留凭据传给后端
    const payload: Record<string, any> = {
      id: form.value.id,
      presetId: props.presetId,
      name: form.value.name,
      domain: form.value.domain,
      pem: form.value.pem,
      key: form.value.key,
      createdAt: form.value.createdAt,
      certType: form.value.certType,
      serverId: form.value.serverId,
      dnsType: form.value.certType === 1 ? form.value.dnsType : '',
      encryption: form.value.encryption,
      autoRenew: !!form.value.autoRenew,
      makeTime: form.value.makeTime || 0,
      endTime: form.value.endTime || '',
    }
    if (form.value.certType === 1) {
      for (const f of currentProvider.value?.fields || []) {
        payload[f.key] = form.value[f.key] || ''
      }
    }

    if (editingCert.value) {
      await api.updateNginxCert(payload)
      toast.success('证书已更新')
    } else {
      await api.addNginxCert(payload)
      toast.success('证书已添加')
    }
    closeDialog()
    await loadCerts()
  } catch (e: any) {
    toast.error('保存失败: ' + (e?.message || e))
  } finally {
    saving.value = false
  }
}

async function onDeleteCert(id: string) {
  // Tauri 下原生 confirm 不弹窗，必须用 plugin-dialog 且 await
  const proceed = await confirmDialog('确定删除该证书？', { title: '删除确认', kind: 'warning' })
  if (!proceed) {return}
  try {
    await api.deleteNginxCert(id)
    toast.success('证书已删除')
    await loadCerts()
  } catch (e: any) {
    toast.error('删除失败: ' + (e?.message || e))
  }
}

function formatTs(ts: number) {
  try {
    return new Date(ts * 1000).toLocaleDateString('zh-CN', { year: 'numeric', month: '2-digit', day: '2-digit' })
  } catch {
    return '-'
  }
}

async function onIssue(cert: any) {
  const proceed = await confirmDialog(
    `将向 Let's Encrypt 为「${cert.domain}」发起证书申请，会在目标服务器执行 acme.sh（需数秒至数分钟）。继续？`,
    { title: '申请证书', kind: 'warning' },
  )
  if (!proceed) {return}
  await runCertAction(cert, 'issue')
}

async function onRenew(cert: any) {
  await runCertAction(cert, 'renew')
}

async function runCertAction(cert: any, kind: 'issue' | 'renew') {
  busyCertId.value = cert.id
  logTitle.value = kind === 'issue' ? `申请证书：${cert.name}` : `续签证书：${cert.name}`
  logContent.value = '正在执行 acme.sh…'
  try {
    const result = kind === 'issue'
      ? await api.issueNginxCert(cert.id)
      : await api.renewNginxCert(cert.id)
    const data = result?.data ?? result
    logContent.value = (data?.output || result?.error || data?.error || '无输出') as string
    showLog.value = true
    if (result?.success === false || data?.success === false) {
      toast.error((result?.error || data?.error || '执行失败') as string, 8000)
    } else {
      toast.success(kind === 'issue' ? '证书申请成功，路径已写回' : '证书续签成功')
      await loadCerts()
    }
  } catch (e: any) {
    logContent.value = String(e?.message || e)
    showLog.value = true
    toast.error('执行失败: ' + (e?.message || e))
  } finally {
    busyCertId.value = ''
  }
}

watch(() => props.presetId, () => { loadCerts() }, { immediate: true })
watch(() => props.presetId, () => { loadServers() }, { immediate: true })
</script>
