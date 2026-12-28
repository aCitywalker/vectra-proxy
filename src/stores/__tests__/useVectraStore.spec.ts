import { beforeEach, describe, expect, it } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'
import { useVectraStore } from '../useVectraStore'

describe('useVectraStore (Phase 1 prototype)', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
  })

  it('starts in explicit mock prototype mode with disconnected state', () => {
    const store = useVectraStore()
    expect(store.isMockMode).toBe(true)
    expect(store.status).toBe('Disconnected')
    expect(store.coreRunning).toBe(false)
    expect(store.systemProxyActive).toBe(false)
  })

  it('masks subscription URLs and rejects duplicates when adding remote profiles', () => {
    const store = useVectraStore()
    const initialCount = store.profiles.length

    const added = store.addRemoteProfile('测试订阅', 'https://my.sub.test/get?token=supersecret')
    expect(added).toBe(true)
    expect(store.profiles.length).toBe(initialCount + 1)
    expect(store.profiles[0].urlMasked).toBe('https://my.sub.test/get?***')

    const duplicate = store.addRemoteProfile('重复订阅', 'https://my.sub.test/get?token=another')
    expect(duplicate).toBe(false)
    expect(store.profiles.length).toBe(initialCount + 1)
  })

  it('switches proxy mode and updates active node in direct mode', () => {
    const store = useVectraStore()
    store.setProxyMode('global')
    expect(store.proxyMode).toBe('global')

    store.setProxyMode('direct')
    expect(store.activeNodeName).toBe('直连（不经过代理）')
  })

  it('prevents enabling TUN before Phase 4 verification', () => {
    const store = useVectraStore()
    expect(store.capabilities.tunReady).toBe(false)
    store.toggleTunMode(true)
    expect(store.settings.tunMode).toBe(false)
  })
})
