import { invoke } from '@tauri-apps/api/core'
import { open as openFileDialog, save as saveFileDialog } from '@tauri-apps/plugin-dialog'
import type {
  AppErrorPayload,
  AppMeta,
  BatchUpdateSummary,
  LogEntry,
  PersistedSettings,
  PlatformCapabilities,
  ProfileItem,
  ProfileNodesPreview,
} from '@/types'

const FALLBACK_META: AppMeta = {
  name: 'Vectra',
  version: '0.1.0',
  phase: 'Phase 2 · 订阅与配置持久化',
  dataMode: 'phase2',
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
  tunReady: false,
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

// --- Profiles (Real SQLite + DPAPI + HTTPS Downloader) ---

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

export async function apiExportSettingsFile(destPath: string): Promise<void> {
  return invoke<void>('export_settings_file', { destPath })
}

export async function apiImportSettingsFile(srcPath: string): Promise<PersistedSettings> {
  return invoke<PersistedSettings>('import_settings_file', { srcPath })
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

// --- Native File Dialogs ---

export async function pickLocalYamlFile(): Promise<string | null> {
  const selected = await openFileDialog({
    title: '选择本地 Clash YAML 配置文件',
    multiple: false,
    filters: [{ name: 'Clash YAML 配置', extensions: ['yaml', 'yml'] }],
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
