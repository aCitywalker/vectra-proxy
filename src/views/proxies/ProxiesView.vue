<script setup lang="ts">
import { computed, ref } from 'vue'
import { Check, Loader2, Search, Sparkles, Hand, Zap, RefreshCw } from 'lucide-vue-next'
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
    case 'pending':
      return { text: '待测试', colorClass: 'text-[var(--text-muted)]' }
    case 'testing':
      return { text: '测速中…', colorClass: 'text-[var(--accent-text)]' }
    case 'ok': {
      const ms = node.delayMs ?? 0
      if (ms <= 100) return { text: `${ms} ms`, colorClass: 'text-[var(--status-connected)]' }
      if (ms <= 200) return { text: `${ms} ms`, colorClass: 'text-[var(--status-connecting)]' }
      return { text: `${ms} ms`, colorClass: 'text-[var(--status-error)]' }
    }
    case 'timeout':
      return { text: '超时', colorClass: 'text-[var(--status-connecting)]' }
    case 'error':
      return { text: '连接失败', colorClass: 'text-[var(--status-error)]' }
    default:
      return { text: '未测速', colorClass: 'text-[var(--text-muted)]' }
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
              ? '已连接代理内核，点击节点立即切换；支持随时单独或分组重新测速'
              : '无需先连接代理即可查看与测速全部节点，选中节点后前往「首页」一键连接'
          }}
        </p>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <!-- Clear mutually exclusive Auto vs Manual mode switch -->
        <div
          v-if="store.activeProfile"
          class="inline-flex rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-subtle)] p-0.5"
        >
          <button
            type="button"
            :disabled="store.switchingSelectionMode"
            class="inline-flex cursor-pointer items-center gap-1.5 rounded-md px-3 py-1 text-xs font-medium transition-colors"
            :class="
              store.currentSelectionMode === 'auto'
                ? 'bg-[var(--bg-surface)] text-[var(--accent-text)] shadow-2xs'
                : 'text-[var(--text-muted)] hover:text-[var(--text-primary)]'
            "
            @click="store.setSelectionMode('auto')"
          >
            <Sparkles class="h-3.5 w-3.5" />
            自动选择
          </button>
          <button
            type="button"
            :disabled="store.switchingSelectionMode"
            class="inline-flex cursor-pointer items-center gap-1.5 rounded-md px-3 py-1 text-xs font-medium transition-colors"
            :class="
              store.currentSelectionMode === 'manual'
                ? 'bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-2xs'
                : 'text-[var(--text-muted)] hover:text-[var(--text-primary)]'
            "
            @click="store.setSelectionMode('manual')"
          >
            <Hand class="h-3.5 w-3.5" />
            手动选择
          </button>
        </div>

        <button
          v-if="currentGroup"
          type="button"
          :disabled="store.testingGroup || store.isTestingActiveProfile"
          class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--accent)] px-3.5 py-1.5 text-xs font-medium text-white hover:bg-[var(--accent-hover)] disabled:cursor-not-allowed disabled:opacity-50"
          @click="store.testGroupDelays(currentGroup.name)"
        >
          <Loader2 v-if="store.testingGroup || store.isTestingActiveProfile" class="h-3.5 w-3.5 animate-spin" />
          <Zap v-else class="h-3.5 w-3.5" />
          {{ store.isTestingActiveProfile ? '测速进行中…' : '测试当前组延迟' }}
        </button>
      </div>
    </div>

    <!-- Auto / Manual Selection Status Banner (inline, non-intrusive) -->
    <section
      v-if="store.activeProfile"
      class="flex flex-wrap items-center justify-between gap-3 rounded-xl border px-4 py-3 text-xs"
      :class="
        store.activeProfileSelection?.autoStatus === 'no_available' ||
        store.activeProfileSelection?.autoStatus === 'switch_failed'
          ? 'border-[var(--status-error)]/40 bg-[var(--status-error-bg)]'
          : store.currentSelectionMode === 'auto'
            ? 'border-[var(--accent)]/35 bg-[var(--accent-soft)]/50'
            : 'border-[var(--border-subtle)] bg-[var(--bg-surface)]'
      "
    >
      <div class="flex flex-wrap items-center gap-2.5">
        <span
          class="inline-flex items-center gap-1 rounded-md px-2 py-0.5 text-[11px] font-medium"
          :class="
            store.currentSelectionMode === 'auto'
              ? 'bg-[var(--accent)] text-white'
              : 'bg-[var(--bg-subtle)] text-[var(--text-secondary)]'
          "
        >
          <Sparkles v-if="store.currentSelectionMode === 'auto'" class="h-3 w-3" />
          <Hand v-else class="h-3 w-3" />
          {{ store.currentSelectionMode === 'auto' ? '自动选择' : '手动选择' }}
        </span>

        <span class="text-[var(--text-secondary)]">
          当前节点：
          <strong class="font-medium text-[var(--text-primary)]">
            {{ store.activeNodeName }}
          </strong>
        </span>

        <span
          v-if="store.activeNodeDelayMs != null"
          class="tabular-nums rounded bg-[var(--bg-surface)] px-1.5 py-0.5 text-[11px] font-medium"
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

        <span
          v-if="store.activeProfileSelection?.message"
          class="text-[11.5px]"
          :class="
            store.activeProfileSelection.autoStatus === 'no_available' ||
            store.activeProfileSelection.autoStatus === 'switch_failed'
              ? 'text-[var(--status-error)]'
              : 'text-[var(--text-muted)]'
          "
        >
          · {{ store.activeProfileSelection.message }}
        </span>
      </div>

      <div class="flex items-center gap-2">
        <button
          v-if="store.currentSelectionMode === 'auto'"
          type="button"
          :disabled="store.switchingSelectionMode"
          class="inline-flex cursor-pointer items-center gap-1 rounded-md border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-2.5 py-1 text-[11px] font-medium text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] disabled:opacity-50"
          @click="store.triggerAutoSelectNow"
        >
          <RefreshCw class="h-3 w-3" :class="{ 'animate-spin': store.switchingSelectionMode }" />
          重新评估
        </button>
        <span v-else class="text-[11px] text-[var(--text-muted)]">
          点击任意节点立即切换（自动测速不会覆盖手动选择）
        </span>
      </div>
    </section>

    <!-- Real-time Delay Test Progress Summary Bar -->
    <section
      v-if="store.activeProfileDelayTask && store.activeProfileDelayTask.total > 0"
      class="rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-4 py-3 text-xs"
    >
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex flex-wrap items-center gap-3">
          <span
            v-if="store.activeProfileDelayTask.status === 'running'"
            class="inline-flex items-center gap-1.5 font-medium text-[var(--accent-text)]"
          >
            <Loader2 class="h-3.5 w-3.5 animate-spin" />
            正在测试节点延迟
          </span>
          <span
            v-else-if="store.activeProfileDelayTask.status === 'completed'"
            class="font-medium text-[var(--status-connected)]"
          >
            测速已完成
          </span>
          <span
            v-else-if="store.activeProfileDelayTask.status === 'failed'"
            class="font-medium text-[var(--status-error)]"
          >
            测速失败：{{ store.activeProfileDelayTask.error ?? '内核不可用' }}
          </span>
          <span v-else class="text-[var(--text-muted)]">测速已取消</span>

          <span class="tabular-nums text-[var(--text-secondary)]">
            测速进度：{{ store.activeProfileDelayTask.completed }} /
            {{ store.activeProfileDelayTask.total }}
          </span>
          <span class="tabular-nums text-[var(--status-connected)]">
            成功：{{ store.activeProfileDelayTask.succeeded }} 个
          </span>
          <span class="tabular-nums text-[var(--text-muted)]">
            失败：{{ store.activeProfileDelayTask.failed }} 个
          </span>
        </div>

        <span class="text-[11px] text-[var(--text-muted)]">
          {{ store.status === 'Connected' ? '复用当前内核实时测速' : '独立后台测速（不开启系统代理与 TUN）' }}
        </span>
      </div>
      <div class="mt-2 h-1.5 w-full overflow-hidden rounded-full bg-[var(--bg-subtle)]">
        <div
          class="h-full rounded-full transition-all duration-200"
          :class="
            store.activeProfileDelayTask.status === 'failed'
              ? 'bg-[var(--status-error)]'
              : store.activeProfileDelayTask.status === 'completed'
                ? 'bg-[var(--status-connected)]'
                : 'bg-[var(--accent)]'
          "
          :style="{
            width: `${Math.min(
              100,
              Math.round(
                (store.activeProfileDelayTask.completed /
                  Math.max(store.activeProfileDelayTask.total, 1)) *
                  100,
              ),
            )}%`,
          }"
        />
      </div>
    </section>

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
          :disabled="node.delayStatus === 'testing'"
          class="tabular-nums inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-md px-2 py-1 text-xs font-medium hover:bg-[var(--bg-subtle)] disabled:cursor-wait disabled:opacity-70"
          :class="delayDisplay(node).colorClass"
          title="点击单独测试该节点延迟（无需先连接代理）"
          @click.stop="currentGroup && store.testSingleNodeDelay(currentGroup.name, node.name)"
        >
          <Loader2 v-if="node.delayStatus === 'testing'" class="h-3 w-3 animate-spin" />
          <span>{{ delayDisplay(node).text }}</span>
        </button>
      </div>
    </div>
  </div>
</template>
