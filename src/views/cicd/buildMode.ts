/**
 * CICD 构建方式（buildMode）归一化。
 *
 * ## 这一项为什么必须单独成文件
 *
 * buildMode 是 2026-05 引入的字段（`local` = 用本机代码目录构建 / `git_clone` = 克隆到
 * 数据目录下的 `cicd-workspace` 隔离构建）。但提交 0cb4a7f2「删除旧分组表单仅保留全功能向导」
 * 把配置页上的两张模式卡片连同整块 UI 一起删掉了，**向导没有接手** →
 * 界面从此没有任何入口，用户既看不到、也关不掉"走 cicd-workspace 构建"。
 *
 * 更糟的是存量库里混进了历史值：
 *   - `single`（助手提案 `useAssistantChat.cicdDefaults` 的默认值）
 *   - `maven`（core `add_cicd_config` 的默认值）
 *   - 空串 / null（老库没迁移过的行）
 *
 * 而后端 `do_git_sync` 原来的判据是「等于 local 才本地，其余全部克隆」——
 * 于是**从没选过的人反而被送进 cicd-workspace**，且界面上无开关可关。
 *
 * 现在前后端统一口径：**只有显式的 `git_clone` 才克隆，其余一律按本地目录**。
 * 本文件是前端唯一的归一化入口，后端对应 `cicd_deploy::is_git_clone_mode`。
 */

export const BUILD_MODES = ['local', 'git_clone'] as const

export type BuildMode = (typeof BUILD_MODES)[number]

/** 任意历史值 → 两态。只有显式 git_clone 才克隆（默认本地，语义最保守）。 */
export function normalizeBuildMode(value: unknown): BuildMode {
  return String(value ?? '').trim() === 'git_clone' ? 'git_clone' : 'local'
}

/** 是否为「克隆到独立工作区」模式 */
export function isGitCloneMode(value: unknown): boolean {
  return normalizeBuildMode(value) === 'git_clone'
}

export interface BuildModeOption {
  key: BuildMode
  name: string
  desc: string
  /** SvgIcon 名称（项目禁止用 emoji 当结构图标） */
  icon: string
}

export const BUILD_MODE_OPTIONS: BuildModeOption[] = [
  {
    key: 'local',
    name: '本地目录构建',
    desc: '直接在本机代码目录构建，不复制代码（默认）',
    icon: 'folder',
  },
  {
    key: 'git_clone',
    name: '独立工作区构建',
    desc: '克隆到数据目录下 cicd-workspace/仓库名，与本机改动隔离',
    icon: 'gitBranch',
  },
]

/**
 * 复刻后端 `get_repo_name`：取 URL/路径最后一段并去掉 `.git`。
 * 后端克隆目录名用的就是它，前端提示必须一致，否则用户照着提示找不到目录。
 */
export function repoDirName(urlOrPath: string): string {
  const raw = String(urlOrPath || '').trim()
  if (!raw) return 'repo'
  const last = raw.replace(/[\\/]+$/, '').split(/[\\/]/).filter(Boolean).pop() || 'repo'
  return last.replace(/\.git$/, '') || 'repo'
}

/** 独立工作区的真实克隆位置：<数据目录>/cicd-workspace/<仓库名> */
export function workspaceDirHint(dataDir: string, urlOrPath: string): string {
  const base = String(dataDir || '').replace(/[\\/]+$/, '')
  if (!base) return `cicd-workspace/${repoDirName(urlOrPath)}`
  return `${base}/cicd-workspace/${repoDirName(urlOrPath)}`
}
