<script setup lang="ts">
defineProps<{
  modelValue: boolean
  disabled?: boolean
}>()

const emit = defineEmits<{
  'update:modelValue': [value: boolean]
}>()
</script>

<template>
  <button
    type="button"
    role="switch"
    :aria-checked="modelValue"
    :disabled="disabled"
    class="relative inline-flex h-5 w-9 shrink-0 items-center rounded-full border transition-colors duration-150 focus:outline-none"
    :class="[
      disabled ? 'cursor-not-allowed opacity-45' : 'cursor-pointer',
      modelValue
        ? 'border-transparent bg-[var(--accent)]'
        : 'border-[var(--border-strong)] bg-[var(--bg-subtle)]',
    ]"
    @click="!disabled && emit('update:modelValue', !modelValue)"
  >
    <span
      class="inline-block h-3.5 w-3.5 rounded-full bg-white shadow-xs transition-transform duration-150"
      :class="modelValue ? 'translate-x-[18px]' : 'translate-x-[2px]'"
    />
  </button>
</template>
