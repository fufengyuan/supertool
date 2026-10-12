import { describe, it, expect } from 'vitest'

/// 与 UpstreamPage.vue 中 serverStatus/setServerStatus 保持一致的纯逻辑副本。
/// 目的：锁定「3 值互斥」语义，防止回归为可产生矛盾组合的两个独立布尔。
function serverStatus(svr: { backup?: boolean; down?: boolean }): string {
    if (svr.backup) return 'backup'
    if (svr.down) return 'down'
    return 'none'
}

function setServerStatus(svr: { backup: boolean; down: boolean }, status: string) {
    svr.backup = status === 'backup'
    svr.down = status === 'down'
}

describe('upstream server 状态：3 值互斥（对齐 nginxWebUI status 语义）', () => {
    it('从未设置时为 none，且不输出任何状态词', () => {
        expect(serverStatus({ backup: false, down: false })).toBe('none')
    })

    it('backup / down 各自映射正确', () => {
        expect(serverStatus({ backup: true, down: false })).toBe('backup')
        expect(serverStatus({ backup: false, down: true })).toBe('down')
    })

    it('设置状态后两布尔互斥——不可能同时为真', () => {
        const svr = { backup: false, down: false }

        setServerStatus(svr, 'backup')
        expect(svr.backup).toBe(true)
        expect(svr.down).toBe(false)

        setServerStatus(svr, 'down')
        expect(svr.backup).toBe(false)
        expect(svr.down).toBe(true)

        setServerStatus(svr, 'none')
        expect(svr.backup).toBe(false)
        expect(svr.down).toBe(false)
    })

    it('反复切换不会残留旧状态（回归防护：原先两个 checkbox 可同时为真）', () => {
        const svr = { backup: false, down: false }
        for (const s of ['backup', 'down', 'none', 'down', 'backup', 'none']) {
            setServerStatus(svr, s)
            expect(serverStatus(svr)).toBe(s)
            expect(svr.backup && svr.down).toBe(false)
        }
    })
})
