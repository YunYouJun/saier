<script lang="ts" setup>
import '../styles/tokens.css'

withDefaults(defineProps<{
  active?: boolean
  disabled?: boolean
  icon?: string
  loading?: boolean
  size?: 'sm' | 'md'
  type?: 'button' | 'submit' | 'reset'
  variant?: 'default' | 'primary' | 'danger' | 'ghost'
}>(), {
  active: false,
  disabled: false,
  loading: false,
  size: 'md',
  type: 'button',
  variant: 'default',
})
</script>

<template>
  <button
    :type="type"
    class="painter-button"
    :class="[
      `painter-button--${variant}`,
      `painter-button--${size}`,
      { 'is-active': active, 'is-loading': loading },
    ]"
    :disabled="disabled || loading"
    :aria-busy="loading || undefined"
  >
    <span v-if="loading" class="painter-button__spinner" aria-hidden="true" />
    <span v-else-if="icon" :class="icon" class="painter-button__icon" aria-hidden="true" />
    <slot />
  </button>
</template>

<style scoped>
.painter-button {
  box-sizing: border-box;
  display: inline-flex;
  min-width: 0;
  height: var(--saier-control-size);
  flex: 0 0 auto;
  align-items: center;
  justify-content: center;
  gap: 6px;
  padding: 0 12px;
  border: 1px solid var(--saier-color-border, rgb(255 255 255 / 12%));
  border-radius: var(--saier-radius-control);
  background: var(--saier-color-surface, rgb(255 255 255 / 6%));
  color: var(--saier-color-text, #eeeef0);
  font-size: var(--saier-font-size-control);
  font-weight: 500;
  line-height: 1;
  white-space: nowrap;
  cursor: pointer;
}

.painter-button--sm {
  height: var(--saier-control-size-sm);
  padding: 0 8px;
  font-size: var(--saier-font-size-caption);
}

.painter-button--ghost {
  border-color: transparent;
  background: transparent;
  color: var(--saier-color-text-muted, #b1b1b8);
}

.painter-button--primary {
  border-color: var(--saier-color-accent-border, rgb(96 165 250 / 55%));
  background: var(--saier-color-accent, #2563eb);
  color: var(--saier-color-on-accent, #fff);
  font-weight: 550;
}

.painter-button--danger {
  border-color: var(--saier-color-danger-border, rgb(255 107 74 / 40%));
  background: var(--saier-color-danger-soft, #39231f);
  color: var(--saier-color-danger-text, #fda48c);
}

.painter-button:hover:not(:disabled) {
  background: var(--saier-color-surface-hover, rgb(255 255 255 / 10%));
  color: var(--saier-color-text, #eeeef0);
}

.painter-button--primary:hover:not(:disabled) {
  background: var(--saier-color-accent-hover, #1d4ed8);
  color: var(--saier-color-on-accent, #fff);
}

.painter-button--danger:hover:not(:disabled) {
  border-color: var(--saier-color-danger, #fda48c);
  background: var(--saier-color-danger-soft, #39231f);
  color: var(--saier-color-danger-text, #fda48c);
}

.painter-button.is-active {
  border-color: var(--saier-color-accent-border, rgb(96 165 250 / 55%));
  background: var(--saier-color-accent-soft, rgb(96 165 250 / 16%));
  color: var(--saier-color-accent-text, #bfdbfe);
}

.painter-button:focus-visible {
  outline: var(--saier-focus-width) solid var(--saier-color-focus, rgb(147 197 253 / 72%));
  outline-offset: 2px;
}

.painter-button:disabled {
  opacity: 0.52;
  cursor: default;
}

.painter-button.is-loading {
  cursor: wait;
}

.painter-button__icon {
  font-size: var(--saier-icon-size);
}

.painter-button__spinner {
  display: inline-block;
  width: 12px;
  height: 12px;
  border: 2px solid currentcolor;
  border-right-color: transparent;
  border-radius: 50%;
  animation: painter-button-spin 0.7s linear infinite;
}

@keyframes painter-button-spin {
  to {
    transform: rotate(360deg);
  }
}

@media (prefers-reduced-motion: reduce) {
  .painter-button__spinner {
    animation-duration: 2.4s;
  }
}
</style>
