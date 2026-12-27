<script setup lang="ts">
import type { Design } from '../workshop'
import { buildPrintTemplateGeometry, printTemplatePixelSize } from '@saier/print'
import { computed, shallowRef, useTemplateRef, watchPostEffect } from 'vue'
import { guides, renderSheet } from '../render'

const props = defineProps<{ design: Design, automatic: boolean }>()
const preview = useTemplateRef('preview')
const failed = shallowRef(false)
const lines = computed(() => {
  const { spec } = props.design
  const geometry = buildPrintTemplateGeometry(spec, printTemplatePixelSize(spec))
  const roles = new Set<keyof typeof guides>(geometry.guides.map(g => g.role))
  if (props.automatic)
    roles.add('contour')
  return [...roles].map(role => guides[role])
})

watchPostEffect(() => {
  if (!preview.value)
    return
  const { spec } = props.design
  const [w, h] = printTemplatePixelSize(spec)
  const k = 540 / Math.max(w, h)
  // Show the actual guides regardless of the editor's temporary visibility toggles.
  try {
    renderSheet(preview.value, {
      ...props.design,
      spec: { ...spec, visible: true, show_trim_mask: true },
      hidden: [],
    }, 'preview', [w * k, h * k], 2)
    failed.value = false
  }
  catch {
    failed.value = true
  }
})
</script>

<template>
  <div class="proof">
    <div class="sheet">
      <canvas v-show="!failed" ref="preview" aria-label="印前检查参考线预览" />
      <small v-if="failed">暂时无法预览</small>
    </div>
    <div class="legend">
      <span v-for="line in lines" :key="line.label">
        <svg width="17" height="6" aria-hidden="true">
          <path d="M0 3H17" :stroke="line.color" stroke-width="2" :stroke-dasharray="line.dash.join(' ')" />
        </svg>
        {{ line.label }}
      </span>
    </div>
  </div>
</template>

<style scoped>
.proof {
  display: grid;
  gap: 14px;
  align-content: center;
  min-width: 0;
}
.sheet {
  display: grid;
  place-items: center;
  grid-template: 100% / 100%;
  background: var(--saier-color-workspace);
  border: 1px solid var(--saier-color-border);
  border-radius: 14px;
  padding: 18px;
  aspect-ratio: 1 / 1.08;
}
.sheet canvas {
  max-width: 100%;
  max-height: 100%;
  filter: drop-shadow(0 3px 7px rgb(var(--saier-color-shade) / 20%));
}
.legend {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 6px 12px;
  font-size: var(--saier-font-size-caption);
  color: var(--saier-color-text-muted);
}
.legend span {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}
@media (max-width: 660px) {
  .proof {
    grid-template-columns: min(30vw, 118px) 1fr;
    align-items: center;
    margin-bottom: 8px;
  }
  .sheet {
    aspect-ratio: 1;
    padding: 7px;
  }
  .legend {
    justify-content: start;
    gap: 6px 9px;
  }
}
@media (max-height: 520px) and (min-width: 500px) {
  .proof {
    position: sticky;
    top: 0;
    align-self: start;
    grid-template-columns: minmax(0, 1fr);
    gap: 7px;
    margin: 0;
  }
  .sheet {
    justify-self: center;
    width: min(100%, clamp(68px, 90dvh - 215px, 200px));
    aspect-ratio: 1;
    padding: 6px;
  }
  .legend {
    justify-content: center;
    gap: 3px 7px;
  }
}
</style>
