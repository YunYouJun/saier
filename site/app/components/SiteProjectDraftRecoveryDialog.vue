<script setup lang="ts">
import PainterButton from '@saier/vue/components/PainterButton.vue'
import PainterDialog from '@saier/vue/components/PainterDialog.vue'
import PainterIconButton from '@saier/vue/components/PainterIconButton.vue'

interface SiteProjectDraftRecoveryLabels {
  close: string
  discard: string
  file: string
  message: string
  restore: string
  size: string
  title: string
  updatedAt: string
}

interface SiteProjectDraftRecoveryMeta {
  name: string
  size: string
  updatedAt: string
}

defineProps<{
  labels: SiteProjectDraftRecoveryLabels
  meta?: SiteProjectDraftRecoveryMeta
  open: boolean
}>()

const emit = defineEmits<{
  discard: []
  restore: []
}>()
</script>

<template>
  <PainterDialog
    :open="Boolean(open && meta)"
    :aria-label="labels.title"
    :close-label="labels.close"
    :show-header="false"
    :close-on-backdrop="false"
    size="md"
    panel-class="site-draft-recovery__panel"
    body-class="site-draft-recovery__body"
    @close="emit('discard')"
  >
    <template v-if="meta">
      <header class="site-draft-recovery__header">
        <span class="site-draft-recovery__mark" aria-hidden="true">
          <span class="i-ph-clock-counter-clockwise" />
        </span>
        <div class="site-draft-recovery__heading">
          <h2>{{ labels.title }}</h2>
          <p>{{ labels.message }}</p>
        </div>
        <PainterIconButton size="sm" :title="labels.close" icon="i-ph-x" @click="emit('discard')" />
      </header>

      <dl class="site-draft-recovery__meta">
        <div>
          <dt>{{ labels.file }}</dt>
          <dd>{{ meta.name }}</dd>
        </div>
        <div>
          <dt>{{ labels.size }}</dt>
          <dd>{{ meta.size }}</dd>
        </div>
        <div>
          <dt>{{ labels.updatedAt }}</dt>
          <dd>{{ meta.updatedAt }}</dd>
        </div>
      </dl>
    </template>

    <template #footer>
      <PainterButton @click="emit('discard')">
        {{ labels.discard }}
      </PainterButton>
      <PainterButton variant="primary" @click="emit('restore')">
        {{ labels.restore }}
      </PainterButton>
    </template>
  </PainterDialog>
</template>

<style scoped>
:deep(.site-draft-recovery__panel) {
  width: min(440px, calc(100vw - 28px));
  border-color: var(--saier-color-accent-border);
}

:deep(.site-draft-recovery__body) {
  display: grid;
  gap: 14px;
}

.site-draft-recovery__header {
  display: grid;
  min-width: 0;
  grid-template-columns: 34px minmax(0, 1fr) 28px;
  align-items: start;
  gap: 10px;
}

.site-draft-recovery__mark {
  display: grid;
  width: 34px;
  height: 34px;
  place-items: center;
  border: 1px solid var(--saier-color-accent-border);
  border-radius: 7px;
  background: var(--saier-color-accent-soft);
  color: var(--saier-color-accent-text);
  font-size: 18px;
}

.site-draft-recovery__heading {
  display: grid;
  min-width: 0;
  gap: 4px;
}

.site-draft-recovery__heading h2,
.site-draft-recovery__heading p,
.site-draft-recovery__meta,
.site-draft-recovery__meta dd {
  margin: 0;
}

.site-draft-recovery__heading h2 {
  font-size: 15px;
  font-weight: 700;
  line-height: 1.25;
}

.site-draft-recovery__heading p {
  color: var(--saier-color-text-muted);
  font-size: 13px;
  line-height: 1.5;
}

.site-draft-recovery__meta {
  display: grid;
  gap: 8px;
  border: 1px solid var(--saier-color-border);
  border-radius: 7px;
  background: var(--saier-color-surface);
  padding: 10px;
}

.site-draft-recovery__meta div {
  display: grid;
  grid-template-columns: 84px minmax(0, 1fr);
  gap: 10px;
}

.site-draft-recovery__meta dt {
  color: var(--saier-color-text-subtle);
  font-size: 11px;
}

.site-draft-recovery__meta dd {
  min-width: 0;
  overflow: hidden;
  color: var(--saier-color-text);
  font-size: 12px;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
