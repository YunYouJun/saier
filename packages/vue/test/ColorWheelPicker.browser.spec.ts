import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { createApp, h, nextTick, ref } from 'vue'
import ColorWheelPicker from '../components/ColorWheelPicker.vue'

interface MountedPicker {
  color: { value: string }
  el: HTMLDivElement
  unmount: () => void
}

const mounted: MountedPicker[] = []

beforeEach(() => {
  window.localStorage.removeItem('saier:color-wheel-style')
})

afterEach(() => {
  for (const item of mounted.splice(0))
    item.unmount()
  window.localStorage.removeItem('saier:color-wheel-style')
})

function mountPicker(initialColor = '#ff0000', size = 184): MountedPicker {
  const color = ref(initialColor)
  const el = document.createElement('div')
  document.body.appendChild(el)

  const app = createApp(ColorWheelPicker, {
    'modelValue': color.value,
    'size': size,
    'onUpdate:modelValue': (next: string | number) => {
      color.value = String(next)
      app._instance?.proxy?.$forceUpdate()
    },
  })
  app.mount(el)

  const item: MountedPicker = {
    color,
    el,
    unmount: () => {
      app.unmount()
      el.remove()
    },
  }
  mounted.push(item)
  return item
}

function mountReactivePicker(initialColor = '#3366ff', size = 184): MountedPicker {
  const color = ref(initialColor)
  const el = document.createElement('div')
  document.body.appendChild(el)

  const app = createApp({
    setup() {
      return () => h(ColorWheelPicker, {
        'modelValue': color.value,
        size,
        'onUpdate:modelValue': (next: string | number) => {
          color.value = String(next)
        },
      })
    },
  })
  app.mount(el)

  const item: MountedPicker = {
    color,
    el,
    unmount: () => {
      app.unmount()
      el.remove()
    },
  }
  mounted.push(item)
  return item
}

describe('color wheel picker', () => {
  it('defaults to sai2 inscribed square and switches freely between styles', async () => {
    const { el } = mountPicker('#ff0000')
    await nextTick()

    const root = el.querySelector<HTMLElement>('.color-wheel-picker')
    expect(root?.dataset.wheelStyle).toBe('sai2')
    expect(el.querySelector('.color-wheel-picker__sv--inscribed')).not.toBeNull()

    el.querySelector<HTMLButtonElement>('[data-style="disc"]')!.click()
    await nextTick()
    expect(root?.dataset.wheelStyle).toBe('disc')
    expect(el.querySelector('.color-wheel-picker__disc-canvas')).not.toBeNull()
    expect(window.localStorage.getItem('saier:color-wheel-style')).toBe('disc')

    el.querySelector<HTMLButtonElement>('[data-style="classic"]')!.click()
    await nextTick()
    expect(root?.dataset.wheelStyle).toBe('classic')
    expect(el.querySelector('.color-wheel-picker__pickers')).not.toBeNull()
    expect(window.localStorage.getItem('saier:color-wheel-style')).toBe('classic')

    el.querySelector<HTMLButtonElement>('[data-style="sai2"]')!.click()
    await nextTick()
    expect(root?.dataset.wheelStyle).toBe('sai2')
  })

  it('preserves hue when picking white or black', async () => {
    const { color, el } = mountReactivePicker('#0000ff')
    await nextTick()

    const slider = el.querySelector<HTMLElement>('[role="slider"]')
    expect(slider?.getAttribute('aria-valuenow')).toBe('240')

    color.value = '#ffffff'
    await nextTick()
    expect(slider?.getAttribute('aria-valuenow')).toBe('240')

    color.value = '#000000'
    await nextTick()
    expect(slider?.getAttribute('aria-valuenow')).toBe('240')
  })

  it('clamps SV drag to pure corners and supports shift fine drag', async () => {
    const { color, el } = mountReactivePicker('#ff0000', 184)
    await nextTick()

    const unified = el.querySelector<HTMLElement>('.color-wheel-picker__unified')!
    const rect = unified.getBoundingClientRect()
    const cx = rect.left + rect.width / 2
    const cy = rect.top + rect.height / 2

    // Pointer down inside SV center -> drag far top-left -> pure white
    unified.dispatchEvent(new PointerEvent('pointerdown', {
      bubbles: true,
      clientX: cx,
      clientY: cy,
      pointerId: 1,
    }))
    window.dispatchEvent(new PointerEvent('pointermove', {
      bubbles: true,
      clientX: cx - 300,
      clientY: cy - 300,
      pointerId: 1,
    }))
    window.dispatchEvent(new PointerEvent('pointerup', {
      bubbles: true,
      clientX: cx - 300,
      clientY: cy - 300,
      pointerId: 1,
    }))
    await nextTick()
    expect(color.value).toBe('#ffffff')

    // Drag far bottom-right -> pure black
    unified.dispatchEvent(new PointerEvent('pointerdown', {
      bubbles: true,
      clientX: cx,
      clientY: cy,
      pointerId: 2,
    }))
    window.dispatchEvent(new PointerEvent('pointermove', {
      bubbles: true,
      clientX: cx + 300,
      clientY: cy + 300,
      pointerId: 2,
    }))
    window.dispatchEvent(new PointerEvent('pointerup', {
      bubbles: true,
      clientX: cx + 300,
      clientY: cy + 300,
      pointerId: 2,
    }))
    await nextTick()
    expect(color.value).toBe('#000000')

    // Shift precision drag from center (50%, 50%) should move less than full drag
    color.value = '#ff8080'
    await nextTick()
    unified.dispatchEvent(new PointerEvent('pointerdown', {
      bubbles: true,
      clientX: cx,
      clientY: cy,
      pointerId: 3,
    }))
    await nextTick()
    const midHex = color.value
    window.dispatchEvent(new PointerEvent('pointermove', {
      bubbles: true,
      clientX: cx + 20,
      clientY: cy,
      pointerId: 3,
      shiftKey: true,
    }))
    await nextTick()
    const fineHex = color.value
    window.dispatchEvent(new PointerEvent('pointermove', {
      bubbles: true,
      clientX: cx + 40,
      clientY: cy,
      pointerId: 3,
      shiftKey: false,
    }))
    window.dispatchEvent(new PointerEvent('pointerup', {
      bubbles: true,
      clientX: cx + 40,
      clientY: cy,
      pointerId: 3,
    }))
    await nextTick()
    expect(fineHex).not.toBe(midHex)
    expect(color.value).not.toBe(fineHex)
  })

  it('supports keyboard adjustment for hue and SV', async () => {
    const { el } = mountReactivePicker('#ff0000')
    await nextTick()

    const slider = el.querySelector<HTMLElement>('[role="slider"]')!
    slider.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, key: 'ArrowRight', shiftKey: true }))
    await nextTick()
    expect(slider.getAttribute('aria-valuenow')).toBe('10')

    slider.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, key: 'End' }))
    await nextTick()
    expect(slider.getAttribute('aria-valuenow')).toBe('359')

    const sv = el.querySelector<HTMLElement>('[role="group"]')!
    sv.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, key: 'ArrowDown', shiftKey: true }))
    await nextTick()
    const thumb = el.querySelector<HTMLElement>('.color-wheel-picker__sv-thumb')!
    expect(thumb.style.top).toBe('10%')
  })
})
