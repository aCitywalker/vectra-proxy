import { beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useVectraStore } from '../useVectraStore'
import { extractErrorMessage } from '@/services/vectraService'

describe('useVectraStore (Phase 3 live core integration)', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  it('initializes in live mode without any fake mock profiles or fake traffic', () => {
    const store = useVectraStore()
    expect(store.appMeta.dataMode).toBe('live')
    expect(store.profiles).toEqual([])
    expect(store.status).toBe('Disconnected')
    expect(store.traffic.upSpeed).toBe(0)
    expect(store.traffic.downSpeed).toBe(0)
    expect(store.traffic.sessionDown).toBe(0)
    expect(store.traffic.historyDown).toBe(0)
  })

  it('updates proxy mode preference and reflects direct mode label', async () => {
    const store = useVectraStore()
    await store.setProxyMode('global')
    expect(store.proxyMode).toBe('global')
    expect(store.settings.proxyMode).toBe('global')

    await store.setProxyMode('direct')
    expect(store.activeNodeName).toBe('直连（Direct）')
  })

  it('prevents enabling TUN before Phase 4 verification', () => {
    const store = useVectraStore()
    expect(store.capabilities.tunReady).toBe(false)
    store.toggleTunMode(true)
    expect(store.settings.tunMode).toBe(false)
  })

  it('extracts friendly Chinese error messages from Rust AppError payloads', () => {
    expect(
      extractErrorMessage({ code: 'PORT_IN_USE', message: '本地代理端口 7897 已被其他程序占用' }),
    ).toBe('本地代理端口 7897 已被其他程序占用')
    expect(extractErrorMessage(null, '默认错误')).toBe('默认错误')
  })
})
