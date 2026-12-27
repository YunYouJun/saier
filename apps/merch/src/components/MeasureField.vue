<script setup lang="ts">
const props = withDefaults(defineProps<{
  label: string
  value: number
  min?: number
  max: number
  unit?: string
}>(), { min: 0, unit: 'mm' })
const emit = defineEmits<{ change: [number] }>()

function commit(event: Event): void {
  const input = event.target as HTMLInputElement
  const n = input.valueAsNumber
  const next = Number.isFinite(n) ? Math.min(props.max, Math.max(props.min, n)) : props.value
  input.value = String(next)
  if (next !== props.value)
    emit('change', next)
}
</script>

<template>
  <label class="measure">
    <span class="field-label">{{ label }}</span>
    <span class="number-box">
      <input
        type="number" :value="value" :min="min" :max="max" step="any" inputmode="decimal"
        :aria-label="label" @change="commit" @keydown.enter="($event.target as HTMLInputElement).blur()"
        @keydown.esc="($event.target as HTMLInputElement).value = String(value)"
      >
      <span>{{ unit }}</span>
    </span>
  </label>
</template>
