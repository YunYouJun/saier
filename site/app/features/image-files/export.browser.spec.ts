import type { Painter } from 'saier'
import { createPainter } from 'saier'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { createApp, h, nextTick, ref } from 'vue'
import SiteImageExportDialog from '../../components/image-files/SiteImageExportDialog.vue'
import { exportDocumentImage } from './export'
import { IMAGE_FILE_MESSAGES } from './messages'

const painters: Painter[] = []
afterEach(() => {
  for (const painter of painters.splice(0))
    painter.destroy()
})

async function fixture(): Promise<Painter> {
  const painter = createPainter({
    view: document.createElement('canvas'),
    size: { width: 200, height: 150 },
    boardSize: { width: 32, height: 32 },
    resolution: 2,
    pixiOptions: { backgroundAlpha: 0 },
    imageDrop: false,
  })
  await painter.init()
  painters.push(painter)
  return painter
}

function image(width: number, height: number): string {
  const canvas = document.createElement('canvas')
  canvas.width = width
  canvas.height = height
  const context = canvas.getContext('2d')!
  context.fillStyle = '#ff0000'
  context.fillRect(0, 0, width / 2, height)
  return canvas.toDataURL('image/png', 1)
}

async function decode(blob: Blob): Promise<ImageData> {
  const bitmap = await createImageBitmap(blob)
  const canvas = document.createElement('canvas')
  canvas.width = bitmap.width
  canvas.height = bitmap.height
  const context = canvas.getContext('2d')!
  context.drawImage(bitmap, 0, 0)
  bitmap.close()
  return context.getImageData(0, 0, canvas.width, canvas.height)
}

describe('site image export', () => {
  it('initializes the filename on lazy mount and resets it for the next document', async () => {
    const open = ref(true)
    const name = ref('my.work.JPEG')
    const host = document.body.appendChild(document.createElement('div'))
    const app = createApp(() => h(SiteImageExportDialog, {
      open: open.value,
      name: name.value,
      busy: false,
      size: { width: 32, height: 32 },
      labels: IMAGE_FILE_MESSAGES.en,
    }))
    const filename = () => document.querySelector<HTMLInputElement>('.image-dialog input[autocomplete="off"]')
    app.mount(host)
    try {
      await vi.waitFor(() => expect(filename()?.value).toBe('my.work'))
      open.value = false
      await nextTick()
      name.value = 'second.png'
      open.value = true
      await vi.waitFor(() => expect(filename()?.value).toBe('second'))
    }
    finally {
      app.unmount()
      host.remove()
    }
  })

  it('exports transparent PNG pixels independent of DPR and viewport zoom', async () => {
    const painter = await fixture()
    await painter.openImage(image(800, 400), { name: 'art.png' })
    painter.zoomViewportAt({ x: 50, y: 50 }, 2)
    const blob = await exportDocumentImage(painter, { format: 'png', background: null, quality: 1 })
    expect(blob.type).toBe('image/png')
    const pixels = await decode(blob)
    expect([pixels.width, pixels.height]).toEqual([800, 400])
    expect([...pixels.data.slice(0, 4)]).toEqual([255, 0, 0, 255])
    expect(pixels.data[(799 * 4) + 3]).toBe(0)
  })

  it('fills transparent pixels with the chosen JPEG background and emits the right MIME type', async () => {
    const painter = await fixture()
    await painter.openImage(image(80, 40))
    const blob = await exportDocumentImage(painter, { format: 'jpeg', background: '#00ff00', quality: 1 })
    expect(blob.type).toBe('image/jpeg')
    const pixels = await decode(blob)
    expect([pixels.width, pixels.height]).toEqual([80, 40])
    const offset = (20 * 80 + 70) * 4
    expect(pixels.data[offset + 1]).toBeGreaterThan(245)
    expect(pixels.data[offset + 3]).toBe(255)
  })
})
