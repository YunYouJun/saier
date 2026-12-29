<script setup lang="ts">
import type { PrintGuideRole } from '@saier/print'
import { buildPrintTemplateGeometry, specAllowsAlphaDieCut } from '@saier/print'
import { computed } from 'vue'
import { guides } from '../render'
import { useWorkshop } from '../workshop'

const ws = useWorkshop()
const roles = computed(() => new Set(buildPrintTemplateGeometry(ws.spec, ws.pixels).guides.map(g => g.role)))

function toggle(role: PrintGuideRole): void {
  const current = ws.design.hidden
  ws.edit({ hidden: current.includes(role) ? current.filter(r => r !== role) : [...current, role] })
}
</script>

<template>
  <section class="properties guides-panel">
    <div class="section-heading">
      <h2>参考线</h2>
      <button class="switch" role="switch" aria-label="显示参考线" :aria-checked="ws.spec.visible" @click="ws.changeSpec({ visible: !ws.spec.visible })" />
    </div>
    <button
      v-for="role in roles" :key="role" class="guide-row" :disabled="!ws.spec.visible"
      :aria-pressed="!ws.design.hidden.includes(role)" @click="toggle(role)"
    >
      <svg width="42" height="6" aria-hidden="true">
        <path d="M 0 3 H 42" :stroke="guides[role].color" stroke-width="2" :stroke-dasharray="guides[role].dash.join(' ')" />
      </svg>
      {{ guides[role].label }}
      <span :class="ws.design.hidden.includes(role) || !ws.spec.visible ? 'i-ph-eye-slash' : 'i-ph-eye'" />
    </button>
    <div v-if="specAllowsAlphaDieCut(ws.spec)" class="switch-row">
      <span title="根据透明像素提取外轮廓">自动刀模边</span>
      <button class="switch" role="switch" aria-label="自动刀模边" :aria-checked="ws.design.dieCut" @click="ws.edit({ dieCut: !ws.design.dieCut })" />
    </div>
    <div class="switch-row">
      <h2>成品遮罩</h2>
      <button class="switch" role="switch" aria-label="成品遮罩" :aria-checked="ws.spec.show_trim_mask" @click="ws.changeSpec({ show_trim_mask: !ws.spec.show_trim_mask })" />
    </div>
  </section>
</template>
