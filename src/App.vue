<script setup lang="ts">
import { onMounted } from 'vue'
import AppShell from '@/layouts/AppShell.vue'
import { useVectraStore } from '@/stores/useVectraStore'

const store = useVectraStore()

onMounted(() => {
  void store.initialize()
})
</script>

<template>
  <AppShell>
    <RouterView />
  </AppShell>
</template>
