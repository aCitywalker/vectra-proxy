<script setup lang="ts">
import { X, Trash2 } from 'lucide-vue-next'
import { useVectraStore } from '@/stores/useVectraStore'

const store = useVectraStore()

function levelBadgeClass(level: string) {
  if (level === 'error') return 'text-[var(--status-error)]'
  if (level === 'warning') return 'text-[var(--status-connecting)]'
  if (level === 'debug') return 'text-[var(--text-muted)]'
  return 'text-[var(--accent-text)]'
}
</script>

<template>
  <Teleport to="body">
    <Transition name="fade">
      <div
        v-if="store.logDrawerOpen"
        class="fixed inset-0 z-40 bg-black/25 backdrop-blur-[1px]"
        @click="store.logDrawerOpen = false"
      />
    </Transition>
    <Transition name="slide-right">
      <aside
        v-if="store.logDrawerOpen"
        class="fixed top-0 right-0 z-50 flex h-full w-[480px] max-w-[92vw] flex-col border-l border-[var(--border-subtle)] bg-[var(--bg-surface)] shadow-xl"
      >
        <div class="flex items-center justify-between border-b border-[var(--border-subtle)] px-5 py-3.5">
          <div class="flex items-center gap-2">
            <h3 class="text-sm font-semibold text-[var(--text-primary)]">运行日志</h3>
            <span
              v-if="store.isMockMode"
              class="rounded-full bg-[var(--bg-subtle)] px-2 py-0.5 text-[11px] text-[var(--text-muted)]"
            >
              模拟日志
            </span>
          </div>
          <div class="flex items-center gap-1">
            <button
              type="button"
              class="flex items-center gap-1 rounded-md px-2 py-1 text-xs text-[var(--text-muted)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
              @click="store.logs = []"
            >
              <Trash2 class="h-3.5 w-3.5" />
              清空
            </button>
            <button
              type="button"
              class="rounded-md p-1 text-[var(--text-muted)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
              @click="store.logDrawerOpen = false"
            >
              <X class="h-4 w-4" />
            </button>
          </div>
        </div>

        <div class="flex-1 overflow-y-auto px-4 py-3 font-mono text-xs">
          <div
            v-if="store.logs.length === 0"
            class="py-12 text-center font-sans text-xs text-[var(--text-muted)]"
          >
            暂无日志记录
          </div>
          <div
            v-for="entry in store.logs"
            :key="entry.id"
            class="flex gap-2.5 border-b border-[var(--border-subtle)]/60 py-2 leading-relaxed last:border-b-0"
          >
            <span class="tabular-nums shrink-0 text-[var(--text-muted)]">{{ entry.timestamp }}</span>
            <span class="w-11 shrink-0 uppercase font-medium" :class="levelBadgeClass(entry.level)">
              {{ entry.level }}
            </span>
            <span class="break-all text-[var(--text-secondary)]">{{ entry.message }}</span>
          </div>
        </div>
      </aside>
    </Transition>
  </Teleport>
</template>

<style scoped>
.fade-enter-active,
.fade-leave-active {
  transition: opacity 0.16s ease;
}
.fade-enter-from,
.fade-leave-to {
  opacity: 0;
}
.slide-right-enter-active,
.slide-right-leave-active {
  transition: transform 0.2s cubic-bezier(0.22, 1, 0.36, 1);
}
.slide-right-enter-from,
.slide-right-leave-to {
  transform: translateX(100%);
}
</style>
