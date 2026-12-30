<script setup lang="ts">
import { computed } from 'vue'
import { useRouter } from 'vue-router'
import {
  ArrowDown,
  ArrowUp,
  Globe,
  Power,
  RefreshCw,
  Terminal,
  Loader2,
  AlertTriangle,
  X,
} from 'lucide-vue-next'
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import { useVectraStore } from '@/stores/useVectraStore'
import { formatBytes, formatDuration, formatSpeed } from '@/utils/format'
import type { ProxyMode } from '@/types'

const router = useRouter()
const store = useVectraStore()

const statusDisplay = computed(() => {
  switch (store.status) {
    case 'Connected':
      return {
        label: '内核运行中',
        en: 'Connected',
        color: 'var(--status-connected)',
        bg: 'var(--status-connected-bg)',
        btnLabel: '断开连接',
      }
    case 'Starting':
      return {
        label: '正在启动内核…',
        en: 'Starting',
        color: 'var(--status-connecting)',
        bg: 'var(--status-connecting-bg)',
        btnLabel: '启动中…',
      }
    case 'Stopping':
      return {
        label: '正在停止内核…',
        en: 'Stopping',
        color: 'var(--status-connecting)',
        bg: 'var(--status-connecting-bg)',
        btnLabel: '断开中…',
      }
    case 'Error':
      return {
        label: '连接异常',
        en: 'Error',
        color: 'var(--status-error)',
        bg: 'var(--status-error-bg)',
        btnLabel: '重新连接',
      }
    default:
      return {
        label: '未连接',
        en: 'Disconnected',
        color: 'var(--status-idle)',
        bg: 'var(--status-idle-bg)',
        btnLabel: '连接代理',
      }
  }
})

const modeLabels: Record<ProxyMode, string> = {
  rule: '规则模式',
  global: '全局模式',
  direct: '直连模式',
}

const isBusy = computed(() => store.status === 'Starting' || store.status === 'Stopping')

const coreProblem = computed(() => {
  const info = store.coreInstallInfo
  if (!info) return null
  if (!info.installed) {
    return {
      title: '内置代理内核文件缺失',
      detail: info.integrityError ?? '未找到内置的 Mihomo 代理内核文件，请重新安装 Vectra 或在设置页手动导入内核。',
    }
  }
  if (info.integrityError) {
    return {
      title: '代理内核完整性校验异常',
      detail: info.integrityError,
    }
  }
  return null
})

const sysProxyLabel = computed(() => {
  if (store.systemProxyActive) return '已启用'
  if (store.systemProxyExternal) return '外部代理接管'
  return '尚未启用'
})

const sparklinePath = computed(() => {
  const pts = store.traffic.historyDownCurve
  const max = Math.max(...pts, 1)
  const w = 220
  const h = 42
  return pts
    .map((v, i) => {
      const x = (i / Math.max(pts.length - 1, 1)) * w
      const y = h - (v / max) * (h - 6) - 3
      return `${i === 0 ? 'M' : 'L'}${x.toFixed(1)},${y.toFixed(1)}`
    })
    .join(' ')
})

async function handleQuickUpdateSub() {
  if (store.activeProfile?.sourceType === 'remote') {
    await store.updateProfile(store.activeProfile.id)
  } else {
    await store.updateAllProfiles()
  }
}
</script>

<template>
  <div class="space-y-5">
    <!-- Page Header -->
    <div class="flex flex-wrap items-end justify-between gap-2">
      <div>
        <h1 class="text-[20px] font-semibold tracking-tight text-[var(--text-primary)]">首页</h1>
        <p class="mt-0.5 text-xs text-[var(--text-muted)]">
          一键启停代理内核，清晰掌握内核、本地端口、Windows 系统代理与 TUN 接管状态
        </p>
      </div>
      <div class="flex items-center gap-2.5 text-xs text-[var(--text-secondary)]">
        <span>Windows 系统代理</span>
        <ToggleSwitch
          :model-value="store.systemProxyActive"
          :disabled="!store.coreRunning || store.togglingSysProxy"
          @update:model-value="store.toggleSystemProxy"
        />
      </div>
    </div>

    <!-- Startup Proxy Auto-Recovery Notice -->
    <section
      v-if="store.recoveryNotice"
      class="flex items-center justify-between gap-3 rounded-xl border border-[var(--accent)]/35 bg-[var(--accent-soft)] px-4 py-2.5 text-xs text-[var(--accent-text)]"
    >
      <span>{{ store.recoveryNotice }}</span>
      <button
        type="button"
        class="cursor-pointer rounded p-0.5 hover:bg-black/10"
        @click="store.recoveryNotice = null"
      >
        <X class="h-3.5 w-3.5" />
      </button>
    </section>

    <!-- Core Missing / Corrupted Warning (Bundled core is ready by default; only shown if damaged/missing) -->
    <section
      v-if="coreProblem"
      class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-[var(--status-error)]/40 bg-[var(--status-error-bg)] px-5 py-3.5"
    >
      <div class="flex items-start gap-2.5 text-xs">
        <AlertTriangle class="mt-0.5 h-4 w-4 shrink-0 text-[var(--status-error)]" />
        <div>
          <div class="font-medium text-[var(--text-primary)]">{{ coreProblem.title }}</div>
          <p class="mt-0.5 text-[var(--text-secondary)]">
            {{ coreProblem.detail }}
          </p>
        </div>
      </div>
      <div class="flex items-center gap-2">
        <button
          type="button"
          class="cursor-pointer rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3 py-1.5 text-xs font-medium text-[var(--text-primary)] hover:border-[var(--border-strong)]"
          @click="router.push('/settings')"
        >
          前往内核设置修复
        </button>
      </div>
    </section>

    <!-- Hero Connection Control Panel -->
    <section
      class="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] p-6 transition-colors"
    >
      <div class="flex flex-col gap-5 sm:flex-row sm:items-center sm:justify-between">
        <div class="space-y-3">
          <div class="flex items-center gap-2.5">
            <span
              class="inline-flex items-center gap-1.5 rounded-full px-2.5 py-1 text-xs font-medium"
              :style="{ color: statusDisplay.color, backgroundColor: statusDisplay.bg }"
            >
              <span
                class="h-1.5 w-1.5 rounded-full"
                :style="{ backgroundColor: statusDisplay.color }"
              />
              {{ statusDisplay.label }}
            </span>
            <span class="text-xs text-[var(--text-muted)]">{{ statusDisplay.en }}</span>
            <span
              v-if="store.corePid"
              class="tabular-nums rounded bg-[var(--bg-subtle)] px-1.5 py-0.5 font-mono text-[11px] text-[var(--text-muted)]"
            >
              PID {{ store.corePid }}
            </span>
          </div>

          <div class="grid grid-cols-2 gap-x-6 gap-y-2 pt-1 sm:grid-cols-4">
            <div>
              <div class="text-[11px] text-[var(--text-muted)]">选择模式</div>
              <div class="mt-0.5 flex items-center gap-1.5 text-sm font-medium text-[var(--text-primary)]">
                <span>{{ store.currentSelectionMode === 'auto' ? '自动选择' : '手动选择' }}</span>
              </div>
            </div>
            <div>
              <div class="text-[11px] text-[var(--text-muted)]">当前节点</div>
              <div class="mt-0.5 flex items-center gap-1.5">
                <span class="truncate text-sm font-medium text-[var(--text-primary)]">
                  {{ store.activeNodeName }}
                </span>
                <span
                  v-if="store.activeNodeDelayMs != null"
                  class="tabular-nums shrink-0 rounded bg-[var(--bg-subtle)] px-1.5 py-0.5 text-[11px] font-medium"
                  :class="
                    store.activeNodeDelayMs <= 100
                      ? 'text-[var(--status-connected)]'
                      : store.activeNodeDelayMs <= 200
                        ? 'text-[var(--status-connecting)]'
                        : 'text-[var(--status-error)]'
                  "
                >
                  {{ store.activeNodeDelayMs }} ms
                </span>
              </div>
            </div>
            <div>
              <div class="text-[11px] text-[var(--text-muted)]">代理模式</div>
              <div class="mt-0.5 text-sm font-medium text-[var(--text-primary)]">
                {{ modeLabels[store.proxyMode] }}
              </div>
            </div>
            <div>
              <div class="text-[11px] text-[var(--text-muted)]">连接时长</div>
              <div class="tabular-nums mt-0.5 text-sm font-medium text-[var(--text-primary)]">
                {{ store.status === 'Connected' ? formatDuration(store.durationSeconds) : '00:00:00' }}
              </div>
            </div>
          </div>

          <p v-if="store.lastError" class="text-xs text-[var(--status-error)]">
            {{ store.lastError }}
          </p>
        </div>

        <!-- Primary Connect Action -->
        <div class="shrink-0">
          <button
            type="button"
            :disabled="isBusy"
            class="inline-flex min-w-[136px] cursor-pointer items-center justify-center gap-2 rounded-lg px-5 py-2.5 text-sm font-medium transition-all duration-150 disabled:cursor-wait disabled:opacity-70"
            :class="
              store.status === 'Connected'
                ? 'border border-[var(--border-strong)] bg-[var(--bg-subtle)] text-[var(--text-primary)] hover:bg-[var(--bg-surface-hover)]'
                : 'bg-[var(--accent)] text-white hover:bg-[var(--accent-hover)]'
            "
            @click="store.toggleConnection"
          >
            <Loader2 v-if="isBusy" class="h-4 w-4 animate-spin" />
            <Power v-else class="h-4 w-4" />
            <span>{{ statusDisplay.btnLabel }}</span>
          </button>
        </div>
      </div>

      <!-- 4 Explicit Separated Takeover Statuses (never conflating Core vs OS Proxy vs TUN) -->
      <div
        class="mt-5 grid grid-cols-2 gap-3 border-t border-[var(--border-subtle)] pt-4 sm:grid-cols-4"
      >
        <div class="rounded-lg bg-[var(--bg-canvas)] px-3 py-2">
          <div class="text-[11px] text-[var(--text-muted)]">代理内核</div>
          <div class="mt-1 flex items-center gap-1.5 text-xs font-medium">
            <span
              class="h-1.5 w-1.5 rounded-full"
              :class="
                store.coreRunning
                  ? 'bg-[var(--status-connected)]'
                  : 'bg-[var(--status-idle)]'
              "
            />
            <span
              :class="
                store.coreRunning
                  ? 'text-[var(--status-connected)]'
                  : 'text-[var(--text-secondary)]'
              "
            >
              {{ store.coreRunning ? '运行中' : '未启动' }}
            </span>
          </div>
        </div>

        <div class="rounded-lg bg-[var(--bg-canvas)] px-3 py-2">
          <div class="text-[11px] text-[var(--text-muted)]">本地代理服务</div>
          <div class="mt-1 flex items-center gap-1.5 text-xs font-medium">
            <span
              class="h-1.5 w-1.5 rounded-full"
              :class="
                store.localProxyReady
                  ? 'bg-[var(--status-connected)]'
                  : 'bg-[var(--status-idle)]'
              "
            />
            <span
              class="tabular-nums truncate"
              :class="
                store.localProxyReady
                  ? 'text-[var(--status-connected)]'
                  : 'text-[var(--text-secondary)]'
              "
            >
              {{
                store.localProxyReady
                  ? `已就绪 (:${store.activeMixedPort ?? store.settings.mixedPort})`
                  : '未监听'
              }}
            </span>
          </div>
        </div>

        <div class="rounded-lg bg-[var(--bg-canvas)] px-3 py-2">
          <div class="text-[11px] text-[var(--text-muted)]">Windows 系统代理</div>
          <div class="mt-1 flex items-center gap-1.5 text-xs font-medium">
            <span
              class="h-1.5 w-1.5 rounded-full"
              :class="
                store.systemProxyActive
                  ? 'bg-[var(--status-connected)]'
                  : store.systemProxyExternal
                    ? 'bg-[var(--status-connecting)]'
                    : 'bg-[var(--status-idle)]'
              "
            />
            <span
              :class="
                store.systemProxyActive
                  ? 'text-[var(--status-connected)]'
                  : store.systemProxyExternal
                    ? 'text-[var(--status-connecting)]'
                    : 'text-[var(--text-secondary)]'
              "
            >
              {{ sysProxyLabel }}
            </span>
          </div>
        </div>

        <div class="rounded-lg bg-[var(--bg-canvas)] px-3 py-2">
          <div class="text-[11px] text-[var(--text-muted)]">TUN 模式</div>
          <div class="mt-1 flex items-center gap-1.5 text-xs font-medium">
            <span
              class="h-1.5 w-1.5 rounded-full"
              :class="
                store.tunActive
                  ? 'bg-[var(--status-connected)]'
                  : 'bg-[var(--status-idle)]'
              "
            />
            <span
              :class="
                store.tunActive
                  ? 'text-[var(--status-connected)]'
                  : 'text-[var(--text-secondary)]'
              "
            >
              {{ store.tunActive ? '已启用 (Vectra)' : '尚未启用' }}
            </span>
          </div>
        </div>
      </div>

      <!-- Clear inline reminder if core is running but neither System Proxy nor TUN is taking over browser traffic -->
      <div
        v-if="store.status === 'Connected' && !store.systemProxyActive && !store.tunActive"
        class="mt-3 flex flex-wrap items-center justify-between gap-2 rounded-lg border border-[var(--status-connecting)]/40 bg-[var(--status-connecting-bg)] px-3.5 py-2 text-xs text-[var(--text-primary)]"
      >
        <span>
          代理内核已就绪，但当前尚未开启「Windows 系统代理」或「TUN 模式」，浏览器流量暂未经过代理。
        </span>
        <button
          type="button"
          :disabled="store.togglingSysProxy"
          class="cursor-pointer rounded-md bg-[var(--accent)] px-2.5 py-1 text-[11.5px] font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-50"
          @click="store.toggleSystemProxy(true)"
        >
          立即开启系统代理
        </button>
      </div>
    </section>

    <!-- Traffic Telemetry Panel -->
    <section class="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] p-5">
      <div class="flex items-center justify-between">
        <h2 class="text-xs font-medium tracking-wide text-[var(--text-muted)]">实时流量监控</h2>
        <span class="text-[11px] text-[var(--text-muted)]">
          {{
            store.status === 'Connected'
              ? store.traffic.wsConnected
                ? '内核 WebSocket 实时推送 (~1Hz)'
                : '流量通道重连中…'
              : '连接代理后自动开始实时统计'
          }}
        </span>
      </div>

      <div class="mt-4 grid grid-cols-2 gap-4 sm:grid-cols-4">
        <div>
          <div class="flex items-center gap-1 text-xs text-[var(--text-muted)]">
            <ArrowDown class="h-3.5 w-3.5 text-[var(--accent)]" />
            <span>实时下载</span>
          </div>
          <div class="tabular-nums mt-1 text-lg font-semibold text-[var(--text-primary)]">
            {{ formatSpeed(store.traffic.downSpeed) }}
          </div>
        </div>

        <div>
          <div class="flex items-center gap-1 text-xs text-[var(--text-muted)]">
            <ArrowUp class="h-3.5 w-3.5 text-[var(--status-connected)]" />
            <span>实时上传</span>
          </div>
          <div class="tabular-nums mt-1 text-lg font-semibold text-[var(--text-primary)]">
            {{ formatSpeed(store.traffic.upSpeed) }}
          </div>
        </div>

        <div>
          <div class="text-xs text-[var(--text-muted)]">本次连接（下 / 上）</div>
          <div class="tabular-nums mt-1 text-sm font-medium text-[var(--text-primary)]">
            {{ formatBytes(store.traffic.sessionDown) }} / {{ formatBytes(store.traffic.sessionUp) }}
          </div>
        </div>

        <div>
          <div class="text-xs text-[var(--text-muted)]">历史累计（下 / 上）</div>
          <div class="tabular-nums mt-1 text-sm font-medium text-[var(--text-secondary)]">
            {{ formatBytes(store.traffic.historyDown) }} / {{ formatBytes(store.traffic.historyUp) }}
          </div>
        </div>
      </div>

      <div class="mt-4 flex items-center justify-between border-t border-[var(--border-subtle)] pt-3">
        <span class="text-[11px] text-[var(--text-muted)]">近期下载速率趋势</span>
        <svg viewBox="0 0 220 42" class="h-9 w-[220px] overflow-visible">
          <path
            :d="sparklinePath"
            fill="none"
            stroke="var(--accent)"
            stroke-width="1.75"
            stroke-linecap="round"
            stroke-linejoin="round"
          />
        </svg>
      </div>
    </section>

    <!-- Quick Actions Bar -->
    <section class="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] p-4">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="flex items-center gap-2">
          <span class="text-xs text-[var(--text-muted)]">代理模式</span>
          <div class="inline-flex rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-subtle)] p-0.5">
            <button
              v-for="mode in (['rule', 'global', 'direct'] as ProxyMode[])"
              :key="mode"
              type="button"
              class="cursor-pointer rounded-md px-3 py-1 text-xs font-medium transition-colors"
              :class="
                store.proxyMode === mode
                  ? 'bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-2xs'
                  : 'text-[var(--text-muted)] hover:text-[var(--text-primary)]'
              "
              @click="store.setProxyMode(mode)"
            >
              {{ modeLabels[mode] }}
            </button>
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <button
            type="button"
            class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs font-medium text-[var(--text-secondary)] transition-colors hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
            @click="router.push('/proxies')"
          >
            <Globe class="h-3.5 w-3.5" />
            切换节点
          </button>

          <button
            type="button"
            :disabled="store.updatingAllProfiles || !store.profiles.some((p) => p.sourceType === 'remote')"
            class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs font-medium text-[var(--text-secondary)] transition-colors hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] disabled:cursor-not-allowed disabled:opacity-45"
            @click="handleQuickUpdateSub"
          >
            <RefreshCw
              class="h-3.5 w-3.5"
              :class="{ 'animate-spin': store.updatingAllProfiles }"
            />
            {{ store.updatingAllProfiles ? '更新中…' : '更新订阅' }}
          </button>

          <button
            type="button"
            class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs font-medium text-[var(--text-secondary)] transition-colors hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
            @click="store.logDrawerOpen = true"
          >
            <Terminal class="h-3.5 w-3.5" />
            打开日志
          </button>
        </div>
      </div>
    </section>
  </div>
</template>
