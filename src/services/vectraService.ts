import { invoke } from '@tauri-apps/api/core'
import type { AppMeta, PlatformCapabilities } from '@/types'

const FALLBACK_META: AppMeta = {
  name: 'Vectra',
  version: '0.1.0',
  phase: 'Phase 1 · UI 原型',
  dataMode: 'mock',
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

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
}

export async function fetchAppMeta(): Promise<AppMeta> {
  if (!isTauriRuntime()) return FALLBACK_META
  try {
    return await invoke<AppMeta>('get_app_meta')
  } catch {
    return FALLBACK_META
  }
}

export async function fetchPlatformCapabilities(): Promise<PlatformCapabilities> {
  if (!isTauriRuntime()) return FALLBACK_CAPABILITIES
  try {
    return await invoke<PlatformCapabilities>('get_platform_capabilities')
  } catch {
    return FALLBACK_CAPABILITIES
  }
}
