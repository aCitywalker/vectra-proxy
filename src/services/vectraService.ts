import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { open as openFileDialog, save as saveFileDialog } from '@tauri-apps/plugin-dialog'
import type {
  AppErrorPayload,
  AppMeta,
  AutoUpdateStatusSnapshot,
  BackupImportSummary,
  BatchUpdateSummary,
  ConnectionStateSnapshot,
  CoreInstallInfo,
  DelayTestResult,
  LiveConnectionsSnapshot,
  LiveProxyGroupPayload,
  LogEntry,
  PersistedSettings,
  PlatformCapabilities,
  ProfileDelayTaskSnapshot,
  ProfileItem,
  ProfileNodesPreview,
  ProfileSelectionSnapshot,
  ProfileUpdateEvent,
  RestoreProxyResponse,
  RuleEntry,
  SelectionMode,
  SystemProxyStatus,
  TrafficEventPayload,
  TunEnvironmentInfo,
} from '@/types'

const FALLBACK_META: AppMeta = {
  name: 'Vectra',
  version: '0.1.0',
  phase: '正式版',
  dataMode: 'live',
  os: 'windows',
  arch: 'x86_64',
  license: 'MIT',
}

const FALLBACK_CAPABILITIES: PlatformCapabilities = {
  platform: 'windows',
  supportsSystemProxy: true,
  supportsTray: true,
  supportsAutostart: true,
  supportsTun: true,
  tunReady: true,
}

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
}

export function extractErrorMessage(err: unknown, fallback = '操作失败，请稍后重试'): string {
  if (typeof err === 'string') return err
  if (err && typeof err === 'object') {
    const payload = err as Partial<AppErrorPayload>
    if (typeof payload.message === 'string' && payload.message.trim()) {
      return payload.message
    }
    if ('message' in err && typeof (err as Error).message === 'string') {
      return (err as Error).message
    }
  }
  return fallback
}

// --- App & Platform ---

export async function fetchAppMeta(): Promise<AppMeta> {
  if (!isTauriRuntime()) return FALLBACK_META
  return invoke<AppMeta>('get_app_meta')
}

export async function fetchPlatformCapabilities(): Promise<PlatformCapabilities> {
  if (!isTauriRuntime()) return FALLBACK_CAPABILITIES
  return invoke<PlatformCapabilities>('get_platform_capabilities')
}

// --- Profiles ---

export async function apiListProfiles(): Promise<ProfileItem[]> {
  return invoke<ProfileItem[]>('list_profiles')
}

export async function apiAddRemoteProfile(name: string, url: string): Promise<ProfileItem> {
  return invoke<ProfileItem>('add_remote_profile', { name, url })
}

export async function apiImportLocalProfile(name: string, filePath: string): Promise<ProfileItem> {
  return invoke<ProfileItem>('import_local_profile', { name, filePath })
}

export async function apiEditProfile(
  id: string,
  name: string,
  newUrl?: string,
): Promise<ProfileItem> {
  return invoke<ProfileItem>('edit_profile', {
    id,
    name,
    newUrl: newUrl && newUrl.trim() ? newUrl.trim() : null,
  })
}

export async function apiUpdateProfile(id: string): Promise<ProfileItem> {
  return invoke<ProfileItem>('update_profile', { id })
}

export async function apiUpdateAllProfiles(): Promise<BatchUpdateSummary> {
  return invoke<BatchUpdateSummary>('update_all_profiles')
}

export async function apiSetActiveProfile(id: string): Promise<ProfileItem[]> {
  return invoke<ProfileItem[]>('set_active_profile', { id })
}

export async function apiDeleteProfile(id: string): Promise<ProfileItem[]> {
  return invoke<ProfileItem[]>('delete_profile', { id })
}

export async function apiGetProfileNodesPreview(id: string): Promise<ProfileNodesPreview> {
  return invoke<ProfileNodesPreview>('get_profile_nodes_preview', { id })
}

// --- Settings & Config Import/Export ---

export async function apiGetSettings(): Promise<PersistedSettings> {
  return invoke<PersistedSettings>('get_settings')
}

export async function apiUpdateSettings(settings: PersistedSettings): Promise<PersistedSettings> {
  return invoke<PersistedSettings>('update_settings', { settings })
}

export async function apiResetSettings(): Promise<PersistedSettings> {
  return invoke<PersistedSettings>('reset_settings')
}

export async function apiGetAutoUpdateStatus(): Promise<AutoUpdateStatusSnapshot> {
  return invoke<AutoUpdateStatusSnapshot>('get_auto_update_status')
}

export async function apiExportSettingsFile(destPath: string): Promise<void> {
  return invoke<void>('export_settings_file', { destPath })
}

export async function apiImportSettingsFile(srcPath: string): Promise<PersistedSettings> {
  return invoke<PersistedSettings>('import_settings_file', { srcPath })
}

export async function apiExportFullBackupFile(destPath: string): Promise<number> {
  return invoke<number>('export_full_backup_file', { destPath })
}

export async function apiImportFullBackupFile(srcPath: string): Promise<BackupImportSummary> {
  return invoke<BackupImportSummary>('import_full_backup_file', { srcPath })
}

export async function apiGetDataDir(): Promise<string> {
  return invoke<string>('get_data_dir')
}

export async function apiOpenDataDir(): Promise<void> {
  return invoke<void>('open_data_dir')
}

// --- Proxy Node Selections ---

export async function apiGetProxySelections(profileId: string): Promise<Record<string, string>> {
  return invoke<Record<string, string>>('get_proxy_selections', { profileId })
}

export async function apiSaveProxySelection(
  profileId: string,
  groupName: string,
  selectedNode: string,
): Promise<void> {
  return invoke<void>('save_proxy_selection', { profileId, groupName, selectedNode })
}

// --- Persisted Redacted Operation Logs ---

export async function apiListOperationLogs(): Promise<LogEntry[]> {
  return invoke<LogEntry[]>('list_operation_logs')
}

export async function apiClearOperationLogs(): Promise<void> {
  return invoke<void>('clear_operation_logs')
}

// --- Core Lifecycle & Live API ---

export async function apiGetCoreInstallInfo(): Promise<CoreInstallInfo> {
  return invoke<CoreInstallInfo>('get_core_install_info')
}

export async function apiInstallOfficialCore(): Promise<CoreInstallInfo> {
  return invoke<CoreInstallInfo>('install_official_core')
}

export async function apiInstallLocalCore(filePath: string): Promise<CoreInstallInfo> {
  return invoke<CoreInstallInfo>('install_local_core', { filePath })
}

export async function apiCheckActiveConfig(): Promise<string> {
  return invoke<string>('check_active_config')
}

export async function apiConnectProxy(): Promise<ConnectionStateSnapshot> {
  return invoke<ConnectionStateSnapshot>('connect_proxy')
}

export async function apiDisconnectProxy(): Promise<ConnectionStateSnapshot> {
  return invoke<ConnectionStateSnapshot>('disconnect_proxy')
}

export async function apiRestartProxy(): Promise<ConnectionStateSnapshot> {
  return invoke<ConnectionStateSnapshot>('restart_proxy')
}

export async function apiGetConnectionState(): Promise<ConnectionStateSnapshot> {
  return invoke<ConnectionStateSnapshot>('get_connection_state')
}

export async function apiGetTrafficSnapshot(): Promise<TrafficEventPayload> {
  return invoke<TrafficEventPayload>('get_traffic_snapshot')
}

export async function apiGetLiveProxyGroups(): Promise<LiveProxyGroupPayload[]> {
  return invoke<LiveProxyGroupPayload[]>('get_live_proxy_groups')
}

export async function apiSelectLiveProxy(groupName: string, nodeName: string): Promise<void> {
  return invoke<void>('select_live_proxy', { groupName, nodeName })
}

export async function apiTestLiveNodeDelay(
  nodeName: string,
  timeoutMs = 5000,
): Promise<DelayTestResult> {
  return invoke<DelayTestResult>('test_live_node_delay', { nodeName, timeoutMs })
}

export async function apiTestLiveGroupDelays(
  groupName: string,
  timeoutMs = 5000,
): Promise<DelayTestResult[]> {
  return invoke<DelayTestResult[]>('test_live_group_delays', { groupName, timeoutMs })
}

export async function apiSetLiveProxyMode(mode: string): Promise<void> {
  return invoke<void>('set_live_proxy_mode', { mode })
}

export async function apiGetLiveConnections(): Promise<LiveConnectionsSnapshot> {
  return invoke<LiveConnectionsSnapshot>('get_live_connections')
}

export async function apiCloseLiveConnection(connId: string): Promise<void> {
  return invoke<void>('close_live_connection', { connId })
}

export async function apiCloseAllLiveConnections(): Promise<void> {
  return invoke<void>('close_all_live_connections')
}

export async function apiGetLiveRules(): Promise<RuleEntry[]> {
  return invoke<RuleEntry[]>('get_live_rules')
}

export async function apiGetCoreLogs(): Promise<LogEntry[]> {
  return invoke<LogEntry[]>('get_core_logs')
}

export async function apiClearCoreLogs(): Promise<void> {
  return invoke<void>('clear_core_logs')
}

export async function apiGetDelayTestSnapshots(): Promise<ProfileDelayTaskSnapshot[]> {
  return invoke<ProfileDelayTaskSnapshot[]>('get_delay_test_snapshots')
}

export async function apiStartProfileDelayTest(
  profileId: string,
  nodeNames?: string[] | null,
  timeoutMs = 5000,
): Promise<ProfileDelayTaskSnapshot> {
  return invoke<ProfileDelayTaskSnapshot>('start_profile_delay_test', {
    profileId,
    nodeNames: nodeNames && nodeNames.length > 0 ? nodeNames : null,
    timeoutMs,
  })
}

export async function apiTestProfileNodeDelay(
  profileId: string,
  nodeName: string,
  timeoutMs = 5000,
): Promise<DelayTestResult> {
  return invoke<DelayTestResult>('test_profile_node_delay', {
    profileId,
    nodeName,
    timeoutMs,
  })
}

export async function apiCancelProfileDelayTest(profileId: string): Promise<void> {
  return invoke<void>('cancel_profile_delay_test', { profileId })
}

export async function apiGetSelectionStates(): Promise<ProfileSelectionSnapshot[]> {
  return invoke<ProfileSelectionSnapshot[]>('get_selection_states')
}

export async function apiSetSelectionMode(
  profileId: string,
  mode: SelectionMode,
): Promise<ProfileSelectionSnapshot> {
  return invoke<ProfileSelectionSnapshot>('set_selection_mode', { profileId, mode })
}

export async function apiTriggerAutoSelectNow(profileId: string): Promise<ProfileSelectionSnapshot> {
  return invoke<ProfileSelectionSnapshot>('trigger_auto_select_now', { profileId })
}

// --- Phase 4: Windows System Proxy, Autostart & TUN ---

export async function apiGetSystemProxyStatus(): Promise<SystemProxyStatus> {
  return invoke<SystemProxyStatus>('get_system_proxy_status')
}

export async function apiSetSystemProxyEnabled(enabled: boolean): Promise<SystemProxyStatus> {
  return invoke<SystemProxyStatus>('set_system_proxy_enabled', { enabled })
}

export async function apiRestoreSystemProxyManual(): Promise<RestoreProxyResponse> {
  return invoke<RestoreProxyResponse>('restore_system_proxy_manual')
}

export async function apiGetAutostartEnabled(): Promise<boolean> {
  return invoke<boolean>('get_autostart_enabled')
}

export async function apiSetAutostartEnabled(enabled: boolean): Promise<boolean> {
  return invoke<boolean>('set_autostart_enabled', { enabled })
}

export async function apiGetTunEnvironment(): Promise<TunEnvironmentInfo> {
  return invoke<TunEnvironmentInfo>('get_tun_environment')
}

export async function apiInstallWintunDriver(): Promise<TunEnvironmentInfo> {
  return invoke<TunEnvironmentInfo>('install_wintun_driver')
}

export async function apiSetTunModeEnabled(enabled: boolean): Promise<ConnectionStateSnapshot> {
  return invoke<ConnectionStateSnapshot>('set_tun_mode_enabled', { enabled })
}

export async function apiRelaunchAsAdmin(): Promise<void> {
  return invoke<void>('relaunch_as_admin')
}

// --- Tauri Realtime Event Subscriptions ---

export async function onStateChanged(
  handler: (payload: ConnectionStateSnapshot) => void,
): Promise<UnlistenFn> {
  return listen<ConnectionStateSnapshot>('vectra://state-changed', (e) => handler(e.payload))
}

export async function onTrafficTick(
  handler: (payload: TrafficEventPayload) => void,
): Promise<UnlistenFn> {
  return listen<TrafficEventPayload>('vectra://traffic', (e) => handler(e.payload))
}

export async function onCoreLog(handler: (payload: LogEntry) => void): Promise<UnlistenFn> {
  return listen<LogEntry>('vectra://log', (e) => handler(e.payload))
}

export async function onDelayUpdate(
  handler: (payload: ProfileDelayTaskSnapshot) => void,
): Promise<UnlistenFn> {
  return listen<ProfileDelayTaskSnapshot>('vectra://delay-update', (e) => handler(e.payload))
}

export async function onSelectionChanged(
  handler: (payload: ProfileSelectionSnapshot) => void,
): Promise<UnlistenFn> {
  return listen<ProfileSelectionSnapshot>('vectra://selection-changed', (e) => handler(e.payload))
}

export async function onProfileUpdate(
  handler: (payload: ProfileUpdateEvent) => void,
): Promise<UnlistenFn> {
  return listen<ProfileUpdateEvent>('vectra://profile-update', (e) => handler(e.payload))
}

export async function onAutoUpdateStatus(
  handler: (payload: AutoUpdateStatusSnapshot) => void,
): Promise<UnlistenFn> {
  return listen<AutoUpdateStatusSnapshot>('vectra://auto-update-status', (e) => handler(e.payload))
}

// --- Native File Dialogs ---

export async function pickLocalYamlFile(): Promise<string | null> {
  const selected = await openFileDialog({
    title: '选择本地 Clash YAML 配置文件',
    multiple: false,
    filters: [{ name: 'Clash YAML 配置', extensions: ['yaml', 'yml'] }],
  })
  return typeof selected === 'string' ? selected : null
}

export async function pickLocalCoreFile(): Promise<string | null> {
  const selected = await openFileDialog({
    title: '选择官方 Mihomo 内核压缩包 (.zip) 或可执行文件 (.exe)',
    multiple: false,
    filters: [{ name: '代理内核文件', extensions: ['zip', 'exe'] }],
  })
  return typeof selected === 'string' ? selected : null
}

export async function pickExportSettingsPath(): Promise<string | null> {
  const path = await saveFileDialog({
    title: '导出 Vectra 用户设置备份',
    defaultPath: 'vectra-settings-backup.json',
    filters: [{ name: 'Vectra 设置备份 (JSON)', extensions: ['json'] }],
  })
  return path ?? null
}

export async function pickImportSettingsFile(): Promise<string | null> {
  const selected = await openFileDialog({
    title: '导入 Vectra 用户设置备份',
    multiple: false,
    filters: [{ name: 'Vectra 设置备份 (JSON)', extensions: ['json'] }],
  })
  return typeof selected === 'string' ? selected : null
}

export async function pickExportFullBackupPath(): Promise<string | null> {
  const path = await saveFileDialog({
    title: '导出 Vectra 完整配置备份（订阅 + 节点选择 + 设置）',
    defaultPath: 'vectra-full-backup-v1.json',
    filters: [{ name: 'Vectra 完整备份 (JSON)', extensions: ['json'] }],
  })
  return path ?? null
}

export async function pickImportFullBackupFile(): Promise<string | null> {
  const selected = await openFileDialog({
    title: '选择 Vectra 完整配置备份文件',
    multiple: false,
    filters: [{ name: 'Vectra 完整备份 (JSON)', extensions: ['json'] }],
  })
  return typeof selected === 'string' ? selected : null
}
