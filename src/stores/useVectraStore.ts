import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import type {
  ActiveConnection,
  AppMeta,
  AppSettings,
  ConnectionStateSnapshot,
  ConnectionStatus,
  CoreInstallInfo,
  DelayTestResult,
  LogEntry,
  PersistedSettings,
  PlatformCapabilities,
  ProfileItem,
  ProxyGroup,
  ProxyMode,
  RuleEntry,
  ThemePreference,
  TrafficEventPayload,
  TrafficSnapshot,
} from '@/types'
import {
  apiAddRemoteProfile,
  apiCheckActiveConfig,
  apiClearCoreLogs,
  apiClearOperationLogs,
  apiCloseAllLiveConnections,
  apiCloseLiveConnection,
  apiConnectProxy,
  apiDeleteProfile,
  apiDisconnectProxy,
  apiEditProfile,
  apiExportSettingsFile,
  apiGetConnectionState,
  apiGetCoreInstallInfo,
  apiGetCoreLogs,
  apiGetDataDir,
  apiGetLiveConnections,
  apiGetLiveProxyGroups,
  apiGetLiveRules,
  apiGetProfileNodesPreview,
  apiGetProxySelections,
  apiGetSettings,
  apiGetTrafficSnapshot,
  apiImportLocalProfile,
  apiImportSettingsFile,
  apiInstallLocalCore,
  apiInstallOfficialCore,
  apiListOperationLogs,
  apiListProfiles,
  apiOpenDataDir,
  apiResetSettings,
  apiRestartProxy,
  apiSaveProxySelection,
  apiSelectLiveProxy,
  apiSetActiveProfile,
  apiSetLiveProxyMode,
  apiTestLiveGroupDelays,
  apiTestLiveNodeDelay,
  apiUpdateAllProfiles,
  apiUpdateProfile,
  apiUpdateSettings,
  extractErrorMessage,
  fetchAppMeta,
  fetchPlatformCapabilities,
  isTauriRuntime,
  onCoreLog,
  onStateChanged,
  onTrafficTick,
  pickExportSettingsPath,
  pickImportSettingsFile,
  pickLocalCoreFile,
  pickLocalYamlFile,
} from '@/services/vectraService'

export interface ToastItem {
  id: number
  tone: 'info' | 'success' | 'warning' | 'error'
  text: string
}

const DEFAULT_PERSISTED_SETTINGS: PersistedSettings = {
  autostart: false,
  minimizeToTray: true,
  closeToTray: true,
  autoConnectOnStart: false,
  language: 'zh-CN',
  theme: 'system',
  systemProxy: false,
  tunMode: false,
  mixedPort: 7897,
  httpPort: 7898,
  socksPort: 7899,
  proxyMode: 'rule',
  logLevel: 'info',
}

function toPersistedSettings(s: AppSettings): PersistedSettings {
  return {
    autostart: s.autostart,
    minimizeToTray: s.minimizeToTray,
    closeToTray: s.closeToTray,
    autoConnectOnStart: s.autoConnectOnStart,
    language: s.language,
    theme: s.theme,
    systemProxy: s.systemProxy,
    tunMode: s.tunMode,
    mixedPort: s.mixedPort,
    httpPort: s.httpPort,
    socksPort: s.socksPort,
    proxyMode: s.proxyMode,
    logLevel: s.logLevel,
  }
}

export const useVectraStore = defineStore('vectra', () => {
  const appMeta = ref<AppMeta>({
    name: 'Vectra',
    version: '0.1.0',
    phase: 'Phase 3 · 代理内核就绪',
    dataMode: 'live',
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

  const coreInstallInfo = ref<CoreInstallInfo | null>(null)
  const installingCore = ref(false)
  const testingGroup = ref(false)

  // Loading indicators for async Rust operations
  const loadingProfiles = ref(false)
  const submittingProfile = ref(false)
  const updatingAllProfiles = ref(false)
  const updatingProfileIds = ref<Record<string, boolean>>({})
  const savingSettings = ref(false)
  const settingsBusy = ref(false)

  // Real connection state driven exclusively by Rust ProxyCore
  const status = ref<ConnectionStatus>('Disconnected')
  const coreRunning = ref(false)
  const corePid = ref<number | null>(null)
  const activeMixedPort = ref<number | null>(null)
  const runningProfileId = ref<string | null>(null)
  const systemProxyActive = ref(false) // Windows system proxy integration lands in Phase 4
  const proxyMode = ref<ProxyMode>('rule')
  const connectedSince = ref<number | null>(null)
  const durationSeconds = ref(0)
  const lastError = ref<string | null>(null)
  const liveActiveNode = ref<string | null>(null)

  // Real traffic state (distinguishing current session vs historical cumulative)
  const traffic = ref<TrafficSnapshot>({
    upSpeed: 0,
    downSpeed: 0,
    sessionUp: 0,
    sessionDown: 0,
    historyUp: 0,
    historyDown: 0,
    wsConnected: false,
    historyDownCurve: Array(24).fill(0),
    historyUpCurve: Array(24).fill(0),
  })

  // Real persisted & live backend state
  const profiles = ref<ProfileItem[]>([])
  const proxyGroups = ref<ProxyGroup[]>([])
  const activeGroupName = ref<string>('')
  const rules = ref<RuleEntry[]>([])
  const connections = ref<ActiveConnection[]>([])
  const connectionsTotalDown = ref(0)
  const connectionsTotalUp = ref(0)
  const logs = ref<LogEntry[]>([])
  const settings = ref<AppSettings>({
    ...DEFAULT_PERSISTED_SETTINGS,
    dataDir: '%APPDATA%\\app.vectra.proxy',
    coreVersion: '检测中…',
  })

  // UI chrome state
  const logDrawerOpen = ref(false)
  const toasts = ref<ToastItem[]>([])
  let toastSeq = 1
  let durationTimer: ReturnType<typeof setInterval> | null = null
  let listenersAttached = false
  let mediaQuery: MediaQueryList | null = null

  const activeProfile = computed(
    () => profiles.value.find((p) => p.isActive) ?? profiles.value[0] ?? null,
  )

  const primaryGroup = computed(() => proxyGroups.value[0] ?? null)

  const activeNodeName = computed(() => {
    if (proxyMode.value === 'direct') return '直连（Direct）'
    if (status.value === 'Connected' && liveActiveNode.value) return liveActiveNode.value
    if (primaryGroup.value?.selected) return primaryGroup.value.selected
    if (activeProfile.value) return `${activeProfile.value.name}（未连接）`
    return '尚未添加订阅配置'
  })

  function pushToast(text: string, tone: ToastItem['tone'] = 'info') {
    const id = toastSeq++
    toasts.value.push({ id, tone, text })
    globalThis.setTimeout(() => {
      toasts.value = toasts.value.filter((t) => t.id !== id)
    }, 3600)
  }

  function applyThemeDom(preference: ThemePreference) {
    if (typeof document === 'undefined') return
    const prefersDark =
      typeof window !== 'undefined' &&
      window.matchMedia &&
      window.matchMedia('(prefers-color-scheme: dark)').matches
    const resolved = preference === 'system' ? (prefersDark ? 'dark' : 'light') : preference
    document.documentElement.dataset.theme = resolved
  }

  function syncDurationTimer() {
    if (durationTimer !== null) {
      globalThis.clearInterval(durationTimer)
      durationTimer = null
    }
    if (status.value === 'Connected' && connectedSince.value) {
      durationSeconds.value = Math.max(0, Math.floor((Date.now() - connectedSince.value) / 1000))
      durationTimer = globalThis.setInterval(() => {
        if (connectedSince.value && status.value === 'Connected') {
          durationSeconds.value = Math.max(
            0,
            Math.floor((Date.now() - connectedSince.value) / 1000),
          )
        }
      }, 1000)
    } else {
      durationSeconds.value = 0
    }
  }

  function applyStateSnapshot(snap: ConnectionStateSnapshot) {
    const wasConnected = status.value === 'Connected'
    status.value = snap.status
    coreRunning.value = snap.coreRunning
    corePid.value = snap.corePid
    activeMixedPort.value = snap.mixedPort
    runningProfileId.value = snap.activeProfileId
    liveActiveNode.value = snap.activeNode
    proxyMode.value = snap.mode
    connectedSince.value = snap.connectedSince
    lastError.value = snap.error
    if (snap.coreVersion) {
      settings.value.coreVersion = snap.coreVersion
    }
    syncDurationTimer()

    if (snap.status === 'Connected' && !wasConnected) {
      void refreshLiveProxiesAndRules()
    } else if (snap.status !== 'Connected' && wasConnected) {
      connections.value = []
      connectionsTotalDown.value = 0
      connectionsTotalUp.value = 0
      void loadOfflineProfileNodes()
    }
  }

  function applyTrafficPayload(payload: TrafficEventPayload) {
    traffic.value.upSpeed = payload.upSpeed
    traffic.value.downSpeed = payload.downSpeed
    traffic.value.sessionUp = payload.sessionUp
    traffic.value.sessionDown = payload.sessionDown
    traffic.value.historyUp = payload.historyUp
    traffic.value.historyDown = payload.historyDown
    traffic.value.wsConnected = payload.wsConnected
    traffic.value.historyDownCurve = [...traffic.value.historyDownCurve.slice(1), payload.downSpeed]
    traffic.value.historyUpCurve = [...traffic.value.historyUpCurve.slice(1), payload.upSpeed]
  }

  async function refreshLogsFromBackend() {
    if (!isTauriRuntime()) return
    try {
      const [opLogs, coreLogs] = await Promise.all([apiListOperationLogs(), apiGetCoreLogs()])
      // Merge persisted app logs with live redacted core logs
      logs.value = [...opLogs, ...coreLogs].slice(-300)
    } catch {
      // ignore non-fatal log refresh errors
    }
  }

  async function clearLogs() {
    if (isTauriRuntime()) {
      try {
        await Promise.all([apiClearOperationLogs(), apiClearCoreLogs()])
      } catch (err) {
        pushToast(extractErrorMessage(err, '清空日志失败'), 'error')
        return
      }
    }
    logs.value = []
  }

  async function refreshCoreInstallInfo() {
    if (!isTauriRuntime()) return
    try {
      const info = await apiGetCoreInstallInfo()
      coreInstallInfo.value = info
      settings.value.coreVersion = info.installed
        ? `Mihomo ${info.version ?? '已安装'}`
        : `未安装（推荐 ${info.recommendedVersion}）`
    } catch {
      // ignore
    }
  }

  async function refreshLiveProxiesAndRules() {
    if (!isTauriRuntime() || status.value !== 'Connected') return
    try {
      const [liveGroups, liveRules] = await Promise.all([
        apiGetLiveProxyGroups(),
        apiGetLiveRules(),
      ])

      // Preserve any real live delay results already measured during this session
      const existingDelays = new Map<
        string,
        { status: ProxyGroup['nodes'][number]['delayStatus']; ms: number | null; msg?: string | null }
      >()
      proxyGroups.value.forEach((g) => {
        g.nodes.forEach((n) => {
          if (n.delayStatus !== 'untested') {
            existingDelays.set(n.name, {
              status: n.delayStatus,
              ms: n.delayMs,
              msg: n.delayMessage,
            })
          }
        })
      })

      proxyGroups.value = liveGroups.map((g) => ({
        name: g.name,
        type: g.groupType,
        selected: g.selected,
        nodes: g.nodes.map((n) => {
          const prev = existingDelays.get(n.name)
          return {
            name: n.name,
            protocol: n.protocol,
            delayStatus: prev?.status ?? 'untested',
            delayMs: prev?.ms ?? null,
            delayMessage: prev?.msg ?? null,
          }
        }),
      }))

      if (
        !activeGroupName.value ||
        !proxyGroups.value.some((g) => g.name === activeGroupName.value)
      ) {
        activeGroupName.value = proxyGroups.value[0]?.name ?? ''
      }
      rules.value = liveRules
    } catch (err) {
      pushToast(extractErrorMessage(err, '从内核读取代理节点失败'), 'warning')
    }
  }

  async function loadOfflineProfileNodes() {
    if (!isTauriRuntime()) return
    const active = activeProfile.value
    if (!active) {
      proxyGroups.value = []
      activeGroupName.value = ''
      rules.value = []
      return
    }
    try {
      const [preview, savedSelections] = await Promise.all([
        apiGetProfileNodesPreview(active.id),
        apiGetProxySelections(active.id),
      ])

      const nodeMap = new Map(preview.nodes.map((n) => [n.name, n]))
      if (preview.groups.length > 0) {
        proxyGroups.value = preview.groups.map((g) => {
          const groupNodes = g.proxies.map((pName) => {
            const found = nodeMap.get(pName)
            return {
              name: pName,
              protocol: found ? found.protocol : 'Group / Built-in',
              delayStatus: 'untested' as const,
              delayMs: null,
            }
          })
          const saved = savedSelections[g.name]
          const selected =
            saved && groupNodes.some((n) => n.name === saved)
              ? saved
              : groupNodes[0]?.name ?? ''
          return {
            name: g.name,
            type: g.groupType,
            selected,
            nodes: groupNodes,
          }
        })
      } else if (preview.nodes.length > 0) {
        const saved = savedSelections['全部节点']
        proxyGroups.value = [
          {
            name: '全部节点',
            type: 'Selector',
            selected: saved || preview.nodes[0].name,
            nodes: preview.nodes.map((n) => ({
              name: n.name,
              protocol: n.protocol,
              delayStatus: 'untested' as const,
              delayMs: null,
            })),
          },
        ]
      } else {
        proxyGroups.value = []
      }
      activeGroupName.value = proxyGroups.value[0]?.name ?? ''
    } catch {
      proxyGroups.value = []
      activeGroupName.value = ''
    }
  }

  async function initialize() {
    const [meta, caps] = await Promise.all([fetchAppMeta(), fetchPlatformCapabilities()])
    appMeta.value = meta
    capabilities.value = caps

    if (isTauriRuntime()) {
      loadingProfiles.value = true
      try {
        if (!listenersAttached) {
          listenersAttached = true
          await Promise.all([
            onStateChanged((snap) => applyStateSnapshot(snap)),
            onTrafficTick((tick) => applyTrafficPayload(tick)),
            onCoreLog((entry) => {
              logs.value.push(entry)
              if (logs.value.length > 350) {
                logs.value.splice(0, logs.value.length - 350)
              }
            }),
          ])
        }

        const [loadedSettings, loadedProfiles, dataDir, connState, trafficSnap] =
          await Promise.all([
            apiGetSettings(),
            apiListProfiles(),
            apiGetDataDir(),
            apiGetConnectionState(),
            apiGetTrafficSnapshot(),
          ])

        settings.value = {
          ...loadedSettings,
          dataDir,
          coreVersion: connState.coreVersion ? `Mihomo ${connState.coreVersion}` : '检测中…',
        }
        proxyMode.value = loadedSettings.proxyMode
        profiles.value = loadedProfiles
        applyThemeDom(loadedSettings.theme)
        applyTrafficPayload(trafficSnap)
        applyStateSnapshot(connState)

        await refreshCoreInstallInfo()
        if (connState.status === 'Connected') {
          await refreshLiveProxiesAndRules()
        } else {
          await loadOfflineProfileNodes()
        }
        await refreshLogsFromBackend()
      } catch (err) {
        pushToast(extractErrorMessage(err, '初始化本地数据与内核状态失败'), 'error')
      } finally {
        loadingProfiles.value = false
      }
    } else {
      applyThemeDom(settings.value.theme)
    }

    if (typeof window !== 'undefined' && window.matchMedia) {
      mediaQuery = window.matchMedia('(prefers-color-scheme: dark)')
      mediaQuery.addEventListener('change', () => {
        if (settings.value.theme === 'system') applyThemeDom('system')
      })
    }
  }

  // --- Core Install & Connection Control ---

  async function installOfficialCore() {
    if (!isTauriRuntime() || installingCore.value) return
    installingCore.value = true
    try {
      const info = await apiInstallOfficialCore()
      coreInstallInfo.value = info
      settings.value.coreVersion = `Mihomo ${info.version ?? '已安装'}`
      await refreshLogsFromBackend()
      pushToast(`已成功下载并校验安装 Mihomo ${info.version ?? ''}`, 'success')
    } catch (err) {
      pushToast(extractErrorMessage(err, '下载安装内核失败'), 'error')
    } finally {
      installingCore.value = false
    }
  }

  async function installLocalCoreWithDialog() {
    if (!isTauriRuntime() || installingCore.value) return
    try {
      const filePath = await pickLocalCoreFile()
      if (!filePath) return
      installingCore.value = true
      const info = await apiInstallLocalCore(filePath)
      coreInstallInfo.value = info
      settings.value.coreVersion = `Mihomo ${info.version ?? '已安装'}`
      await refreshLogsFromBackend()
      pushToast(`已手动导入代理内核 Mihomo ${info.version ?? ''}`, 'success')
    } catch (err) {
      pushToast(extractErrorMessage(err, '手动导入内核失败'), 'error')
    } finally {
      installingCore.value = false
    }
  }

  async function checkActiveConfig() {
    if (!isTauriRuntime()) return
    try {
      await apiCheckActiveConfig()
      pushToast('Mihomo 离线配置预检 (-t) 通过，可以安全启动', 'success')
    } catch (err) {
      pushToast(extractErrorMessage(err, '配置预检未通过'), 'error')
    }
  }

  async function toggleConnection() {
    if (status.value === 'Starting' || status.value === 'Stopping') return
    if (!isTauriRuntime()) {
      pushToast('请在 Vectra Windows 桌面应用中启动代理内核', 'warning')
      return
    }

    if (status.value === 'Connected') {
      try {
        const snap = await apiDisconnectProxy()
        applyStateSnapshot(snap)
        await refreshLogsFromBackend()
        pushToast('代理内核已安全停止', 'info')
      } catch (err) {
        pushToast(extractErrorMessage(err, '停止代理内核失败'), 'error')
      }
      return
    }

    try {
      const snap = await apiConnectProxy()
      applyStateSnapshot(snap)
      await Promise.all([refreshLiveProxiesAndRules(), refreshLogsFromBackend()])
      pushToast(
        `代理内核已就绪（本地端口 127.0.0.1:${snap.mixedPort ?? settings.value.mixedPort}）`,
        'success',
      )
    } catch (err) {
      pushToast(extractErrorMessage(err, '启动代理内核失败'), 'error')
      await refreshLogsFromBackend()
    }
  }

  async function restartCore() {
    if (!isTauriRuntime()) return
    try {
      const snap = await apiRestartProxy()
      applyStateSnapshot(snap)
      await Promise.all([refreshLiveProxiesAndRules(), refreshLogsFromBackend()])
      pushToast('代理内核已重启并恢复就绪', 'success')
    } catch (err) {
      pushToast(extractErrorMessage(err, '重启内核失败'), 'error')
    }
  }

  // --- Live Proxy Mode, Nodes & Delay Testing ---

  async function setProxyMode(mode: ProxyMode) {
    if (proxyMode.value === mode) return
    proxyMode.value = mode
    settings.value.proxyMode = mode
    const labelMap: Record<ProxyMode, string> = {
      rule: '规则模式',
      global: '全局模式',
      direct: '直连模式',
    }
    if (!isTauriRuntime()) {
      pushToast(`已切换至${labelMap[mode]}`, 'info')
      return
    }
    try {
      await apiSetLiveProxyMode(mode)
      await refreshLogsFromBackend()
      pushToast(
        status.value === 'Connected'
          ? `内核已实时切换为${labelMap[mode]}`
          : `已保存代理模式偏好：${labelMap[mode]}`,
        'success',
      )
    } catch (err) {
      pushToast(extractErrorMessage(err, '切换代理模式失败'), 'error')
    }
  }

  async function selectProxy(groupName: string, nodeName: string) {
    const group = proxyGroups.value.find((g) => g.name === groupName)
    if (!group || group.selected === nodeName) return

    if (!isTauriRuntime()) {
      group.selected = nodeName
      return
    }

    if (status.value === 'Connected') {
      try {
        await apiSelectLiveProxy(groupName, nodeName)
        group.selected = nodeName
        await refreshLogsFromBackend()
        pushToast(`内核已切换至节点：${nodeName}`, 'success')
      } catch (err) {
        pushToast(extractErrorMessage(err, '切换节点失败'), 'error')
      }
    } else if (activeProfile.value) {
      try {
        await apiSaveProxySelection(activeProfile.value.id, groupName, nodeName)
        group.selected = nodeName
        pushToast(`已保存节点偏好（启动连接后生效）：${nodeName}`, 'info')
      } catch (err) {
        pushToast(extractErrorMessage(err, '保存节点选择失败'), 'error')
      }
    }
  }

  function applyDelayResultToGroups(res: DelayTestResult) {
    proxyGroups.value.forEach((g) => {
      g.nodes.forEach((n) => {
        if (n.name === res.nodeName) {
          n.delayStatus = res.status
          n.delayMs = res.delayMs
          n.delayMessage = res.message
        }
      })
    })
  }

  async function testSingleNodeDelay(groupName: string, nodeName: string) {
    if (!isTauriRuntime() || status.value !== 'Connected') {
      pushToast('请先在「首页」启动代理内核，再进行真实节点延迟测试', 'info')
      return
    }
    const group = proxyGroups.value.find((g) => g.name === groupName)
    const node = group?.nodes.find((n) => n.name === nodeName)
    if (!node || node.delayStatus === 'testing') return

    node.delayStatus = 'testing'
    node.delayMs = null
    node.delayMessage = null
    try {
      const res = await apiTestLiveNodeDelay(nodeName, 5000)
      applyDelayResultToGroups(res)
    } catch (err) {
      node.delayStatus = 'error'
      node.delayMs = null
      node.delayMessage = extractErrorMessage(err, '测速失败')
    }
  }

  async function testGroupDelays(groupName: string) {
    if (!isTauriRuntime() || status.value !== 'Connected') {
      pushToast('请先在「首页」启动代理内核，再执行真实批量测速', 'info')
      return
    }
    if (testingGroup.value) return
    const group = proxyGroups.value.find((g) => g.name === groupName)
    if (!group) return

    testingGroup.value = true
    group.nodes.forEach((n) => {
      n.delayStatus = 'testing'
      n.delayMs = null
      n.delayMessage = null
    })

    try {
      const results = await apiTestLiveGroupDelays(groupName, 5000)
      results.forEach((r) => applyDelayResultToGroups(r))
      const okCount = results.filter((r) => r.status === 'ok').length
      pushToast(`测速完成：${okCount}/${results.length} 个节点可用`, 'success')
    } catch (err) {
      pushToast(extractErrorMessage(err, '批量延迟测试失败'), 'error')
      group.nodes.forEach((n) => {
        if (n.delayStatus === 'testing') n.delayStatus = 'error'
      })
    } finally {
      testingGroup.value = false
    }
  }

  // --- Live Connections (Fetched on demand when viewing Connections page) ---

  async function refreshLiveConnections() {
    if (!isTauriRuntime() || status.value !== 'Connected') {
      connections.value = []
      connectionsTotalDown.value = 0
      connectionsTotalUp.value = 0
      return
    }
    try {
      const snap = await apiGetLiveConnections()
      connections.value = snap.connections
      connectionsTotalDown.value = snap.downloadTotal
      connectionsTotalUp.value = snap.uploadTotal
    } catch {
      // keep existing UI stable on transient poll error
    }
  }

  async function closeConnection(id: string) {
    if (!isTauriRuntime() || status.value !== 'Connected') return
    try {
      await apiCloseLiveConnection(id)
      connections.value = connections.value.filter((c) => c.id !== id)
      pushToast('已关闭指定连接', 'info')
    } catch (err) {
      pushToast(extractErrorMessage(err, '关闭连接失败'), 'error')
    }
  }

  async function closeAllConnections() {
    if (!isTauriRuntime() || status.value !== 'Connected' || connections.value.length === 0) return
    try {
      await apiCloseAllLiveConnections()
      connections.value = []
      pushToast('已关闭全部活跃连接', 'info')
    } catch (err) {
      pushToast(extractErrorMessage(err, '关闭全部连接失败'), 'error')
    }
  }

  // --- Settings & Profiles ---

  async function persistSettings(silent = false): Promise<boolean> {
    if (!isTauriRuntime()) return true
    savingSettings.value = true
    try {
      const saved = await apiUpdateSettings(toPersistedSettings(settings.value))
      settings.value = {
        ...settings.value,
        ...saved,
      }
      proxyMode.value = saved.proxyMode
      if (!silent) {
        pushToast('设置已保存至本地数据库', 'success')
      }
      await refreshLogsFromBackend()
      return true
    } catch (err) {
      pushToast(extractErrorMessage(err, '保存设置失败'), 'error')
      return false
    } finally {
      savingSettings.value = false
    }
  }

  async function applyTheme(preference: ThemePreference) {
    settings.value.theme = preference
    applyThemeDom(preference)
    await persistSettings(true)
  }

  async function addRemoteProfile(
    name: string,
    rawUrl: string,
  ): Promise<{ ok: boolean; error?: string }> {
    if (!isTauriRuntime()) {
      return { ok: false, error: '请在 Vectra 桌面应用中执行真实订阅下载' }
    }
    submittingProfile.value = true
    try {
      const added = await apiAddRemoteProfile(name, rawUrl)
      profiles.value = await apiListProfiles()
      if (status.value !== 'Connected') {
        await loadOfflineProfileNodes()
      }
      await refreshLogsFromBackend()
      pushToast(`已添加订阅「${added.name}」（共 ${added.nodeCount} 个节点）`, 'success')
      return { ok: true }
    } catch (err) {
      const message = extractErrorMessage(err, '添加订阅失败')
      pushToast(message, 'error')
      await refreshLogsFromBackend()
      return { ok: false, error: message }
    } finally {
      submittingProfile.value = false
    }
  }

  async function importLocalProfileWithDialog(): Promise<void> {
    if (!isTauriRuntime()) {
      pushToast('请在 Vectra 桌面应用中导入本地 YAML 文件', 'warning')
      return
    }
    try {
      const filePath = await pickLocalYamlFile()
      if (!filePath) return
      submittingProfile.value = true
      const imported = await apiImportLocalProfile('', filePath)
      profiles.value = await apiListProfiles()
      if (status.value !== 'Connected') {
        await loadOfflineProfileNodes()
      }
      await refreshLogsFromBackend()
      pushToast(`已导入本地配置「${imported.name}」（共 ${imported.nodeCount} 个节点）`, 'success')
    } catch (err) {
      pushToast(extractErrorMessage(err, '导入本地配置文件失败'), 'error')
      await refreshLogsFromBackend()
    } finally {
      submittingProfile.value = false
    }
  }

  async function editProfile(
    id: string,
    name: string,
    newUrl?: string,
  ): Promise<{ ok: boolean; error?: string }> {
    if (!isTauriRuntime()) return { ok: false, error: '非桌面运行环境' }
    submittingProfile.value = true
    try {
      const updated = await apiEditProfile(id, name, newUrl)
      profiles.value = await apiListProfiles()
      await refreshLogsFromBackend()
      pushToast(`已保存配置「${updated.name}」`, 'success')
      return { ok: true }
    } catch (err) {
      const message = extractErrorMessage(err, '编辑订阅失败')
      pushToast(message, 'error')
      return { ok: false, error: message }
    } finally {
      submittingProfile.value = false
    }
  }

  async function updateProfile(id: string): Promise<void> {
    if (!isTauriRuntime() || updatingProfileIds.value[id]) return
    updatingProfileIds.value = { ...updatingProfileIds.value, [id]: true }
    try {
      const refreshed = await apiUpdateProfile(id)
      profiles.value = await apiListProfiles()
      if (refreshed.isActive && status.value === 'Connected') {
        // Safely resynthesize runtime.yaml & restart core with updated active subscription
        await restartCore()
      } else if (refreshed.isActive) {
        await loadOfflineProfileNodes()
      }
      await refreshLogsFromBackend()
      pushToast(`订阅「${refreshed.name}」更新成功（共 ${refreshed.nodeCount} 个节点）`, 'success')
    } catch (err) {
      try {
        profiles.value = await apiListProfiles()
      } catch {
        // ignore
      }
      await refreshLogsFromBackend()
      pushToast(`${extractErrorMessage(err, '更新订阅失败')}（原有配置已保留）`, 'error')
    } finally {
      const copy = { ...updatingProfileIds.value }
      delete copy[id]
      updatingProfileIds.value = copy
    }
  }

  async function updateAllProfiles(): Promise<void> {
    if (!isTauriRuntime() || updatingAllProfiles.value) return
    const remoteCount = profiles.value.filter((p) => p.sourceType === 'remote').length
    if (remoteCount === 0) {
      pushToast('当前没有可更新的远程订阅', 'info')
      return
    }
    updatingAllProfiles.value = true
    try {
      const summary = await apiUpdateAllProfiles()
      profiles.value = summary.profiles
      if (status.value === 'Connected' && summary.succeeded > 0) {
        await restartCore()
      } else {
        await loadOfflineProfileNodes()
      }
      await refreshLogsFromBackend()
      if (summary.failed === 0) {
        pushToast(`全部 ${summary.succeeded} 个远程订阅更新成功`, 'success')
      } else {
        pushToast(
          `更新完成：成功 ${summary.succeeded} 个，失败 ${summary.failed} 个（失败项已保留旧配置）`,
          'warning',
        )
      }
    } catch (err) {
      pushToast(extractErrorMessage(err, '批量更新订阅失败'), 'error')
    } finally {
      updatingAllProfiles.value = false
    }
  }

  async function setActiveProfile(id: string): Promise<void> {
    if (!isTauriRuntime()) return
    try {
      profiles.value = await apiSetActiveProfile(id)
      const active = profiles.value.find((p) => p.id === id)
      if (status.value === 'Connected' && runningProfileId.value !== id) {
        pushToast(`正在切换运行配置至「${active?.name ?? ''}」…`, 'info')
        await restartCore()
      } else {
        await loadOfflineProfileNodes()
        if (active) {
          pushToast(`已切换当前配置：${active.name}`, 'success')
        }
      }
      await refreshLogsFromBackend()
    } catch (err) {
      pushToast(extractErrorMessage(err, '切换配置失败'), 'error')
    }
  }

  async function deleteProfile(id: string): Promise<void> {
    if (!isTauriRuntime()) return
    const deletingRunning = status.value === 'Connected' && runningProfileId.value === id
    try {
      if (deletingRunning) {
        await apiDisconnectProxy()
      }
      profiles.value = await apiDeleteProfile(id)
      await Promise.all([loadOfflineProfileNodes(), refreshLogsFromBackend()])
      pushToast('已删除配置及对应本地文件', 'info')
    } catch (err) {
      pushToast(extractErrorMessage(err, '删除配置失败'), 'error')
    }
  }

  async function toggleSystemProxy(enabled: boolean) {
    settings.value.systemProxy = enabled
    systemProxyActive.value = false
    const ok = await persistSettings(true)
    if (ok) {
      pushToast(
        enabled
          ? '已保存「系统代理」偏好（Windows 系统代理自动接管将在 Phase 4 实现）'
          : '已保存「关闭系统代理」偏好',
        'info',
      )
    }
  }

  function toggleTunMode(enabled: boolean) {
    if (enabled && !capabilities.value.tunReady) {
      settings.value.tunMode = false
      pushToast('TUN 模式将在 Phase 4 完成 Wintun 与管理员权限验证后开放', 'warning')
      return
    }
    settings.value.tunMode = enabled
  }

  async function openDataDirectory() {
    if (!isTauriRuntime()) return
    try {
      await apiOpenDataDir()
    } catch (err) {
      pushToast(extractErrorMessage(err, '打开数据目录失败'), 'error')
    }
  }

  async function exportSettingsBackup() {
    if (!isTauriRuntime() || settingsBusy.value) return
    try {
      const dest = await pickExportSettingsPath()
      if (!dest) return
      settingsBusy.value = true
      await apiExportSettingsFile(dest)
      await refreshLogsFromBackend()
      pushToast('用户设置备份已成功导出（不含敏感订阅凭据）', 'success')
    } catch (err) {
      pushToast(extractErrorMessage(err, '导出配置失败'), 'error')
    } finally {
      settingsBusy.value = false
    }
  }

  async function importSettingsBackup() {
    if (!isTauriRuntime() || settingsBusy.value) return
    try {
      const src = await pickImportSettingsFile()
      if (!src) return
      settingsBusy.value = true
      const imported = await apiImportSettingsFile(src)
      settings.value = {
        ...settings.value,
        ...imported,
      }
      proxyMode.value = imported.proxyMode
      applyThemeDom(imported.theme)
      await refreshLogsFromBackend()
      pushToast('已成功从备份文件导入并应用设置', 'success')
    } catch (err) {
      pushToast(extractErrorMessage(err, '导入配置失败'), 'error')
    } finally {
      settingsBusy.value = false
    }
  }

  async function resetSettings() {
    if (isTauriRuntime()) {
      settingsBusy.value = true
      try {
        const defaults = await apiResetSettings()
        settings.value = {
          ...settings.value,
          ...defaults,
        }
        proxyMode.value = defaults.proxyMode
        applyThemeDom(defaults.theme)
        await refreshLogsFromBackend()
        pushToast('已恢复并保存全部默认设置', 'success')
      } catch (err) {
        pushToast(extractErrorMessage(err, '恢复默认设置失败'), 'error')
      } finally {
        settingsBusy.value = false
      }
    } else {
      settings.value = {
        ...settings.value,
        ...DEFAULT_PERSISTED_SETTINGS,
      }
      proxyMode.value = DEFAULT_PERSISTED_SETTINGS.proxyMode
      applyThemeDom(DEFAULT_PERSISTED_SETTINGS.theme)
    }
  }

  return {
    appMeta,
    capabilities,
    coreInstallInfo,
    installingCore,
    testingGroup,
    loadingProfiles,
    submittingProfile,
    updatingAllProfiles,
    updatingProfileIds,
    savingSettings,
    settingsBusy,
    status,
    coreRunning,
    corePid,
    activeMixedPort,
    runningProfileId,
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
    connectionsTotalDown,
    connectionsTotalUp,
    logs,
    settings,
    logDrawerOpen,
    toasts,
    initialize,
    applyTheme,
    persistSettings,
    pushToast,
    refreshLogsFromBackend,
    clearLogs,
    refreshCoreInstallInfo,
    installOfficialCore,
    installLocalCoreWithDialog,
    checkActiveConfig,
    toggleConnection,
    restartCore,
    setProxyMode,
    selectProxy,
    testSingleNodeDelay,
    testGroupDelays,
    refreshLiveConnections,
    closeConnection,
    closeAllConnections,
    addRemoteProfile,
    importLocalProfileWithDialog,
    editProfile,
    updateProfile,
    updateAllProfiles,
    setActiveProfile,
    deleteProfile,
    toggleSystemProxy,
    toggleTunMode,
    openDataDirectory,
    exportSettingsBackup,
    importSettingsBackup,
    resetSettings,
  }
})
