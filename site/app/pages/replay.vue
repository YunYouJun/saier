<script setup lang="ts">
import { computed } from 'vue'
import { useRoute } from '#imports'
import TrajectoryReplayViewer from '~/components/trajectory/TrajectoryReplayViewer.vue'

const route = useRoute()
const initialUrl = computed(() => {
  const value = route.query.url
  return typeof value === 'string' && value.trim() ? value.trim() : undefined
})
</script>

<template>
  <TrajectoryReplayViewer :initial-url="initialUrl" />
</template>
