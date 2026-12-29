import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import type {
  ActiveConnection,
  AppMeta,
  AppSettings,
  AutoUpdateStatusSnapshot,
  ConnectionStateSnapshot,
  ConnectionStatus,
  CoreInstallInfo,
  LogEntry,
  PersistedSettings,
  PlatformCapabilities,
  ProfileDelayTaskSnapshot,
  ProfileItem,
  ProfileSelectionSnapshot,
  ProfileUpdateEvent,
  ProxyGroup,
  ProxyMode,
  RuleEntry,
  SelectionMode,
  SystemProxyStatus,
  ThemePreference,
  TrafficEventPayload,
  TrafficSnapshot,
  TunEnvironmentInfo,
} from '@/types'
import {
  apiAddRemoteProfile,
  apiCancelProfileDelayTest,
  apiCheckActiveConfig,
  apiClearCoreLogs,
  apiClearOperationLogs,
  apiCloseAllLiveConnections,
  apiCloseLiveConnection,
  apiConnectProxy,
  apiDeleteProfile,
  apiDisconnectProxy,
  apiEditProfile,
  apiExportFullBackupFile,
  apiExportSettingsFile,
  apiGetAutostartEnabled,
  apiGetAutoUpdateStatus,
  apiGetConnectionState,
  apiGetCoreInstallInfo,
  apiGetCoreLogs,
  apiGetDataDir,
  apiGetDelayTestSnapshots,
  apiGetLiveConnections,
  apiGetLiveProxyGroups,
  apiGetLiveRules,
  apiGetProfileNodesPreview,
  apiGetProxySelections,
  apiGetSelectionStates,
  apiGetSettings,
  apiGetSystemProxyStatus,
  apiGetTrafficSnapshot,
  apiGetTunEnvironment,
  apiImportFullBackupFile,
  apiImportLocalProfile,
  apiImportSettingsFile,
  apiInstallLocalCore,
  apiInstallOfficialCore,
  apiInstallWintunDriver,
  apiListOperationLogs,
  apiListProfiles,
  apiOpenDataDir,
  apiRelaunchAsAdmin,
  apiResetSettings,
  apiRestartProxy,
  apiRestoreSystemProxyManual,
  apiSaveProxySelection,
  apiSelectLiveProxy,
  apiSetActiveProfile,
  apiSetAutostartEnabled,
  apiSetLiveProxyMode,
  apiSetSelectionMode,
  apiSetSystemProxyEnabled,
  apiSetTunModeEnabled,
  apiStartProfileDelayTest,
  apiTestProfileNodeDelay,
  apiTriggerAutoSelectNow,
  apiUpdateAllProfiles,
  apiUpdateProfile,
  apiUpdateSettings,
  extractErrorMessage,
  fetchAppMeta,
  fetchPlatformCapabilities,
  isTauriRuntime,
  onCoreLog,
  onDelayUpdate,
  onProfileUpdate,
  onAutoUpdateStatus,
  onSelectionChanged,
  onStateChanged,
  onTrafficTick,
  pickExportFullBackupPath,
  pickExportSettingsPath,
  pickImportFullBackupFile,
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
  autoUpdateEnabled: true,
  autoUpdateIntervalHours: 6,
  autoUpdateOnStart: true,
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
    autoUpdateEnabled: s.autoUpdateEnabled,
    autoUpdateIntervalHours: s.autoUpdateIntervalHours,
    autoUpdateOnStart: s.autoUpdateOnStart,
  }
}

export const useVectraStore = defineStore('vectra', () => {
  const appMeta = ref<AppMeta>({
    name: 'Vectra',
    version: '0.1.0',
    phase: '正式版',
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
    tunReady: true,
  })

  const coreInstallInfo = ref<CoreInstallInfo | null>(null)
  const systemProxyStatus = ref<SystemProxyStatus | null>(null)
  const tunEnv = ref<TunEnvironmentInfo | null>(null)

  const installingCore = ref(false)
  const installingWintun = ref(false)
  const togglingSysProxy = ref(false)
  const togglingTun = ref(false)
  const testingGroup = ref(false)

  // Loading indicators for async Rust operations
  const loadingProfiles = ref(false)
  const submittingProfile = ref(false)
  const updatingAllProfiles = ref(false)
  const updatingProfileIds = ref<Record<string, boolean>>({})
  const pendingReloadProfileIds = ref<Record<string, boolean>>({})
  const autoUpdateStatus = ref<AutoUpdateStatusSnapshot>({
    enabled: true,
    intervalHours: 6,
    onStart: true,
    isRunning: false,
    updatingProfileIds: [],
    lastAutoUpdateAt: null,
    nextScheduledAt: null,
    lastSucceeded: 0,
    lastFailed: 0,
  })
  const savingSettings = ref(false)
  const settingsBusy = ref(false)

  // 4 Independent Real Runtime States driven exclusively by Rust backend
  const status = ref<ConnectionStatus>('Disconnected')
  const coreRunning = ref(false)
  const localProxyReady = ref(false)
  const systemProxyActive = ref(false)
  const systemProxyExternal = ref(false)
  const tunActive = ref(false)

  const corePid = ref<number | null>(null)
  const activeMixedPort = ref<number | null>(null)
  const runningProfileId = ref<string | null>(null)
  const proxyMode = ref<ProxyMode>('rule')
  const connectedSince = ref<number | null>(null)
  const durationSeconds = ref(0)
  const lastError = ref<string | null>(null)
  const recoveryNotice = ref<string | null>(null)
  const liveActiveNode = ref<string | null>(null)
  const liveActiveNodeDelayMs = ref<number | null>(null)
  const liveSelectionMode = ref<SelectionMode>('auto')
  const switchingSelectionMode = ref(false)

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

  const profiles = ref<ProfileItem[]>([])
  const delayTasksByProfile = ref<Record<string, ProfileDelayTaskSnapshot>>({})
  const selectionStatesByProfile = ref<Record<string, ProfileSelectionSnapshot>>({})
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

  const logDrawerOpen = ref(false)
  const toasts = ref<ToastItem[]>([])
  let toastSeq = 1
  let durationTimer: ReturnType<typeof setInterval> | null = null
  let listenersAttached = false
  let mediaQuery: MediaQueryList | null = null

  const activeProfile = computed(
    () => profiles.value.find((p) => p.isActive) ?? profiles.value[0] ?? null,
  )

  const activeProfileDelayTask = computed<ProfileDelayTaskSnapshot | null>(() => {
    const pid = activeProfile.value?.id
    if (!pid) return null
    return delayTasksByProfile.value[pid] ?? null
  })

  const isTestingActiveProfile = computed(
    () => activeProfileDelayTask.value?.status === 'running',
  )

  const activeProfileSelection = computed<ProfileSelectionSnapshot | null>(() => {
    const pid =
      status.value === 'Connected' && runningProfileId.value
        ? runningProfileId.value
        : activeProfile.value?.id
    if (!pid) return null
    return selectionStatesByProfile.value[pid] ?? null
  })

  const currentSelectionMode = computed<SelectionMode>(() => {
    return activeProfileSelection.value?.mode ?? liveSelectionMode.value
  })

  const primaryGroup = computed(() => proxyGroups.value[0] ?? null)

  const activeNodeName = computed(() => {
    if (proxyMode.value === 'direct') return '直连（Direct）'
    if (activeProfileSelection.value?.activeNode) return activeProfileSelection.value.activeNode
    if (status.value === 'Connected' && liveActiveNode.value) return liveActiveNode.value
    if (primaryGroup.value?.selected) return primaryGroup.value.selected
    if (activeProfile.value) return '待测速确定节点'
    return '尚未添加订阅配置'
  })

  const activeNodeDelayMs = computed<number | null>(() => {
    if (proxyMode.value === 'direct') return null
    const sel = activeProfileSelection.value
    if (sel?.activeNodeDelayMs != null) return sel.activeNodeDelayMs
    const nodeName = activeNodeName.value
    const pid =
      status.value === 'Connected' && runningProfileId.value
        ? runningProfileId.value
        : activeProfile.value?.id
    if (pid) {
      const entry = delayTasksByProfile.value[pid]?.results[nodeName]
      if (entry && entry.status === 'ok' && entry.delayMs != null) {
        return entry.delayMs
      }
    }
    return liveActiveNodeDelayMs.value
  })

  function pushToast(text: string, tone: ToastItem['tone'] = 'info') {
    const id = toastSeq++
    toasts.value.push({ id, tone, text })
    globalThis.setTimeout(() => {
      toasts.value = toasts.value.filter((t) => t.id !== id)
    }, 3800)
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
    localProxyReady.value = snap.localProxyReady
    systemProxyActive.value = snap.systemProxyEnabled
    systemProxyExternal.value = snap.systemProxyExternal
    tunActive.value = snap.tunEnabled
    corePid.value = snap.corePid
    activeMixedPort.value = snap.mixedPort
    runningProfileId.value = snap.activeProfileId
    liveActiveNode.value = snap.activeNode
    liveActiveNodeDelayMs.value = snap.activeNodeDelayMs
    if (snap.selectionMode) {
      liveSelectionMode.value = snap.selectionMode
    }
    proxyMode.value = snap.mode
    connectedSince.value = snap.connectedSince
    lastError.value = snap.error
    if (snap.recoveryNotice) {
      recoveryNotice.value = snap.recoveryNotice
    }
    if (snap.coreVersion) {
      settings.value.coreVersion = `Mihomo ${snap.coreVersion}`
    }
    syncDurationTimer()

    if (snap.status === 'Connected' && !wasConnected) {
      void refreshLiveProxiesAndRules()
      void refreshSystemIntegrations()
    } else if (snap.status !== 'Connected' && wasConnected) {
      connections.value = []
      connectionsTotalDown.value = 0
      connectionsTotalUp.value = 0
      void loadOfflineProfileNodes()
      void refreshSystemIntegrations()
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
      logs.value = [...opLogs, ...coreLogs].slice(-300)
    } catch {
      // ignore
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

  async function refreshSystemIntegrations() {
    if (!isTauriRuntime()) return
    try {
      const [sp, tun, auto] = await Promise.all([
        apiGetSystemProxyStatus(),
        apiGetTunEnvironment(),
        apiGetAutostartEnabled().catch(() => settings.value.autostart),
      ])
      systemProxyStatus.value = sp
      systemProxyActive.value = sp.enabledByVectra
      systemProxyExternal.value = sp.externallyModified
      tunEnv.value = tun
      settings.value.autostart = auto
    } catch {
      // ignore non-fatal query error
    }
  }

  function applyProfileDelayOverlay(profileId: string | null) {
    if (!profileId) return
    const task = delayTasksByProfile.value[profileId]
    if (!task) return
    proxyGroups.value.forEach((g) => {
      g.nodes.forEach((n) => {
        const entry = task.results[n.name]
        if (entry) {
          n.delayStatus = entry.status
          n.delayMs = entry.delayMs
          n.delayMessage = entry.message
        }
      })
    })
  }

  function applySelectionSnapshot(snap: ProfileSelectionSnapshot) {
    selectionStatesByProfile.value = {
      ...selectionStatesByProfile.value,
      [snap.profileId]: snap,
    }
    const displayedProfileId =
      status.value === 'Connected' && runningProfileId.value
        ? runningProfileId.value
        : activeProfile.value?.id ?? null
    if (displayedProfileId && displayedProfileId === snap.profileId) {
      liveSelectionMode.value = snap.mode
      if (snap.activeNode) {
        liveActiveNode.value = snap.activeNode
      }
      liveActiveNodeDelayMs.value = snap.activeNodeDelayMs
      if (snap.targetGroup && snap.activeNode) {
        const grp = proxyGroups.value.find((g) => g.name === snap.targetGroup)
        if (grp && grp.nodes.some((n) => n.name === snap.activeNode)) {
          grp.selected = snap.activeNode
        }
      }
    }
  }

  function applyAutoUpdateStatus(snap: AutoUpdateStatusSnapshot) {
    autoUpdateStatus.value = snap
    const nextMap: Record<string, boolean> = {}
    for (const id of snap.updatingProfileIds) {
      nextMap[id] = true
    }
    updatingProfileIds.value = nextMap
  }

  function applyProfileUpdateEvent(ev: ProfileUpdateEvent) {
    const idx = profiles.value.findIndex((p) => p.id === ev.profileId)
    if (idx !== -1) {
      const current = profiles.value[idx]
      const updated: ProfileItem = {
        ...current,
        status: ev.status,
        lastError: ev.status === 'failed' ? ev.error : ev.status === 'success' ? null : current.lastError,
        updatedAt: ev.updatedAt ?? current.updatedAt,
        lastAttemptAt: ev.lastAttemptAt ?? current.lastAttemptAt,
        nodeCount: ev.nodeCount ?? current.nodeCount,
      }
      profiles.value = [
        ...profiles.value.slice(0, idx),
        updated,
        ...profiles.value.slice(idx + 1),
      ]
    }

    if (ev.status === 'success' && ev.runningConfigPendingReload) {
      pendingReloadProfileIds.value = {
        ...pendingReloadProfileIds.value,
        [ev.profileId]: true,
      }
    }

    if (ev.status === 'success' || ev.status === 'failed') {
      void apiListProfiles()
        .then((list) => {
          profiles.value = list
          if (status.value !== 'Connected') {
            void loadOfflineProfileNodes()
          }
        })
        .catch(() => {})
    }
  }

  function applyDelaySnapshot(snap: ProfileDelayTaskSnapshot) {
    delayTasksByProfile.value = {
      ...delayTasksByProfile.value,
      [snap.profileId]: snap,
    }
    const displayedProfileId =
      status.value === 'Connected' && runningProfileId.value
        ? runningProfileId.value
        : activeProfile.value?.id ?? null
    if (displayedProfileId && displayedProfileId === snap.profileId) {
      applyProfileDelayOverlay(snap.profileId)
    }
  }

  async function refreshLiveProxiesAndRules() {
    if (!isTauriRuntime() || status.value !== 'Connected') return
    try {
      const [liveGroups, liveRules] = await Promise.all([
        apiGetLiveProxyGroups(),
        apiGetLiveRules(),
      ])

      const currentProfileId = runningProfileId.value ?? activeProfile.value?.id ?? null
      const profileResults = currentProfileId
        ? delayTasksByProfile.value[currentProfileId]?.results ?? {}
        : {}

      proxyGroups.value = liveGroups.map((g) => ({
        name: g.name,
        type: g.groupType,
        selected: g.selected,
        nodes: g.nodes.map((n) => {
          const cached = profileResults[n.name]
          return {
            name: n.name,
            protocol: n.protocol,
            delayStatus: cached?.status ?? 'untested',
            delayMs: cached?.delayMs ?? null,
            delayMessage: cached?.message ?? null,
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

      const profileResults = delayTasksByProfile.value[active.id]?.results ?? {}
      const nodeMap = new Map(preview.nodes.map((n) => [n.name, n]))
      if (preview.groups.length > 0) {
        proxyGroups.value = preview.groups.map((g) => {
          const groupNodes = g.proxies.map((pName) => {
            const found = nodeMap.get(pName)
            const cached = profileResults[pName]
            return {
              name: pName,
              protocol: found ? found.protocol : 'Group / Built-in',
              delayStatus: cached?.status ?? ('untested' as const),
              delayMs: cached?.delayMs ?? null,
              delayMessage: cached?.message ?? null,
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
            nodes: preview.nodes.map((n) => {
              const cached = profileResults[n.name]
              return {
                name: n.name,
                protocol: n.protocol,
                delayStatus: cached?.status ?? ('untested' as const),
                delayMs: cached?.delayMs ?? null,
                delayMessage: cached?.message ?? null,
              }
            }),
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
            onDelayUpdate((snap) => applyDelaySnapshot(snap)),
            onSelectionChanged((snap) => applySelectionSnapshot(snap)),
            onProfileUpdate((ev) => applyProfileUpdateEvent(ev)),
            onAutoUpdateStatus((st) => applyAutoUpdateStatus(st)),
            onCoreLog((entry) => {
              logs.value.push(entry)
              if (logs.value.length > 1000) {
                logs.value.splice(0, logs.value.length - 1000)
              }
            }),
          ])
        }

        const [
          loadedSettings,
          loadedProfiles,
          dataDir,
          connState,
          trafficSnap,
          delaySnaps,
          selSnaps,
          autoUpdStatus,
        ] = await Promise.all([
          apiGetSettings(),
          apiListProfiles(),
          apiGetDataDir(),
          apiGetConnectionState(),
          apiGetTrafficSnapshot(),
          apiGetDelayTestSnapshots().catch(() => [] as ProfileDelayTaskSnapshot[]),
          apiGetSelectionStates().catch(() => [] as ProfileSelectionSnapshot[]),
          apiGetAutoUpdateStatus().catch(() => null),
        ])

        if (autoUpdStatus) {
          applyAutoUpdateStatus(autoUpdStatus)
        }

        const delayMap: Record<string, ProfileDelayTaskSnapshot> = {}
        delaySnaps.forEach((s) => {
          delayMap[s.profileId] = s
        })
        delayTasksByProfile.value = delayMap

        const selMap: Record<string, ProfileSelectionSnapshot> = {}
        selSnaps.forEach((s) => {
          selMap[s.profileId] = s
        })
        selectionStatesByProfile.value = selMap

        settings.value = {
          ...loadedSettings,
          dataDir,
          coreVersion: connState.coreVersion ? `Mihomo ${connState.coreVersion}` : '校验中…',
        }
        proxyMode.value = loadedSettings.proxyMode
        profiles.value = loadedProfiles
        applyThemeDom(loadedSettings.theme)
        applyTrafficPayload(trafficSnap)
        applyStateSnapshot(connState)

        // Run non-blocking background lookups after initial paint
        void Promise.all([
          refreshCoreInstallInfo(),
          refreshSystemIntegrations(),
          connState.status === 'Connected'
            ? refreshLiveProxiesAndRules()
            : loadOfflineProfileNodes(),
          refreshLogsFromBackend(),
        ])
      } catch (err) {
        pushToast(extractErrorMessage(err, '初始化本地数据与系统状态失败'), 'error')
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
        await Promise.all([refreshSystemIntegrations(), refreshLogsFromBackend()])
        pushToast('已安全断开连接并恢复修改前的系统代理设置', 'info')
      } catch (err) {
        pushToast(extractErrorMessage(err, '停止代理内核失败'), 'error')
      }
      return
    }

    try {
      const snap = await apiConnectProxy()
      pendingReloadProfileIds.value = {}
      applyStateSnapshot(snap)
      await Promise.all([
        refreshLiveProxiesAndRules(),
        refreshSystemIntegrations(),
        refreshLogsFromBackend(),
      ])
      const detail = snap.tunEnabled
        ? 'TUN 虚拟网卡已接管'
        : snap.systemProxyEnabled
          ? `Windows 系统代理已接管 (127.0.0.1:${snap.mixedPort})`
          : `本地端口已就绪 (127.0.0.1:${snap.mixedPort})`
      pushToast(`已连接：${detail}`, 'success')
    } catch (err) {
      pushToast(extractErrorMessage(err, '启动代理内核失败'), 'error')
      await Promise.all([refreshSystemIntegrations(), refreshLogsFromBackend()])
    }
  }

  async function restartCore() {
    if (!isTauriRuntime()) return
    try {
      const snap = await apiRestartProxy()
      pendingReloadProfileIds.value = {}
      applyStateSnapshot(snap)
      await Promise.all([
        refreshLiveProxiesAndRules(),
        refreshSystemIntegrations(),
        refreshLogsFromBackend(),
      ])
      pushToast('代理内核已重启并恢复就绪', 'success')
    } catch (err) {
      pushToast(extractErrorMessage(err, '重启内核失败'), 'error')
    }
  }

  // --- Phase 4: Real Windows System Proxy, Autostart & TUN ---

  async function toggleSystemProxy(enabled: boolean) {
    if (!isTauriRuntime()) {
      settings.value.systemProxy = enabled
      return
    }
    if (togglingSysProxy.value) return
    togglingSysProxy.value = true
    try {
      const sp = await apiSetSystemProxyEnabled(enabled)
      settings.value.systemProxy = enabled
      systemProxyStatus.value = sp
      systemProxyActive.value = sp.enabledByVectra
      systemProxyExternal.value = sp.externallyModified
      await refreshLogsFromBackend()
      if (enabled) {
        pushToast(`Windows 系统代理已开启 (${sp.osProxyServer ?? ''})`, 'success')
      } else {
        pushToast('已关闭 Vectra 系统代理并恢复修改前的系统设置', 'info')
      }
    } catch (err) {
      settings.value.systemProxy = systemProxyActive.value
      pushToast(extractErrorMessage(err, '切换 Windows 系统代理失败'), 'error')
    } finally {
      togglingSysProxy.value = false
    }
  }

  async function restoreSystemProxyManual() {
    if (!isTauriRuntime()) return
    try {
      const res = await apiRestoreSystemProxyManual()
      systemProxyStatus.value = res.status
      systemProxyActive.value = res.status.enabledByVectra
      systemProxyExternal.value = res.status.externallyModified
      settings.value.systemProxy = res.status.enabledByVectra
      await refreshLogsFromBackend()
      if (res.outcome === 'restoredOriginal') {
        pushToast('已成功恢复修改前的 Windows 系统代理设置', 'success')
      } else if (res.outcome === 'preservedExternalChange') {
        pushToast('系统代理已被外部程序修改，已保留当前外部设置', 'info')
      } else {
        pushToast('当前没有待恢复的 Vectra 系统代理备份', 'info')
      }
    } catch (err) {
      pushToast(extractErrorMessage(err, '手动恢复系统代理失败'), 'error')
    }
  }

  async function setAutostart(enabled: boolean) {
    if (!isTauriRuntime()) {
      settings.value.autostart = enabled
      return
    }
    try {
      const actual = await apiSetAutostartEnabled(enabled)
      settings.value.autostart = actual
      pushToast(actual ? '已开启 Windows 开机静默启动' : '已关闭 Windows 开机启动', 'success')
    } catch (err) {
      pushToast(extractErrorMessage(err, '设置开机启动失败'), 'error')
    }
  }

  async function installWintunDriver() {
    if (!isTauriRuntime() || installingWintun.value) return
    installingWintun.value = true
    try {
      const info = await apiInstallWintunDriver()
      tunEnv.value = info
      await refreshLogsFromBackend()
      pushToast(`已通过 SHA-256 校验安装官方 Wintun ${info.wintunVersion}`, 'success')
    } catch (err) {
      pushToast(extractErrorMessage(err, '安装 Wintun 驱动失败'), 'error')
    } finally {
      installingWintun.value = false
    }
  }

  async function toggleTunMode(enabled: boolean) {
    if (!isTauriRuntime()) {
      settings.value.tunMode = false
      return
    }
    if (togglingTun.value) return
    togglingTun.value = true
    try {
      const snap = await apiSetTunModeEnabled(enabled)
      applyStateSnapshot(snap)
      settings.value.tunMode = enabled
      await Promise.all([refreshSystemIntegrations(), refreshLogsFromBackend()])
      if (enabled) {
        pushToast(
          snap.tunEnabled
            ? 'TUN 虚拟网卡模式已验证并开启 (Vectra)'
            : '已保存 TUN 偏好，点击「连接代理」后自动创建虚拟网卡',
          'success',
        )
      } else {
        pushToast('TUN 虚拟网卡模式已关闭', 'info')
      }
    } catch (err) {
      settings.value.tunMode = tunActive.value
      pushToast(extractErrorMessage(err, '切换 TUN 模式失败'), 'error')
      await Promise.all([refreshSystemIntegrations(), refreshLogsFromBackend()])
    } finally {
      togglingTun.value = false
    }
  }

  async function relaunchAsAdmin() {
    if (!isTauriRuntime()) return
    try {
      await apiRelaunchAsAdmin()
    } catch (err) {
      pushToast(extractErrorMessage(err, '管理员提权未完成'), 'warning')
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

  async function setSelectionMode(mode: SelectionMode) {
    const targetProfileId =
      status.value === 'Connected' && runningProfileId.value
        ? runningProfileId.value
        : activeProfile.value?.id
    if (!targetProfileId) return
    if (!isTauriRuntime()) {
      liveSelectionMode.value = mode
      return
    }
    if (switchingSelectionMode.value) return
    switchingSelectionMode.value = true
    try {
      const snap = await apiSetSelectionMode(targetProfileId, mode)
      applySelectionSnapshot(snap)
      await refreshLogsFromBackend()
    } catch (err) {
      pushToast(extractErrorMessage(err, '切换节点选择模式失败'), 'error')
    } finally {
      switchingSelectionMode.value = false
    }
  }

  async function triggerAutoSelectNow() {
    const targetProfileId =
      status.value === 'Connected' && runningProfileId.value
        ? runningProfileId.value
        : activeProfile.value?.id
    if (!targetProfileId || !isTauriRuntime()) return
    switchingSelectionMode.value = true
    try {
      const snap = await apiTriggerAutoSelectNow(targetProfileId)
      applySelectionSnapshot(snap)
    } catch (err) {
      pushToast(extractErrorMessage(err, '执行自动选择失败'), 'error')
    } finally {
      switchingSelectionMode.value = false
    }
  }

  async function selectProxy(groupName: string, nodeName: string) {
    const group = proxyGroups.value.find((g) => g.name === groupName)
    if (!group) return
    if (group.selected === nodeName && currentSelectionMode.value === 'manual') return

    if (!isTauriRuntime()) {
      group.selected = nodeName
      liveSelectionMode.value = 'manual'
      return
    }

    if (status.value === 'Connected') {
      try {
        await apiSelectLiveProxy(groupName, nodeName)
        group.selected = nodeName
        await refreshLogsFromBackend()
      } catch (err) {
        pushToast(extractErrorMessage(err, '切换节点失败'), 'error')
      }
    } else if (activeProfile.value) {
      try {
        await apiSaveProxySelection(activeProfile.value.id, groupName, nodeName)
        group.selected = nodeName
      } catch (err) {
        pushToast(extractErrorMessage(err, '保存节点选择失败'), 'error')
      }
    }
  }

  async function testSingleNodeDelay(groupName: string, nodeName: string) {
    if (!isTauriRuntime()) return
    const targetProfileId =
      status.value === 'Connected' && runningProfileId.value
        ? runningProfileId.value
        : activeProfile.value?.id
    if (!targetProfileId) {
      pushToast('请先添加并选中一个订阅配置', 'info')
      return
    }
    const group = proxyGroups.value.find((g) => g.name === groupName)
    const node = group?.nodes.find((n) => n.name === nodeName)
    if (!node || node.delayStatus === 'testing') return

    try {
      await apiTestProfileNodeDelay(targetProfileId, nodeName, 5000)
    } catch (err) {
      pushToast(extractErrorMessage(err, '单节点测速失败'), 'warning')
    }
  }

  async function testGroupDelays(groupName: string) {
    if (!isTauriRuntime()) return
    const targetProfileId =
      status.value === 'Connected' && runningProfileId.value
        ? runningProfileId.value
        : activeProfile.value?.id
    if (!targetProfileId) {
      pushToast('请先添加并选中一个订阅配置', 'info')
      return
    }
    const group = proxyGroups.value.find((g) => g.name === groupName)
    if (!group) return

    testingGroup.value = true
    try {
      const nodeNames = group.nodes.map((n) => n.name)
      const snap = await apiStartProfileDelayTest(targetProfileId, nodeNames, 5000)
      applyDelaySnapshot(snap)
    } catch (err) {
      pushToast(extractErrorMessage(err, '批量延迟测试启动失败'), 'error')
    } finally {
      testingGroup.value = false
    }
  }

  async function retestProfileAllNodes(profileId: string) {
    if (!isTauriRuntime()) return
    try {
      const snap = await apiStartProfileDelayTest(profileId, null, 5000)
      applyDelaySnapshot(snap)
    } catch (err) {
      pushToast(extractErrorMessage(err, '重新测速失败'), 'error')
    }
  }

  async function cancelProfileDelayTest(profileId: string) {
    if (!isTauriRuntime()) return
    try {
      await apiCancelProfileDelayTest(profileId)
    } catch {
      // ignore
    }
  }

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
      // ignore transient poll error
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
      pushToast(
        added.nodeCount > 0
          ? `已添加订阅「${added.name}」（解析 ${added.nodeCount} 个节点），正在后台自动测速…`
          : `已添加订阅「${added.name}」（共 ${added.nodeCount} 个节点）`,
        'success',
      )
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
      pushToast(
        imported.nodeCount > 0
          ? `已导入本地配置「${imported.name}」（解析 ${imported.nodeCount} 个节点），正在后台自动测速…`
          : `已导入本地配置「${imported.name}」（共 ${imported.nodeCount} 个节点）`,
        'success',
      )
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
      const isRunningActive = status.value === 'Connected' && runningProfileId.value === refreshed.id
      if (isRunningActive) {
        pendingReloadProfileIds.value = {
          ...pendingReloadProfileIds.value,
          [refreshed.id]: true,
        }
      } else if (refreshed.isActive) {
        await loadOfflineProfileNodes()
      }
      await refreshLogsFromBackend()
      pushToast(
        isRunningActive
          ? `订阅「${refreshed.name}」已保存（共 ${refreshed.nodeCount} 个节点），当前连接未中断，重启内核后生效`
          : `订阅「${refreshed.name}」更新成功（共 ${refreshed.nodeCount} 个节点），已触发节点测速`,
        'success',
      )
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
      const activeUpdatedWhileConnected =
        status.value === 'Connected' &&
        runningProfileId.value != null &&
        summary.results.some((r) => r.success && r.profileId === runningProfileId.value)
      if (activeUpdatedWhileConnected && runningProfileId.value) {
        pendingReloadProfileIds.value = {
          ...pendingReloadProfileIds.value,
          [runningProfileId.value]: true,
        }
      } else if (status.value !== 'Connected') {
        await loadOfflineProfileNodes()
      }
      await refreshLogsFromBackend()
      if (summary.failed === 0) {
        pushToast(
          activeUpdatedWhileConnected
            ? `全部 ${summary.succeeded} 个远程订阅已更新并保存（当前连接未中断）`
            : `全部 ${summary.succeeded} 个远程订阅更新成功，已触发节点测速`,
          'success',
        )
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
      const nextMap = { ...delayTasksByProfile.value }
      delete nextMap[id]
      delayTasksByProfile.value = nextMap
      const nextSel = { ...selectionStatesByProfile.value }
      delete nextSel[id]
      selectionStatesByProfile.value = nextSel
      const nextReload = { ...pendingReloadProfileIds.value }
      delete nextReload[id]
      pendingReloadProfileIds.value = nextReload
      await Promise.all([loadOfflineProfileNodes(), refreshLogsFromBackend()])
      pushToast('已删除配置及对应本地文件', 'info')
    } catch (err) {
      pushToast(extractErrorMessage(err, '删除配置失败'), 'error')
    }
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

  async function exportFullBackup() {
    if (!isTauriRuntime() || settingsBusy.value) return
    try {
      const dest = await pickExportFullBackupPath()
      if (!dest) return
      settingsBusy.value = true
      const count = await apiExportFullBackupFile(dest)
      await refreshLogsFromBackend()
      pushToast(
        `完整配置备份已导出（含 ${count} 个订阅、节点选择与设置，敏感地址已加密保护）`,
        'success',
      )
    } catch (err) {
      pushToast(extractErrorMessage(err, '导出完整备份失败'), 'error')
    } finally {
      settingsBusy.value = false
    }
  }

  async function importFullBackup() {
    if (!isTauriRuntime() || settingsBusy.value) return
    try {
      const src = await pickImportFullBackupFile()
      if (!src) return
      settingsBusy.value = true
      const wasConnected = status.value === 'Connected'
      if (wasConnected) {
        const stopped = await apiDisconnectProxy()
        applyStateSnapshot(stopped)
      }
      const summary = await apiImportFullBackupFile(src)
      settings.value = {
        ...settings.value,
        ...summary.settings,
      }
      proxyMode.value = summary.settings.proxyMode
      applyThemeDom(summary.settings.theme)
      profiles.value = await apiListProfiles()
      await Promise.all([loadOfflineProfileNodes(), refreshLogsFromBackend()])
      const extra =
        summary.remoteFallbackToLocal > 0
          ? `（其中 ${summary.remoteFallbackToLocal} 个远程订阅因跨设备导入已安全转为本地配置，YAML 节点均完整保留）`
          : ''
      pushToast(
        `完整备份已恢复：${summary.profilesRestored} 个订阅、${summary.selectionsRestored} 条节点选择与用户设置${extra}`,
        'success',
      )
    } catch (err) {
      pushToast(extractErrorMessage(err, '导入完整备份失败（原配置未受影响）'), 'error')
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
    systemProxyStatus,
    tunEnv,
    installingCore,
    installingWintun,
    togglingSysProxy,
    togglingTun,
    testingGroup,
    loadingProfiles,
    submittingProfile,
    updatingAllProfiles,
    updatingProfileIds,
    pendingReloadProfileIds,
    autoUpdateStatus,
    savingSettings,
    settingsBusy,
    status,
    coreRunning,
    localProxyReady,
    systemProxyActive,
    systemProxyExternal,
    tunActive,
    corePid,
    activeMixedPort,
    runningProfileId,
    proxyMode,
    connectedSince,
    durationSeconds,
    lastError,
    recoveryNotice,
    traffic,
    profiles,
    activeProfile,
    delayTasksByProfile,
    selectionStatesByProfile,
    activeProfileDelayTask,
    activeProfileSelection,
    currentSelectionMode,
    switchingSelectionMode,
    isTestingActiveProfile,
    proxyGroups,
    activeGroupName,
    activeNodeName,
    activeNodeDelayMs,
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
    refreshSystemIntegrations,
    installOfficialCore,
    installLocalCoreWithDialog,
    checkActiveConfig,
    toggleConnection,
    restartCore,
    setProxyMode,
    setSelectionMode,
    triggerAutoSelectNow,
    selectProxy,
    testSingleNodeDelay,
    testGroupDelays,
    retestProfileAllNodes,
    cancelProfileDelayTest,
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
    restoreSystemProxyManual,
    setAutostart,
    installWintunDriver,
    toggleTunMode,
    relaunchAsAdmin,
    openDataDirectory,
    exportSettingsBackup,
    importSettingsBackup,
    exportFullBackup,
    importFullBackup,
    resetSettings,
  }
})
