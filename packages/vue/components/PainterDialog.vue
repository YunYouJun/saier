<script lang="ts" setup>
import { nextTick, shallowRef, useTemplateRef, watch } from 'vue'
import PainterIconButton from './PainterIconButton.vue'
import '../styles/tokens.css'

const props = withDefaults(defineProps<{
  open: boolean
  title?: string
  ariaLabel?: string
  closeLabel?: string
  size?: 'sm' | 'md' | 'lg' | 'xl'
  closeOnBackdrop?: boolean
  closeOnEscape?: boolean
  autoFocusClose?: boolean
  showHeader?: boolean
  showCloseButton?: boolean
  panelClass?: string | Record<string, boolean> | Array<string | Record<string, boolean>>
  overlayClass?: string | Record<string, boolean> | Array<string | Record<string, boolean>>
  bodyClass?: string | Record<string, boolean> | Array<string | Record<string, boolean>>
  footerClass?: string | Record<string, boolean> | Array<string | Record<string, boolean>>
  teleport?: boolean
}>(), {
  closeLabel: 'Close',
  size: 'md',
  closeOnBackdrop: true,
  closeOnEscape: true,
  autoFocusClose: true,
  showHeader: true,
  showCloseButton: true,
  teleport: false,
})

const emit = defineEmits<{
  close: []
}>()

const closeButtonRef = useTemplateRef<InstanceType<typeof PainterIconButton>>('closeButton')
const fallbackCloseActive = shallowRef(false)
let returnFocus: HTMLElement | null = null

watch(
  () => props.open,
  async (isOpen) => {
    if (isOpen) {
      if (props.autoFocusClose && typeof document !== 'undefined') {
        returnFocus = document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null
        await nextTick()
        const el = closeButtonRef.value?.$el as HTMLElement | undefined
        if (el && typeof el.focus === 'function') {
          el.focus()
          fallbackCloseActive.value = true
        }
      }
      return
    }

    if (fallbackCloseActive.value && returnFocus && typeof returnFocus.focus === 'function') {
      returnFocus.focus()
    }
    returnFocus = null
    fallbackCloseActive.value = false
  },
  { immediate: true },
)

function handleBackdropClick(): void {
  if (props.closeOnBackdrop)
    emit('close')
}

function handleEscape(): void {
  if (props.closeOnEscape)
    emit('close')
}
</script>

<template>
  <Teleport to="body" :disabled="!teleport">
    <div
      v-if="open"
      class="painter-dialog-overlay"
      :class="overlayClass"
      role="dialog"
      aria-modal="true"
      :aria-label="ariaLabel ?? title"
      @click.self="handleBackdropClick"
      @keydown.esc.stop.prevent="handleEscape"
    >
      <section
        class="painter-dialog-panel"
        :class="[`painter-dialog-panel--${size}`, panelClass]"
      >
        <slot v-if="$slots.header" name="header" />
        <header v-else-if="showHeader" class="painter-dialog__header">
          <h2 class="painter-dialog__title">
            {{ title }}
          </h2>
          <div class="painter-dialog__header-actions">
            <slot name="header-actions" />
            <PainterIconButton
              v-if="showCloseButton"
              ref="closeButton"
              size="sm"
              class="painter-dialog__close"
              :title="closeLabel"
              icon="i-ph-x"
              @click="emit('close')"
            />
          </div>
        </header>

        <div class="painter-dialog__body" :class="bodyClass">
          <slot />
        </div>

        <footer v-if="$slots.footer" class="painter-dialog__footer" :class="footerClass">
          <slot name="footer" />
        </footer>
      </section>
    </div>
  </Teleport>
</template>

<style scoped>
.painter-dialog-overlay {
  box-sizing: border-box;
  position: fixed;
  z-index: var(--saier-z-dialog, 70);
  inset: 0;
  display: grid;
  place-items: center;
  overflow: auto;
  padding: 14px;
  background: var(--saier-color-scrim, rgb(0 0 0 / 42%));
}

.painter-dialog-panel {
  box-sizing: border-box;
  position: relative;
  display: flex;
  flex-direction: column;
  width: min(460px, calc(100vw - 28px));
  max-height: var(--saier-dialog-max-height, min(680px, calc(100dvh - 28px)));
  min-height: 0;
  overflow: hidden;
  border: 1px solid var(--saier-color-border, rgb(255 255 255 / 12%));
  border-radius: var(--saier-radius-dialog, 10px);
  background: var(--saier-color-panel-raised, #343437);
  box-shadow: var(--saier-shadow-dialog, 0 24px 70px rgb(0 0 0 / 42%));
  color: var(--saier-color-text, #eeeef0);
}

.painter-dialog-panel--sm {
  width: min(380px, calc(100vw - 28px));
}

.painter-dialog-panel--md {
  width: min(460px, calc(100vw - 28px));
}

.painter-dialog-panel--lg {
  width: min(720px, calc(100vw - 28px));
}

.painter-dialog-panel--xl {
  width: min(920px, calc(100vw - 28px));
}

.painter-dialog__header {
  display: flex;
  flex: 0 0 auto;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  min-height: var(--saier-panel-header-height, 32px);
  padding: 10px 14px;
  border-bottom: 1px solid var(--saier-color-border, rgb(255 255 255 / 12%));
}

.painter-dialog__title {
  margin: 0;
  min-width: 0;
  overflow: hidden;
  font-size: 15px;
  font-weight: 700;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.painter-dialog__header-actions {
  display: inline-flex;
  flex: 0 0 auto;
  align-items: center;
  gap: 6px;
}

.painter-dialog__body {
  flex: 1 1 auto;
  min-height: 0;
  overflow: auto;
  padding: 14px;
}

.painter-dialog__footer {
  display: flex;
  flex: 0 0 auto;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  padding: 10px 14px;
  border-top: 1px solid var(--saier-color-border, rgb(255 255 255 / 12%));
}
</style>
