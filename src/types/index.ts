export type ConnectionStatus =
  | 'Disconnected'
  | 'Starting'
  | 'Connected'
  | 'Stopping'
  | 'Error'

export type ProxyMode = 'rule' | 'global' | 'direct'

export type SelectionMode = 'auto' | 'manual'

export type AutoSelectStatus =
  | 'idle'
  | 'selecting'
  | 'selected'
  | 'waiting_for_test'
  | 'no_available'
  | 'switch_failed'
  | 'manual'

export type ThemePreference = 'system' | 'light' | 'dark'

export type LanguagePreference = 'zh-CN' | 'en-US'

export type LogLevel = 'debug' | 'info' | 'warning' | 'error'

export type DelayTestStatus = 'untested' | 'pending' | 'testing' | 'ok' | 'timeout' | 'error'

export type ProfileUpdateStatus = 'idle' | 'updating' | 'success' | 'failed' | 'error'

export interface AppErrorPayload {
  code: string
  message: string
  detail?: string | null
}

export interface AppMeta {
  name: string
  version: string
  phase: string
  dataMode: 'mock' | 'phase2' | 'live'
  os: string
  arch: string
  license: string
}

export interface PlatformCapabilities {
  platform: string
  supportsSystemProxy: boolean
  supportsTray: boolean
  supportsAutostart: boolean
  supportsTun: boolean
  tunReady: boolean
}

export interface CoreInstallInfo {
  installed: boolean
  integrityVerified: boolean
  source: 'bundled' | 'user' | 'missing'
  integrityError: string | null
  version: string | null
  rawVersionOutput: string | null
  exePath: string
  sha256: string | null
  os: string
  arch: string
  archSupported: boolean
  recommendedVersion: string
  officialAssetName: string
  officialSourceUrl: string
  manualInstallHint: string
}

export interface SystemProxyStatus {
  enabledByVectra: boolean
  osProxyEnabled: boolean
  osProxyServer: string | null
  osAutoConfigUrl: string | null
  externallyModified: boolean
  hasBackup: boolean
  backupSummary: string | null
}

export interface RestoreProxyResponse {
  outcome: 'restoredOriginal' | 'preservedExternalChange' | 'nothingToRestore'
  status: SystemProxyStatus
}

export interface TunEnvironmentInfo {
  isAdmin: boolean
  wintunInstalled: boolean
  wintunPath: string
  wintunSha256: string | null
  wintunVersion: string
  deviceName: string
  adapterActive: boolean
  conflictingAdapters: string[]
}

export interface ConnectionStateSnapshot {
  status: ConnectionStatus
  coreRunning: boolean
  localProxyReady: boolean
  systemProxyEnabled: boolean
  systemProxyExternal: boolean
  tunEnabled: boolean
  corePid: number | null
  coreVersion: string | null
  mixedPort: number | null
  controllerPort: number | null
  activeProfileId: string | null
  activeProfileName: string | null
  activeNode: string | null
  activeNodeDelayMs: number | null
  selectionMode: SelectionMode
  mode: ProxyMode
  connectedSince: number | null
  error: string | null
  recoveryNotice: string | null
}

export interface TrafficEventPayload {
  upSpeed: number
  downSpeed: number
  sessionUp: number
  sessionDown: number
  historyUp: number
  historyDown: number
  wsConnected: boolean
}

export interface TrafficSnapshot extends TrafficEventPayload {
  historyDownCurve: number[]
  historyUpCurve: number[]
}

export interface ProfileItem {
  id: string
  name: string
  sourceType: 'remote' | 'local'
  urlMasked: string | null
  fileName: string
  nodeCount: number
  isActive: boolean
  status: ProfileUpdateStatus
  lastError: string | null
  updatedAt: number
  lastAttemptAt?: number | null
  createdAt?: number
}

export interface AutoUpdateStatusSnapshot {
  enabled: boolean
  intervalHours: number
  onStart: boolean
  isRunning: boolean
  updatingProfileIds: string[]
  lastAutoUpdateAt: number | null
  nextScheduledAt: number | null
  lastSucceeded: number
  lastFailed: number
}

export interface ProfileUpdateEvent {
  profileId: string
  profileName: string
  status: 'idle' | 'updating' | 'success' | 'failed'
  trigger: 'manual' | 'startup' | 'scheduled'
  error: string | null
  updatedAt: number | null
  lastAttemptAt: number | null
  nodeCount: number | null
  runningConfigPendingReload: boolean
}

export interface BatchUpdateItemResult {
  profileId: string
  profileName: string
  success: boolean
  error: string | null
}

export interface BatchUpdateSummary {
  total: number
  succeeded: number
  failed: number
  results: BatchUpdateItemResult[]
  profiles: ProfileItem[]
}

export interface ParsedProxyNode {
  name: string
  protocol: string
}

export interface ParsedProxyGroup {
  name: string
  groupType: string
  proxies: string[]
}

export interface ProfileNodesPreview {
  profileId: string
  nodes: ParsedProxyNode[]
  groups: ParsedProxyGroup[]
}

export interface LiveProxyNodePayload {
  name: string
  protocol: string
  alive: boolean
}

export interface LiveProxyGroupPayload {
  name: string
  groupType: string
  selected: string
  nodes: LiveProxyNodePayload[]
}

export interface DelayTestResult {
  nodeName: string
  status: 'ok' | 'timeout' | 'error'
  delayMs: number | null
  message: string | null
}

export interface NodeDelayEntry {
  nodeName: string
  status: DelayTestStatus
  delayMs: number | null
  message: string | null
  updatedAt: number
}

export interface ProfileDelayTaskSnapshot {
  profileId: string
  profileName: string
  taskId: string
  trigger: 'auto' | 'manual'
  status: 'idle' | 'running' | 'completed' | 'cancelled' | 'failed'
  total: number
  completed: number
  succeeded: number
  failed: number
  error: string | null
  results: Record<string, NodeDelayEntry>
}

export interface ProfileSelectionSnapshot {
  profileId: string
  mode: SelectionMode
  autoStatus: AutoSelectStatus
  targetGroup: string | null
  activeNode: string | null
  activeNodeDelayMs: number | null
  manualNode: string | null
  autoNode: string | null
  message: string | null
  lastSwitchedAt: number | null
}

export interface ProxyNode {
  name: string
  protocol: string
  delayStatus: DelayTestStatus
  delayMs: number | null
  delayMessage?: string | null
}

export interface ProxyGroup {
  name: string
  type: string
  selected: string
  nodes: ProxyNode[]
}

export interface RuleEntry {
  id: number
  ruleType: string
  payload: string
  target: string
}

export interface ActiveConnection {
  id: string
  target: string
  network: string
  chains: string[]
  proxyNode: string
  rule: string
  uploadBytes: number
  downloadBytes: number
  startedAt: number | null
}

export interface LiveConnectionsSnapshot {
  downloadTotal: number
  uploadTotal: number
  connections: ActiveConnection[]
}

export interface LogEntry {
  id: string | number
  timestamp: string
  level: LogLevel
  source: 'app' | 'core'
  message: string
}

export interface PersistedSettings {
  autostart: boolean
  minimizeToTray: boolean
  closeToTray: boolean
  autoConnectOnStart: boolean
  language: LanguagePreference
  theme: ThemePreference
  systemProxy: boolean
  tunMode: boolean
  mixedPort: number
  httpPort: number
  socksPort: number
  proxyMode: ProxyMode
  logLevel: LogLevel
  autoUpdateEnabled: boolean
  autoUpdateIntervalHours: number
  autoUpdateOnStart: boolean
}

export interface BackupImportSummary {
  profilesRestored: number
  selectionsRestored: number
  remoteFallbackToLocal: number
  settings: PersistedSettings
}

export interface AppSettings extends PersistedSettings {
  dataDir: string
  coreVersion: string
}
