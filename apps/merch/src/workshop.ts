import type { BleedFillMode, PrintArtworkTransform, PrintGuideRole, PrintSize, PrintTemplateSpec } from '@saier/print'
import type { InjectionKey } from 'vue'
import { BUILTIN_PRINT_TEMPLATES, effectivePrintCutPolicy, fitPrintArtwork, getPrintTemplateCatalog, isDieCutSticker, printTemplatePixelSize, sanitizePrintTemplateSpec, specAllowsAlphaDieCut } from '@saier/print'
import { computed, inject, onUnmounted, provide, reactive, ref, shallowRef } from 'vue'
import portraitUrl from './assets/yun-alpha-compressed.webp'
import chibiUrl from './assets/yun-good-alpha-compressed.png'
import avatarUrl from './assets/yun-good-with-bg.jpg'
import shyUrl from './assets/yun-shy.png'

export type MobilePanel = 'templates' | 'spec' | 'image' | 'guides'

export interface Artwork {
  file?: File
  name: string
  image: HTMLImageElement
  size: PrintSize
  thumb: string
  hasTransparency: boolean
}

export interface Design {
  spec: PrintTemplateSpec
  transform: PrintArtworkTransform
  artwork: Artwork | null
  hidden: PrintGuideRole[]
  dieCut: boolean
  bleedFill: BleedFillMode
}

const origin = { offsetX: 0, offsetY: 0, scale: 1, rotation: 0 }
const first = BUILTIN_PRINT_TEMPLATES[0]!.spec

async function decode(url: string, name: string): Promise<Artwork> {
  const image = new Image()
  image.src = url
  await image.decode()
  const size: PrintSize = [image.naturalWidth, image.naturalHeight]
  const thumbnail = document.createElement('canvas')
  const k = Math.min(1, 256 / Math.max(...size))
  thumbnail.width = Math.max(1, Math.round(size[0] * k))
  thumbnail.height = Math.max(1, Math.round(size[1] * k))
  const ctx = thumbnail.getContext('2d')!
  ctx.drawImage(image, 0, 0, thumbnail.width, thumbnail.height)
  // Check the source before placement. Empty sheet margins are not an alpha silhouette.
  const { data } = ctx.getImageData(0, 0, thumbnail.width, thumbnail.height)
  const hasTransparency = data.some((value, i) => i % 4 === 3 && value < 38)
  return { image, size, name, thumb: thumbnail.toDataURL(), hasTransparency }
}

function createWorkshop() {
  const design = shallowRef<Design>({ spec: first, artwork: null, transform: origin, hidden: [], dieCut: true, bleedFill: 'none' })
  const panel = ref<MobilePanel>('templates')
  const mode = ref<'flat' | 'mockup'>('flat')
  const pixels = computed(() => printTemplatePixelSize(design.value.spec))
  const zoom = ref(1)
  const notice = ref('')
  const busy = ref(false)
  const exporting = ref(false)
  const interacting = ref(false)
  const samples = shallowRef<{ avatar: Artwork, chibi: Artwork, portrait: Artwork, shy: Artwork }>()
  // A material estimate is shared by both physical views, separate from print history.
  const thicknesses = reactive<Record<string, number>>({})
  const defaults = { badge: 3, acrylic: 3, paper: 0.4, book: 0.15 }
  const thickness = computed({
    get: () => thicknesses[design.value.spec.id] ?? (isDieCutSticker(design.value.spec) ? 0.32 : defaults[design.value.spec.category]),
    set: (value: number) => {
      if (Number.isFinite(value))
        thicknesses[design.value.spec.id] = Number(Math.min(100, Math.max(0.01, value)).toFixed(3))
    },
  })
  const past = shallowRef<Design[]>([])
  const future = shallowRef<Design[]>([])
  let start: Design | undefined
  let loadId = 0

  // Only immutable parameters and image references enter history, never canvas snapshots.
  function finish(): void {
    interacting.value = false
    if (!start)
      return
    if (start !== design.value) {
      past.value = [...past.value.slice(-39), start]
      future.value = []
    }
    start = undefined
  }

  function edit(patch: Partial<Design>, live = false): void {
    if (live)
      interacting.value = true
    start ??= design.value
    design.value = { ...design.value, ...patch }
    if (!live)
      finish()
  }

  function travel(redo: boolean): void {
    finish()
    const from = redo ? future : past
    const to = redo ? past : future
    const next = from.value.at(-1)
    if (!next)
      return
    from.value = from.value.slice(0, -1)
    to.value = [...to.value, design.value]
    if (next.spec.id !== design.value.spec.id)
      zoom.value = 1
    design.value = next
  }

  function changeSpec(patch: Partial<PrintTemplateSpec>): void {
    edit({ spec: sanitizePrintTemplateSpec({ ...design.value.spec, ...patch }) })
  }

  function artworkFor(spec: PrintTemplateSpec): Artwork | null {
    const demo = samples.value
    if (!demo)
      return design.value.artwork
    if (spec.standee_slot_mm || spec.spine_width_mm || spec.id === 'paper_laser_ticket')
      return demo.portrait
    return (spec.category === 'acrylic' || isDieCutSticker(spec)) ? demo.chibi : demo.avatar
  }

  function initialTransform(spec: PrintTemplateSpec, art: Artwork | null): PrintArtworkTransform {
    if (!art)
      return origin
    // Keep the face clear of the heart's point and the rectangular badge's bottom edge.
    if (art === samples.value?.avatar && spec.category === 'badge' && spec.shape !== 'circle')
      return { ...origin, offsetY: spec.shape === 'heart' ? -0.11 : -0.16 }
    const portrait = art === samples.value?.portrait
    if (portrait && spec.id === 'paper_laser_ticket')
      return { ...origin, scale: 0.78, offsetX: -0.01 }
    if (spec.category !== 'acrylic' && !isDieCutSticker(spec) && !(portrait && spec.spine_width_mm))
      return origin
    const fit = fitPrintArtwork(printTemplatePixelSize(spec), art.size, 'contain')
    // Place the illustration on the front cover, or above the standee's base slot.
    if (portrait && spec.spine_width_mm)
      return { ...fit, scale: fit.scale * 0.9, offsetX: 0.25 }
    if (portrait && spec.standee_slot_mm)
      return { ...fit, scale: fit.scale * 0.9, offsetY: -0.015 }
    return { ...fit, scale: fit.scale * 0.82, offsetY: spec.standee_slot_mm ? 0.12 : 0 }
  }

  function thumbnail(spec: PrintTemplateSpec, w: number, h: number) {
    const art = artworkFor(spec)
    if (!art)
      return
    const { scale, offsetX, offsetY } = initialTransform(spec, art)
    const k = Math.max(w / art.size[0], h / art.size[1]) * scale
    const width = art.size[0] * k
    const height = art.size[1] * k
    return { href: art.thumb, width, height, x: w * (0.5 + offsetX) - width / 2, y: h * (0.5 + offsetY) - height / 2 }
  }

  function select(spec: PrintTemplateSpec): boolean {
    if (spec.id === design.value.spec.id)
      return false
    const prevFamily = getPrintTemplateCatalog(design.value.spec.id)?.family_id
    const nextFamily = getPrintTemplateCatalog(spec.id)?.family_id
    const sameFamily = Boolean(prevFamily && prevFamily === nextFamily)
    const nextBleedFill: BleedFillMode = spec.transparent_background || spec.bleed_mm <= 0 || specAllowsAlphaDieCut(spec) ? 'none' : design.value.bleedFill
    const nextDieCut = effectivePrintCutPolicy(spec).default_mode === 'alpha' ? true : design.value.dieCut
    // Preserve custom user artwork & framing when switching sibling variants inside the same family.
    if (sameFamily && !samples.value) {
      edit({ spec, bleedFill: nextBleedFill, dieCut: nextDieCut })
    }
    else {
      const artwork = artworkFor(spec)
      edit({ spec, artwork, transform: initialTransform(spec, artwork), hidden: [], dieCut: true, bleedFill: nextBleedFill })
    }
    zoom.value = 1
    return true
  }

  function transform(patch: Partial<PrintArtworkTransform>, live = false): void {
    const current = design.value.transform
    const next = { ...current, ...patch }
    if (next.offsetX === current.offsetX && next.offsetY === current.offsetY && next.scale === current.scale && next.rotation === current.rotation)
      return
    edit({ transform: next }, live)
  }

  function fit(kind: 'cover' | 'contain' | 'center' | 'reset'): void {
    const { artwork, spec, transform: t } = design.value
    if (!artwork)
      return
    if (kind === 'center')
      transform({ offsetX: 0, offsetY: 0 })
    else if (kind === 'reset')
      transform(initialTransform(spec, artwork))
    else
      transform(fitPrintArtwork(pixels.value, artwork.size, kind, t.rotation))
  }

  function installArt(artwork: Artwork, options?: { fit?: 'cover' | 'contain', bleedFill?: BleedFillMode }): void {
    // Start a new history on import so old full-resolution images can be released.
    interacting.value = false
    start = undefined
    past.value = []
    future.value = []
    const spec = design.value.spec
    const transform = options?.fit === 'contain'
      ? fitPrintArtwork(pixels.value, artwork.size, 'contain', 0)
      : initialTransform(spec, artwork)
    const allowsBleedFill = !spec.transparent_background && spec.bleed_mm > 0 && !specAllowsAlphaDieCut(spec)
    const bleedFill: BleedFillMode = allowsBleedFill
      ? (options?.bleedFill && options.bleedFill !== 'none' ? options.bleedFill : design.value.bleedFill)
      : 'none'
    design.value = { ...design.value, artwork, transform, bleedFill }
    zoom.value = 1
    notice.value = ''
  }

  async function openFile(file: File, options?: { fit?: 'cover' | 'contain', bleedFill?: BleedFillMode }): Promise<void> {
    if (!['image/png', 'image/jpeg', 'image/webp'].includes(file.type)) {
      notice.value = '请选择 PNG、JPG 或 WebP 图片。'
      return
    }
    const id = ++loadId
    busy.value = true
    const url = URL.createObjectURL(file)
    try {
      const art = await decode(url, file.name)
      if (id === loadId) {
        art.file = file
        samples.value = undefined
        installArt(art, options)
      }
    }
    catch {
      if (id === loadId)
        notice.value = '无法读取图片，请确认文件完整后重试。'
    }
    finally {
      URL.revokeObjectURL(url)
      if (id === loadId)
        busy.value = false
    }
  }

  async function restoreDraft(saved: Omit<Design, 'artwork'>, sampleCutout: boolean, file?: File): Promise<void> {
    const id = ++loadId
    const spec = sampleCutout ? first : sanitizePrintTemplateSpec(saved.spec)
    let artwork = artworkFor(spec)
    if (file) {
      const url = URL.createObjectURL(file)
      try {
        artwork = { ...await decode(url, file.name), file }
      }
      finally {
        URL.revokeObjectURL(url)
      }
    }
    if (!artwork || id !== loadId)
      throw new Error('草稿图片不可用')
    if (file)
      samples.value = undefined
    installArt(artwork)
    design.value = { ...saved, spec, artwork, transform: sampleCutout ? origin : saved.transform }
  }

  async function loadSamples(): Promise<void> {
    const id = ++loadId
    const [avatar, chibi, portrait, shy] = await Promise.all([
      decode(avatarUrl, '云游君头像.jpg').catch(() => null),
      decode(chibiUrl, '小云点赞.png').catch(() => null),
      decode(portraitUrl, '小云立绘.webp').catch(() => null),
      decode(shyUrl, '小云害羞.png').catch(() => null),
    ])
    if (id !== loadId)
      return
    const available = avatar ?? chibi ?? portrait ?? shy
    if (!available) {
      notice.value = '示例加载失败，可以直接导入自己的图片。'
      return
    }
    samples.value = {
      avatar: avatar ?? available,
      chibi: chibi ?? portrait ?? available,
      portrait: portrait ?? chibi ?? available,
      shy: shy ?? chibi ?? available,
    }
    installArt(artworkFor(design.value.spec) ?? available)
  }

  onUnmounted(() => {
    loadId++
  })
  void loadSamples()

  return reactive({
    design,
    artwork: computed(() => design.value.artwork),
    spec: computed(() => design.value.spec),
    demo: computed(() => Boolean(samples.value)),
    // Fit the tall spring sample inside the opening sheet, including the hair curl.
    springSample: computed(() => {
      if (!samples.value || design.value.spec !== first || design.value.transform !== origin)
        return
      const artwork = samples.value.shy
      const fit = fitPrintArtwork(printTemplatePixelSize(first), artwork.size, 'contain')
      return { artwork, transform: { ...fit, scale: fit.scale * 0.88 } }
    }),
    sampleCutout: computed(() => design.value.spec === first && design.value.transform === origin
      ? samples.value?.chibi
      : undefined),
    thickness,
    exampleThickness: computed(() => thicknesses[design.value.spec.id] == null),
    pixels,
    mode,
    panel,
    zoom,
    notice,
    busy,
    exporting,
    interacting,
    thumbnail,
    canUndo: computed(() => past.value.length > 0),
    canRedo: computed(() => future.value.length > 0),
    travel,
    edit,
    finish,
    select,
    changeSpec,
    transform,
    fit,
    openFile,
    restoreDraft,
  })
}

export type Workshop = ReturnType<typeof createWorkshop>
const key: InjectionKey<Workshop> = Symbol('merch')

/** Provide one independent workspace per mounted editor. */
export function provideWorkshop(): Workshop {
  const state = createWorkshop()
  provide(key, state)
  return state
}

/** Access the current editor's state and undoable actions. */
export function useWorkshop(): Workshop {
  return inject(key)!
}
