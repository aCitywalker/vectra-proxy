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
  ShieldCheck,
} from 'lucide-vue-next'
import { useVectraStore } from '@/stores/useVectraStore'
import { formatBytes, formatDuration, formatSpeed } from '@/utils/format'
import type { ProxyMode } from '@/types'

const router = useRouter()
const store = useVectraStore()

const statusDisplay = computed(() => {
  switch (store.status) {
    case 'Connected':
      return {
        label: '已连接',
        en: 'Connected',
        color: 'var(--status-connected)',
        bg: 'var(--status-connected-bg)',
        btnLabel: '断开连接',
      }
    case 'Connecting':
      return {
        label: '正在连接…',
        en: 'Connecting',
        color: 'var(--status-connecting)',
        bg: 'var(--status-connecting-bg)',
        btnLabel: '连接中…',
      }
    case 'Disconnecting':
      return {
        label: '正在断开…',
        en: 'Disconnecting',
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

const isBusy = computed(
  () => store.status === 'Connecting' || store.status === 'Disconnecting',
)

// Lightweight pure-SVG sparkline path (zero chart library overhead)
const sparklinePath = computed(() => {
  const pts = store.traffic.historyDown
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
    <div class="flex items-end justify-between">
      <div>
        <h1 class="text-[20px] font-semibold tracking-tight text-[var(--text-primary)]">首页</h1>
        <p class="mt-0.5 text-xs text-[var(--text-muted)]">
          一键控制连接状态，随时掌握节点与流量情况
        </p>
      </div>
      <div class="flex items-center gap-2 text-xs text-[var(--text-muted)]">
        <ShieldCheck class="h-3.5 w-3.5 text-[var(--accent)]" />
        <span>
          系统代理：
          <strong class="font-medium text-[var(--text-secondary)]">
            {{ store.systemProxyActive ? `已开启 (127.0.0.1:${store.settings.mixedPort})` : '未开启' }}
          </strong>
        </span>
      </div>
    </div>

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
          </div>

          <div class="grid grid-cols-1 gap-x-8 gap-y-2 pt-1 sm:grid-cols-3">
            <div>
              <div class="text-[11px] text-[var(--text-muted)]">当前节点</div>
              <div class="mt-0.5 truncate text-sm font-medium text-[var(--text-primary)]">
                {{ store.activeNodeName }}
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
    </section>

    <!-- Traffic Telemetry Panel -->
    <section class="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] p-5">
      <div class="flex items-center justify-between">
        <h2 class="text-xs font-medium tracking-wide text-[var(--text-muted)]">实时流量监控</h2>
        <span v-if="!store.coreReady" class="text-[11px] text-[var(--text-muted)]">
          待接入（Phase 3 集成 Mihomo 内核后展示真实流量）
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
          <div class="text-xs text-[var(--text-muted)]">累计下载</div>
          <div class="tabular-nums mt-1 text-base font-medium text-[var(--text-secondary)]">
            {{ formatBytes(store.traffic.totalDown) }}
          </div>
        </div>

        <div>
          <div class="text-xs text-[var(--text-muted)]">累计上传</div>
          <div class="tabular-nums mt-1 text-base font-medium text-[var(--text-secondary)]">
            {{ formatBytes(store.traffic.totalUp) }}
          </div>
        </div>
      </div>

      <!-- Minimal inline SVG trend line -->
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
        <!-- Segmented Mode Switcher -->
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

        <!-- Direct Action Buttons -->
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
            class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs font-medium text-[var(--text-secondary)] transition-colors hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
            @click="handleQuickUpdateSub"
          >
            <RefreshCw class="h-3.5 w-3.5" />
            更新订阅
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
