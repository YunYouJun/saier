<script setup lang="ts">
import type { Action } from '../../motion/model'
import { actions } from '../../motion/model'
import MotionGlyph from './MotionGlyph.vue'

defineProps<{
  action: Action
}>()

const emit = defineEmits<{
  select: [action: Action]
}>()
</script>

<template>
  <div class="motion-modes" role="group" aria-label="试玩动效">
    <button
      v-for="item in actions"
      :key="item.id"
      type="button"
      class="motion-mode"
      :data-action="item.id"
      :aria-pressed="action === item.id"
      @click="emit('select', item.id)"
    >
      <span class="motion-glyph" aria-hidden="true">
        <MotionGlyph :name="item.id" />
      </span>
      <span class="motion-label">{{ item.label }}</span>
    </button>
  </div>
</template>

<style scoped>
.motion-modes {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  width: 100%;
  padding: 3px;
  background: var(--saier-color-panel);
  border: 1px solid var(--saier-color-border-control);
  border-radius: 12px;
  box-shadow:
    inset 0 1px 0 var(--motion-card-glow),
    var(--saier-shadow-control);
}
.motion-mode {
  --divider: 1px dashed var(--saier-color-border-control);
  --glyph-tilt: -6deg;
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: var(--motion-label-gap, 6px);
  /* Two square rows plus the slim featured row share the height of the former 2×2 grid. */
  min-height: max(44px, calc(var(--motion-cell, 90px) * 0.78));
  border-radius: 9px;
  color: var(--saier-color-text);
  font-weight: 600;
  font-size: var(--motion-caption, 14px);
  line-height: 1.25;
  white-space: nowrap;
}
.motion-mode[data-action='peel'] {
  --motion-accent: var(--motion-peel);
}
.motion-mode[data-action='open'] {
  --motion-accent: var(--motion-open);
  --glyph-tilt: 5deg;
}
.motion-mode[data-action='tear'] {
  --motion-accent: var(--motion-tear);
}
.motion-mode[data-action='swing'] {
  --motion-accent: var(--motion-swing);
  --glyph-tilt: 7deg;
}
/* The fifth, featured mode spans the full row as a compact horizontal ticket. */
.motion-mode[data-action='shaker'] {
  --motion-accent: var(--motion-shaker);
  --glyph-tilt: -9deg;
  grid-column: 1 / -1;
  flex-direction: row;
  gap: 10px;
  min-height: max(44px, calc(var(--motion-cell, 90px) * 0.44));
}
.motion-mode[data-action='shaker'] .motion-glyph {
  width: calc(var(--motion-symbol, 37px) * 0.86);
}
.motion-mode:nth-child(even)::before,
.motion-mode:nth-child(n + 3)::after {
  content: '';
  position: absolute;
  pointer-events: none;
}
.motion-mode:nth-child(even)::before {
  inset: 6px auto 6px 0;
  border-left: var(--divider);
}
.motion-mode:nth-child(n + 3)::after {
  inset: 0 6px auto;
  border-top: var(--divider);
}
.motion-mode[aria-pressed='true'] {
  --divider: none;
  z-index: 1;
  background: linear-gradient(
    180deg,
    color-mix(in srgb, var(--motion-accent) var(--motion-tint-mix), var(--saier-color-panel)),
    color-mix(in srgb, var(--motion-accent) calc(var(--motion-tint-mix) * 0.68), var(--saier-color-panel))
  );
  box-shadow:
    inset 0 1px 0 var(--motion-card-glow),
    inset 0 0 0 1.5px var(--saier-color-selected-text),
    0 2px 8px -3px color-mix(in srgb, var(--saier-color-selected-text) 28%, transparent);
  font-weight: 700;
}
.motion-mode:focus-visible {
  z-index: 2;
}
.motion-glyph {
  width: var(--motion-symbol, 37px);
  aspect-ratio: 1;
}
.motion-label {
  position: relative;
  isolation: isolate;
}
.motion-mode[aria-pressed='true'] .motion-label::before {
  content: '';
  position: absolute;
  inset: auto -4px 0;
  height: 6px;
  z-index: -1;
  border-radius: 999px;
  background-color: color-mix(in srgb, var(--motion-accent) var(--motion-highlight-mix), transparent);
}
@media (prefers-reduced-motion: no-preference) {
  .motion-glyph {
    transition: transform 180ms cubic-bezier(0.22, 1, 0.36, 1);
  }
  @media (hover: hover) and (pointer: fine) {
    .motion-mode:not([aria-pressed='true']):hover {
      background-color: color-mix(in srgb, var(--motion-accent) 12%, var(--saier-color-panel));
    }
    .motion-mode:hover .motion-glyph {
      transform: translateY(-2px) rotate(var(--glyph-tilt));
    }
  }
  .motion-mode:active .motion-glyph {
    transform: translateY(1px) scale(0.95);
  }
}
@container player (max-height: 262px) {
  .motion-modes {
    grid-template-columns: repeat(5, minmax(0, 1fr));
  }
  .motion-mode:nth-child(n + 3)::after {
    display: none;
  }
  .motion-mode {
    min-height: max(44px, var(--motion-cell, 90px));
  }
  .motion-mode:nth-child(n + 2)::before {
    content: '';
    position: absolute;
    inset: 6px auto 6px 0;
    border-left: var(--divider);
  }
  .motion-mode[data-action='shaker'] {
    grid-column: auto;
    flex-direction: column;
    gap: var(--motion-label-gap, 6px);
    min-height: max(44px, var(--motion-cell, 90px));
  }
  .motion-mode[data-action='shaker'] .motion-glyph {
    width: var(--motion-symbol, 37px);
  }
}
@container player (max-height: 152px) {
  .motion-mode,
  .motion-mode[data-action='shaker'] {
    min-height: 44px;
  }
  .motion-glyph {
    display: none;
  }
}
@media (forced-colors: active) {
  .motion-mode[aria-pressed='true'] .motion-label::before {
    display: none;
  }
}
</style>
