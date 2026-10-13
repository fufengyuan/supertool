import { ref } from 'vue'
import { getTauriAPI } from '../utils/tauri-api'
import { useErrorHandler } from './useErrorHandler'
import { useToast } from './useToast'

export function useNginxConfig() {
  const { handleError } = useErrorHandler()
  const toast = useToast()

  const loading = ref(false)
  const presets = ref<any[]>([])
  const currentPreset = ref<any>(null)
  const configContent = ref('')
  const versions = ref<any[]>([])
  const testResult = ref<any>(null)
  const servers = ref<any[]>([])
  const serverGroups = ref<any[]>([])

  // Load all presets
  const loadPresets = async () => {
    try {
      loading.value = true
      const result = await getTauriAPI().getNginxPresets()
      presets.value = result?.data || result || []
    } catch (err) {
      handleError(err, { context: 'loadNginxPresets' })
    } finally {
      loading.value = false
    }
  }

  // Load servers for selector
  const loadServers = async () => {
    // ⚠️ 两个请求必须**各自独立 try/catch**。
    // 原先写在一个 try 里：`getServerGroups()` 抛错（Web 端未实现该命令，
    // 实测 "Web 端暂未实现命令: get_server_groups"）会中断整个函数 ——
    // 即使 `getAllServers()` 已成功赋值，错误仍把调用方拖进 catch，
    // 表现为「新增预设」弹窗显示「去添加服务器」，
    // 而库里明明有服务器（浏览器实测：库中 1 台 / UI 显示 0 台）。
    //
    // 分组属**可选**的辅助展示：拿不到就退化成平铺列表，不该让核心数据一起失效。
    try {
      servers.value = await getTauriAPI().getAllServers() || []
    } catch (err) {
      handleError(err, { context: 'loadServers' })
    }
    try {
      serverGroups.value = await getTauriAPI().getServerGroups() || []
    } catch {
      // 分组不可用（如 Web 端未实现）：静默降级为「无分组」，不打断服务器列表
      serverGroups.value = []
    }
  }

  // Save preset (create or update)
  const savePreset = async (preset: any) => {
    try {
      preset.updatedAt = new Date().toISOString()
      if (preset.id) {
        await getTauriAPI().updateNginxPreset(preset)
        toast.success('预设已更新')
      } else {
        preset.id = crypto.randomUUID()
        preset.createdAt = new Date().toISOString()
        await getTauriAPI().addNginxPreset(preset)
        toast.success('预设已创建')
      }
      await loadPresets()
      return preset
    } catch (err) {
      handleError(err, { context: 'saveNginxPreset' })
    }
  }

  // Delete preset
  const deletePreset = async (id: string) => {
    try {
      await getTauriAPI().deleteNginxPreset(id)
      toast.success('预设已删除')
      if (currentPreset.value?.id === id) {
        currentPreset.value = null
        configContent.value = ''
      }
      await loadPresets()
    } catch (err) {
      handleError(err, { context: 'deleteNginxPreset' })
    }
  }

  // Fetch remote nginx config
  const fetchConfig = async (preset: any) => {
    try {
      loading.value = true
      currentPreset.value = preset
      const result = await getTauriAPI().fetchNginxConfig(preset.serverId, preset.configPath)
      configContent.value = result?.data || result || ''
      // Load version history
      const verResult = await getTauriAPI().getNginxConfigVersions(preset.id)
      versions.value = verResult?.data || verResult || []
      toast.success('配置已获取')
    } catch (err) {
      handleError(err, { context: 'fetchNginxConfig' })
    } finally {
      loading.value = false
    }
  }

  // Test nginx config
  const testConfig = async (serverId: string, configPath: string) => {
    try {
      loading.value = true
      const result = await getTauriAPI().testNginxConfig(serverId, configPath)
      testResult.value = result?.data || result
      return result?.data || result
    } catch (err) {
      handleError(err, { context: 'testNginxConfig' })
    } finally {
      loading.value = false
    }
  }

  // Test nginx config content (write to temp file and test)
  const testConfigContent = async (serverId: string, configPath: string, content: string) => {
    try {
      loading.value = true
      const result = await getTauriAPI().testNginxConfigContent(serverId, configPath, content)
      testResult.value = result?.data || result
      return result?.data || result
    } catch (err) {
      handleError(err, { context: 'testNginxConfigContent' })
    } finally {
      loading.value = false
    }
  }

  // Deploy config to remote
  const deployConfig = async (comment: string, confirmed?: boolean) => {
    if (!currentPreset.value || !configContent.value) {return}
    try {
      loading.value = true
      const p = currentPreset.value
      const result = await getTauriAPI().deployNginxConfig(p.serverId, p.configPath, configContent.value, comment, confirmed)
      // tauriCall 已解包 .data，但 deployNginxConfig 可能返回 {success, data} 或直接返回数据
      const ok = result?.success || result?.data?.success
      if (ok) {
        // Save version to local DB
        await getTauriAPI().saveNginxConfigVersion({
          id: crypto.randomUUID(),
          presetId: p.id,
          content: configContent.value,
          checksum: await computeChecksum(configContent.value),
          comment,
          isCurrent: true,
          createdAt: new Date().toISOString(),
        })
        // Reload versions
        const verResult = await getTauriAPI().getNginxConfigVersions(p.id)
        versions.value = verResult?.data || verResult || []
        toast.success('配置已发布')
      } else if (result?.requiresApproval) {
        // 审批未确认：不弹 error，由调用方（onDeploy）提示 warning 并走确认弹窗
        return result
      } else {
        toast.error(result?.error || result?.data?.error || '发布失败')
      }
      return result
    } catch (err) {
      handleError(err, { context: 'deployNginxConfig' })
    } finally {
      loading.value = false
    }
  }

  // Rollback to a specific version
  const rollbackToVersion = async (versionId: string, confirmed?: boolean) => {
    if (!currentPreset.value) {return}
    try {
      loading.value = true
      const version = versions.value.find(v => v.id === versionId)
      if (!version) {
        toast.error('未找到指定版本')
        return
      }

      // Deploy the old version's content
      const p = currentPreset.value
      const result = await getTauriAPI().deployNginxConfig(p.serverId, p.configPath, version.content, `回滚到版本: ${version.comment || versionId}`, confirmed)
      const ok = result?.success || result?.data?.success
      if (ok) {
        configContent.value = version.content
        // Save rollback as new version entry
        await getTauriAPI().saveNginxConfigVersion({
          id: crypto.randomUUID(),
          presetId: p.id,
          content: version.content,
          checksum: await computeChecksum(version.content),
          comment: `回滚到: ${version.comment || versionId.substring(0, 8)}`,
          isCurrent: true,
          createdAt: new Date().toISOString(),
        })
        await getTauriAPI().setActiveNginxVersion(p.id, versionId)
        const verResult = await getTauriAPI().getNginxConfigVersions(p.id)
        versions.value = verResult?.data || verResult || []
        toast.success('已回滚')
      } else {
        toast.error(result?.error || result?.data?.error || '回滚失败')
      }
    } catch (err) {
      handleError(err, { context: 'rollbackNginxVersion' })
    } finally {
      loading.value = false
    }
  }

  // Load cached config from local DB (latest version)
  const loadCachedConfig = async (presetId: string): Promise<boolean> => {
    try {
      const verResult = await getTauriAPI().getNginxConfigVersions(presetId)
      versions.value = verResult?.data || verResult || []
      const latest = versions.value[0]
      if (latest?.content) {
        configContent.value = latest.content
        toast.success('已加载缓存配置')
        return true
      }
      return false
    } catch {
      versions.value = []
      configContent.value = ''
      return false
    }
  }

  // Simple checksum
  const computeChecksum = async (content: string): Promise<string> => {
    const encoder = new TextEncoder()
    const data = encoder.encode(content)
    const hashBuffer = await crypto.subtle.digest('SHA-256', data)
    const hashArray = Array.from(new Uint8Array(hashBuffer))
    return hashArray.map(b => b.toString(16).padStart(2, '0')).join('').substring(0, 16)
  }

  return {
    loading, presets, currentPreset, configContent, versions, testResult,
    servers, serverGroups,
    loadPresets, loadServers, savePreset, deletePreset,
    fetchConfig, testConfig, testConfigContent, deployConfig, rollbackToVersion,
    loadCachedConfig,
  }
}
