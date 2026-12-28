export type ConnectionStatus =
  | 'Disconnected'
  | 'Connecting'
  | 'Connected'
  | 'Disconnecting'
  | 'Error'

export type ProxyMode = 'rule' | 'global' | 'direct'

export type ThemePreference = 'system' | 'light' | 'dark'

export type LanguagePreference = 'zh-CN' | 'en-US'

export type LogLevel = 'debug' | 'info' | 'warning' | 'error'

export type DelayTestStatus = 'untested' | 'testing' | 'ok' | 'timeout' | 'error'

export type ProfileUpdateStatus = 'idle' | 'updating' | 'success' | 'error'

export interface AppMeta {
  name: string
  version: string
  phase: string
  dataMode: 'mock' | 'live'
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

export interface TrafficSnapshot {
  upSpeed: number
  downSpeed: number
  totalUp: number
  totalDown: number
  historyDown: number[]
  historyUp: number[]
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
}

export interface ProxyNode {
  name: string
  protocol: string
  delayStatus: DelayTestStatus
  delayMs: number | null
}

export interface ProxyGroup {
  name: string
  type: 'Selector' | 'URLTest' | 'Fallback'
  selected: string
  nodes: ProxyNode[]
}

export interface RuleEntry {
  id: number
  type: string
  payload: string
  target: string
}

export interface ActiveConnection {
  id: string
  target: string
  network: 'TCP' | 'UDP'
  proxyNode: string
  rule: string
  uploadBytes: number
  downloadBytes: number
  startedAt: number
}

export interface LogEntry {
  id: string
  timestamp: string
  level: LogLevel
  source: 'app' | 'core'
  message: string
}

export interface AppSettings {
  // General
  autostart: boolean
  minimizeToTray: boolean
  closeToTray: boolean
  autoConnectOnStart: boolean
  language: LanguagePreference
  theme: ThemePreference
  // Network
  systemProxy: boolean
  tunMode: boolean
  mixedPort: number
  httpPort: number
  socksPort: number
  // Core & Advanced
  logLevel: LogLevel
  dataDir: string
  coreVersion: string
}
