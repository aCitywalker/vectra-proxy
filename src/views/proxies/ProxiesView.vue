<script setup lang="ts">
import { computed, ref } from 'vue'
import { Check, Loader2, Search, Zap } from 'lucide-vue-next'
import { useVectraStore } from '@/stores/useVectraStore'
import type { ProxyNode } from '@/types'

const store = useVectraStore()

const searchQuery = ref('')
const protocolFilter = ref<string>('ALL')

const currentGroup = computed(
  () =>
    store.proxyGroups.find((g) => g.name === store.activeGroupName) ??
    store.proxyGroups[0] ??
    null,
)

const availableProtocols = computed(() => {
  const set = new Set<string>()
  currentGroup.value?.nodes.forEach((n) => set.add(n.protocol))
  return ['ALL', ...Array.from(set)]
})

const filteredNodes = computed(() => {
  if (!currentGroup.value) return []
  const q = searchQuery.value.trim().toLowerCase()
  return currentGroup.value.nodes.filter((n) => {
    const matchProto = protocolFilter.value === 'ALL' || n.protocol === protocolFilter.value
    const matchQuery = !q || n.name.toLowerCase().includes(q) || n.protocol.toLowerCase().includes(q)
    return matchProto && matchQuery
  })
})

function delayDisplay(node: ProxyNode): { text: string; colorClass: string } {
  switch (node.delayStatus) {
    case 'testing':
      return { text: '测试中', colorClass: 'text-[var(--accent-text)]' }
    case 'ok': {
      const ms = node.delayMs ?? 0
      if (ms <= 100) return { text: `${ms} ms`, colorClass: 'text-[var(--status-connected)]' }
      if (ms <= 200) return { text: `${ms} ms`, colorClass: 'text-[var(--status-connecting)]' }
      return { text: `${ms} ms`, colorClass: 'text-[var(--status-error)]' }
    }
    case 'timeout':
      return { text: '超时', colorClass: 'text-[var(--status-connecting)]' }
    case 'error':
      return { text: '失败', colorClass: 'text-[var(--status-error)]' }
    default:
      return { text: '未测试', colorClass: 'text-[var(--text-muted)]' }
  }
}
</script>

<template>
  <div class="space-y-5">
    <!-- Header -->
    <div class="flex flex-wrap items-end justify-between gap-3">
      <div>
        <h1 class="text-[20px] font-semibold tracking-tight text-[var(--text-primary)]">节点管理</h1>
        <p class="mt-0.5 text-xs text-[var(--text-muted)]">
          {{
            store.status === 'Connected'
              ? '已连接 Mihomo 实时节点列表，点击即可切换并持久化；点击右侧延迟可真实测速'
              : '当前展示已解析的配置节点；在「首页」启动代理内核后即可实时切换与测速'
          }}
        </p>
      </div>

      <button
        v-if="currentGroup"
        type="button"
        :disabled="store.testingGroup || store.status !== 'Connected'"
        class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--accent)] px-3.5 py-1.5 text-xs font-medium text-white hover:bg-[var(--accent-hover)] disabled:cursor-not-allowed disabled:opacity-50"
        @click="store.testGroupDelays(currentGroup.name)"
      >
        <Loader2 v-if="store.testingGroup" class="h-3.5 w-3.5 animate-spin" />
        <Zap v-else class="h-3.5 w-3.5" />
        {{ store.testingGroup ? '正在测速…' : '测试当前组延迟' }}
      </button>
    </div>

    <!-- Proxy Group Tabs -->
    <div class="flex flex-wrap items-center gap-1.5 border-b border-[var(--border-subtle)] pb-3">
      <button
        v-for="group in store.proxyGroups"
        :key="group.name"
        type="button"
        class="inline-flex cursor-pointer items-center gap-2 rounded-lg px-3 py-1.5 text-xs font-medium transition-colors"
        :class="
          group.name === currentGroup?.name
            ? 'bg-[var(--bg-active)] text-[var(--accent-text)]'
            : 'text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]'
        "
        @click="store.activeGroupName = group.name; protocolFilter = 'ALL'"
      >
        <span>{{ group.name }}</span>
        <span class="text-[11px] opacity-70">{{ group.type }}</span>
      </button>
    </div>

    <!-- Search & Protocol Filter -->
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="relative min-w-[220px] flex-1 sm:max-w-[320px]">
        <Search
          class="pointer-events-none absolute top-1/2 left-3 h-3.5 w-3.5 -translate-y-1/2 text-[var(--text-muted)]"
        />
        <input
          v-model="searchQuery"
          type="text"
          placeholder="搜索节点名称或协议…"
          class="w-full rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] py-1.5 pr-3 pl-8 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
        />
      </div>

      <div class="flex flex-wrap items-center gap-1">
        <button
          v-for="proto in availableProtocols"
          :key="proto"
          type="button"
          class="cursor-pointer rounded-md px-2.5 py-1 text-[11.5px] transition-colors"
          :class="
            protocolFilter === proto
              ? 'bg-[var(--bg-surface)] font-medium text-[var(--text-primary)] ring-1 ring-[var(--border-strong)]'
              : 'text-[var(--text-muted)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]'
          "
          @click="protocolFilter = proto"
        >
          {{ proto === 'ALL' ? '全部协议' : proto }}
        </button>
      </div>
    </div>

    <!-- Node Grid -->
    <div v-if="store.proxyGroups.length === 0" class="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-6 py-12 text-center text-xs text-[var(--text-muted)]">
      当前暂无已解析的节点。请先前往「订阅管理」添加远程订阅或导入本地 Clash YAML 配置文件。
    </div>

    <div v-else-if="filteredNodes.length === 0" class="py-12 text-center text-xs text-[var(--text-muted)]">
      没有匹配的节点
    </div>

    <div v-else class="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
      <div
        v-for="node in filteredNodes"
        :key="node.name"
        class="group flex cursor-pointer items-center justify-between rounded-xl border px-4 py-3 transition-colors"
        :class="
          currentGroup?.selected === node.name
            ? 'border-[var(--accent)] bg-[var(--accent-soft)]/50'
            : 'border-[var(--border-subtle)] bg-[var(--bg-surface)] hover:border-[var(--border-strong)] hover:bg-[var(--bg-surface-hover)]'
        "
        @click="currentGroup && store.selectProxy(currentGroup.name, node.name)"
      >
        <div class="flex min-w-0 items-center gap-2.5">
          <div
            class="flex h-4 w-4 shrink-0 items-center justify-center rounded-full"
            :class="
              currentGroup?.selected === node.name
                ? 'bg-[var(--accent)] text-white'
                : 'border border-[var(--border-strong)]'
            "
          >
            <Check v-if="currentGroup?.selected === node.name" class="h-2.5 w-2.5" :stroke-width="3" />
          </div>

          <div class="min-w-0">
            <div class="truncate text-[13.5px] font-medium text-[var(--text-primary)]">
              {{ node.name }}
            </div>
            <div class="mt-0.5 text-[11px] text-[var(--text-muted)]">{{ node.protocol }}</div>
          </div>
        </div>

        <button
          type="button"
          :disabled="store.status !== 'Connected' || node.delayStatus === 'testing'"
          class="tabular-nums inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-md px-2 py-1 text-xs font-medium hover:bg-[var(--bg-subtle)] disabled:cursor-not-allowed disabled:opacity-55"
          :class="delayDisplay(node).colorClass"
          :title="store.status === 'Connected' ? '点击单独测试该节点延迟' : '启动代理连接后可测速'"
          @click.stop="currentGroup && store.testSingleNodeDelay(currentGroup.name, node.name)"
        >
          <Loader2 v-if="node.delayStatus === 'testing'" class="h-3 w-3 animate-spin" />
          <span>{{ delayDisplay(node).text }}</span>
        </button>
      </div>
    </div>
  </div>
</template>
