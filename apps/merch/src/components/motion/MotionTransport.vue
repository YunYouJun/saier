<script setup lang="ts">
import type { Action } from '../../motion/model'
import { computed } from 'vue'
import { fps, isPendulum, seconds } from '../../motion/model'

const props = defineProps<{
  playing: boolean
  sound: boolean
  disabled: boolean
  action: Action
  amount: number
  time: number | null
}>()
const emit = defineEmits<{ play: [], mute: [], reset: [], scrub: [time: number], seek: [percent: number] }>()

const slider = computed(() => {
  if (props.time !== null) {
    const label = props.time.toFixed(1)
    return {
      name: '播放进度',
      min: 0,
      max: fps * seconds,
      value: Math.round(props.time * fps),
      text: `${label} s`,
      description: `${label} 秒，共 ${seconds} 秒`,
    }
  }
  const text = `${props.amount}%`
  return {
    name: props.action === 'shaker' ? '摇摇乐摆幅' : props.action === 'swing' ? '挂件摆幅' : '互动进度',
    min: isPendulum(props.action) ? -100 : 0,
    max: 100,
    value: props.amount,
    text,
    description: text,
  }
})
const meter = computed(() => {
  const { value, min, max } = slider.value
  return `${(value - min) / (max - min) * 100}%`
})

function adjust(event: Event): void {
  const target = event.target as HTMLInputElement
  if (props.time === null)
    emit('seek', target.valueAsNumber)
  else
    emit('scrub', target.valueAsNumber / fps)
}
</script>

<template>
  <div class="motion-controls">
    <button
      class="icon-button play" :data-playing="playing" :disabled="disabled" :aria-label="playing ? '暂停演示' : '播放演示'"
      :title="playing ? '暂停演示' : '播放演示'" @click="emit('play')"
    >
      <span :class="playing ? 'i-ph-pause-fill' : 'i-ph-play-fill'" />
      <span class="play-label">{{ playing ? '暂停' : '播放' }}</span>
    </button>
    <button class="icon-button" :disabled="disabled" aria-label="复位" title="复位" @click="emit('reset')">
      <span class="i-ph-arrow-counter-clockwise" />
    </button>
    <input
      type="range" :disabled="disabled" :aria-label="slider.name" :aria-valuetext="slider.description"
      :min="slider.min" :max="slider.max" :value="slider.value" :style="{ '--progress': meter }" @input="adjust"
    >
    <span class="readout" aria-hidden="true">{{ slider.text }}</span>
    <button
      class="icon-button audio" :disabled="disabled" :aria-pressed="sound" aria-label="音效与触感"
      title="音效与触感，导出时包含音效" @click="emit('mute')"
    >
      <span :class="sound ? 'i-ph-speaker-high' : 'i-ph-speaker-slash'" />
    </button>
  </div>
</template>

<style scoped>
.motion-controls {
  display: flex;
  align-items: center;
  gap: 3px;
  min-width: 0;
  font-size: 14px;
}
.icon-button {
  min-width: 44px;
  min-height: 44px;
}
.play {
  font-weight: 650;
  gap: 4px;
  padding-inline: 10px 12px;
  border-radius: 10px;
  background: var(--saier-color-surface);
  border: 1px solid var(--saier-color-border);
  color: var(--saier-color-text);
}
.play[data-playing='true'] {
  background: var(--saier-color-active);
  border-color: color-mix(in srgb, var(--saier-color-accent) 36%, transparent);
  color: var(--saier-color-selected-text);
}
.play [class*='i-ph-'] {
  font-size: 15px;
}
.audio {
  font-size: 19px;
}
.audio[aria-pressed='true'] {
  color: var(--saier-color-selected-text);
  background: var(--saier-color-active);
}
.motion-controls input {
  height: 44px;
  flex: 1;
  margin-inline: 3px;
  background-size: 100% 5px;
}
input[type='range']::-webkit-slider-thumb {
  background: var(--saier-color-accent);
  border: 2px solid var(--saier-color-panel);
  box-shadow:
    0 0 0 1px var(--saier-color-accent),
    0 2px 5px rgb(var(--saier-color-shade) / 18%);
  width: 15px;
  height: 15px;
}
input[type='range']::-moz-range-thumb {
  background: var(--saier-color-accent);
  border: 2px solid var(--saier-color-panel);
  box-shadow:
    0 0 0 1px var(--saier-color-accent),
    0 2px 5px rgb(var(--saier-color-shade) / 18%);
}
@media (prefers-reduced-motion: no-preference) {
  input[type='range']::-webkit-slider-thumb {
    transition: transform 140ms cubic-bezier(0.22, 1, 0.36, 1);
  }
  input[type='range']:hover:enabled::-webkit-slider-thumb,
  input[type='range']:active:enabled::-webkit-slider-thumb {
    transform: scale(1.16);
  }
}
.readout {
  width: 42px;
  text-align: right;
  color: var(--saier-color-text-muted);
  white-space: nowrap;
  font-size: 12px;
  font-weight: 600;
}
@container player (max-height: 152px) or (max-width: 250px) {
  .play-label,
  .readout {
    display: none;
  }
  .play {
    padding-inline: 0;
    width: 44px;
  }
}
</style>
