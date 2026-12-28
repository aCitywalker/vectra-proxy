<script setup lang="ts">
import { useVectraStore } from '@/stores/useVectraStore'

const store = useVectraStore()

function dotColor(tone: string) {
  if (tone === 'success') return 'bg-[var(--status-connected)]'
  if (tone === 'warning') return 'bg-[var(--status-connecting)]'
  if (tone === 'error') return 'bg-[var(--status-error)]'
  return 'bg-[var(--accent)]'
}
</script>

<template>
  <div class="pointer-events-none fixed right-5 bottom-5 z-50 flex flex-col gap-2">
    <TransitionGroup name="toast">
      <div
        v-for="toast in store.toasts"
        :key="toast.id"
        class="pointer-events-auto flex items-center gap-2.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3.5 py-2.5 text-xs text-[var(--text-primary)] shadow-md"
      >
        <span class="h-2 w-2 shrink-0 rounded-full" :class="dotColor(toast.tone)" />
        <span>{{ toast.text }}</span>
      </div>
    </TransitionGroup>
  </div>
</template>

<style scoped>
.toast-enter-active,
.toast-leave-active {
  transition: all 0.18s ease;
}
.toast-enter-from,
.toast-leave-to {
  opacity: 0;
  transform: translateY(6px);
}
</style>
