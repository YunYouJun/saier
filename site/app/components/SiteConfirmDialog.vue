<script setup lang="ts">
import PainterButton from '@saier/vue/components/PainterButton.vue'
import PainterDialog from '@saier/vue/components/PainterDialog.vue'

defineProps<{
  cancelLabel: string
  confirmLabel: string
  message: string
  open: boolean
  title: string
}>()

const emit = defineEmits<{
  cancel: []
  confirm: []
}>()
</script>

<template>
  <PainterDialog
    :open="open"
    :title="title"
    :close-label="cancelLabel"
    size="sm"
    :close-on-backdrop="false"
    @close="emit('cancel')"
  >
    <p class="site-confirm__message">
      {{ message }}
    </p>
    <template #footer>
      <PainterButton @click="emit('cancel')">
        {{ cancelLabel }}
      </PainterButton>
      <PainterButton variant="danger" @click="emit('confirm')">
        {{ confirmLabel }}
      </PainterButton>
    </template>
  </PainterDialog>
</template>

<style scoped>
.site-confirm__message {
  margin: 0;
  color: var(--saier-color-text-muted);
  font-size: 13px;
  line-height: 1.5;
}
</style>
