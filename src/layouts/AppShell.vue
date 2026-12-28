<script setup lang="ts">
import { computed } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import {
  Activity,
  FolderKanban,
  Gauge,
  Globe,
  Network,
  Settings,
  Sun,
  Moon,
  Monitor,
  Terminal,
} from 'lucide-vue-next'
import VectraLogo from '@/components/VectraLogo.vue'
import LogDrawer from '@/components/LogDrawer.vue'
import ToastHost from '@/components/ToastHost.vue'
import { useVectraStore } from '@/stores/useVectraStore'
import type { ThemePreference } from '@/types'

const route = useRoute()
const router = useRouter()
const store = useVectraStore()

const navItems = [
  { path: '/overview', label: '首页', sub: 'Overview', icon: Gauge },
  { path: '/profiles', label: '订阅管理', sub: 'Profiles', icon: FolderKanban },
  { path: '/proxies', label: '节点管理', sub: 'Proxies', icon: Globe },
  { path: '/rules', label: '代理规则', sub: 'Rules', icon: Network },
  { path: '/connections', label: '连接管理', sub: 'Connections', icon: Activity },
  { path: '/settings', label: '设置', sub: 'Settings', icon: Settings },
]

const coreBadge = computed(() => {
  if (store.coreRunning) {
    return {
      label: `内核运行中${store.activeMixedPort ? ` · :${store.activeMixedPort}` : ''}`,
      dot: 'bg-[var(--status-connected)]',
    }
  }
  if (store.coreInstallInfo && !store.coreInstallInfo.installed) {
    return { label: '内核：未安装', dot: 'bg-[var(--status-connecting)]' }
  }
  return { label: '内核：已就绪（未启动）', dot: 'bg-[var(--status-idle)]' }
})

function cycleTheme() {
  const order: ThemePreference[] = ['light', 'dark', 'system']
  const next = order[(order.indexOf(store.settings.theme) + 1) % order.length]
  store.applyTheme(next)
}

const themeLabel = computed(() => {
  if (store.settings.theme === 'light') return '浅色'
  if (store.settings.theme === 'dark') return '深色'
  return '跟随系统'
})
</script>

<template>
  <div class="flex h-full w-full overflow-hidden bg-[var(--bg-canvas)] text-[var(--text-primary)]">
    <!-- Left Navigation Sidebar -->
    <aside
      class="flex w-[220px] shrink-0 flex-col border-r border-[var(--border-subtle)] bg-[var(--bg-sidebar)] select-none"
    >
      <!-- Top Brand Header -->
      <div class="flex items-center justify-between px-4 pt-4 pb-3">
        <div class="flex items-center gap-2.5">
          <VectraLogo :size="26" :show-dot="store.status === 'Connected'" />
          <div class="leading-tight">
            <div class="text-[15px] font-semibold tracking-tight text-[var(--text-primary)]">
              Vectra
            </div>
            <div class="text-[11px] text-[var(--text-muted)]">Simple. Fast. Connected.</div>
          </div>
        </div>
      </div>

      <!-- Navigation Links -->
      <nav class="flex-1 space-y-0.5 px-2.5 py-2">
        <button
          v-for="item in navItems"
          :key="item.path"
          type="button"
          class="flex w-full cursor-pointer items-center gap-2.5 rounded-lg px-3 py-2 text-left text-[13.5px] transition-colors duration-120"
          :class="
            route.path === item.path
              ? 'bg-[var(--bg-active)] font-medium text-[var(--accent-text)]'
              : 'text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]'
          "
          @click="router.push(item.path)"
        >
          <component
            :is="item.icon"
            class="h-[17px] w-[17px] shrink-0"
            :stroke-width="route.path === item.path ? 2 : 1.75"
          />
          <span class="flex-1 truncate">{{ item.label }}</span>
          <span
            v-if="item.path === '/connections' && store.connections.length > 0"
            class="tabular-nums rounded-full bg-[var(--bg-subtle)] px-1.5 py-0.2 text-[11px] text-[var(--text-muted)]"
          >
            {{ store.connections.length }}
          </span>
        </button>
      </nav>

      <!-- Bottom Status & Brand Footer -->
      <div class="border-t border-[var(--border-subtle)] px-3.5 py-3">
        <div class="flex items-center justify-between">
          <div class="flex items-center gap-2 text-xs text-[var(--text-secondary)]">
            <span class="h-2 w-2 shrink-0 rounded-full" :class="coreBadge.dot" />
            <span class="truncate">{{ coreBadge.label }}</span>
          </div>
          <button
            type="button"
            class="cursor-pointer rounded-md p-1 text-[var(--text-muted)] transition-colors hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
            title="打开运行日志"
            @click="store.logDrawerOpen = true"
          >
            <Terminal class="h-3.5 w-3.5" />
          </button>
        </div>

        <div class="mt-2.5 flex items-center justify-between text-[11px] text-[var(--text-muted)]">
          <span>Vectra v{{ store.appMeta.version }}</span>
          <button
            type="button"
            class="inline-flex cursor-pointer items-center gap-1 rounded px-1.5 py-0.5 hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
            :title="`切换主题（当前：${themeLabel}）`"
            @click="cycleTheme"
          >
            <Sun v-if="store.settings.theme === 'light'" class="h-3 w-3" />
            <Moon v-else-if="store.settings.theme === 'dark'" class="h-3 w-3" />
            <Monitor v-else class="h-3 w-3" />
            <span>{{ themeLabel }}</span>
          </button>
        </div>
      </div>
    </aside>

    <!-- Right Content Area -->
    <div class="flex min-w-0 flex-1 flex-col overflow-hidden">
      <!-- Gentle takeover prompt when core is running but neither OS Proxy nor TUN is active -->
      <div
        v-if="store.status === 'Connected' && !store.systemProxyActive && !store.tunActive"
        class="flex shrink-0 items-center justify-between border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] px-6 py-1.5 text-[12px] text-[var(--text-muted)]"
      >
        <div class="flex items-center gap-2">
          <span
            class="inline-flex items-center rounded bg-[var(--status-connecting-bg)] px-1.5 py-0.5 text-[11px] font-medium text-[var(--status-connecting)]"
          >
            仅本地代理就绪
          </span>
          <span>
            内核已监听
            <strong class="font-mono text-[var(--text-primary)]">
              127.0.0.1:{{ store.activeMixedPort ?? store.settings.mixedPort }}
            </strong>
            ，浏览器尚未自动走代理。
          </span>
        </div>
        <button
          type="button"
          :disabled="store.togglingSysProxy"
          class="cursor-pointer rounded-md bg-[var(--accent)] px-2.5 py-1 text-[11px] font-medium text-white hover:bg-[var(--accent-hover)] disabled:opacity-60"
          @click="store.toggleSystemProxy(true)"
        >
          一键开启 Windows 系统代理
        </button>
      </div>

      <main class="flex-1 overflow-y-auto px-7 py-6">
        <div class="mx-auto max-w-[920px]">
          <slot />
        </div>
      </main>
    </div>

    <LogDrawer />
    <ToastHost />
  </div>
</template>
