import type { ComputedRef, Ref, ShallowRef } from 'vue'
import { computed, shallowRef, watch } from 'vue'

/**
 * Track whether a horizontal scroll container still has hidden content to its
 * right edge, matching `docs/design/ui-guidelines.md#scroll-edge-fade`.
 */
export function useScrollEdgeFade(
  containerRef: Readonly<Ref<HTMLElement | null | undefined> | ShallowRef<HTMLElement | null | undefined>>,
): ComputedRef<boolean> {
  const canScrollRight = shallowRef(false)

  watch(containerRef, (element, _previous, onCleanup) => {
    if (!element) {
      canScrollRight.value = false
      return
    }

    const updateOverflow = (): void => {
      canScrollRight.value = element.scrollWidth - element.clientWidth - element.scrollLeft > 1
    }

    const observer = typeof ResizeObserver !== 'undefined'
      ? new ResizeObserver(updateOverflow)
      : undefined
    observer?.observe(element)
    for (const child of element.children)
      observer?.observe(child)

    element.addEventListener('scroll', updateOverflow, { passive: true })
    updateOverflow()

    onCleanup(() => {
      observer?.disconnect()
      element.removeEventListener('scroll', updateOverflow)
    })
  }, { immediate: true, flush: 'post' })

  return computed(() => canScrollRight.value)
}
