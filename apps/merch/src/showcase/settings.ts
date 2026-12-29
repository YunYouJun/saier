import type { InjectionKey } from 'vue'
import type { VideoShape } from '../motion/model'
import type { Workshop } from '../workshop'
import { computed, inject, provide, reactive, ref, shallowRef, watch } from 'vue'
import { readFoilMask } from './mask'

export const finishes = [
  { id: 'gloss', title: '亮面' },
  { id: 'matte', title: '磨砂' },
  { id: 'holo', title: '幻彩' },
] as const

export const foils = [
  { id: 'none', title: '无' },
  { id: 'gold', title: '烫金' },
  { id: 'silver', title: '烫银' },
  { id: 'rose', title: '玫瑰金' },
] as const

export const palettes = [
  { id: 'sakura', title: '樱花粉', color: '#ecaebe' },
  { id: 'sky', title: '晴空蓝', color: '#89bfe2' },
  { id: 'oat', title: '燕麦杏', color: '#dbbe93' },
] as const

export const sizes = {
  portrait: [1536, 2048],
  square: [1800, 1800],
} as const

export interface Styling {
  finish: typeof finishes[number]['id']
  foil: typeof foils[number]['id']
  shadow: boolean
  ring: boolean
  yaw: number
  gloss: number
}

export interface Poster {
  scene: 'card' | 'bag'
  palette: typeof palettes[number]['id']
  shape: keyof typeof sizes
  title: string
  author: string
  demo: boolean
}

export type Lighting = 'day' | 'night' | 'card' | 'bag'

/** Keep the composition on this device. Never put an uploaded filename on the poster. */
function createShowcase(ws: Workshop) {
  const defaults: Styling = { finish: 'gloss', foil: 'none', yaw: -12, gloss: 68, shadow: true, ring: true }
  const styling = reactive({ ...defaults })
  const poster = reactive<Poster>({
    scene: 'card',
    palette: 'sakura',
    shape: 'portrait',
    title: '',
    author: '',
    demo: false,
  })
  const mask = shallowRef<HTMLImageElement | null>(null)
  const maskFiles = new WeakMap<HTMLImageElement, File>()
  const maskFile = computed(() => mask.value ? maskFiles.get(mask.value) : undefined)
  const loadingMask = ref(false)
  const cutout = ref(true)
  const videoShape = ref<VideoShape>('portrait')
  const zoom = ref(100)
  const size = computed(() => sizes[poster.shape])
  watch(() => ws.artwork, () => {
    mask.value = null
    if (ws.demo && poster.demo)
      return
    poster.demo = ws.demo
    poster.title = ws.demo ? '小云的晴天' : ''
    poster.author = ''
  }, { immediate: true, flush: 'sync' })
  watch(() => ws.spec.id, () => {
    zoom.value = 100
  })

  async function loadMask(file?: File): Promise<void> {
    const art = ws.artwork
    if (!file || !art || loadingMask.value)
      return
    loadingMask.value = true
    ws.notice = ''
    try {
      const image = await readFoilMask(file, art.size)
      maskFiles.set(image, file)
      if (art === ws.artwork)
        mask.value = image
    }
    catch (error) {
      if (art === ws.artwork)
        ws.notice = error instanceof Error ? error.message : '烫印图层载入失败。'
    }
    finally {
      loadingMask.value = false
    }
  }

  function reset(): void {
    Object.assign(styling, defaults)
    zoom.value = 100
  }

  return reactive({ styling, poster, cutout, videoShape, zoom, size, reset, mask, maskFile, loadingMask, loadMask })
}

type Studio = ReturnType<typeof createShowcase>
const key: InjectionKey<Studio> = Symbol('showcase')

/** Mount the display preferences beside the document, outside the undo stack. */
export function provideShowcase(ws: Workshop): Studio {
  const studio = createShowcase(ws)
  provide(key, studio)
  return studio
}

/** Access the current workbench's material and poster settings. */
export function useShowcase(): Studio {
  return inject(key)!
}
