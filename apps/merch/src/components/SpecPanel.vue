<script setup lang="ts">
import type { PrintTemplateSpec } from '@saier/print'
import { BUILTIN_PRINT_TEMPLATES } from '@saier/print'
import { computed } from 'vue'
import { useWorkshop } from '../workshop'
import MeasureField from './MeasureField.vue'

const ws = useWorkshop()
const spec = computed(() => ws.spec)
const safeMax = computed(() => Math.min(200, Math.min(spec.value.trim_width_mm, spec.value.trim_height_mm) * 0.45))

function resize(patch: Partial<PrintTemplateSpec>): void {
  ws.changeSpec(patch)
}

function reset(): void {
  const template = BUILTIN_PRINT_TEMPLATES.find(p => p.spec.id === ws.spec.id)!
  const { visible, show_trim_mask } = ws.spec
  ws.edit({ spec: { ...template.spec, visible, show_trim_mask } })
}
</script>

<template>
  <section class="properties spec-panel">
    <div class="section-heading">
      <h2>制品规格</h2>
      <button class="icon-button" title="重置制品规格" aria-label="重置制品规格" @click="reset">
        <span class="i-ph-arrow-counter-clockwise" />
      </button>
    </div>
    <div class="measure-grid">
      <MeasureField
        v-if="spec.shape === 'circle'" class="wide" label="成品直径" :min="5" :max="2000"
        :value="spec.trim_width_mm" @change="resize({ trim_width_mm: $event, trim_height_mm: $event })"
      />
      <template v-else>
        <MeasureField
          :label="spec.spine_width_mm ? '单页宽度' : '成品宽度'" :min="5" :max="2000"
          :value="spec.trim_width_mm" @change="resize({ trim_width_mm: $event })"
        />
        <MeasureField label="成品高度" :min="5" :max="2000" :value="spec.trim_height_mm" @change="resize({ trim_height_mm: $event })" />
      </template>
      <MeasureField label="出血" :max="100" :value="spec.bleed_mm" @change="resize({ bleed_mm: $event })" />
      <MeasureField label="安全边距" :max="safeMax" :value="spec.safe_margin_mm" @change="resize({ safe_margin_mm: $event })" />
      <MeasureField v-if="spec.spine_width_mm" label="书脊宽度" :min="0.5" :max="200" :value="spec.spine_width_mm" @change="resize({ spine_width_mm: $event })" />
      <MeasureField v-if="spec.shape === 'rounded_rect'" label="圆角半径" :max="Math.min(500, spec.trim_width_mm / 2, spec.trim_height_mm / 2)" :value="spec.corner_radius_mm" @change="resize({ corner_radius_mm: $event })" />
      <MeasureField v-if="spec.safe_margin_bottom_mm != null" label="底部安全边距" :max="Math.min(200, spec.trim_height_mm * 0.45)" :value="spec.safe_margin_bottom_mm" @change="resize({ safe_margin_bottom_mm: $event })" />
      <template v-if="spec.standee_slot_mm">
        <MeasureField
          label="插槽宽度" :min="1" :max="Math.min(200, spec.trim_width_mm)" :value="spec.standee_slot_mm.width_mm"
          @change="resize({ standee_slot_mm: { ...spec.standee_slot_mm!, width_mm: $event } })"
        />
        <MeasureField
          label="插槽高度" :min="0.5" :max="Math.min(100, spec.trim_height_mm)" :value="spec.standee_slot_mm.height_mm"
          @change="resize({ standee_slot_mm: { ...spec.standee_slot_mm!, height_mm: $event } })"
        />
      </template>
      <template v-if="spec.punch_hole_mm">
        <MeasureField
          label="挂孔直径" :min="0.5" :max="Math.min(100, spec.trim_width_mm)" :value="spec.punch_hole_mm.diameter_mm"
          @change="resize({ punch_hole_mm: { ...spec.punch_hole_mm!, diameter_mm: $event } })"
        />
        <MeasureField
          label="孔心距顶" :max="Math.min(200, spec.trim_height_mm / 2)" :value="spec.punch_hole_mm.offset_top_mm"
          @change="resize({ punch_hole_mm: { ...spec.punch_hole_mm!, offset_top_mm: $event } })"
        />
      </template>
      <label class="measure dpi">
        <span class="field-label">分辨率</span>
        <span class="select-box">
          <select :value="spec.dpi" aria-label="分辨率" @change="resize({ dpi: Number(($event.target as HTMLSelectElement).value) })">
            <option v-for="dpi in [72, 150, 300, 350, 600, 1200]" :key="dpi" :value="dpi">{{ dpi }} DPI</option>
          </select>
          <span class="i-ph-caret-down" />
        </span>
      </label>
    </div>
  </section>
</template>
