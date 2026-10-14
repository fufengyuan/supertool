import { ref, computed, watch } from 'vue'
import { readTextFile, writeTextFile } from '@tauri-apps/plugin-fs'
import { getTauriAPI } from '../utils/tauri-api'
import { confirmDialog } from '../utils/confirmDialog'
import { useToast } from './useToast'

export interface GitRepo {
  id: string
  name: string
  path: string
}

export function useGitManager(repo: GitRepo | null, _onClose: () => void) {
  const toast = useToast()
  const api = getTauriAPI()

  // 核心状态
  const loading = ref(false)
  const currentBranch = ref('')
  const statusData = ref<{
    modified: string[]
    added: string[]
    deleted: string[]
    untracked: string[]
    conflicted: string[]
    ahead: number
    behind: number
  } | null>(null)
  const selectedFiles = ref(new Set<string>())
  const collapsedGroups = ref(new Set<string>())
  const commitMessage = ref('')
  const committing = ref(false)
  const totalChanges = ref(0)

  // Log 状态
  const logData = ref<any[]>([])
  const logSearch = ref('')
  const selectedCommit = ref<any>(null)
  const commitDiff = ref<any>(null)
  const loadingDiff = ref(false)
  const logCount = ref(0)
  const hasMoreLog = ref(false)
  const filteredLog = computed(() => {
    if (!logSearch.value) {return logData.value}
    return logData.value.filter(c => 
      c.message?.toLowerCase().includes(logSearch.value.toLowerCase()) ||
      c.hash?.includes(logSearch.value)
    )
  })

  // Branch 状态
  const branchesData = ref<any[]>([])
  const localBranches = ref<any[]>([])
  const remoteBranches = ref<any[]>([])
  const showBranchesPopup = ref(false)
  const showCreateBranch = ref(false)
  const newBranchName = ref('')
  const newBranchFrom = ref('')
  const mergeTarget = ref('')
  const merging = ref(false)

  // Stash 状态
  const showStashPanel = ref(false)
  const stashList = ref<any[]>([])
  
  // Diff Preview 状态（提交面板文件预览）
  const previewDiff = ref<string | null>(null)
  const selectedPreviewFile = ref<string | null>(null)
  const loadingPreview = ref(false)
  const selectedStash = ref<any>(null)
  const showStashSaveDialog = ref(false)
  const stashSaveMessage = ref('')
  const stashIncludeUntracked = ref(false)

  // Tags 状态
  const showTagsDialog = ref(false)
  const tagsList = ref<any[]>([])
  const showCreateTagDialog = ref(false)
  const newTagName = ref('')
  const newTagMessage = ref('')

  // Push/Pull 状态
  const pushing = ref(false)
  const pulling = ref(false)
  const showPushDialog = ref(false)
  const showPullDialog = ref(false)
  const pushForce = ref(false)

  // Rebase 状态
  const showRebaseDialog = ref(false)
  const rebaseTarget = ref('')
  const rebasing = ref(false)

  // 其他对话框状态
  const cherryPickTarget = ref('')
  const cherryPicking = ref(false)
  const revertTarget = ref('')
  const reverting = ref(false)
  const showFileHistoryDialog = ref(false)
  const fileHistoryFile = ref('')
  const fileHistoryData = ref<any[]>([])
  const showBlameDialog = ref(false)
  const blameFile = ref('')
  const blameData = ref<any>(null)
  const showAmendDialog = ref(false)
  const amendMessage = ref('')
  const amending = ref(false)
  const showResetDialog = ref(false)
  const resetTarget = ref('')
  const resetMode = ref('hard')
  const resetting = ref(false)
  const showRemotesDialog = ref(false)
  const remotesList = ref<string[]>([])
  const showSubmodulesDialog = ref(false)
  const submodulesList = ref<any[]>([])
  const smLoading = ref(false)

  // Context menu
  const contextMenu = ref({ show: false, x: 0, y: 0, file: '', fileType: '' })
  const logContextMenu = ref({ show: false, x: 0, y: 0, commit: null as any })
  const stashContextMenu = ref({ show: false, x: 0, y: 0, stash: null as any })

  // Log 扩展状态
  const logTotalEstimate = ref(0)
  const logViewMode = ref<'table' | 'graph'>('table')
  const logDateFrom = ref('')
  const logDateTo = ref('')
  const showAuthorFilter = ref(false)
  const logAuthors = ref<string[]>([])
  const selectedAuthors = ref<Set<string>>(new Set())
  const selectedLogCommits = ref<Set<string>>(new Set())
  const graphLog = ref<any[]>([])
  const graphLoading = ref(false)
  const graphHoveredIndex = ref(-1)
  const graphSelectedCommit = ref<any>(null)
  const BRANCH_COLORS: Record<string, string> = {}
  const graphCanvasRef = ref<HTMLCanvasElement | null>(null)

  // Console 状态
  const consoleHistory = ref<{ command: string; output: string; isError: boolean }[]>([])
  const consoleInput = ref('')
  const consoleInputRef = ref<HTMLInputElement | null>(null)
  const consoleOutputRef = ref<HTMLDivElement | null>(null)
  const consoleHistoryIndex = ref(-1)
  const consoleInputHistory = ref<string[]>([])
  const resizeObserver = ref<ResizeObserver | null>(null)

  // Stash 扩展状态
  const stashShowContent = ref('')
  const stashSaveInput = ref<HTMLInputElement | null>(null)

  // Tag 扩展状态
  const newTagCommit = ref('')

  // 对话框状态
  const showCompareBranchesDialog = ref(false)
  const compareBranchTarget = ref('')
  const compareResult = ref<any>(null)
  const rebaseInProgress = ref(false)
  const showCompareWithDialog = ref(false)
  const compareWithTarget = ref('')
  const compareWithCommit = ref('')
  const pushRemote = ref('')
  const pushBranch = ref('')
  const pushSetUpstream = ref(false)
  const pushUnpushedCommits = ref<{ hash: string; date?: string; message: string }[]>([])
  const pullRemote = ref('')
  const pullBranch = ref('')
  const pullRebase = ref(false)
  const pullAutoStash = ref(false)
  const amendNoEdit = ref(false)
  const showInteractiveRebaseDialog = ref(false)
  const interactiveRebaseBase = ref('')
  const irCommits = ref<any[]>([])
  const irSelectedIndex = ref(-1)
  const irLoading = ref(false)
  const remoteUrls = ref<Record<string, string>>({})
  const showAddRemoteForm = ref(false)
  const newRemoteName = ref('')
  const newRemoteUrl = ref('')
  const showBranchRenameDialog = ref(false)
  const branchRenameOld = ref('')
  const branchRenameNew = ref('')
  const commitSignOff = ref(false)
  const commitNoVerify = ref(false)
  const showCompareCommitsDialog = ref(false)
  const compareCommitFrom = ref('')
  const compareCommitTo = ref('')
  const compareCommitsDiff = ref<any>(null)
  const ccLoading = ref(false)
  const showGetFileRevisionDialog = ref(false)
  const getFileCommit = ref('')
  const getFilePath = ref('')
  const getFileContent = ref('')
  const showGetFilePreviewDialog = ref(false)
  const showCreatePatchDialog = ref(false)
  const patchFrom = ref('')
  const patchTo = ref('')
  const patchContent = ref('')
  const patchOutputDir = ref('')
  const showApplyPatchDialog = ref(false)
  const applyPatchFile = ref('')
  const applyPatchCheck = ref(false)
  const applyPatchSign = ref(false)
  const applyPatch3way = ref(false)
  const applyPatchResult = ref('')
  const applyPatchError = ref('')
  const showCherryPickMultiDialog = ref(false)
  const cherryPickMultiNoCommit = ref(false)
  const showGitCleanDialog = ref(false)
  const gitCleanIncludeIgnored = ref(false)
  const gitCleanForceDirectories = ref(false)
  const gitCleanFiles = ref<any[]>([])
  const gcLoading = ref(false)
  const selectedTagForBranch = ref('')
  const deleteRemoteBranchTarget = ref('')
  const deletingBranch = ref(false)
  const showMergeDialog = ref(false)

  // 分支弹窗（IDEA 风格）状态
  const branchSearch = ref('')
  // 分支树选中的分支（用于筛选日志，null = 当前分支）
  const selectedBranchFilter = ref<string | null>(null)

  // 布局状态
  const commitPanelWidth = ref(300)
  const isResizing = ref(false)

  // Repo path
  const repoPath = computed(() => repo?.path || '')

  // ============ 核心加载函数 ============

  async function loadStatus() {
    if (!repoPath.value) {return}
    loading.value = true
    try {
      const res = await api.gitStatus(repoPath.value)
      const files = (res as any).files || []
      // 转换数据结构：后端返回 { files: [{path, type}] }，前端需要 { modified: [], added: [], ... }
      const grouped: any = {
        modified: [],
        added: [],
        deleted: [],
        untracked: [],
        conflicted: [],
        ahead: 0,
        behind: 0
      }
      for (const f of files) {
        const type = f.type || 'untracked'
        if (grouped[type]) {
          grouped[type].push(f.path)
        }
      }
      statusData.value = grouped
      totalChanges.value = files.length
    } catch (e: any) {
      toast.error('加载状态失败: ' + e.message)
    } finally {
      loading.value = false
    }
  }

  async function loadCurrentBranch() {
    if (!repoPath.value) {return}
    try {
      const res = await api.gitCurrentBranch(repoPath.value)
      currentBranch.value = (res as any).branch || ''
    } catch (e: any) {
      console.error('加载当前分支失败:', e)
    }
  }

  async function loadBranches() {
    if (!repoPath.value) {return}
    try {
      const res = await api.gitBranches(repoPath.value)
      const branches = (res as any).branches || []
      branchesData.value = branches
      localBranches.value = branches.filter((b: any) => !b.name?.includes('remotes/'))
      remoteBranches.value = branches.filter((b: any) => b.name?.includes('remotes/'))
    } catch (e: any) {
      toast.error('加载分支失败: ' + e.message)
    }
  }

  async function loadLog(opts?: { limit?: number }) {
    if (!repoPath.value) {return}
    loading.value = true
    try {
      const limit = opts?.limit || 50
      const res = await api.gitLog(repoPath.value, limit)
      logData.value = (res as any).commits || []
      logCount.value = logData.value.length
      hasMoreLog.value = logData.value.length >= limit
    } catch (e: any) {
      toast.error('加载日志失败: ' + e.message)
    } finally {
      loading.value = false
    }
  }

  async function loadMoreLog() {
    if (!repoPath.value || !hasMoreLog.value) {return}
    try {
      const res = await api.gitLog(repoPath.value, logCount.value + 50)
      logData.value = (res as any).commits || []
      logCount.value = logData.value.length
    } catch (e: any) {
      toast.error('加载更多日志失败: ' + e.message)
    }
  }

  async function selectCommit(commit: any) {
    selectedCommit.value = commit
    await loadCommitDiff()
  }

  async function loadCommitDiff() {
    if (!repoPath.value || !selectedCommit.value) {return}
    loadingDiff.value = true
    try {
      const res = await api.getGitCommitDetail(repoPath.value, selectedCommit.value.hash)
      // res now contains { hash, author, authorEmail, date, message, files, diff }
      commitDiff.value = res
    } catch (e: any) {
      toast.error('加载提交详情失败: ' + e.message)
    } finally {
      loadingDiff.value = false
    }
  }

  async function refreshAll() {
    await Promise.all([
      loadStatus(),
      loadCurrentBranch(),
      loadBranches(),
      loadLog(),
    ])
  }

  // ============ 文件操作 ============

  function toggleGroup(group: string) {
    if (collapsedGroups.value.has(group)) {
      collapsedGroups.value.delete(group)
    } else {
      collapsedGroups.value.add(group)
    }
  }

  function toggleFileSelect(file: string) {
    if (selectedFiles.value.has(file)) {
      selectedFiles.value.delete(file)
    } else {
      selectedFiles.value.add(file)
    }
  }

  function selectAllFiles() {
    if (!statusData.value) {return}
    const allFiles = [
      ...statusData.value.modified,
      ...statusData.value.added,
      ...statusData.value.deleted,
      ...statusData.value.untracked,
      ...statusData.value.conflicted
    ]
    allFiles.forEach(f => selectedFiles.value.add(f))
  }

  async function doCommit(opts?: { noVerify?: boolean; signoff?: boolean }) {
    if (!repoPath.value || !commitMessage.value.trim()) {
      toast.error('请输入提交信息')
      return
    }
    committing.value = true
    try {
      const filesToCommit = Array.from(selectedFiles.value)
      if (filesToCommit.length > 0) {
        await api.gitAdd(repoPath.value, filesToCommit)
      }
      await api.gitCommit(
        repoPath.value,
        commitMessage.value,
        filesToCommit.length > 0 ? filesToCommit : undefined,
        opts?.signoff,
        opts?.noVerify
      )
      toast.success('提交成功')
      commitMessage.value = ''
      selectedFiles.value.clear()
      await refreshAll()
    } catch (e: any) {
      toast.error('提交失败: ' + e.message)
    } finally {
      committing.value = false
    }
  }

  async function doCommitAndPush() {
    await doCommit({ signoff: commitSignOff.value, noVerify: commitNoVerify.value })
    await doPush()
  }

  // ============ 分支操作 ============

  async function checkoutBranch(branch: string) {
    if (!repoPath.value) {return}
    try {
      await api.gitCheckout(repoPath.value, branch)
      toast.success('切换分支成功')
      await refreshAll()
    } catch (e: any) {
      toast.error('切换分支失败: ' + e.message)
    }
  }

  async function doCreateBranch() {
    if (!repoPath.value || !newBranchName.value.trim()) {
      toast.error('请输入分支名')
      return
    }
    try {
      await api.gitCreateBranch(repoPath.value, newBranchName.value, newBranchFrom.value || undefined)
      toast.success('创建分支成功')
      showCreateBranch.value = false
      newBranchName.value = ''
      newBranchFrom.value = ''
      await loadBranches()
    } catch (e: any) {
      toast.error('创建分支失败: ' + e.message)
    }
  }

  async function doDeleteBranch(branchName: string, force: boolean = false) {
    if (!repoPath.value) {return}
    try {
      await api.gitDeleteBranch(repoPath.value, branchName, force)
      toast.success('删除分支成功')
      await loadBranches()
    } catch (e: any) {
      toast.error('删除分支失败: ' + e.message)
    }
  }

  async function doMerge() {
    if (!repoPath.value || !mergeTarget.value) {return}
    merging.value = true
    try {
      await api.gitMerge(repoPath.value, mergeTarget.value)
      toast.success('合并成功')
      showBranchesPopup.value = false
      showMergeDialog.value = false
      mergeTarget.value = ''
      await refreshAll()
    } catch (e: any) {
      toast.error('合并失败: ' + e.message)
    } finally {
      merging.value = false
    }
  }

  // 打开合并对话框；fromBranch 指定后默认选中该源分支（分支右键「合并到当前」入口）
  function openMergeDialog(fromBranch?: string) {
    mergeTarget.value = fromBranch || ''
    showMergeDialog.value = true
  }

  function closeMergeDialog() {
    showMergeDialog.value = false
    mergeTarget.value = ''
  }

  // ============ Push/Pull 操作 ============

  async function doPush(opts?: { force?: boolean }) {
    if (!repoPath.value) {return}
    pushing.value = true
    try {
      if (opts?.force) {
        await api.gitForcePush(repoPath.value)
      } else {
        await api.gitPush(repoPath.value)
      }
      toast.success('推送成功')
      await loadLog()
    } catch (e: any) {
      toast.error('推送失败: ' + e.message)
    } finally {
      pushing.value = false
    }
  }

  async function doPull() {
    if (!repoPath.value) {return}
    pulling.value = true
    try {
      await api.gitPull(repoPath.value)
      toast.success('拉取成功')
      await refreshAll()
    } catch (e: any) {
      toast.error('拉取失败: ' + e.message)
    } finally {
      pulling.value = false
    }
  }

  async function doFetch() {
    if (!repoPath.value) {return}
    try {
      await api.gitFetch(repoPath.value)
      toast.success('获取远程信息成功')
      await loadBranches()
    } catch (e: any) {
      toast.error('获取失败: ' + e.message)
    }
  }

  async function doForcePush() {
    await doPush({ force: true })
  }

  // ============ Stash 操作 ============

  async function loadStashList() {
    if (!repoPath.value) {return}
    try {
      const res = await api.gitStashList(repoPath.value)
      stashList.value = (res as any).stashes || []
    } catch (e: any) {
      toast.error('加载暂存列表失败: ' + e.message)
    }
  }

  function openStashSave() {
    showStashSaveDialog.value = true
    stashSaveMessage.value = ''
    stashIncludeUntracked.value = false
  }

  async function doStashSave() {
    if (!repoPath.value) {return}
    try {
      await api.gitStashSave(repoPath.value, stashSaveMessage.value || undefined, stashIncludeUntracked.value, false)
      toast.success('暂存保存成功')
      showStashSaveDialog.value = false
      await loadStashList()
      await loadStatus()
    } catch (e: any) {
      toast.error('暂存失败: ' + e.message)
    }
  }

  async function doStashPop(stashRef?: string) {
    if (!repoPath.value) {return}
    try {
      await api.gitStashPop(repoPath.value, stashRef)
      toast.success('暂存弹出成功')
      await loadStashList()
      await loadStatus()
    } catch (e: any) {
      toast.error('暂存弹出失败: ' + e.message)
    }
  }

  async function doStashDrop(stashRef?: string) {
    if (!repoPath.value) {return}
    try {
      await api.gitStashDrop(repoPath.value, stashRef)
      toast.success('暂存删除成功')
      await loadStashList()
    } catch (e: any) {
      toast.error('暂存删除失败: ' + e.message)
    }
  }

  // ============ Tag 操作 ============

  async function loadTags() {
    if (!repoPath.value) {return}
    try {
      const res = await api.gitListTags(repoPath.value)
      tagsList.value = (res as any).tags || []
    } catch (e: any) {
      toast.error('加载标签失败: ' + e.message)
    }
  }

  async function doCreateTag() {
    if (!repoPath.value || !newTagName.value.trim()) {
      toast.error('请输入标签名')
      return
    }
    try {
      await api.gitCreateTag(repoPath.value, newTagName.value, newTagMessage.value || undefined, false)
      toast.success('创建标签成功')
      showCreateTagDialog.value = false
      newTagName.value = ''
      newTagMessage.value = ''
      await loadTags()
    } catch (e: any) {
      toast.error('创建标签失败: ' + e.message)
    }
  }

  async function doDeleteTag(tagName: string) {
    if (!repoPath.value) {return}
    try {
      await api.gitDeleteTag(repoPath.value, tagName)
      toast.success('删除标签成功')
      await loadTags()
    } catch (e: any) {
      toast.error('删除标签失败: ' + e.message)
    }
  }

  // ============ 高级操作 ============

  async function doCherryPick() {
    if (!repoPath.value || !cherryPickTarget.value) {return}
    cherryPicking.value = true
    try {
      await api.gitCherryPick(repoPath.value, cherryPickTarget.value, false)
      toast.success('拣选提交成功')
      cherryPickTarget.value = ''
      await refreshAll()
    } catch (e: any) {
      toast.error('拣选提交失败: ' + e.message)
    } finally {
      cherryPicking.value = false
    }
  }

  async function doRevert() {
    if (!repoPath.value || !revertTarget.value) {return}
    reverting.value = true
    try {
      await api.gitRevert(repoPath.value, revertTarget.value, false)
      toast.success('回退成功')
      revertTarget.value = ''
      await refreshAll()
    } catch (e: any) {
      toast.error('回退失败: ' + e.message)
    } finally {
      reverting.value = false
    }
  }

  async function doRebase() {
    if (!repoPath.value || !rebaseTarget.value) {return}
    rebasing.value = true
    try {
      await api.gitRebase(repoPath.value, rebaseTarget.value)
      toast.success('变基成功')
      showRebaseDialog.value = false
      await refreshAll()
    } catch (e: any) {
      toast.error('变基失败: ' + e.message)
    } finally {
      rebasing.value = false
    }
  }

  async function doRebaseAbort() {
    if (!repoPath.value) {return}
    try {
      await api.gitRebaseAbort(repoPath.value)
      toast.success('Rebase中止')
      await refreshAll()
    } catch (e: any) {
      toast.error('中止失败: ' + e.message)
    }
  }

  async function doRebaseContinue() {
    if (!repoPath.value) {return}
    try {
      await api.gitRebaseContinue(repoPath.value)
      toast.success('Rebase继续')
      await refreshAll()
    } catch (e: any) {
      toast.error('继续失败: ' + e.message)
    }
  }

  async function doAmend() {
    if (!repoPath.value) {return}
    amending.value = true
    try {
      await api.gitAmendCommit(repoPath.value, amendMessage.value)
      toast.success('修改提交成功')
      showAmendDialog.value = false
      amendMessage.value = ''
      await loadLog()
    } catch (e: any) {
      toast.error('修改失败: ' + e.message)
    } finally {
      amending.value = false
    }
  }

  async function doReset() {
    if (!repoPath.value || !resetTarget.value) {return}
    resetting.value = true
    try {
      await api.gitResetToCommit(repoPath.value, resetTarget.value, resetMode.value)
      toast.success('重置成功')
      showResetDialog.value = false
      await refreshAll()
    } catch (e: any) {
      toast.error('重置失败: ' + e.message)
    } finally {
      resetting.value = false
    }
  }

  async function loadRemotes() {
    if (!repoPath.value) {return}
    try {
      const res = await api.gitRemotes(repoPath.value)
      const remotes = (res as any).remotes || []
      remotesList.value = remotes.map((r: any) => r.name)
      // 转换为 Record<string, string> 用于显示
      remoteUrls.value = {}
      for (const r of remotes) {
        remoteUrls.value[r.name] = r.fetchUrl || r.pushUrl || ''
      }
    } catch (e: any) {
      toast.error('加载远程仓库失败: ' + e.message)
    }
  }

  async function loadSubmodules() {
    if (!repoPath.value) {return}
    smLoading.value = true
    try {
      const res = await api.gitSubmoduleList(repoPath.value)
      submodulesList.value = (res as any).submodules || []
    } catch (e: any) {
      toast.error('加载子模块失败: ' + e.message)
    } finally {
      smLoading.value = false
    }
  }

  async function doSubmoduleInit(recursive: boolean = true) {
    if (!repoPath.value) {return}
    try {
      await api.gitSubmoduleInit(repoPath.value, recursive)
      toast.success('初始化子模块成功')
      await loadSubmodules()
    } catch (e: any) {
      toast.error('初始化失败: ' + e.message)
    }
  }

  async function showFileHistory(file: string) {
    if (!repoPath.value) {return}
    fileHistoryFile.value = file
    showFileHistoryDialog.value = true
    try {
      const res = await api.gitFileHistory(repoPath.value, file, 20)
      fileHistoryData.value = res
    } catch (e: any) {
      toast.error('加载文件历史失败: ' + e.message)
    }
  }

  async function showFileBlame(file: string) {
    if (!repoPath.value) {return}
    blameFile.value = file
    showBlameDialog.value = true
    try {
      const res = await api.gitFileBlame(repoPath.value, file)
      blameData.value = res
    } catch (e: any) {
      toast.error('加载作者信息失败: ' + e.message)
    }
  }

  async function showFileDiff(file: string) {
    if (!repoPath.value) {return}
    loadingDiff.value = true
    try {
      const res = await api.gitDiff(repoPath.value, file)
      // 显示差异，构造完整的 commitDiff 对象
      commitDiff.value = {
        hash: '',
        author: '',
        authorEmail: '',
        date: '',
        message: '',
        files: [{ path: file, changes: '', status: 'modified' }],
        diff: (res as any).diff || ''
      }
    } catch (e: any) {
      toast.error('加载差异失败: ' + e.message)
      commitDiff.value = null
    } finally {
      loadingDiff.value = false
    }
  }

  async function previewCommitFile(file: string) {
    if (!repoPath.value) {return}
    loadingPreview.value = true
    selectedPreviewFile.value = file
    try {
      const res = await api.gitDiff(repoPath.value, file)
      previewDiff.value = (res as any).diff || ''
    } catch (e: any) {
      toast.error('加载预览失败: ' + e.message)
      previewDiff.value = null
      selectedPreviewFile.value = null
    } finally {
      loadingPreview.value = false
    }
  }

  function clearPreview() {
    previewDiff.value = null
    selectedPreviewFile.value = null
  }

  async function doAddFile(file: string) {
    if (!repoPath.value) {return}
    try {
      await api.gitAdd(repoPath.value, [file])
      toast.success('已添加到暂存区')
      await loadStatus()
    } catch (e: any) {
      toast.error('添加失败: ' + e.message)
    }
  }

  async function doResetFile(file: string) {
    if (!repoPath.value) {return}
    try {
      await api.gitReset(repoPath.value, file)
      toast.success('已从暂存区移除')
      await loadStatus()
    } catch (e: any) {
      toast.error('移除失败: ' + e.message)
    }
  }

  async function doDiscardChanges(file: string) {
    if (!repoPath.value) {return}
    try {
      await api.gitDiscardChanges(repoPath.value, file)
      toast.success('丢弃更改成功')
      await loadStatus()
    } catch (e: any) {
      toast.error('丢弃更改失败: ' + e.message)
    }
  }

  async function loadUnpushedCommits() {
    if (!repoPath.value) {return}
    try {
      const res = await api.gitUnpushedCommits(repoPath.value)
      pushUnpushedCommits.value = (res as any).commits || []
    } catch {
      pushUnpushedCommits.value = []
    }
  }

  // 辅助函数
  function formatRelativeDate(dateStr: string): string {
    const date = new Date(dateStr)
    const now = new Date()
    const diff = now.getTime() - date.getTime()
    const days = Math.floor(diff / (1000 * 60 * 60 * 24))
    if (days === 0) {return '今天'}
    if (days === 1) {return '昨天'}
    if (days < 7) {return `${days}天前`}
    if (days < 30) {return `${Math.floor(days / 7)}周前`}
    return `${Math.floor(days / 30)}月前`
  }

  function formatFullDate(dateStr: string): string {
    return new Date(dateStr).toLocaleString('zh-CN')
  }

  // ============ 右键菜单操作 ============

  function showFileContextMenu(event: MouseEvent, file: string, type: string) {
    event.preventDefault()
    contextMenu.value = {
      show: true,
      x: event.clientX,
      y: event.clientY,
      file,
      fileType: type
    }
  }

  function showLogContextMenu(event: MouseEvent, commit: any) {
    event.preventDefault()
    logContextMenu.value = {
      show: true,
      x: event.clientX,
      y: event.clientY,
      commit
    }
  }

  function closeContextMenu() {
    contextMenu.value.show = false
    logContextMenu.value.show = false
    stashContextMenu.value.show = false
  }

  function contextMenuAction(action: string) {
    const file = contextMenu.value.file
    switch (action) {
      case 'diff':
        showFileDiff(file)
        break
      case 'history':
        showFileHistory(file)
        break
      case 'blame':
        showFileBlame(file)
        break
      case 'discard':
        doDiscardChanges(file)
        break
      case 'add':
        doAddFile(file)
        break
      case 'reset':
        doResetFile(file)
        break
      case 'gitignore':
        addToGitignore(file)
        break
    }
    closeContextMenu()
  }

  function logContextAction(action: string) {
    const commit = logContextMenu.value.commit
    switch (action) {
      case 'cherry-pick':
        // 只设置目标，由 GitConfirmDialogs 确认后再执行（避免确认框闪现即执行）
        cherryPickTarget.value = commit?.hash || ''
        break
      case 'revert':
        revertTarget.value = commit?.hash || ''
        break
      case 'create-tag':
        newTagName.value = ''
        newTagMessage.value = ''
        showCreateTagDialog.value = true
        break
      case 'cherry-pick-multi':
        showCherryPickMultiDialog.value = true
        break
      case 'compare-commits':
      case 'compare-with':
        openCompareCommitsDialog()
        break
      case 'get-file':
        openGetFileRevisionDialog()
        break
    }
    closeContextMenu()
  }

  async function addToGitignore(file: string) {
    if (!repoPath.value) {return}
    const gitignorePath = `${repoPath.value}/.gitignore`
    try {
      let content = ''
      try {
        content = await readTextFile(gitignorePath)
      } catch {
        // 文件不存在，创建新文件
        content = ''
      }
      // 检查是否已存在
      if (content.split('\n').some(line => line.trim() === file)) {
        toast.info('该文件已在 .gitignore 中')
        return
      }
      // 追加新行
      const newContent = content.endsWith('\n') || content === ''
        ? `${content}${file}\n`
        : `${content}\n${file}\n`
      await writeTextFile(gitignorePath, newContent)
      toast.success('已添加到 .gitignore')
      await loadStatus()
    } catch (e: any) {
      toast.error('添加失败: ' + e.message)
    }
  }

  // ============ 图形视图和 Console 功能 ============

  function switchToGraphView() {
    logViewMode.value = 'graph'
    loadGraphLog()
  }

  async function loadGraphLog() {
    if (!repoPath.value || graphLoading.value) {return}
    graphLoading.value = true
    try {
      const res = await api.gitLog(repoPath.value, 100)
      graphLog.value = (res as any).commits || []
      drawGraph()
    } catch (e: any) {
      toast.error('加载图形日志失败: ' + e.message)
    } finally {
      graphLoading.value = false
    }
  }

  function drawGraph() {
    if (!graphCanvasRef.value || graphLog.value.length === 0) {return}
    const canvas = graphCanvasRef.value
    const ctx = canvas.getContext('2d')
    if (!ctx) {return}

    const width = canvas.width
    const height = canvas.height
    ctx.clearRect(0, 0, width, height)

    const nodeRadius = 6
    const rowHeight = 30
    const leftPadding = 20

    // 分配分支颜色
    const colors = ['#3b82f6', '#10b981', '#f59e0b', '#ef4444', '#8b5cf6', '#ec4899']
    graphLog.value.forEach((commit: any, i: number) => {
      const branch = commit.branch || 'main'
      if (!BRANCH_COLORS[branch]) {
        BRANCH_COLORS[branch] = colors[Object.keys(BRANCH_COLORS).length % colors.length]
      }
      const y = i * rowHeight + leftPadding
      const x = leftPadding + (commit.branchLevel || 0) * 20

      // 绘制节点
      ctx.beginPath()
      ctx.arc(x, y, nodeRadius, 0, Math.PI * 2)
      ctx.fillStyle = BRANCH_COLORS[branch]
      ctx.fill()

      // 绘制连接线
      if (i > 0) {
        const prevCommit = graphLog.value[i - 1]
        const prevY = (i - 1) * rowHeight + leftPadding
        const prevX = leftPadding + (prevCommit.branchLevel || 0) * 20
        ctx.beginPath()
        ctx.moveTo(prevX, prevY)
        ctx.lineTo(x, y)
        ctx.strokeStyle = BRANCH_COLORS[branch]
        ctx.stroke()
      }

      // 绘制提交信息
      ctx.fillStyle = '#e5e7eb'
      ctx.font = '12px sans-serif'
      const shortHash = commit.hash?.substring(0, 7) || ''
      const message = commit.message?.substring(0, 30) || ''
      ctx.fillText(`${shortHash} ${message}`, x + nodeRadius + 10, y + 4)
    })
  }

  function onGraphMouseMove(e: MouseEvent) {
    if (!graphCanvasRef.value) {return}
    const canvas = graphCanvasRef.value
    const rect = canvas.getBoundingClientRect()
    const y = e.clientY - rect.top

    const rowHeight = 30
    const index = Math.floor((y - 20) / rowHeight)
    if (index >= 0 && index < graphLog.value.length) {
      graphHoveredIndex.value = index
    } else {
      graphHoveredIndex.value = -1
    }
  }

  function onGraphClick(_e: MouseEvent) {
    if (graphHoveredIndex.value >= 0 && graphHoveredIndex.value < graphLog.value.length) {
      graphSelectedCommit.value = graphLog.value[graphHoveredIndex.value]
    }
  }

  async function execConsoleCommand() {
    if (!repoPath.value || !consoleInput.value.trim()) {return}
    const cmd = consoleInput.value.trim()
    // 按对象结构记录（模板渲染 line.command / line.output / line.isError），字符串会导致渲染空白
    consoleHistory.value.push({ command: cmd, output: '', isError: false })
    consoleInputHistory.value.unshift(cmd)
    consoleHistoryIndex.value = -1

    try {
      const res = await api.gitRawCommand(repoPath.value, cmd.split(' '))
      const output = typeof res === 'string' ? res : JSON.stringify(res, null, 2)
      const last = consoleHistory.value[consoleHistory.value.length - 1]
      if (last && last.command === cmd) {
        last.output = output
      }
    } catch (e: any) {
      const last = consoleHistory.value[consoleHistory.value.length - 1]
      if (last) {
        last.isError = true
        last.output = e.message
      }
    }

    consoleInput.value = ''
    scrollToConsoleBottom()
  }

  function scrollToConsoleBottom() {
    if (consoleOutputRef.value) {
      consoleOutputRef.value.scrollTop = consoleOutputRef.value.scrollHeight
    }
  }

  function consoleHistoryUp() {
    if (consoleInputHistory.value.length === 0) {return}
    if (consoleHistoryIndex.value < consoleInputHistory.value.length - 1) {
      consoleHistoryIndex.value++
      consoleInput.value = consoleInputHistory.value[consoleHistoryIndex.value]
    }
  }

  function consoleHistoryDown() {
    if (consoleHistoryIndex.value > 0) {
      consoleHistoryIndex.value--
      consoleInput.value = consoleInputHistory.value[consoleHistoryIndex.value]
    } else if (consoleHistoryIndex.value === 0) {
      consoleHistoryIndex.value = -1
      consoleInput.value = ''
    }
  }
  function getAuthorName(commit: any): string { return commit?.authorName || '' }
  function parseRefs(refs: string | string[]): string[] {
  if (Array.isArray(refs)) {return refs}
  return refs?.split(',').map(r => r.trim()).filter(Boolean) || []
}
  // stash 预览请求序号：快速切换 stash 时丢弃过期响应
  let stashPreviewSeq = 0
  async function selectStash(stash: any) {
    selectedStash.value = stash
    if (!repoPath.value || !stash) { return }
    const seq = ++stashPreviewSeq
    stashShowContent.value = '加载中...'
    try {
      const res = await api.gitStashShow(repoPath.value, stash.ref)
      // 请求返回前用户可能已切换到其他 stash，丢弃过期响应
      if (seq !== stashPreviewSeq) { return }
      stashShowContent.value = res?.diff || '(无内容)'
    } catch (e: any) {
      if (seq !== stashPreviewSeq) { return }
      stashShowContent.value = '加载失败: ' + e.message
    }
  }
  function showStashContextMenu(event: MouseEvent, stash: any) {
    event.preventDefault()
    stashContextMenu.value = { show: true, x: event.clientX, y: event.clientY, stash }
  }
  function stashContextAction(action: string) {
    const stash = stashContextMenu.value.stash
    switch (action) {
      case 'apply': doStashApply(stash?.ref); break
      case 'pop': doStashPop(stash?.ref); break
      case 'drop': doStashDrop(stash?.ref); break
    }
    stashContextMenu.value.show = false
  }

  async function doStashApply(stashRef?: string) {
    if (!repoPath.value) {return}
    try {
      await api.gitStashApply(repoPath.value, stashRef)
      toast.success('Stash 应用成功')
      await loadStashList()
      await loadStatus()
    } catch (e: any) {
      toast.error('应用失败: ' + e.message)
    }
  }
  function openStashSaveIncludeUntracked() {
    showStashSaveDialog.value = true
    stashSaveMessage.value = ''
    stashIncludeUntracked.value = true
  }
// 改用跨端封装：原生 confirm 在桌面端 Tauri webview 里
// **不弹窗且返回 false**（CLAUDE.md 已记），即桌面端该操作永不执行。
async function confirmDeleteBranch(name: string) {
  if (await confirmDialog(`确定删除分支 ${name}?`, { title: '确认删除', kind: 'warning' })) {
    doDeleteBranch(name, false)
  }
}
  async function doCompareBranches() {
    if (!repoPath.value || !compareBranchTarget.value) {return}
    try {
      const res = await api.gitDiffBranches(repoPath.value, compareBranchTarget.value)
      compareResult.value = res
    } catch (e: any) {
      toast.error('对比失败: ' + e.message)
    }
  }
  function doCompareWith() {
    if (!repoPath.value || !compareWithTarget.value) {return}
    doCompareBranches()
  }
  function openRebaseDialog() { showRebaseDialog.value = true }
  function openPushDialog() { showPushDialog.value = true }
  function openPullDialog() { showPullDialog.value = true }
  async function doPushWithOptions() {
    if (!repoPath.value) {return}
    try {
      pushing.value = true
      await api.gitPush(repoPath.value)
      toast.success('推送成功')
      showPushDialog.value = false
      refreshAll()
    } catch (e: any) {
      toast.error('推送失败: ' + e.message)
    } finally {
      pushing.value = false
    }
  }
  function doFetchRemote() {
    if (!repoPath.value) {return}
    doFetch()
  }
  function openAmendDialog() { showAmendDialog.value = true }
  function openResetDialog() { showResetDialog.value = true }
  function openInteractiveRebaseDialog() { showInteractiveRebaseDialog.value = true; loadInteractiveRebaseCommits() }
  function loadInteractiveRebaseCommits() {
    if (!repoPath.value || !interactiveRebaseBase.value) {return}
    irLoading.value = true
    api.gitRebaseTodoList(repoPath.value, interactiveRebaseBase.value)
      .then((res: any) => {
        irCommits.value = res.commits || []
      })
      .catch((e: any) => {
        toast.error('加载失败: ' + e.message)
      })
      .finally(() => {
        irLoading.value = false
      })
  }
  function irMoveUp() {
    if (irSelectedIndex.value > 0) {
      const commits = irCommits.value
      const tmp = commits[irSelectedIndex.value]
      commits[irSelectedIndex.value] = commits[irSelectedIndex.value - 1]
      commits[irSelectedIndex.value - 1] = tmp
      irSelectedIndex.value--
    }
  }
  function irMoveDown() {
    if (irSelectedIndex.value < irCommits.value.length - 1) {
      const commits = irCommits.value
      const tmp = commits[irSelectedIndex.value]
      commits[irSelectedIndex.value] = commits[irSelectedIndex.value + 1]
      commits[irSelectedIndex.value + 1] = tmp
      irSelectedIndex.value++
    }
  }
  function doInteractiveRebase() {
    if (!repoPath.value || !interactiveRebaseBase.value || irCommits.value.length === 0) {
      toast.error('请选择基准提交和要操作的提交')
      return
    }
    irLoading.value = true
    // 构建操作列表
    const operations = irCommits.value.map((c: any) => ({
      action: c.action || 'pick',
      hash: c.hash || c.id,
      message: c.message || c.subject || ''
    }))
    api.gitRebaseInteractive(repoPath.value, interactiveRebaseBase.value, operations)
      .then(() => {
        toast.success('交互式 Rebase 成功')
        showInteractiveRebaseDialog.value = false
        loadLog()
        loadStatus()
      })
      .catch((e: any) => {
        toast.error('Rebase 失败: ' + e.message)
      })
      .finally(() => {
        irLoading.value = false
      })
  }
  function openRemotesDialog() { showRemotesDialog.value = true; loadRemotes() }
  function openAddRemote() { showAddRemoteForm.value = true }
  async function doAddRemote() {
    if (!repoPath.value || !newRemoteName.value || !newRemoteUrl.value) {return}
    try {
      await api.gitAddRemote(repoPath.value, newRemoteName.value, newRemoteUrl.value)
      toast.success('添加远程仓库成功')
      newRemoteName.value = ''
      newRemoteUrl.value = ''
      showAddRemoteForm.value = false
      loadRemotes()
    } catch (e: any) {
      toast.error('添加失败: ' + e.message)
    }
  }
  // 改用跨端封装：原生 confirm 在桌面端 Tauri webview 里
  // **不弹窗且返回 false**（CLAUDE.md 已记），即桌面端该操作永不执行。
  async function confirmDeleteRemote(name: string) {
    if (await confirmDialog(`确定删除远程仓库 ${name}?`, { title: '确认删除', kind: 'warning' })) {
      doDeleteRemote(name)
    }
  }
  async function doDeleteRemote(name: string) {
    if (!repoPath.value) {return}
    try {
      await api.gitDeleteRemote(repoPath.value, name)
      toast.success('删除成功')
      loadRemotes()
    } catch (e: any) {
      toast.error('删除失败: ' + e.message)
    }
  }
  function openBranchRename(branch?: string) {
    if (branch) { branchRenameOld.value = branch }
    branchRenameNew.value = ''
    showBranchRenameDialog.value = true
  }
  function doBranchRename() {
    if (!repoPath.value || !branchRenameOld.value || !branchRenameNew.value) {return}
    api.gitRenameBranch(repoPath.value, branchRenameOld.value, branchRenameNew.value).then(() => {
      toast.success('重命名成功')
      loadBranches()
      showBranchRenameDialog.value = false
    }).catch((e: any) => {
      toast.error('重命名失败: ' + e.message)
    })
  }
  function toggleAuthor(author: string) {
    if (selectedAuthors.value.has(author)) {
      selectedAuthors.value.delete(author)
    } else {
      selectedAuthors.value.add(author)
    }
  }
  function doCommitWithOptions() {
    doCommit({ signoff: commitSignOff.value, noVerify: commitNoVerify.value })
  }
  async function doUndoLastCommit() {
    if (!repoPath.value) {return}
    try {
      await api.gitResetToCommit(repoPath.value, 'HEAD~1', 'soft')
      toast.success('已撤销上次提交')
      refreshAll()
    } catch (e: any) {
      toast.error('撤销失败: ' + e.message)
    }
  }
  function openSubmodulesDialog() { showSubmodulesDialog.value = true; loadSubmodules() }
  function doSubmoduleUpdate(path?: string) {
    if (!repoPath.value) {return}
    if (!path) {
      toast.error('请选择子模块')
      return
    }
    api.gitSubmoduleUpdate(repoPath.value, path, true).then(() => {
      toast.success('子模块更新成功')
      loadSubmodules()
    }).catch((e: any) => {
      toast.error('更新失败: ' + e.message)
    })
  }
  function doSubmoduleInitAll() {
    if (!repoPath.value) {return}
    api.gitSubmoduleInit(repoPath.value, true).then(() => {
      toast.success('初始化完成')
      loadSubmodules()
    }).catch((e: any) => {
      toast.error('初始化失败: ' + e.message)
    })
  }
  function doSubmoduleUpdateAll() {
    if (!repoPath.value) {return}
    api.gitSubmoduleUpdateAll(repoPath.value, true).then(() => {
      toast.success('批量更新完成')
      loadSubmodules()
    }).catch((e: any) => {
      toast.error('批量更新失败: ' + e.message)
    })
  }
  function openSubmodulePath(path: string) {
    api.openInFileManager(path).catch((e: any) => {
      toast.error('打开失败: ' + e.message)
    })
  }
  async function doPushTags() {
    if (!repoPath.value) {return}
    try {
      await api.gitPushTags(repoPath.value)
      toast.success('推送标签成功')
    } catch (e: any) {
      toast.error('推送失败: ' + e.message)
    }
  }
  function openCompareCommitsDialog() { showCompareCommitsDialog.value = true }
  function openCompareBranchesDialog() { showCompareBranchesDialog.value = true }
  async function doCompareCommits() {
    if (!repoPath.value || !compareCommitFrom.value || !compareCommitTo.value) {return}
    ccLoading.value = true
    try {
      const res = await api.gitCompareCommits(repoPath.value, compareCommitFrom.value, compareCommitTo.value)
      compareResult.value = res
      toast.success('对比完成')
    } catch (e: any) {
      toast.error('对比失败: ' + e.message)
    }
    ccLoading.value = false
  }
  function openGetFileRevisionDialog() { showGetFileRevisionDialog.value = true }
  async function doGetFileAtRevision() {
    if (!repoPath.value || !getFileCommit.value || !getFilePath.value) {return}
    try {
      const res: any = await api.gitGetFileAtRevision(repoPath.value, getFileCommit.value, getFilePath.value)
      // 后端返回 `{content}`（与 core / Web 三端统一）。
      // 原先这里直接赋值，而后端返回空串，所以「查看某次提交的文件」
      // **一直是空白且不报错**（前端曾用注释「原来永远不会显示」绕过，
      // 但绕过的是行为不是根因）。现兼容两种形状以防回退。
      getFileContent.value = typeof res === 'string' ? res : (res?.content ?? '')
      // 拿到内容后打开预览框（原来永远不会显示）
      showGetFilePreviewDialog.value = true
    } catch (e: any) {
      toast.error('获取失败: ' + e.message)
    }
  }
  function copyFileContent() {
    if (getFileContent.value) {
      navigator.clipboard.writeText(getFileContent.value)
      toast.success('已复制')
    }
  }
  async function doCreatePatch() {
    if (!repoPath.value || !patchFrom.value || !patchTo.value) {return}
    try {
      const res = await api.gitCreatePatch(repoPath.value, patchFrom.value, patchTo.value)
      patchContent.value = res.patch || ''
      toast.success('补丁已生成')
    } catch (e: any) {
      toast.error('创建补丁失败: ' + e.message)
    }
  }
  async function selectPatchFile() {
    const res = await api.showOpenDialog({ filters: [{ name: 'Patch Files', extensions: ['patch', 'diff'] }] })
    if (res.filePaths?.[0]) {
      applyPatchFile.value = res.filePaths[0]
    }
  }
  async function doApplyPatch() {
    if (!repoPath.value || !applyPatchFile.value) {return}
    try {
      // 读取补丁文件内容
      const content = await api.readFileContent(repoPath.value, applyPatchFile.value)
      await api.gitApplyPatch(repoPath.value, content)
      toast.success('补丁已应用')
      refreshAll()
    } catch (e: any) {
      toast.error('应用补丁失败: ' + e.message)
    }
  }
  function toggleLogCommitSelect(hash: string) {
    if (selectedLogCommits.value.has(hash)) {
      selectedLogCommits.value.delete(hash)
    } else {
      selectedLogCommits.value.add(hash)
    }
  }
  function toggleSelectAllLogCommits() {
    if (selectedLogCommits.value.size === filteredLog.value.length) {
      selectedLogCommits.value.clear()
    } else {
      filteredLog.value.forEach((c: any) => selectedLogCommits.value.add(c.hash))
    }
  }
  function getCommitMessage(commit: any): string { return commit?.message || '' }
  async function doCherryPickMulti() {
    const hashes = Array.from(selectedLogCommits.value)
    if (hashes.length === 0) {
      toast.warning('请先选择要拣选的提交')
      return
    }
    cherryPicking.value = true
    let successCount = 0
    try {
      // 逐个串行 cherry-pick，遇冲突中止避免后续连续失败
      for (const hash of hashes) {
        try {
          await api.gitCherryPick(repoPath.value, hash, cherryPickMultiNoCommit.value)
          successCount++
        } catch (e: any) {
          toast.error(`拣选 ${hash} 失败（已中止）: ${e.message}`)
          break
        }
      }
      if (successCount > 0) {
        toast.success(`已拣选 ${successCount} 个提交`)
      }
      showCherryPickMultiDialog.value = false
      selectedLogCommits.value.clear()
      await refreshAll()
    } finally {
      cherryPicking.value = false
    }
  }
  function openGitCleanDialog() { showGitCleanDialog.value = true }
async function doGitCleanDryRun() {
    if (!repoPath.value) {return}
    try {
      gcLoading.value = true
      const res = await api.gitClean(repoPath.value, true, true, gitCleanIncludeIgnored.value, gitCleanForceDirectories.value)
      gitCleanFiles.value = (res as any).files || []
    } catch (e: any) {
      toast.error('预览失败: ' + e.message)
    } finally {
      gcLoading.value = false
    }
  }
  async function doGitClean() {
    if (!repoPath.value) {return}
    try {
      await api.gitClean(repoPath.value, false, true, gitCleanIncludeIgnored.value, gitCleanForceDirectories.value)
      toast.success('清理完成')
      refreshAll()
    } catch (e: any) {
      toast.error('清理失败: ' + e.message)
    }
  }
  function openCreateBranchFromTag() {
    if (selectedTagForBranch.value) {
      newBranchName.value = ''
      newBranchFrom.value = selectedTagForBranch.value
      showCreateBranch.value = true
    }
  }
  function confirmDeleteRemoteBranch(name: string) {
    // 走 GitConfirmDialogs 确认框（而非原生 confirm），避免参数丢失
    deleteRemoteBranchTarget.value = name
  }
  async function doDeleteRemoteBranch(name?: string) {
    const target = name || deleteRemoteBranchTarget.value
    if (!repoPath.value || !target) {return}
    deletingBranch.value = true
    try {
      await api.gitDeleteRemoteBranch(repoPath.value, target)
      toast.success('删除成功')
      deleteRemoteBranchTarget.value = ''
      loadBranches()
    } catch (e: any) {
      toast.error('删除失败: ' + e.message)
    } finally {
      deletingBranch.value = false
    }
  }
  // 基于指定分支新建分支（分支右键「新建分支」入口）
  function openNewBranchFrom(branch: string) {
    newBranchName.value = ''
    newBranchFrom.value = branch
    showCreateBranch.value = true
  }
  async function checkoutRemoteBranch(name: string) {
    if (!repoPath.value) {return}
    try {
      await api.gitCheckout(repoPath.value, name)
      toast.success(`已切换到 ${name}`)
      loadCurrentBranch()
      refreshAll()
    } catch (e: any) {
      toast.error('切换失败: ' + e.message)
    }
  }
  function startResize(_e: MouseEvent) { isResizing.value = true }
  function doPullWithOptions() {
    if (!repoPath.value) {return}
    doPull()
  }
  function openTagsDialog() { showTagsDialog.value = true; loadTags() }
  function openCreateTag() { showCreateTagDialog.value = true }
  // 改用跨端封装：原生 confirm 在桌面端 Tauri webview 里
  // **不弹窗且返回 false**（CLAUDE.md 已记），即桌面端该操作永不执行。
  async function confirmDeleteTag(name: string) {
    if (await confirmDialog(`确定删除标签 ${name}?`, { title: '确认删除', kind: 'warning' })) {
      doDeleteTag(name)
    }
  }

  // 初始化加载
  watch(repoPath, (path) => {
    if (path) {refreshAll()}
  }, { immediate: true })

  return {
    // 状态
    toast, api, loading, currentBranch, statusData, selectedFiles, collapsedGroups,
    commitMessage, committing, totalChanges,
    repoPath,

    // Log
    logData, logSearch, selectedCommit, commitDiff, loadingDiff,
    logCount, logTotalEstimate, filteredLog, hasMoreLog,
    logViewMode, logDateFrom, logDateTo, showAuthorFilter, logAuthors, selectedAuthors,
    graphLog, graphLoading, graphHoveredIndex, graphSelectedCommit, BRANCH_COLORS, graphCanvasRef,
    switchToGraphView, loadGraphLog, drawGraph, onGraphMouseMove, onGraphClick,
    consoleHistory, consoleInput, consoleInputRef, consoleOutputRef,
    consoleHistoryIndex, consoleInputHistory, execConsoleCommand,
    scrollToConsoleBottom, consoleHistoryUp, consoleHistoryDown, resizeObserver,
    getAuthorName, parseRefs, selectedLogCommits,
    loadLog, loadMoreLog, selectCommit, loadCommitDiff,

    // Branch
    branchesData, localBranches, remoteBranches, showBranchesPopup, showCreateBranch,
    newBranchName, newBranchFrom, mergeTarget, merging, showMergeDialog,
    branchSearch, openMergeDialog, closeMergeDialog, openNewBranchFrom,
    selectedBranchFilter,
    loadBranches, loadCurrentBranch, checkoutBranch, doCreateBranch,
    confirmDeleteBranch, doDeleteBranch, doMerge,

    // Push/Pull
    pushing, pulling, showPushDialog, showPullDialog, pushForce,
    pushRemote, pushBranch, pushSetUpstream, pushUnpushedCommits,
    pullRemote, pullBranch, pullRebase, pullAutoStash,
    doPush, doPull, doForcePush, doFetch, doFetchRemote,
    openPushDialog, openPullDialog, doPushWithOptions, doPullWithOptions, loadUnpushedCommits,

    // Commit
    commitSignOff, commitNoVerify,
    doCommit, doCommitAndPush, doCommitWithOptions, doUndoLastCommit,

    // File
    toggleGroup, toggleFileSelect, selectAllFiles, doDiscardChanges,
    previewDiff, selectedPreviewFile, loadingPreview, previewCommitFile, clearPreview,

    // Stash
    showStashPanel, stashList, selectedStash, stashShowContent,
    showStashSaveDialog, stashSaveMessage, stashIncludeUntracked, stashSaveInput, stashContextMenu,
    loadStashList, openStashSave, openStashSaveIncludeUntracked,
    doStashSave, doStashPop, doStashDrop, selectStash,
    showStashContextMenu, stashContextAction,

    // Tags
    showTagsDialog, tagsList, showCreateTagDialog, newTagName, newTagCommit, newTagMessage,
    selectedTagForBranch,
    openTagsDialog, openCreateTag, loadTags, doCreateTag, confirmDeleteTag, doDeleteTag,
    openCreateBranchFromTag,

    // Advanced
    cherryPickTarget, cherryPicking, revertTarget, reverting,
    showRebaseDialog, rebaseTarget, rebasing, rebaseInProgress,
    showAmendDialog, amendMessage, amendNoEdit, amending,
    showResetDialog, resetTarget, resetMode, resetting,
    showInteractiveRebaseDialog, interactiveRebaseBase, irCommits, irSelectedIndex, irLoading,
    openInteractiveRebaseDialog, loadInteractiveRebaseCommits, irMoveUp, irMoveDown, doInteractiveRebase,
    showRemotesDialog, remotesList, remoteUrls, showAddRemoteForm, newRemoteName, newRemoteUrl,
    openRemotesDialog, openAddRemote, doAddRemote, confirmDeleteRemote, doDeleteRemote,
    showBranchRenameDialog, branchRenameOld, branchRenameNew,
    openBranchRename, doBranchRename,
    showCompareBranchesDialog, compareBranchTarget, compareResult,
    showCompareWithDialog, compareWithTarget, compareWithCommit,
    showCompareCommitsDialog, compareCommitFrom, compareCommitTo, compareCommitsDiff, ccLoading,
    showGetFileRevisionDialog, getFileCommit, getFilePath, getFileContent, showGetFilePreviewDialog,
    showCreatePatchDialog, patchFrom, patchTo, patchOutputDir,
    showApplyPatchDialog, applyPatchFile, applyPatchCheck, applyPatchSign, applyPatch3way, applyPatchResult, applyPatchError,
    showCherryPickMultiDialog, cherryPickMultiNoCommit,
    showGitCleanDialog, gitCleanIncludeIgnored, gitCleanForceDirectories, gitCleanFiles, gcLoading,
    deleteRemoteBranchTarget, deletingBranch,
    showFileHistoryDialog, fileHistoryFile, fileHistoryData,
    showBlameDialog, blameFile, blameData,
    showSubmodulesDialog, submodulesList, smLoading,
    openSubmodulesDialog, loadSubmodules, doSubmoduleInit, doSubmoduleUpdate,
    doSubmoduleInitAll, doSubmoduleUpdateAll, openSubmodulePath,
    contextMenu, logContextMenu,
    showFileContextMenu, showLogContextMenu, closeContextMenu,
    contextMenuAction, logContextAction, addToGitignore,
    toggleAuthor, toggleLogCommitSelect, toggleSelectAllLogCommits, getCommitMessage,
    doCompareBranches,
    doRebase, doRebaseAbort, doRebaseContinue, doCompareWith,
    doAmend, doReset,
    doCherryPick, doRevert, doCherryPickMulti,
    openGetFileRevisionDialog, doGetFileAtRevision, copyFileContent,
    openCompareCommitsDialog, doCompareCommits,
    openCompareBranchesDialog,
    openRebaseDialog, openAmendDialog, openResetDialog,
    loadRemotes,
    doCreatePatch, selectPatchFile, doApplyPatch,
    openGitCleanDialog, doGitCleanDryRun, doGitClean,
    confirmDeleteRemoteBranch, doDeleteRemoteBranch, checkoutRemoteBranch,
    doPushTags,

    // Layout
    commitPanelWidth, isResizing, startResize,

    // Functions
    showFileHistory, showFileBlame,
    refreshAll, loadStatus,

    // Utils
    formatRelativeDate, formatFullDate,
  }
}