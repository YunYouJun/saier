import type { BrushPreset } from '@saier/core'
import { resolvePresetMixingDefaults } from '@saier/core'
import { afterEach, describe, expect, it } from 'vitest'
import { createApp, nextTick } from 'vue'
import BrushStudioDialog from '../components/BrushStudioDialog.vue'

const mounted: { unmount: () => void }[] = []

afterEach(() => {
  for (const item of mounted.splice(0))
    item.unmount()
})

describe('brush studio dialog', () => {
  it('initializes and synchronizes pickup slider with imported blending field', async () => {
    const preset: BrushPreset = {
      id: 'imported-wet-blend',
      name: 'Imported Wet Blend',
      engine: 'smudge',
      tipId: 'round-soft',
      size: 18,
      opacity: 0.9,
      spacing: 0.25,
      hardness: 0.6,
      smudge: 0.1,
      blending: 0.8,
      colorAmount: 0.2,
      dilution: 0.15,
      persistence: 0.75,
    }
    const applied: BrushPreset[] = []
    const root = document.createElement('div')
    document.body.appendChild(root)
    const app = createApp(BrushStudioDialog, {
      open: true,
      preset,
      onApply: (next: BrushPreset) => applied.push(next),
    })
    app.mount(root)
    mounted.push({
      unmount: () => {
        app.unmount()
        root.remove()
      },
    })
    await nextTick()

    const grainTab = [...root.querySelectorAll<HTMLButtonElement>('[role="tab"]')]
      .find(btn => btn.textContent?.includes('Grain & Mix'))
    expect(grainTab).toBeTruthy()
    grainTab!.click()
    await nextTick()

    const pickupSlider = root.querySelector<HTMLElement>('[role="slider"][aria-label="Pickup"]')
    expect(pickupSlider).not.toBeNull()
    expect(pickupSlider!.getAttribute('aria-valuenow')).toBe('0.8')

    // Move slider left 45 steps (step=0.01) waiting a Vue tick per step so controlled modelValue updates: 0.8 -> 0.35
    for (let i = 0; i < 45; i++) {
      pickupSlider!.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', bubbles: true }))
      await nextTick()
    }

    expect(Number(pickupSlider!.getAttribute('aria-valuenow'))).toBeCloseTo(0.35, 2)

    const applyBtn = [...root.querySelectorAll<HTMLButtonElement>('.brush-studio__footer button')]
      .find(btn => btn.textContent?.includes('Apply'))
    expect(applyBtn).toBeTruthy()
    applyBtn!.click()
    await nextTick()

    expect(applied).toHaveLength(1)
    expect(applied[0]!.smudge).toBeCloseTo(0.35, 2)
    expect(applied[0]!.blending).toBeCloseTo(0.35, 2)
    expect(resolvePresetMixingDefaults(applied[0]!).smudge).toBeCloseTo(0.35, 2)
  })
})
