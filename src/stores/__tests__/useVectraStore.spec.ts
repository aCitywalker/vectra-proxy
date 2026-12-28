import { beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useVectraStore } from '../useVectraStore'
import { extractErrorMessage } from '@/services/vectraService'

describe('useVectraStore (Phase 2 real backend integration)', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  it('starts cleanly without injecting fake mock subscriptions', () => {
    const store = useVectraStore()
    expect(store.appMeta.dataMode).toBe('phase2')
    expect(store.coreReady).toBe(false)
    expect(store.profiles).toEqual([])
    expect(store.status).toBe('Disconnected')
  })

  it('updates proxy mode preference and active node summary', async () => {
    const store = useVectraStore()
    await store.setProxyMode('global')
    expect(store.proxyMode).toBe('global')
    expect(store.settings.proxyMode).toBe('global')

    await store.setProxyMode('direct')
    expect(store.activeNodeName).toBe('直连（不经过代理）')
  })

  it('prevents enabling TUN before Phase 4 verification', () => {
    const store = useVectraStore()
    expect(store.capabilities.tunReady).toBe(false)
    store.toggleTunMode(true)
    expect(store.settings.tunMode).toBe(false)
  })

  it('extracts friendly Chinese error messages from Rust AppError payloads', () => {
    expect(
      extractErrorMessage({ code: 'SUBSCRIPTION_TIMEOUT', message: '下载订阅超时' }),
    ).toBe('下载订阅超时')
    expect(extractErrorMessage(null, '默认错误')).toBe('默认错误')
  })
})
