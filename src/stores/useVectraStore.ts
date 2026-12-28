import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import type {
  ActiveConnection,
  AppMeta,
  AppSettings,
  ConnectionStatus,
  LogEntry,
  PlatformCapabilities,
  ProfileItem,
  ProxyGroup,
  ProxyMode,
  RuleEntry,
  ThemePreference,
  TrafficSnapshot,
} from '@/types'
import {
  MOCK_CONNECTIONS,
  MOCK_DEFAULT_SETTINGS,
  MOCK_INITIAL_LOGS,
  MOCK_PROFILES,
  MOCK_PROXY_GROUPS,
  MOCK_RULES,
} from '@/mocks/prototypeData'
import { fetchAppMeta, fetchPlatformCapabilities } from '@/services/vectraService'
import { maskSubscriptionUrl } from '@/utils/format'

export interface ToastItem {
  id: number
  tone: 'info' | 'success' | 'warning' | 'error'
  text: string
}

const THEME_STORAGE_KEY = 'vectra.theme.v1'

function nowClock(): string {
  const d = new Date()
  return [d.getHours(), d.getMinutes(), d.getSeconds()]
    .map((n) => String(n).padStart(2, '0'))
    .join(':')
}

export const useVectraStore = defineStore('vectra', () => {
  const appMeta = ref<AppMeta>({
    name: 'Vectra',
    version: '0.1.0',
    phase: 'Phase 1 · UI 原型',
    dataMode: 'mock',
    os: 'windows',
    arch: 'x86_64',
    license: 'MIT',
  })

  const capabilities = ref<PlatformCapabilities>({
    platform: 'windows',
    supportsSystemProxy: true,
    supportsTray: true,
    supportsAutostart: true,
    supportsTun: true,
    tunReady: false,
  })

  // Phase 1 explicit prototype marker
  const isMockMode = computed(() => appMeta.value.dataMode === 'mock')

  // Connection state (separated: core vs system proxy)
  const status = ref<ConnectionStatus>('Disconnected')
  const coreRunning = ref(false)
  const systemProxyActive = ref(false)
  const proxyMode = ref<ProxyMode>('rule')
  const connectedSince = ref<number | null>(null)
  const durationSeconds = ref(0)
  const lastError = ref<string | null>(null)

  // Traffic telemetry (Phase 1 deterministic preview curve when Connected in prototype)
  const traffic = ref<TrafficSnapshot>({
    upSpeed: 0,
    downSpeed: 0,
    totalUp: 0,
    totalDown: 0,
    historyDown: Array(24).fill(0),
    historyUp: Array(24).fill(0),
  })

  // Domain state initialized from clearly isolated Phase 1 prototype mocks
  const profiles = ref<ProfileItem[]>(structuredClone(MOCK_PROFILES))
  const proxyGroups = ref<ProxyGroup[]>(structuredClone(MOCK_PROXY_GROUPS))
  const activeGroupName = ref<string>(MOCK_PROXY_GROUPS[0].name)
  const rules = ref<RuleEntry[]>(structuredClone(MOCK_RULES))
  const connections = ref<ActiveConnection[]>([])
  const logs = ref<LogEntry[]>(structuredClone(MOCK_INITIAL_LOGS))
  const settings = ref<AppSettings>(structuredClone(MOCK_DEFAULT_SETTINGS))

  // UI chrome state
  const logDrawerOpen = ref(false)
  const toasts = ref<ToastItem[]>([])
  let toastSeq = 1
  let timerHandle: ReturnType<typeof setInterval> | null = null
  let mockTickIndex = 0
  let mediaQuery: MediaQueryList | null = null

  const activeProfile = computed(
    () => profiles.value.find((p) => p.isActive) ?? profiles.value[0] ?? null,
  )

  const primaryGroup = computed(() => proxyGroups.value[0] ?? null)

  const activeNodeName = computed(() => {
    if (proxyMode.value === 'direct') return '直连（不经过代理）'
    return primaryGroup.value?.selected ?? '未选择节点'
  })

  function pushToast(text: string, tone: ToastItem['tone'] = 'info') {
    const id = toastSeq++
    toasts.value.push({ id, tone, text })
    globalThis.setTimeout(() => {
      toasts.value = toasts.value.filter((t) => t.id !== id)
    }, 3200)
  }

  function appendLog(message: string, level: LogEntry['level'] = 'info', source: 'app' | 'core' = 'app') {
    logs.value.push({
      id: `log-${Date.now()}-${Math.random().toString(16).slice(2, 6)}`,
      timestamp: nowClock(),
      level,
      source,
      message,
    })
    if (logs.value.length > 300) {
      logs.value.splice(0, logs.value.length - 300)
    }
  }

  function applyTheme(preference: ThemePreference) {
    settings.value.theme = preference
    try {
      localStorage.setItem(THEME_STORAGE_KEY, preference)
    } catch {
      // ignore storage failure
    }
    const prefersDark =
      window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches
    const resolved = preference === 'system' ? (prefersDark ? 'dark' : 'light') : preference
    document.documentElement.dataset.theme = resolved
  }

  async function initialize() {
    // Restore saved theme preference
    try {
      const savedTheme = localStorage.getItem(THEME_STORAGE_KEY) as ThemePreference | null
      if (savedTheme === 'light' || savedTheme === 'dark' || savedTheme === 'system') {
        settings.value.theme = savedTheme
      }
    } catch {
      // ignore
    }
    applyTheme(settings.value.theme)

    if (window.matchMedia) {
      mediaQuery = window.matchMedia('(prefers-color-scheme: dark)')
      mediaQuery.addEventListener('change', () => {
        if (settings.value.theme === 'system') applyTheme('system')
      })
    }

    const [meta, caps] = await Promise.all([
      fetchAppMeta(),
      fetchPlatformCapabilities(),
    ])
    appMeta.value = meta
    capabilities.value = caps
  }

  function startPrototypeTicker() {
    stopPrototypeTicker()
    // Deterministic gentle sample curve solely for Phase 1 UI layout preview
    const downSamples = [420_000, 680_000, 1_240_000, 960_000, 1_580_000, 820_000, 540_000, 1_120_000]
    const upSamples = [64_000, 92_000, 140_000, 118_000, 185_000, 76_000, 58_000, 125_000]

    timerHandle = globalThis.setInterval(() => {
      if (connectedSince.value) {
        durationSeconds.value = Math.floor((Date.now() - connectedSince.value) / 1000)
      }
      const d = downSamples[mockTickIndex % downSamples.length]
      const u = upSamples[mockTickIndex % upSamples.length]
      mockTickIndex++

      traffic.value.downSpeed = d
      traffic.value.upSpeed = u
      traffic.value.totalDown += d
      traffic.value.totalUp += u
      traffic.value.historyDown = [...traffic.value.historyDown.slice(1), d]
      traffic.value.historyUp = [...traffic.value.historyUp.slice(1), u]
    }, 1000)
  }

  function stopPrototypeTicker() {
    if (timerHandle !== null) {
      globalThis.clearInterval(timerHandle)
      timerHandle = null
    }
    traffic.value.downSpeed = 0
    traffic.value.upSpeed = 0
  }

  async function toggleConnection() {
    if (status.value === 'Connecting' || status.value === 'Disconnecting') return

    if (status.value === 'Connected') {
      status.value = 'Disconnecting'
      appendLog('[原型模拟] 正在断开连接并还原系统代理状态…')
      await new Promise((r) => setTimeout(r, 420))
      stopPrototypeTicker()
      coreRunning.value = false
      systemProxyActive.value = false
      settings.value.systemProxy = false
      connectedSince.value = null
      durationSeconds.value = 0
      connections.value = []
      status.value = 'Disconnected'
      appendLog('[原型模拟] 已安全断开连接')
      pushToast('已断开连接（原型演示）', 'info')
      return
    }

    if (!activeProfile.value) {
      status.value = 'Error'
      lastError.value = '请先在「订阅管理」中添加并选择一个有效配置'
      pushToast(lastError.value, 'error')
      return
    }

    lastError.value = null
    status.value = 'Connecting'
    appendLog(`[原型模拟] 正在加载配置「${activeProfile.value.name}」并启动代理…`)
    await new Promise((r) => setTimeout(r, 520))

    coreRunning.value = true
    systemProxyActive.value = true
    settings.value.systemProxy = true
    connectedSince.value = Date.now()
    durationSeconds.value = 0
    status.value = 'Connected'
    connections.value = structuredClone(MOCK_CONNECTIONS)
    startPrototypeTicker()
    appendLog(`[原型模拟] 已连接至节点「${activeNodeName.value}」（端口 ${settings.value.mixedPort}）`, 'info', 'core')
    pushToast(`已连接：${activeNodeName.value}（原型演示）`, 'success')
  }

  function setProxyMode(mode: ProxyMode) {
    if (proxyMode.value === mode) return
    proxyMode.value = mode
    const labelMap: Record<ProxyMode, string> = {
      rule: '规则模式',
      global: '全局模式',
      direct: '直连模式',
    }
    appendLog(`[原型模拟] 代理模式已切换为：${labelMap[mode]}`, 'info', 'core')
    pushToast(`已切换至${labelMap[mode]}`, 'info')
  }

  function selectProxy(groupName: string, nodeName: string) {
    const group = proxyGroups.value.find((g) => g.name === groupName)
    if (!group || group.selected === nodeName) return
    group.selected = nodeName
    appendLog(`[原型模拟] 策略组「${groupName}」已切换节点：${nodeName}`, 'info', 'core')
    pushToast(`已切换节点：${nodeName}`, 'success')
  }

  async function testSingleNodeDelay(groupName: string, nodeName: string) {
    const group = proxyGroups.value.find((g) => g.name === groupName)
    const node = group?.nodes.find((n) => n.name === nodeName)
    if (!node || node.delayStatus === 'testing') return

    const previousStatus = node.delayStatus
    const previousMs = node.delayMs
    node.delayStatus = 'testing'
    appendLog(`[原型模拟] 触发节点「${nodeName}」测速交互（真实测速将在 Phase 3 接入内核）`)

    await new Promise((r) => setTimeout(r, 480))
    // Keep deterministic prototype result (no random numbers pretending to be real latency)
    if (previousStatus === 'timeout') {
      node.delayStatus = 'timeout'
      node.delayMs = null
    } else if (previousStatus === 'error') {
      node.delayStatus = 'error'
      node.delayMs = null
    } else {
      node.delayStatus = 'ok'
      node.delayMs = previousMs ?? 68
    }
  }

  async function testGroupDelays(groupName: string) {
    const group = proxyGroups.value.find((g) => g.name === groupName)
    if (!group) return
    pushToast(`正在演示「${groupName}」批量测速状态…`, 'info')
    await Promise.all(group.nodes.map((n) => testSingleNodeDelay(groupName, n.name)))
    pushToast('批量测速交互演示完成（真实延迟将在 Phase 3 接入）', 'success')
  }

  function addRemoteProfile(name: string, rawUrl: string) {
    const cleanName = name.trim() || '未命名订阅'
    const masked = maskSubscriptionUrl(rawUrl)
    const exists = profiles.value.some((p) => p.urlMasked === masked)
    if (exists) {
      pushToast('已存在相同地址的订阅，请勿重复添加', 'warning')
      return false
    }
    const item: ProfileItem = {
      id: `mock-prof-${Date.now()}`,
      name: cleanName,
      sourceType: 'remote',
      urlMasked: masked,
      fileName: `${cleanName.slice(0, 12)}.yaml`,
      nodeCount: 8,
      isActive: profiles.value.length === 0,
      status: 'success',
      lastError: null,
      updatedAt: Date.now(),
    }
    profiles.value.unshift(item)
    appendLog(`[原型模拟] 已添加订阅「${cleanName}」（${masked}）`)
    pushToast(`已添加订阅：${cleanName}`, 'success')
    return true
  }

  function importLocalProfile(name: string, fileName: string) {
    const cleanName = name.trim() || fileName.replace(/\.(ya?ml)$/i, '')
    const item: ProfileItem = {
      id: `mock-local-${Date.now()}`,
      name: cleanName,
      sourceType: 'local',
      urlMasked: null,
      fileName,
      nodeCount: 5,
      isActive: profiles.value.length === 0,
      status: 'success',
      lastError: null,
      updatedAt: Date.now(),
    }
    profiles.value.unshift(item)
    appendLog(`[原型模拟] 已导入本地配置「${cleanName}」（${fileName}）`)
    pushToast(`已导入配置：${cleanName}`, 'success')
  }

  function editProfile(id: string, name: string, newUrl?: string) {
    const target = profiles.value.find((p) => p.id === id)
    if (!target) return
    target.name = name.trim() || target.name
    if (target.sourceType === 'remote' && newUrl && newUrl.trim()) {
      target.urlMasked = maskSubscriptionUrl(newUrl)
    }
    appendLog(`[原型模拟] 已更新订阅信息「${target.name}」`)
    pushToast('订阅信息已保存', 'success')
  }

  async function updateProfile(id: string) {
    const target = profiles.value.find((p) => p.id === id)
    if (!target || target.sourceType === 'local' || target.status === 'updating') return
    target.status = 'updating'
    target.lastError = null
    appendLog(`[原型模拟] 正在更新订阅「${target.name}」…`)
    await new Promise((r) => setTimeout(r, 600))
    target.status = 'success'
    target.updatedAt = Date.now()
    appendLog(`[原型模拟] 订阅「${target.name}」更新完成（共 ${target.nodeCount} 个节点）`)
    pushToast(`已更新订阅：${target.name}`, 'success')
  }

  async function updateAllProfiles() {
    const remoteList = profiles.value.filter((p) => p.sourceType === 'remote')
    if (remoteList.length === 0) {
      pushToast('当前没有可更新的远程订阅', 'info')
      return
    }
    await Promise.all(remoteList.map((p) => updateProfile(p.id)))
  }

  function setActiveProfile(id: string) {
    profiles.value.forEach((p) => {
      p.isActive = p.id === id
    })
    const active = profiles.value.find((p) => p.id === id)
    if (active) {
      appendLog(`[原型模拟] 已切换当前配置为「${active.name}」`)
      pushToast(`已切换配置：${active.name}`, 'success')
    }
  }

  function deleteProfile(id: string) {
    const idx = profiles.value.findIndex((p) => p.id === id)
    if (idx === -1) return
    const [removed] = profiles.value.splice(idx, 1)
    if (removed.isActive && profiles.value.length > 0) {
      profiles.value[0].isActive = true
    }
    appendLog(`[原型模拟] 已删除配置「${removed.name}」`)
    pushToast(`已删除：${removed.name}`, 'info')
  }

  function closeConnection(id: string) {
    connections.value = connections.value.filter((c) => c.id !== id)
    pushToast('已关闭指定连接（原型演示）', 'info')
  }

  function closeAllConnections() {
    if (connections.value.length === 0) return
    connections.value = []
    appendLog('[原型模拟] 已关闭全部活跃连接', 'info', 'core')
    pushToast('已断开全部活跃连接', 'info')
  }

  function toggleSystemProxy(enabled: boolean) {
    settings.value.systemProxy = enabled
    systemProxyActive.value = enabled
    appendLog(`[原型模拟] 系统代理状态切换为：${enabled ? '开启' : '关闭'}`)
    pushToast(enabled ? '系统代理已开启（原型演示）' : '系统代理已关闭（原型演示）', 'info')
  }

  function toggleTunMode(enabled: boolean) {
    if (enabled && !capabilities.value.tunReady) {
      settings.value.tunMode = false
      pushToast('TUN 模式将在 Phase 4 完成 Wintun 与管理员权限验证后开放', 'warning')
      return
    }
    settings.value.tunMode = enabled
  }

  function resetSettings() {
    const currentTheme = settings.value.theme
    settings.value = structuredClone(MOCK_DEFAULT_SETTINGS)
    applyTheme(settings.value.theme)
    if (currentTheme !== settings.value.theme) {
      applyTheme(settings.value.theme)
    }
    appendLog('[原型模拟] 已恢复全部默认设置')
    pushToast('已恢复默认设置', 'success')
  }

  return {
    appMeta,
    capabilities,
    isMockMode,
    status,
    coreRunning,
    systemProxyActive,
    proxyMode,
    connectedSince,
    durationSeconds,
    lastError,
    traffic,
    profiles,
    activeProfile,
    proxyGroups,
    activeGroupName,
    activeNodeName,
    rules,
    connections,
    logs,
    settings,
    logDrawerOpen,
    toasts,
    initialize,
    applyTheme,
    pushToast,
    appendLog,
    toggleConnection,
    setProxyMode,
    selectProxy,
    testSingleNodeDelay,
    testGroupDelays,
    addRemoteProfile,
    importLocalProfile,
    editProfile,
    updateProfile,
    updateAllProfiles,
    setActiveProfile,
    deleteProfile,
    closeConnection,
    closeAllConnections,
    toggleSystemProxy,
    toggleTunMode,
    resetSettings,
  }
})
