/**
 * 公网隧道启动进度推算（纯函数，便于单测）。
 *
 * 后端 `TunnelState::Starting` 携带 `phase` / `startedAtMs` / `attempt`，
 * 后端**不做定时刷新**（避免额外复杂度），由前端按 `startedAtMs` 自行推算已用时长与百分比。
 *
 * 进度口径（与后端 `URL_TIMEOUT = 30s` 对齐）：
 * - `locatingBinary` → 8%（瞬时阶段，仅作视觉起步）
 * - `spawning`       → 20%（瞬时阶段）
 * - `waitingForUrl`  → 20% 起步，随已用时长线性爬升，**95% 封顶**（只有真正拿到 URL 才 100%）
 * - `running`        → 100%
 */

/** 后端 `URL_TIMEOUT`（秒）。用于把「已等待时长」映射到进度。 */
export const URL_TIMEOUT_SEC = 30

/** 开始阶段（定位二进制）的起始百分比。 */
const PHASE_LOCATING_PERCENT = 8
/** 进程启动阶段的百分比。 */
const PHASE_SPAWNING_PERCENT = 20
/** 等待 URL 的起步百分比（= spawning，阶段间无缝衔接）。 */
const PHASE_WAIT_BASE_PERCENT = 20
/** 等待 URL 阶段的进度上限：只有拿到 URL 才能到 100%。 */
const PHASE_WAIT_MAX_PERCENT = 95

export interface TunnelProgressInput {
  /** 隧道状态：`off` / `starting` / `running` / `failed` / `binaryMissing`。 */
  state: string
  /** 启动阶段（仅 `starting` 时有意义）。 */
  phase?: string
  /** 本次尝试开始时间（Unix 毫秒），用于推算已用时长。 */
  startedAtMs?: number
  /** 已重试次数（0 = 首次）。 */
  attempt?: number
  /** 当前时间（Unix 毫秒）；默认取 `Date.now()`，测试可注入。 */
  nowMs?: number
}

/** 已用时长（毫秒）。`startedAtMs` 缺失/为 0/时钟回拨时按 0 处理。 */
export function elapsedMs(startedAtMs: number | undefined, nowMs: number): number {
  if (!startedAtMs || !Number.isFinite(startedAtMs)) return 0
  const delta = nowMs - startedAtMs
  return delta > 0 ? delta : 0
}

/**
 * 进度百分比（0~100 整数）。
 * 非 `starting` 状态：`running` → 100，其余（off/failed/binaryMissing）→ 0。
 */
export function progressPercent(input: TunnelProgressInput): number {
  const now = input.nowMs ?? Date.now()
  switch (input.state) {
    case 'running':
      return 100
    case 'starting':
      return startingPhasePercent(input.phase, elapsedMs(input.startedAtMs, now))
    default:
      return 0
  }
}

/** `starting` 各阶段的百分比。 */
function startingPhasePercent(phase: string | undefined, elapsed: number): number {
  switch (phase) {
    case 'locatingBinary':
      return PHASE_LOCATING_PERCENT
    case 'spawning':
      return PHASE_SPAWNING_PERCENT
    case 'waitingForUrl': {
      // 按已用时长线性爬升：base + elapsed / URL_TIMEOUT * (max - base)，到 max 封顶
      const ratio = Math.min(elapsed / (URL_TIMEOUT_SEC * 1000), 1)
      const span = PHASE_WAIT_MAX_PERCENT - PHASE_WAIT_BASE_PERCENT
      return Math.min(PHASE_WAIT_MAX_PERCENT, Math.round(PHASE_WAIT_BASE_PERCENT + ratio * span))
    }
    default:
      // 阶段未知（旧后端 / 字段缺失）：按起步值展示，至少不显示 0
      return PHASE_LOCATING_PERCENT
  }
}

/** 阶段文案（中文）；`attempt > 0` 时补「第 N 次重试」。 */
export function phaseLabel(input: TunnelProgressInput): string {
  const retry = input.attempt && input.attempt > 0 ? `（第 ${input.attempt} 次重试）` : ''
  switch (input.state) {
    case 'starting': {
      const now = input.nowMs ?? Date.now()
      switch (input.phase) {
        case 'locatingBinary':
          return `正在查找 cloudflared…${retry}`
        case 'spawning':
          return `正在启动隧道进程…${retry}`
        case 'waitingForUrl': {
          const waited = Math.floor(elapsedMs(input.startedAtMs, now) / 1000)
          return `等待公网地址分配…（已等待 ${waited} 秒）${retry}`
        }
        default:
          return `启动中…${retry}`
      }
    }
    case 'running':
      return '运行中'
    case 'failed':
      return '启动失败（自动重试中）'
    case 'binaryMissing':
      return '未找到 cloudflared'
    case 'off':
      return '已关闭'
    default:
      return input.state
  }
}
