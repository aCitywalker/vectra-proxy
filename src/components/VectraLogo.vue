<script setup lang="ts">
withDefaults(
  defineProps<{
    size?: number
    showDot?: boolean
  }>(),
  {
    size: 26,
    showDot: false,
  },
)
</script>

<template>
  <svg
    :width="size"
    :height="size"
    viewBox="0 0 128 128"
    fill="none"
    xmlns="http://www.w3.org/2000/svg"
    class="shrink-0"
    aria-label="Vectra"
  >
    <rect width="128" height="128" rx="28" fill="#182032" />
    <path d="M30 34H50.5L64 68.5L53.8 92L30 34Z" fill="#3B6FD8" />
    <path d="M98 34H77.5L53.8 92H71.2L98 34Z" fill="#7BA6FF" />
    <circle v-if="showDot" cx="94" cy="92" r="7" fill="#34D399" />
  </svg>
</template>
