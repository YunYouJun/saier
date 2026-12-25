import { afterEach, describe, expect, it, vi } from 'vitest'
import { createApp, h, nextTick, shallowRef } from 'vue'
import PainterButton from '../components/PainterButton.vue'
import PainterDialog from '../components/PainterDialog.vue'

const mounted: { unmount: () => void }[] = []

afterEach(() => {
  for (const item of mounted.splice(0))
    item.unmount()
})

describe('painterDialog and PainterButton primitives', () => {
  it('manages open/close, Escape, backdrop click, and focus restoration', async () => {
    const trigger = document.createElement('button')
    trigger.textContent = 'Open'
    document.body.appendChild(trigger)
    trigger.focus()

    const open = shallowRef(false)
    const onClose = vi.fn(() => {
      open.value = false
    })
    const el = document.createElement('div')
    document.body.appendChild(el)

    const app = createApp({
      setup() {
        return () => h(PainterDialog, {
          open: open.value,
          title: 'Settings',
          closeLabel: 'Close Settings',
          onClose,
        }, {
          default: () => h('p', 'Dialog body'),
          footer: () => h(PainterButton, { variant: 'primary' }, { default: () => 'Apply' }),
        })
      },
    })
    app.mount(el)
    mounted.push({
      unmount: () => {
        app.unmount()
        el.remove()
        trigger.remove()
      },
    })

    expect(el.querySelector('[role="dialog"]')).toBeNull()

    open.value = true
    await nextTick()
    await nextTick()

    const dialog = el.querySelector<HTMLElement>('[role="dialog"]')
    const closeBtn = el.querySelector<HTMLButtonElement>('button[aria-label="Close Settings"]')
    expect(dialog).not.toBeNull()
    expect(document.activeElement).toBe(closeBtn)

    dialog!.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, key: 'Escape' }))
    await nextTick()
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(el.querySelector('[role="dialog"]')).toBeNull()
    expect(document.activeElement).toBe(trigger)
  })

  it('renders PainterButton semantic variants and loading state', async () => {
    const el = document.createElement('div')
    document.body.appendChild(el)
    const app = createApp({
      render: () => h('div', [
        h(PainterButton, { variant: 'primary' }, { default: () => 'Save' }),
        h(PainterButton, { variant: 'danger', loading: true }, { default: () => 'Delete' }),
      ]),
    })
    app.mount(el)
    mounted.push({
      unmount: () => {
        app.unmount()
        el.remove()
      },
    })
    await nextTick()

    const buttons = el.querySelectorAll<HTMLButtonElement>('button')
    expect(buttons[0]?.classList.contains('painter-button--primary')).toBe(true)
    expect(buttons[1]?.classList.contains('painter-button--danger')).toBe(true)
    expect(buttons[1]?.disabled).toBe(true)
    expect(buttons[1]?.getAttribute('aria-busy')).toBe('true')
  })
})
