import { computed, ref } from 'vue'
import { defineStore } from 'pinia'
import type {
  ActiveConnection,
  AppMeta,
  AppSettings,
  ConnectionStatus,
  LogEntry,
  PersistedSettings,
  PlatformCapabilities,
  ProfileItem,
  ProxyGroup,
  ProxyMode,
  RuleEntry,
  ThemePreference,
  TrafficSnapshot,
} from '@/types'
import { MOCK_RULES } from '@/mocks/prototypeData'
import {
  apiAddRemoteProfile,
  apiClearOperationLogs,
  apiDeleteProfile,
  apiEditProfile,
  apiExportSettingsFile,
  apiGetDataDir,
  apiGetProfileNodesPreview,
  apiGetProxySelections,
  apiGetSettings,
  apiImportLocalProfile,
  apiImportSettingsFile,
  apiListOperationLogs,
  apiListProfiles,
  apiOpenDataDir,
  apiResetSettings,
  apiSaveProxySelection,
  apiSetActiveProfile,
  apiUpdateAllProfiles,
  apiUpdateProfile,
  apiUpdateSettings,
  extractErrorMessage,
  fetchAppMeta,
  fetchPlatformCapabilities,
  isTauriRuntime,
  pickExportSettingsPath,
  pickImportSettingsFile,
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

function nowClock(): string {
  const d = new Date()
  return [d.getHours(), d.getMinutes(), d.getSeconds()]
    .map((n) => String(n).padStart(2, '0'))
    .join(':')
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
    phase: 'Phase 2 · 订阅与配置持久化',
    dataMode: 'phase2',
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

  // Phase 2: Profiles & Settings are REAL SQLite; Proxy Core starts in Phase 3
  const isMockMode = computed(() => appMeta.value.dataMode !== 'live')
  const coreReady = computed(() => appMeta.value.dataMode === 'live')

  // Loading indicators for async Rust operations
  const loadingProfiles = ref(false)
  const submittingProfile = ref(false)
  const updatingAllProfiles = ref(false)
  const updatingProfileIds = ref<Record<string, boolean>>({})
  const savingSettings = ref(false)
  const settingsBusy = ref(false)

  // Connection state (Proxy Core integration lands in Phase 3)
  const status = ref<ConnectionStatus>('Disconnected')
  const coreRunning = ref(false)
  const systemProxyActive = ref(false)
  const proxyMode = ref<ProxyMode>('rule')
  const durationSeconds = ref(0)
  const lastError = ref<string | null>(null)

  const traffic = ref<TrafficSnapshot>({
    upSpeed: 0,
    downSpeed: 0,
    totalUp: 0,
    totalDown: 0,
    historyDown: Array(24).fill(0),
    historyUp: Array(24).fill(0),
  })

  // Real persisted state loaded from Rust SQLite backend
  const profiles = ref<ProfileItem[]>([])
  const proxyGroups = ref<ProxyGroup[]>([])
  const activeGroupName = ref<string>('')
  const rules = ref<RuleEntry[]>(structuredClone(MOCK_RULES))
  const connections = ref<ActiveConnection[]>([])
  const logs = ref<LogEntry[]>([])
  const settings = ref<AppSettings>({
    ...DEFAULT_PERSISTED_SETTINGS,
    dataDir: '%APPDATA%\\app.vectra.proxy',
    coreVersion: '待接入（Phase 3 集成 Mihomo）',
  })

  // UI chrome state
  const logDrawerOpen = ref(false)
  const toasts = ref<ToastItem[]>([])
  let toastSeq = 1
  let mediaQuery: MediaQueryList | null = null

  const activeProfile = computed(
    () => profiles.value.find((p) => p.isActive) ?? profiles.value[0] ?? null,
  )

  const primaryGroup = computed(() => proxyGroups.value[0] ?? null)

  const activeNodeName = computed(() => {
    if (proxyMode.value === 'direct') return '直连（不经过代理）'
    if (primaryGroup.value?.selected) return primaryGroup.value.selected
    if (activeProfile.value) return `${activeProfile.value.name}（待 Phase 3 启动内核）`
    return '尚未添加订阅配置'
  })

  function pushToast(text: string, tone: ToastItem['tone'] = 'info') {
    const id = toastSeq++
    toasts.value.push({ id, tone, text })
    globalThis.setTimeout(() => {
      toasts.value = toasts.value.filter((t) => t.id !== id)
    }, 3600)
  }

  function appendLocalLog(
    message: string,
    level: LogEntry['level'] = 'info',
    source: 'app' | 'core' = 'app',
  ) {
    logs.value.push({
      id: `local-${Date.now()}-${Math.random().toString(16).slice(2, 6)}`,
      timestamp: nowClock(),
      level,
      source,
      message,
    })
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

  async function refreshLogsFromBackend() {
    if (!isTauriRuntime()) return
    try {
      logs.value = await apiListOperationLogs()
    } catch {
      // ignore non-fatal log read failure
    }
  }

  async function clearLogs() {
    if (isTauriRuntime()) {
      try {
        await apiClearOperationLogs()
      } catch (err) {
        pushToast(extractErrorMessage(err, '清空日志失败'), 'error')
        return
      }
    }
    logs.value = []
  }

  async function loadActiveProfileNodes() {
    if (!isTauriRuntime()) return
    const active = activeProfile.value
    if (!active) {
      proxyGroups.value = []
      activeGroupName.value = ''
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
          const groupNodes = g.proxies
            .map((pName) => {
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
        const [loadedSettings, loadedProfiles, dataDir] = await Promise.all([
          apiGetSettings(),
          apiListProfiles(),
          apiGetDataDir(),
        ])
        settings.value = {
          ...loadedSettings,
          dataDir,
          coreVersion: '待接入（Phase 3 集成 Mihomo）',
        }
        proxyMode.value = loadedSettings.proxyMode
        profiles.value = loadedProfiles
        applyThemeDom(loadedSettings.theme)
        await Promise.all([loadActiveProfileNodes(), refreshLogsFromBackend()])
      } catch (err) {
        pushToast(extractErrorMessage(err, '读取本地 SQLite 数据失败'), 'error')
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

  async function setProxyMode(mode: ProxyMode) {
    if (proxyMode.value === mode) return
    proxyMode.value = mode
    settings.value.proxyMode = mode
    const labelMap: Record<ProxyMode, string> = {
      rule: '规则模式',
      global: '全局模式',
      direct: '直连模式',
    }
    const ok = await persistSettings(true)
    if (ok) {
      pushToast(`已保存代理模式偏好：${labelMap[mode]}`, 'info')
    }
  }

  async function toggleConnection() {
    if (!coreReady.value) {
      pushToast('Phase 2 暂不启动真实代理转发，代理内核连接将在 Phase 3 接入 Mihomo', 'info')
      appendLocalLog('当前为 Phase 2（配置持久化阶段），实际代理连接将在 Phase 3 集成 Mihomo 内核后启用')
      return
    }
  }

  async function selectProxy(groupName: string, nodeName: string) {
    const group = proxyGroups.value.find((g) => g.name === groupName)
    if (!group || group.selected === nodeName) return
    group.selected = nodeName

    if (isTauriRuntime() && activeProfile.value) {
      try {
        await apiSaveProxySelection(activeProfile.value.id, groupName, nodeName)
        pushToast(`已记住节点选择：${nodeName}`, 'success')
      } catch (err) {
        pushToast(extractErrorMessage(err, '保存节点选择失败'), 'error')
      }
    } else {
      pushToast(`已选择节点：${nodeName}`, 'success')
    }
  }

  async function testSingleNodeDelay(_groupName: string, _nodeName: string) {
    pushToast('真实节点延迟测试将在 Phase 3 接入 Mihomo 内核 API 后启用（绝不使用随机假延迟）', 'info')
  }

  async function testGroupDelays(_groupName: string) {
    pushToast('真实批量延迟测试将在 Phase 3 接入 Mihomo 内核 API 后启用', 'info')
  }

  // --- Real Subscription & Local Config Commands ---

  async function addRemoteProfile(name: string, rawUrl: string): Promise<{ ok: boolean; error?: string }> {
    if (!isTauriRuntime()) {
      return { ok: false, error: '请在 Vectra 桌面应用中执行真实订阅下载' }
    }
    submittingProfile.value = true
    try {
      const added = await apiAddRemoteProfile(name, rawUrl)
      profiles.value = await apiListProfiles()
      await Promise.all([loadActiveProfileNodes(), refreshLogsFromBackend()])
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
      await Promise.all([loadActiveProfileNodes(), refreshLogsFromBackend()])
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
      if (refreshed.isActive) {
        await loadActiveProfileNodes()
      }
      await refreshLogsFromBackend()
      pushToast(`订阅「${refreshed.name}」更新成功（共 ${refreshed.nodeCount} 个节点）`, 'success')
    } catch (err) {
      // Refresh list to reflect status='error' & preserved old node_count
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
      await Promise.all([loadActiveProfileNodes(), refreshLogsFromBackend()])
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
      await Promise.all([loadActiveProfileNodes(), refreshLogsFromBackend()])
      const active = profiles.value.find((p) => p.id === id)
      if (active) {
        pushToast(`已切换当前配置：${active.name}`, 'success')
      }
    } catch (err) {
      pushToast(extractErrorMessage(err, '切换配置失败'), 'error')
    }
  }

  async function deleteProfile(id: string): Promise<void> {
    if (!isTauriRuntime()) return
    try {
      profiles.value = await apiDeleteProfile(id)
      await Promise.all([loadActiveProfileNodes(), refreshLogsFromBackend()])
      pushToast('已删除配置及对应本地文件', 'info')
    } catch (err) {
      pushToast(extractErrorMessage(err, '删除配置失败'), 'error')
    }
  }

  // --- Settings Actions ---

  function closeConnection(id: string) {
    connections.value = connections.value.filter((c) => c.id !== id)
  }

  function closeAllConnections() {
    connections.value = []
  }

  async function toggleSystemProxy(enabled: boolean) {
    settings.value.systemProxy = enabled
    systemProxyActive.value = false // Real Windows system proxy switching lands in Phase 4
    const ok = await persistSettings(true)
    if (ok) {
      pushToast(
        enabled
          ? '已保存「开启系统代理」偏好（真实系统代理控制将在 Phase 4 启用）'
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
    if (!isTauriRuntime()) {
      pushToast('请在桌面应用中打开数据目录', 'info')
      return
    }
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
      pushToast('已恢复默认设置', 'success')
    }
  }

  return {
    appMeta,
    capabilities,
    isMockMode,
    coreReady,
    loadingProfiles,
    submittingProfile,
    updatingAllProfiles,
    updatingProfileIds,
    savingSettings,
    settingsBusy,
    status,
    coreRunning,
    systemProxyActive,
    proxyMode,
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
    persistSettings,
    pushToast,
    appendLocalLog,
    refreshLogsFromBackend,
    clearLogs,
    toggleConnection,
    setProxyMode,
    selectProxy,
    testSingleNodeDelay,
    testGroupDelays,
    addRemoteProfile,
    importLocalProfileWithDialog,
    editProfile,
    updateProfile,
    updateAllProfiles,
    setActiveProfile,
    deleteProfile,
    closeConnection,
    closeAllConnections,
    toggleSystemProxy,
    toggleTunMode,
    openDataDirectory,
    exportSettingsBackup,
    importSettingsBackup,
    resetSettings,
  }
})
