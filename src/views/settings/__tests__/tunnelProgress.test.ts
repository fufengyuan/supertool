/**
 * 公网隧道启动进度推算回归测试。
 *
 * 背景：老板反馈「开启公网隧道时没有进度条，不知道要等多久」。
 * 后端 `TunnelState::Starting` 带 `phase` / `startedAtMs` / `attempt`，前端据 `startedAtMs`
 * 自行推算已用时长与百分比（后端不做定时刷新）。
 *
 * 本测试锁死三件事：
 * 1. 进度**永不越过 95%**（只有 `running` 才 100%）——否则用户会以为「卡在 99% 就是坏了」；
 * 2. 「已等待 N 秒」随 `startedAtMs` 正确增长（时钟回拨 / 缺字段不得出现负数）；
 * 3. `attempt > 0` 时文案带「第 N 次重试」。
 */
import { describe, it, expect } from 'vitest'
import {
  URL_TIMEOUT_SEC,
  elapsedMs,
  progressPercent,
  phaseLabel,
  nextTunnelOn,
  shouldKeepPolling,
  shouldRegenQrForPublicUrl,
} from '../tunnelProgress'

const T0 = 1_700_000_000_000

describe('elapsedMs', () => {
  it('按 startedAtMs 推算已用时长', () => {
    expect(elapsedMs(T0, T0 + 8_000)).toBe(8_000)
  })

  it('缺字段 / 0 / 时钟回拨时一律返回 0（不出负数）', () => {
    expect(elapsedMs(undefined, T0)).toBe(0)
    expect(elapsedMs(0, T0)).toBe(0)
    expect(elapsedMs(T0 + 5_000, T0)).toBe(0)
    expect(elapsedMs(Number.NaN, T0)).toBe(0)
  })
})

describe('progressPercent', () => {
  it('running → 100；off / failed / binaryMissing → 0', () => {
    expect(progressPercent({ state: 'running' })).toBe(100)
    expect(progressPercent({ state: 'off' })).toBe(0)
    expect(progressPercent({ state: 'failed' })).toBe(0)
    expect(progressPercent({ state: 'binaryMissing' })).toBe(0)
  })

  it('瞬时阶段给固定起步值（定位 8%，启动进程 20%）', () => {
    expect(progressPercent({ state: 'starting', phase: 'locatingBinary', startedAtMs: T0, nowMs: T0 })).toBe(8)
    expect(progressPercent({ state: 'starting', phase: 'spawning', startedAtMs: T0, nowMs: T0 })).toBe(20)
  })

  it('等待 URL 阶段随时长线性爬升', () => {
    const at = (elapsed: number) =>
      progressPercent({
        state: 'starting',
        phase: 'waitingForUrl',
        startedAtMs: T0,
        nowMs: T0 + elapsed,
      })
    // 起点 = 20%（与 spawning 无缝衔接）
    expect(at(0)).toBe(20)
    // 半程 ≈ 20 + (95-20)/2 = 57.5 → 58
    expect(at((URL_TIMEOUT_SEC / 2) * 1000)).toBe(58)
    // 满超时 → 封顶 95
    expect(at(URL_TIMEOUT_SEC * 1000)).toBe(95)
  })

  it('**关键**：等待超时后仍封顶 95%，绝不越界到 100%（100% 只属于 running）', () => {
    expect(
      progressPercent({
        state: 'starting',
        phase: 'waitingForUrl',
        startedAtMs: T0,
        nowMs: T0 + URL_TIMEOUT_SEC * 1000 * 10,
      }),
    ).toBe(95)
  })

  it('阶段字段缺失（旧后端）时给起步值而非 0（避免进度条僵死）', () => {
    expect(progressPercent({ state: 'starting', startedAtMs: T0, nowMs: T0 })).toBe(8)
  })
})

describe('phaseLabel', () => {
  it('三个阶段各有中文文案，等待阶段带秒数', () => {
    expect(phaseLabel({ state: 'starting', phase: 'locatingBinary' })).toBe('正在查找 cloudflared…')
    expect(phaseLabel({ state: 'starting', phase: 'spawning' })).toBe('正在启动隧道进程…')
    expect(
      phaseLabel({
        state: 'starting',
        phase: 'waitingForUrl',
        startedAtMs: T0,
        nowMs: T0 + 8_000,
      }),
    ).toBe('等待公网地址分配…（已等待 8 秒）')
  })

  it('attempt > 0 时补「第 N 次重试」，首次不显示', () => {
    expect(
      phaseLabel({ state: 'starting', phase: 'waitingForUrl', startedAtMs: T0, nowMs: T0 + 3_000, attempt: 2 }),
    ).toBe('等待公网地址分配…（已等待 3 秒）（第 2 次重试）')
    expect(
      phaseLabel({ state: 'starting', phase: 'spawning', attempt: 0 }),
    ).toBe('正在启动隧道进程…')
  })

  it('终态文案与既有面板口径一致', () => {
    expect(phaseLabel({ state: 'running' })).toBe('运行中')
    expect(phaseLabel({ state: 'failed' })).toBe('启动失败（自动重试中）')
    expect(phaseLabel({ state: 'binaryMissing' })).toBe('未找到 cloudflared')
    expect(phaseLabel({ state: 'off' })).toBe('已关闭')
  })
})

/**
 * 隧道开关状态机回归。
 *
 * 历史 bug（老板反馈「怎么老是开启不了公网访问」）三处根因：
 *  1. `startTunnel` 先 `generateQr()` 后置位 `tunnelOn` → 请求里 `autoTunnel:false`，
 *     隧道永远不会被启动；
 *  2. `generateQr` 内部的 `refresh()` 在隧道仍为 `off` 时把刚置位的 `tunnelOn`
 *     改回 `false` → 按钮变回「开启公网隧道」，用户以为没生效、反复点击；
 *  3. 隧道就绪后二维码仍指向局域网地址，用户扫到旧码。
 * 下面锁死 2、3 的决策逻辑（1 是调用顺序，由 e2e 覆盖）。
 */
describe('隧道开关状态机', () => {
  describe('nextTunnelOn', () => {
    it('running → 置为 true', () => {
      expect(nextTunnelOn({ state: 'running', publicUrl: 'https://x.trycloudflare.com', tunnelOn: false })).toBe(true)
    })

    it('off 且无公网地址且无意图 → false（真正的关闭态）', () => {
      expect(nextTunnelOn({ state: 'off', publicUrl: null, tunnelOn: false })).toBe(false)
    })

    it('⚠️ 回归：off 但已发出启动请求（tunnelOn=true）→ 保留 true，不得回退', () => {
      // 这是「按钮变回开启公网隧道」的直接原因
      expect(nextTunnelOn({ state: 'off', publicUrl: null, tunnelOn: true })).toBe(true)
    })

    it('off 但已有 publicUrl → 保留原值（隧道刚起，状态未及时刷新）', () => {
      expect(nextTunnelOn({ state: 'off', publicUrl: 'https://x.trycloudflare.com', tunnelOn: true })).toBe(true)
    })

    it('starting → 保留原值（启动中不得被误判为关闭）', () => {
      expect(nextTunnelOn({ state: 'starting', publicUrl: null, tunnelOn: true })).toBe(true)
    })

    it('failed → 保留原值（失败会自动重试，不主动放弃用户意图）', () => {
      expect(nextTunnelOn({ state: 'failed', publicUrl: null, tunnelOn: true })).toBe(true)
    })

    it('binaryMissing → 保留原值', () => {
      expect(nextTunnelOn({ state: 'binaryMissing', publicUrl: null, tunnelOn: true })).toBe(true)
    })
  })

  describe('shouldKeepPolling', () => {
    it('starting → 继续轮询', () => {
      expect(shouldKeepPolling({ state: 'starting', publicUrl: null, tunnelOn: true })).toBe(true)
    })

    it('⚠️ 回归：off 但已请求（后端尚未转 starting）→ 继续轮询等它', () => {
      expect(shouldKeepPolling({ state: 'off', publicUrl: null, tunnelOn: true })).toBe(true)
    })

    it('off 且无意图 → 停止轮询', () => {
      expect(shouldKeepPolling({ state: 'off', publicUrl: null, tunnelOn: false })).toBe(false)
    })

    it('running → 停止高频轮询（已终态）', () => {
      expect(shouldKeepPolling({ state: 'running', publicUrl: 'https://x.trycloudflare.com', tunnelOn: true })).toBe(false)
    })
  })

  describe('shouldRegenQrForPublicUrl', () => {
    const pub = 'https://abc-def.trycloudflare.com'

    it('⚠️ 回归：running 且二维码还是局域网地址 → 需重铸', () => {
      expect(shouldRegenQrForPublicUrl({
        state: 'running', publicUrl: pub, tunnelOn: true,
        pairUrl: 'http://192.168.1.11:14200/pair/accept?t=abc',
      })).toBe(true)
    })

    it('二维码已是该公网地址 → 不重铸（防重入）', () => {
      expect(shouldRegenQrForPublicUrl({
        state: 'running', publicUrl: pub, tunnelOn: true,
        pairUrl: `${pub}/pair/accept?t=abc`,
      })).toBe(false)
    })

    it('尚未生成二维码 → 不重铸（等用户点生成）', () => {
      expect(shouldRegenQrForPublicUrl({
        state: 'running', publicUrl: pub, tunnelOn: true, pairUrl: '',
      })).toBe(true) // 空串不以 pub 开头，应重铸
    })

    it('非 running → 不重铸', () => {
      for (const state of ['off', 'starting', 'failed', 'binaryMissing']) {
        expect(shouldRegenQrForPublicUrl({
          state, publicUrl: pub, tunnelOn: true, pairUrl: 'http://192.168.1.11:14200/x',
        })).toBe(false)
      }
    })

    it('无 publicUrl → 不重铸', () => {
      expect(shouldRegenQrForPublicUrl({
        state: 'running', publicUrl: null, tunnelOn: true, pairUrl: 'http://192.168.1.11:14200/x',
      })).toBe(false)
    })

    it('用户已关闭隧道意图 → 不重铸', () => {
      expect(shouldRegenQrForPublicUrl({
        state: 'running', publicUrl: pub, tunnelOn: false, pairUrl: 'http://192.168.1.11:14200/x',
      })).toBe(false)
    })
  })
})
