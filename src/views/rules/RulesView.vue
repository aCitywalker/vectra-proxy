<script setup lang="ts">
import { computed, ref } from 'vue'
import { Check, Globe, GitBranch, ArrowRightLeft, Search } from 'lucide-vue-next'
import { useVectraStore } from '@/stores/useVectraStore'
import type { ProxyMode } from '@/types'

const store = useVectraStore()
const searchQuery = ref('')

const modeOptions: Array<{
  id: ProxyMode
  title: string
  en: string
  summary: string
  icon: typeof GitBranch
}> = [
  {
    id: 'rule',
    title: '规则模式',
    en: 'Rule',
    summary: '自动分流：国内网站直连，海外常用服务走代理，兼顾速度与体验（推荐）。',
    icon: GitBranch,
  },
  {
    id: 'global',
    title: '全局模式',
    en: 'Global',
    summary: '所有网络流量统一通过当前选中的代理节点转发，适合排查分流问题。',
    icon: Globe,
  },
  {
    id: 'direct',
    title: '直连模式',
    en: 'Direct',
    summary: '所有流量直接访问网络，不经过任何代理节点，相当于临时暂停代理转发。',
    icon: ArrowRightLeft,
  },
]

const MAX_VISIBLE_RULES = 300

const filteredRules = computed(() => {
  const q = searchQuery.value.trim().toLowerCase()
  if (!q) return store.rules
  return store.rules.filter(
    (r) =>
      r.ruleType.toLowerCase().includes(q) ||
      r.payload.toLowerCase().includes(q) ||
      r.target.toLowerCase().includes(q),
  )
})

const visibleRules = computed(() => filteredRules.value.slice(0, MAX_VISIBLE_RULES))
</script>

<template>
  <div class="space-y-5">
    <div>
      <h1 class="text-[20px] font-semibold tracking-tight text-[var(--text-primary)]">代理规则</h1>
      <p class="mt-0.5 text-xs text-[var(--text-muted)]">
        选择适合当前场景的流量转发模式，切换后与代理内核配置保持同步
      </p>
    </div>

    <!-- 3 Base Mode Cards -->
    <div class="grid grid-cols-1 gap-3 sm:grid-cols-3">
      <button
        v-for="item in modeOptions"
        :key="item.id"
        type="button"
        class="flex cursor-pointer flex-col items-start rounded-xl border p-4 text-left transition-colors"
        :class="
          store.proxyMode === item.id
            ? 'border-[var(--accent)] bg-[var(--accent-soft)]/50'
            : 'border-[var(--border-subtle)] bg-[var(--bg-surface)] hover:border-[var(--border-strong)] hover:bg-[var(--bg-surface-hover)]'
        "
        @click="store.setProxyMode(item.id)"
      >
        <div class="flex w-full items-center justify-between">
          <div class="flex items-center gap-2">
            <component :is="item.icon" class="h-4 w-4 text-[var(--accent)]" />
            <span class="text-sm font-semibold text-[var(--text-primary)]">{{ item.title }}</span>
            <span class="text-[11px] text-[var(--text-muted)]">{{ item.en }}</span>
          </div>
          <span
            v-if="store.proxyMode === item.id"
            class="flex h-4 w-4 items-center justify-center rounded-full bg-[var(--accent)] text-white"
          >
            <Check class="h-2.5 w-2.5" :stroke-width="3" />
          </span>
        </div>
        <p class="mt-2 text-xs leading-relaxed text-[var(--text-secondary)]">
          {{ item.summary }}
        </p>
      </button>
    </div>

    <!-- Read-Only Rules Preview -->
    <section class="overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]">
      <div class="flex flex-wrap items-center justify-between gap-3 border-b border-[var(--border-subtle)] px-5 py-3.5">
        <div class="flex items-center gap-2">
          <h2 class="text-xs font-medium text-[var(--text-secondary)]">当前生效规则摘要</h2>
          <span class="tabular-nums rounded-full bg-[var(--bg-subtle)] px-2 py-0.5 text-[11px] text-[var(--text-muted)]">
            {{ filteredRules.length }} 条
          </span>
        </div>

        <div class="relative w-56">
          <Search
            class="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-[var(--text-muted)]"
          />
          <input
            v-model="searchQuery"
            type="text"
            placeholder="筛选域名或策略…"
            class="w-full rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] py-1 pr-2.5 pl-8 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
          />
        </div>
      </div>

      <div
        v-if="filteredRules.length === 0"
        class="px-5 py-10 text-center text-xs text-[var(--text-muted)]"
      >
        {{
          store.status === 'Connected'
            ? '未找到匹配的规则条目'
            : '启动代理连接后，此处将展示 Mihomo 内核当前生效的分流规则摘要。'
        }}
      </div>
      <div v-else class="divide-y divide-[var(--border-subtle)]">
        <div
          v-for="rule in visibleRules"
          :key="rule.id"
          class="grid grid-cols-12 items-center gap-2 px-5 py-2.5 text-xs"
        >
          <span class="col-span-3 font-mono text-[11px] text-[var(--text-muted)]">
            {{ rule.ruleType }}
          </span>
          <span class="col-span-6 truncate font-mono text-[var(--text-primary)]">
            {{ rule.payload }}
          </span>
          <span class="col-span-3 text-right">
            <span
              class="inline-block rounded px-2 py-0.5 text-[11px] font-medium"
              :class="
                rule.target === 'DIRECT'
                  ? 'bg-[var(--status-connected-bg)] text-[var(--status-connected)]'
                  : 'bg-[var(--accent-soft)] text-[var(--accent-text)]'
              "
            >
              {{ rule.target }}
            </span>
          </span>
        </div>
        <div
          v-if="filteredRules.length > MAX_VISIBLE_RULES"
          class="bg-[var(--bg-canvas)] px-5 py-2.5 text-center text-[11px] text-[var(--text-muted)]"
        >
          已展示前 {{ MAX_VISIBLE_RULES }} 条（共 {{ filteredRules.length }} 条），可使用上方搜索框快速筛选
        </div>
      </div>
    </section>
  </div>
</template>
