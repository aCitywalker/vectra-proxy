<script setup lang="ts">
import {
  CheckCircle2,
  FolderOpen,
  RotateCcw,
  Terminal,
  Upload,
  Download,
  RefreshCw,
  Loader2,
} from 'lucide-vue-next'
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import { useVectraStore } from '@/stores/useVectraStore'
import { formatLocalDateTime } from '@/utils/format'
import type { LogLevel, ThemePreference } from '@/types'

const store = useVectraStore()

const AUTO_UPDATE_INTERVAL_OPTIONS = [
  { value: 1, label: '每 1 小时' },
  { value: 3, label: '每 3 小时' },
  { value: 6, label: '每 6 小时（默认）' },
  { value: 12, label: '每 12 小时' },
  { value: 24, label: '每 24 小时' },
]

async function onToggleAutoUpdate(value: boolean) {
  store.settings.autoUpdateEnabled = value
  const ok = await store.persistSettings(true)
  if (ok) {
    store.pushToast(value ? '已开启订阅自动更新' : '已关闭订阅自动更新（仍可手动更新）', 'info')
  }
}

async function onAutoUpdateIntervalChange(event: Event) {
  store.settings.autoUpdateIntervalHours = Number((event.target as HTMLSelectElement).value)
  const ok = await store.persistSettings(true)
  if (ok) {
    store.pushToast(`自动更新间隔已调整为每 ${store.settings.autoUpdateIntervalHours} 小时`, 'success')
  }
}

async function onToggleAutoUpdateOnStart(value: boolean) {
  store.settings.autoUpdateOnStart = value
  const ok = await store.persistSettings(true)
  if (ok) {
    store.pushToast(
      value ? '已开启启动应用时自动检查订阅' : '已关闭启动应用时自动检查订阅',
      'info',
    )
  }
}

async function onThemeChange(theme: ThemePreference) {
  await store.applyTheme(theme)
  store.pushToast('主题外观已保存', 'success')
}

async function onLogLevelChange(event: Event) {
  store.settings.logLevel = (event.target as HTMLSelectElement).value as LogLevel
  await store.persistSettings(true)
  store.pushToast(`日志等级已保存为 ${store.settings.logLevel}`, 'info')
}

async function onToggleGeneralSetting(
  key: 'autostart' | 'autoConnectOnStart' | 'minimizeToTray' | 'closeToTray',
  value: boolean,
) {
  store.settings[key] = value
  await store.persistSettings(true)
}

async function onPortBlur() {
  await store.persistSettings(false)
}

function handleCoreRestart() {
  void store.restartCore()
}

function handleConfigCheck() {
  void store.checkActiveConfig()
}
</script>

<template>
  <div class="space-y-6 pb-4">
    <div class="flex items-end justify-between">
      <div>
        <h1 class="text-[20px] font-semibold tracking-tight text-[var(--text-primary)]">设置</h1>
        <p class="mt-0.5 text-xs text-[var(--text-muted)]">
          管理外观、Windows 系统代理、TUN 虚拟网卡、内核维护与配置备份
        </p>
      </div>
      <div
        v-if="store.savingSettings || store.settingsBusy"
        class="inline-flex items-center gap-1.5 text-xs text-[var(--text-muted)]"
      >
        <Loader2 class="h-3.5 w-3.5 animate-spin" />
        <span>正在保存…</span>
      </div>
    </div>

    <!-- 1. General Settings -->
    <section class="overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]">
      <div class="border-b border-[var(--border-subtle)] px-5 py-3 text-xs font-semibold text-[var(--text-secondary)]">
        常规设置
      </div>

      <div class="divide-y divide-[var(--border-subtle)]">
        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">主题外观</div>
            <div class="text-xs text-[var(--text-muted)]">支持浅色、深色或跟随 Windows 系统自动切换</div>
          </div>
          <div class="inline-flex rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-subtle)] p-0.5">
            <button
              v-for="opt in [
                { id: 'light', label: '浅色' },
                { id: 'dark', label: '深色' },
                { id: 'system', label: '跟随系统' },
              ] as Array<{ id: ThemePreference; label: string }>"
              :key="opt.id"
              type="button"
              class="cursor-pointer rounded-md px-2.5 py-1 text-xs font-medium transition-colors"
              :class="
                store.settings.theme === opt.id
                  ? 'bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-2xs'
                  : 'text-[var(--text-muted)] hover:text-[var(--text-primary)]'
              "
              @click="onThemeChange(opt.id)"
            >
              {{ opt.label }}
            </button>
          </div>
        </div>

        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">界面语言</div>
            <div class="text-xs text-[var(--text-muted)]">当前正式版默认使用统一简体中文界面</div>
          </div>
          <span class="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-secondary)]">
            简体中文
          </span>
        </div>

        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">开机自动启动</div>
            <div class="text-xs text-[var(--text-muted)]">登录 Windows 时静默启动至系统托盘（已接入系统注册表）</div>
          </div>
          <ToggleSwitch
            :model-value="store.settings.autostart"
            @update:model-value="store.setAutostart"
          />
        </div>

        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">启动时自动连接</div>
            <div class="text-xs text-[var(--text-muted)]">打开软件后自动连接上次选中的节点</div>
          </div>
          <ToggleSwitch
            :model-value="store.settings.autoConnectOnStart"
            @update:model-value="(v) => onToggleGeneralSetting('autoConnectOnStart', v)"
          />
        </div>

        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">最小化到系统托盘</div>
            <div class="text-xs text-[var(--text-muted)]">最小化窗口时隐藏任务栏图标，降低前台资源占用</div>
          </div>
          <ToggleSwitch
            :model-value="store.settings.minimizeToTray"
            @update:model-value="(v) => onToggleGeneralSetting('minimizeToTray', v)"
          />
        </div>

        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">关闭窗口时最小化到托盘</div>
            <div class="text-xs text-[var(--text-muted)]">点击右上角关闭按钮时不中断代理连接</div>
          </div>
          <ToggleSwitch
            :model-value="store.settings.closeToTray"
            @update:model-value="(v) => onToggleGeneralSetting('closeToTray', v)"
          />
        </div>
      </div>
    </section>

    <!-- 1.5 Subscription Auto-Update Settings -->
    <section class="overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]">
      <div class="flex items-center justify-between border-b border-[var(--border-subtle)] px-5 py-3">
        <span class="text-xs font-semibold text-[var(--text-secondary)]">订阅更新</span>
        <span
          class="rounded px-1.5 py-0.5 text-[11px]"
          :class="
            store.autoUpdateStatus.isRunning
              ? 'bg-[var(--accent-soft)] text-[var(--accent-text)]'
              : store.settings.autoUpdateEnabled
                ? 'bg-[var(--status-connected-bg)] text-[var(--status-connected)]'
                : 'bg-[var(--bg-subtle)] text-[var(--text-muted)]'
          "
        >
          {{
            store.autoUpdateStatus.isRunning
              ? '正在后台更新…'
              : store.settings.autoUpdateEnabled
                ? '自动更新已开启'
                : '自动更新已关闭'
          }}
        </span>
      </div>

      <div class="divide-y divide-[var(--border-subtle)]">
        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">自动更新订阅</div>
            <div class="text-xs text-[var(--text-muted)]">
              关闭后将停止定时与启动时自动检查，但仍可随时手动更新订阅；更新失败时自动保留旧配置且不中断当前代理
            </div>
          </div>
          <ToggleSwitch
            :model-value="store.settings.autoUpdateEnabled"
            @update:model-value="onToggleAutoUpdate"
          />
        </div>

        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">自动更新间隔</div>
            <div class="text-xs text-[var(--text-muted)]">
              修改后立即重新计算下次计划更新时间，不会创建重复后台任务
            </div>
          </div>
          <select
            :value="store.settings.autoUpdateIntervalHours"
            :disabled="!store.settings.autoUpdateEnabled"
            class="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2.5 py-1.5 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)] disabled:cursor-not-allowed disabled:opacity-50"
            @change="onAutoUpdateIntervalChange"
          >
            <option
              v-for="opt in AUTO_UPDATE_INTERVAL_OPTIONS"
              :key="opt.value"
              :value="opt.value"
            >
              {{ opt.label }}
            </option>
          </select>
        </div>

        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">启动应用时自动检查订阅</div>
            <div class="text-xs text-[var(--text-muted)]">
              独立于定时间隔，仅检查远程订阅（不请求本地 YAML），在后台异步执行不阻塞主窗口启动
            </div>
          </div>
          <ToggleSwitch
            :model-value="store.settings.autoUpdateOnStart"
            :disabled="!store.settings.autoUpdateEnabled"
            @update:model-value="onToggleAutoUpdateOnStart"
          />
        </div>

        <div class="grid grid-cols-1 gap-3 bg-[var(--bg-canvas)]/60 px-5 py-3.5 text-xs sm:grid-cols-2">
          <div class="flex flex-col gap-0.5">
            <span class="text-[var(--text-muted)]">上一次自动更新时间（本地时区）</span>
            <span class="tabular-nums font-medium text-[var(--text-primary)]">
              {{ formatLocalDateTime(store.autoUpdateStatus.lastAutoUpdateAt, '尚未更新') }}
            </span>
          </div>
          <div class="flex flex-col gap-0.5">
            <span class="text-[var(--text-muted)]">下一次计划更新时间（本地时区）</span>
            <span class="tabular-nums font-medium text-[var(--text-primary)]">
              {{
                store.settings.autoUpdateEnabled
                  ? formatLocalDateTime(store.autoUpdateStatus.nextScheduledAt, '计算中…')
                  : '未计划'
              }}
            </span>
          </div>
        </div>
      </div>
    </section>

    <!-- 2. Network Settings -->
    <section class="overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]">
      <div class="border-b border-[var(--border-subtle)] px-5 py-3 text-xs font-semibold text-[var(--text-secondary)]">
        网络设置
      </div>

      <div class="divide-y divide-[var(--border-subtle)]">
        <div class="flex flex-wrap items-center justify-between gap-3 px-5 py-3.5">
          <div class="min-w-0 flex-1">
            <div class="flex items-center gap-2 text-sm text-[var(--text-primary)]">
              <span>Windows 系统代理</span>
              <span
                class="rounded px-1.5 py-0.5 text-[11px]"
                :class="
                  store.systemProxyActive
                    ? 'bg-[var(--status-connected-bg)] text-[var(--status-connected)]'
                    : store.systemProxyExternal
                      ? 'bg-[var(--status-connecting-bg)] text-[var(--status-connecting)]'
                      : 'bg-[var(--bg-subtle)] text-[var(--text-muted)]'
                "
              >
                {{
                  store.systemProxyActive
                    ? 'Vectra 已接管'
                    : store.systemProxyExternal
                      ? '外部程序已改写'
                      : '未由 Vectra 接管'
                }}
              </span>
            </div>
            <div class="mt-0.5 text-xs text-[var(--text-muted)]">
              当前系统状态：{{
                store.systemProxyStatus?.osProxyEnabled
                  ? `已开启 (${store.systemProxyStatus.osProxyServer ?? '自定义'})`
                  : '未开启'
              }}
              <span v-if="store.systemProxyStatus?.backupSummary">
                · 备份：{{ store.systemProxyStatus.backupSummary }}
              </span>
            </div>
          </div>
          <div class="flex items-center gap-2.5">
            <button
              type="button"
              class="cursor-pointer rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2.5 py-1 text-xs text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
              @click="store.restoreSystemProxyManual"
            >
              手动恢复原代理
            </button>
            <ToggleSwitch
              :model-value="store.systemProxyActive"
              :disabled="store.togglingSysProxy"
              @update:model-value="store.toggleSystemProxy"
            />
          </div>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-3 px-5 py-3.5">
          <div class="min-w-0 flex-1">
            <div class="flex flex-wrap items-center gap-2 text-sm text-[var(--text-primary)]">
              <span>TUN 虚拟网卡模式（独立于系统代理）</span>
              <span
                class="rounded px-1.5 py-0.5 text-[11px]"
                :class="
                  store.tunActive
                    ? 'bg-[var(--status-connected-bg)] text-[var(--status-connected)]'
                    : 'bg-[var(--bg-subtle)] text-[var(--text-muted)]'
                "
              >
                {{ store.tunActive ? '网卡 Vectra 已启用' : '未启用' }}
              </span>
              <span
                v-if="store.tunEnv"
                class="rounded px-1.5 py-0.5 text-[11px]"
                :class="
                  store.tunEnv.isAdmin
                    ? 'bg-[var(--status-connected-bg)] text-[var(--status-connected)]'
                    : 'bg-[var(--status-connecting-bg)] text-[var(--status-connecting)]'
                "
              >
                {{ store.tunEnv.isAdmin ? '管理员权限已就绪' : '需要管理员权限' }}
              </span>
            </div>
            <div class="mt-0.5 text-xs text-[var(--text-muted)]">
              Wintun {{ store.tunEnv?.wintunVersion ?? '0.14.1' }}：{{
                store.tunEnv?.wintunInstalled ? '已安装校验通过' : '未安装'
              }}
              <span
                v-if="store.tunEnv && store.tunEnv.conflictingAdapters.length > 0"
                class="text-[var(--status-error)]"
              >
                · 检测到潜在冲突网卡：{{ store.tunEnv.conflictingAdapters.join(', ') }}
              </span>
            </div>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <button
              v-if="store.tunEnv && !store.tunEnv.wintunInstalled"
              type="button"
              :disabled="store.installingWintun"
              class="inline-flex cursor-pointer items-center gap-1 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2.5 py-1 text-xs text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] disabled:opacity-50"
              @click="store.installWintunDriver"
            >
              <Loader2 v-if="store.installingWintun" class="h-3 w-3 animate-spin" />
              {{ store.installingWintun ? '安装中…' : '安装 Wintun' }}
            </button>
            <button
              v-if="store.tunEnv && !store.tunEnv.isAdmin"
              type="button"
              class="cursor-pointer rounded-lg border border-[var(--status-connecting)]/50 bg-[var(--status-connecting-bg)] px-2.5 py-1 text-xs font-medium text-[var(--status-connecting)]"
              @click="store.relaunchAsAdmin"
            >
              以管理员重启
            </button>
            <ToggleSwitch
              :model-value="store.tunActive || store.settings.tunMode"
              :disabled="store.togglingTun"
              @update:model-value="store.toggleTunMode"
            />
          </div>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-3 px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">本地代理混合端口（HTTP + SOCKS5）</div>
            <div class="text-xs text-[var(--text-muted)]">
              仅监听 127.0.0.1 本机回环地址，HTTP 与 SOCKS5 共用同一端口以减少端口冲突（1024–65535）
            </div>
          </div>
          <input
            v-model.number="store.settings.mixedPort"
            type="number"
            min="1024"
            max="65535"
            class="tabular-nums w-28 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
            @blur="onPortBlur"
          />
        </div>
      </div>
    </section>

    <!-- 3. Core Settings -->
    <section class="overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]">
      <div class="border-b border-[var(--border-subtle)] px-5 py-3 text-xs font-semibold text-[var(--text-secondary)]">
        内核设置
      </div>

      <div class="divide-y divide-[var(--border-subtle)]">
        <div class="flex flex-wrap items-center justify-between gap-3 px-5 py-3.5">
          <div class="min-w-0 flex-1">
            <div class="flex flex-wrap items-center gap-2 text-sm text-[var(--text-primary)]">
              <span>代理内核版本（Mihomo 独立进程）</span>
              <span
                v-if="store.coreInstallInfo"
                class="rounded px-1.5 py-0.5 text-[11px]"
                :class="
                  store.coreInstallInfo.integrityVerified
                    ? 'bg-[var(--status-connected-bg)] text-[var(--status-connected)]'
                    : 'bg-[var(--status-error-bg)] text-[var(--status-error)]'
                "
              >
                {{
                  store.coreInstallInfo.integrityError
                    ? '校验异常'
                    : store.coreInstallInfo.source === 'bundled'
                      ? '内置官方内核 · 校验通过'
                      : store.coreInstallInfo.source === 'user'
                        ? '用户自定义内核'
                        : '内核文件缺失'
                }}
              </span>
            </div>
            <div class="mt-0.5 text-xs text-[var(--text-muted)]">{{ store.settings.coreVersion }}</div>
            <div
              v-if="store.coreInstallInfo?.exePath"
              class="mt-0.5 truncate font-mono text-[11px] text-[var(--text-muted)]"
            >
              路径：{{ store.coreInstallInfo.exePath }}
            </div>
            <div
              v-if="store.coreInstallInfo?.integrityError"
              class="mt-1 text-[11px] text-[var(--status-error)]"
            >
              {{ store.coreInstallInfo.integrityError }}
            </div>
          </div>
          <span
            class="rounded-full px-2.5 py-1 text-xs"
            :class="
              store.coreRunning
                ? 'bg-[var(--status-connected-bg)] text-[var(--status-connected)]'
                : 'bg-[var(--bg-subtle)] text-[var(--text-secondary)]'
            "
          >
            {{ store.coreRunning ? `运行中 (PID ${store.corePid})` : '未启动' }}
          </span>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-2 px-5 py-3.5">
          <div class="text-xs text-[var(--text-muted)]">内核完整性校验与维护（安装即内置，无需手动下载）</div>
          <div class="flex flex-wrap items-center gap-2">
            <button
              type="button"
              :disabled="store.installingCore"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] disabled:cursor-not-allowed disabled:opacity-50"
              @click="store.refreshCoreInstallInfo"
            >
              <CheckCircle2 class="h-3.5 w-3.5" />
              重新校验完整性
            </button>
            <button
              type="button"
              :disabled="store.installingCore || store.coreRunning"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] disabled:cursor-not-allowed disabled:opacity-50"
              @click="store.installLocalCoreWithDialog"
            >
              <Upload class="h-3.5 w-3.5" />
              手动导入替换内核
            </button>
            <button
              type="button"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
              @click="store.logDrawerOpen = true"
            >
              <Terminal class="h-3.5 w-3.5" />
              查看日志
            </button>
            <button
              type="button"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
              @click="handleConfigCheck"
            >
              <CheckCircle2 class="h-3.5 w-3.5" />
              检查配置 (-t)
            </button>
            <button
              type="button"
              :disabled="!store.coreRunning"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] disabled:cursor-not-allowed disabled:opacity-45"
              @click="handleCoreRestart"
            >
              <RefreshCw class="h-3.5 w-3.5" />
              重启内核
            </button>
          </div>
        </div>
      </div>
    </section>

    <!-- 4. Advanced & About -->
    <section class="overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]">
      <div class="border-b border-[var(--border-subtle)] px-5 py-3 text-xs font-semibold text-[var(--text-secondary)]">
        高级设置与关于
      </div>

      <div class="divide-y divide-[var(--border-subtle)]">
        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">日志等级</div>
            <div class="text-xs text-[var(--text-muted)]">所有日志均自动脱敏，不记录密码与订阅 Token</div>
          </div>
          <select
            :value="store.settings.logLevel"
            class="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2.5 py-1.5 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
            @change="onLogLevelChange"
          >
            <option value="debug">Debug</option>
            <option value="info">Info（推荐）</option>
            <option value="warning">Warning</option>
            <option value="error">Error</option>
          </select>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-2 px-5 py-3.5">
          <div class="min-w-0 flex-1">
            <div class="text-sm text-[var(--text-primary)]">完整配置备份与恢复</div>
            <div class="mt-0.5 text-xs text-[var(--text-muted)]">
              统一备份与恢复订阅列表、节点选择记录与用户设置；远程订阅地址仅保存 DPAPI 密文，绝不明文导出
            </div>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <button
              type="button"
              :disabled="store.settingsBusy"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--accent)] px-3 py-1.5 text-xs font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-50"
              @click="store.exportFullBackup"
            >
              <Download class="h-3.5 w-3.5" />
              导出完整备份
            </button>
            <button
              type="button"
              :disabled="store.settingsBusy"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] disabled:opacity-50"
              @click="store.importFullBackup"
            >
              <Upload class="h-3.5 w-3.5" />
              导入完整备份
            </button>
          </div>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-2 px-5 py-3.5">
          <div class="min-w-0 flex-1">
            <div class="text-sm text-[var(--text-primary)]">数据目录与设置维护</div>
            <div class="truncate font-mono text-xs text-[var(--text-muted)]">
              {{ store.settings.dataDir }}
            </div>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <button
              type="button"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
              @click="store.openDataDirectory"
            >
              <FolderOpen class="h-3.5 w-3.5" />
              打开目录
            </button>
            <button
              type="button"
              :disabled="store.settingsBusy"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] disabled:opacity-50"
              @click="store.importSettingsBackup"
            >
              <Upload class="h-3.5 w-3.5" />
              仅导入设置
            </button>
            <button
              type="button"
              :disabled="store.settingsBusy"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] disabled:opacity-50"
              @click="store.exportSettingsBackup"
            >
              <Download class="h-3.5 w-3.5" />
              仅导出设置
            </button>
            <button
              type="button"
              :disabled="store.settingsBusy"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--status-error)] hover:border-[var(--status-error)] disabled:opacity-50"
              @click="store.resetSettings"
            >
              <RotateCcw class="h-3.5 w-3.5" />
              恢复默认
            </button>
          </div>
        </div>

        <div class="px-5 py-3.5 text-xs leading-relaxed text-[var(--text-muted)]">
          <div class="font-medium text-[var(--text-secondary)]">
            Vectra v{{ store.appMeta.version }} · {{ store.appMeta.license }} License
          </div>
          <p class="mt-1">
            Vectra 自有源码遵循 MIT 协议开源；独立外部代理内核（Mihomo）保持 GPL-3.0 许可证，以独立进程方式通过本地 API 通信，详见项目 THIRD_PARTY_NOTICES.md。
          </p>
        </div>
      </div>
    </section>
  </div>
</template>
