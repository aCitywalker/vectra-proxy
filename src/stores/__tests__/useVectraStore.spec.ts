import { beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useVectraStore } from '../useVectraStore'
import { extractErrorMessage } from '@/services/vectraService'

describe('useVectraStore (Phase 4 Windows system integration)', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  it('tracks core, local proxy, system proxy, and TUN states independently', () => {
    const store = useVectraStore()
    expect(store.appMeta.dataMode).toBe('live')
    expect(store.coreRunning).toBe(false)
    expect(store.localProxyReady).toBe(false)
    expect(store.systemProxyActive).toBe(false)
    expect(store.tunActive).toBe(false)
    expect(store.profiles).toEqual([])
  })

  it('updates proxy mode preference and reflects direct mode label', async () => {
    const store = useVectraStore()
    await store.setProxyMode('global')
    expect(store.proxyMode).toBe('global')
    expect(store.settings.proxyMode).toBe('global')

    await store.setProxyMode('direct')
    expect(store.activeNodeName).toBe('直连（Direct）')
  })

  it('extracts friendly Chinese error messages from Rust AppError payloads', () => {
    expect(
      extractErrorMessage({ code: 'TUN_REQUIRES_ADMIN', message: '开启 TUN 虚拟网卡模式需要 Windows 管理员权限' }),
    ).toBe('开启 TUN 虚拟网卡模式需要 Windows 管理员权限')
    expect(extractErrorMessage(null, '默认错误')).toBe('默认错误')
  })

  it('initializes Phase 6 subscription auto-update defaults accurately', () => {
    const store = useVectraStore()
    expect(store.settings.autoUpdateEnabled).toBe(true)
    expect(store.settings.autoUpdateIntervalHours).toBe(6)
    expect(store.settings.autoUpdateOnStart).toBe(true)
    expect(store.autoUpdateStatus.lastAutoUpdateAt).toBeNull()
    expect(store.pendingReloadProfileIds).toEqual({})
  })
})
