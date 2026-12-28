<script setup lang="ts">
import { computed, ref } from 'vue'
import { Search, X, Unplug } from 'lucide-vue-next'
import { useVectraStore } from '@/stores/useVectraStore'
import { formatBytes, formatDuration } from '@/utils/format'

const store = useVectraStore()
const searchQuery = ref('')

const filteredConnections = computed(() => {
  const q = searchQuery.value.trim().toLowerCase()
  if (!q) return store.connections
  return store.connections.filter(
    (c) =>
      c.target.toLowerCase().includes(q) ||
      c.proxyNode.toLowerCase().includes(q) ||
      c.rule.toLowerCase().includes(q),
  )
})

const totalActiveDown = computed(() =>
  store.connections.reduce((sum, c) => sum + c.downloadBytes, 0),
)
const totalActiveUp = computed(() =>
  store.connections.reduce((sum, c) => sum + c.uploadBytes, 0),
)

function connDuration(startedAt: number): string {
  return formatDuration(Math.max(0, Math.floor((Date.now() - startedAt) / 1000)))
}
</script>

<template>
  <div class="space-y-5">
    <div class="flex flex-wrap items-end justify-between gap-3">
      <div>
        <h1 class="text-[20px] font-semibold tracking-tight text-[var(--text-primary)]">连接管理</h1>
        <p class="mt-0.5 text-xs text-[var(--text-muted)]">
          查看当前通过代理内核的活跃连接，支持按需断开指定连接
        </p>
      </div>

      <button
        type="button"
        :disabled="store.connections.length === 0"
        class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3 py-1.5 text-xs font-medium text-[var(--text-secondary)] hover:border-[var(--status-error)] hover:text-[var(--status-error)] disabled:cursor-not-allowed disabled:opacity-45"
        @click="store.closeAllConnections"
      >
        <Unplug class="h-3.5 w-3.5" />
        断开全部连接
      </button>
    </div>

    <!-- Compact Metrics + Search -->
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="flex items-center gap-5 text-xs text-[var(--text-muted)]">
        <span>
          活跃连接
          <strong class="tabular-nums ml-1 text-[var(--text-primary)]">
            {{ store.connections.length }}
          </strong>
        </span>
        <span>
          下载
          <strong class="tabular-nums ml-1 text-[var(--text-primary)]">
            {{ formatBytes(totalActiveDown) }}
          </strong>
        </span>
        <span>
          上传
          <strong class="tabular-nums ml-1 text-[var(--text-primary)]">
            {{ formatBytes(totalActiveUp) }}
          </strong>
        </span>
      </div>

      <div class="relative w-60">
        <Search
          class="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-[var(--text-muted)]"
        />
        <input
          v-model="searchQuery"
          type="text"
          placeholder="搜索目标地址或节点…"
          class="w-full rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] py-1.5 pr-3 pl-8 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
        />
      </div>
    </div>

    <!-- Connections Table -->
    <section class="overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]">
      <div
        v-if="filteredConnections.length === 0"
        class="px-6 py-14 text-center text-xs text-[var(--text-muted)]"
      >
        {{
          store.status === 'Connected'
            ? '当前没有匹配的活跃连接'
            : '代理未连接。在「首页」开启连接后，此处将实时展示活跃连接。'
        }}
      </div>

      <div v-else class="overflow-x-auto">
        <table class="w-full border-collapse text-left text-xs">
          <thead>
            <tr class="border-b border-[var(--border-subtle)] text-[11px] text-[var(--text-muted)]">
              <th class="px-4 py-2.5 font-medium">目标地址</th>
              <th class="px-4 py-2.5 font-medium">代理节点</th>
              <th class="px-4 py-2.5 font-medium text-right">上传</th>
              <th class="px-4 py-2.5 font-medium text-right">下载</th>
              <th class="px-4 py-2.5 font-medium text-right">时长</th>
              <th class="w-12 px-3 py-2.5 text-right font-medium">操作</th>
            </tr>
          </thead>
          <tbody class="divide-y divide-[var(--border-subtle)]">
            <tr
              v-for="conn in filteredConnections"
              :key="conn.id"
              class="transition-colors hover:bg-[var(--bg-surface-hover)]"
            >
              <td class="px-4 py-3">
                <div class="flex items-center gap-2">
                  <span class="rounded bg-[var(--bg-subtle)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--text-muted)]">
                    {{ conn.network }}
                  </span>
                  <span class="font-mono text-[var(--text-primary)]">{{ conn.target }}</span>
                </div>
                <div class="mt-0.5 text-[11px] text-[var(--text-muted)]">{{ conn.rule }}</div>
              </td>
              <td class="px-4 py-3 text-[var(--text-secondary)]">{{ conn.proxyNode }}</td>
              <td class="tabular-nums px-4 py-3 text-right text-[var(--text-secondary)]">
                {{ formatBytes(conn.uploadBytes) }}
              </td>
              <td class="tabular-nums px-4 py-3 text-right text-[var(--text-primary)]">
                {{ formatBytes(conn.downloadBytes) }}
              </td>
              <td class="tabular-nums px-4 py-3 text-right text-[var(--text-muted)]">
                {{ connDuration(conn.startedAt) }}
              </td>
              <td class="px-3 py-3 text-right">
                <button
                  type="button"
                  class="cursor-pointer rounded p-1 text-[var(--text-muted)] hover:bg-[var(--status-error-bg)] hover:text-[var(--status-error)]"
                  title="关闭此连接"
                  @click="store.closeConnection(conn.id)"
                >
                  <X class="h-3.5 w-3.5" />
                </button>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </section>
  </div>
</template>
