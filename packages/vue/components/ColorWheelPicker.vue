<script lang="ts">
export type ColorWheelStyle = 'sai2' | 'disc' | 'classic'
</script>

<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, shallowRef, useId, useTemplateRef, watch } from 'vue'
import PainterSlider from './PainterSlider.vue'

interface HsvColor {
  h: number
  s: number
  v: number
}

interface RgbColor {
  r: number
  g: number
  b: number
}

interface Point2D {
  x: number
  y: number
}

interface ColorWheelPickerLabels {
  blue: string
  current: string
  green: string
  hex: string
  hue: string
  palette: string
  red: string
  saturation: string
  styleClassic: string
  styleDisc: string
  styleSquare: string
  value: string
  wheelStyle: string
}

type ColorPickerSectionId = 'palette' | 'rgbSliders' | 'wheel'

type ColorPickerVisibleSections = Partial<Record<ColorPickerSectionId, boolean>>

type ColorWheelPickerDensity = 'comfortable' | 'compact'

const STORAGE_KEY = 'saier:color-wheel-style'
const HUE_ANGLE_OFFSET_DEG = -150
const HUE_ANGLE_OFFSET_RAD = HUE_ANGLE_OFFSET_DEG * Math.PI / 180
const RING_OUTER_RATIO = 0.485
const RING_INNER_RATIO = 0.382
const DISC_RADIUS_RATIO = 0.340

const props = withDefaults(defineProps<{
  classicSize?: number
  density?: ColorWheelPickerDensity
  labels?: Partial<ColorWheelPickerLabels>
  size?: number
  swatches?: string[]
  visibleSections?: ColorPickerVisibleSections
  wheelStyle?: ColorWheelStyle
}>(), {
  density: 'comfortable',
  size: 184,
  swatches: () => [
    '#000000',
    '#ffffff',
    '#ef4444',
    '#f97316',
    '#facc15',
    '#22c55e',
    '#06b6d4',
    '#3b82f6',
    '#8b5cf6',
    '#ec4899',
    '#7c2d12',
    '#525252',
  ],
})

const emit = defineEmits<{
  'update:wheelStyle': [style: ColorWheelStyle]
}>()

const model = defineModel<string | number>({ required: true })
const hueId = useId()
const svId = useId()
const discCanvasRef = useTemplateRef<HTMLCanvasElement>('discCanvas')

const DEFAULT_LABELS: ColorWheelPickerLabels = {
  blue: 'Blue',
  current: 'Current color',
  green: 'Green',
  hex: 'Hex',
  hue: 'Hue',
  palette: 'Palette',
  red: 'Red',
  saturation: 'Saturation',
  styleClassic: 'Classic',
  styleDisc: 'Disc',
  styleSquare: 'Square',
  value: 'Value',
  wheelStyle: 'Color wheel style',
}

const text = computed(() => ({
  ...DEFAULT_LABELS,
  ...props.labels,
}))

const internalWheelStyle = shallowRef<ColorWheelStyle>(loadSavedWheelStyle())
const activeWheelStyle = computed<ColorWheelStyle>(() => props.wheelStyle ?? internalWheelStyle.value)

const hsv = shallowRef<HsvColor>(hexToHsv(toHex(model.value)))
const hexValue = shallowRef(toHex(model.value))
const activeDrag = shallowRef<'hue' | 'sv' | null>(null)
let activeDragTarget: HTMLElement | null = null
let activePointerId: number | null = null
let lastPointerPos: Point2D | null = null

const isUnifiedWheel = computed(() => activeWheelStyle.value !== 'classic')
const classicWheelSize = computed(() => props.classicSize ?? (props.density === 'compact' ? 84 : Math.min(props.size, 148)))
const effectiveWheelSize = computed(() => isUnifiedWheel.value ? props.size : classicWheelSize.value)
const ringThickness = computed(() => {
  if (isUnifiedWheel.value)
    return Math.round(effectiveWheelSize.value * (RING_OUTER_RATIO - RING_INNER_RATIO))
  return props.density === 'compact' ? 12 : 18
})
const innerDiameter = computed(() => Math.max(24, effectiveWheelSize.value - ringThickness.value * 2))
const squareSize = computed(() => Math.max(24, Math.floor(innerDiameter.value / Math.SQRT2) - 4))
const discDiameter = computed(() => Math.max(24, Math.round(effectiveWheelSize.value * DISC_RADIUS_RATIO * 2)))

const pickerClass = computed(() => ({
  'color-wheel-picker--compact': props.density === 'compact',
  'color-wheel-picker--unified': isUnifiedWheel.value,
}))

const unifiedWheelStyle = computed(() => ({
  width: `${effectiveWheelSize.value}px`,
  height: `${effectiveWheelSize.value}px`,
}))

const ringOuterStyle = computed(() => {
  const outerPx = Math.round(effectiveWheelSize.value * RING_OUTER_RATIO * 2)
  const insetPx = Math.round(effectiveWheelSize.value * (RING_OUTER_RATIO - RING_INNER_RATIO))
  return {
    'width': `${outerPx}px`,
    'height': `${outerPx}px`,
    '--wheel-ring-inset': `${insetPx}px`,
  }
})

const classicRingStyle = computed(() => ({
  'width': `${classicWheelSize.value}px`,
  'height': `${classicWheelSize.value}px`,
  '--wheel-ring-inset': `${ringThickness.value}px`,
}))

const hueThumbStyle = computed(() => {
  const containerSize = isUnifiedWheel.value
    ? Math.round(effectiveWheelSize.value * RING_OUTER_RATIO * 2)
    : classicWheelSize.value
  const radius = isUnifiedWheel.value
    ? effectiveWheelSize.value * (RING_OUTER_RATIO + RING_INNER_RATIO) * 0.5
    : containerSize / 2 - ringThickness.value / 2
  const angle = hueToAngleRad(hsv.value.h)
  return {
    left: `${containerSize / 2 + Math.cos(angle) * radius}px`,
    top: `${containerSize / 2 + Math.sin(angle) * radius}px`,
  }
})

const hueThumbIsLight = computed(() => isLightRgb(hsvToRgb(hsv.value.h, 1, 1)))
const currentThumbIsLight = computed(() => isLightRgb(hsvToRgb(hsv.value.h, hsv.value.s, hsv.value.v)))

const unifiedSquareStyle = computed(() => ({
  width: `${squareSize.value}px`,
  height: `${squareSize.value}px`,
  backgroundColor: `hsl(${hsv.value.h} 100% 50%)`,
}))

const classicSvStyle = computed(() => ({
  backgroundColor: `hsl(${hsv.value.h} 100% 50%)`,
  height: `${classicWheelSize.value}px`,
}))

const discCanvasStyle = computed(() => ({
  width: `${discDiameter.value}px`,
  height: `${discDiameter.value}px`,
}))

const svThumbStyle = computed(() => {
  if (activeWheelStyle.value === 'disc') {
    const ny = 1 - 2 * hsv.value.v
    const chord = Math.sqrt(Math.max(0, 1 - ny * ny))
    const nx = (2 * hsv.value.s - 1) * chord
    return {
      left: `${50 + nx * 50}%`,
      top: `${50 + ny * 50}%`,
    }
  }
  return {
    left: `${hsv.value.s * 100}%`,
    top: `${(1 - hsv.value.v) * 100}%`,
  }
})

const normalizedSwatches = computed(() => props.swatches.map(toHex))
const visible = computed<Required<Record<ColorPickerSectionId, boolean>>>(() => ({
  palette: props.visibleSections?.palette ?? true,
  rgbSliders: props.visibleSections?.rgbSliders ?? true,
  wheel: props.visibleSections?.wheel ?? true,
}))

const rgb = computed(() => hexToRgb(hexValue.value))

const red = computed({
  get: () => rgb.value.r,
  set: value => setRgbChannel('r', value),
})

const green = computed({
  get: () => rgb.value.g,
  set: value => setRgbChannel('g', value),
})

const blue = computed({
  get: () => rgb.value.b,
  set: value => setRgbChannel('b', value),
})

const styleOptions = computed<Array<{ id: ColorWheelStyle, label: string }>>(() => [
  { id: 'sai2', label: text.value.styleSquare },
  { id: 'disc', label: text.value.styleDisc },
  { id: 'classic', label: text.value.styleClassic },
])

watch(() => model.value, (value) => {
  const next = toHex(value)
  if (next === hexValue.value || next === hsvToHex(hsv.value))
    return

  hexValue.value = next
  const nextHsv = hexToHsv(next)
  const preservedH = nextHsv.s < 1e-4 || nextHsv.v < 1e-4 ? hsv.value.h : nextHsv.h
  const preservedS = nextHsv.v < 1e-4 ? hsv.value.s : nextHsv.s
  hsv.value = { h: preservedH, s: preservedS, v: nextHsv.v }
})

watch([activeWheelStyle, () => hsv.value.h, discDiameter], () => {
  if (activeWheelStyle.value === 'disc')
    drawSvDisc()
})

onMounted(() => {
  if (activeWheelStyle.value === 'disc')
    drawSvDisc()
})

onBeforeUnmount(() => {
  endDrag()
})

function loadSavedWheelStyle(): ColorWheelStyle {
  if (typeof window === 'undefined')
    return 'sai2'
  try {
    const saved = window.localStorage.getItem(STORAGE_KEY)
    if (saved === 'sai2' || saved === 'disc' || saved === 'classic')
      return saved
  }
  catch {
    // Ignore storage access errors in restricted sandboxes.
  }
  return 'sai2'
}

function selectWheelStyle(style: ColorWheelStyle): void {
  internalWheelStyle.value = style
  emit('update:wheelStyle', style)
  if (typeof window !== 'undefined') {
    try {
      window.localStorage.setItem(STORAGE_KEY, style)
    }
    catch {
      // Ignore storage access errors.
    }
  }
}

function drawSvDisc(): void {
  const canvas = discCanvasRef.value
  if (!canvas)
    return
  const cssSize = discDiameter.value
  const dpr = typeof window !== 'undefined' ? Math.min(2, window.devicePixelRatio || 1) : 1
  const pxSize = Math.max(2, Math.round(cssSize * dpr))
  if (canvas.width !== pxSize || canvas.height !== pxSize) {
    canvas.width = pxSize
    canvas.height = pxSize
  }
  const ctx = canvas.getContext('2d')
  if (!ctx)
    return

  const img = ctx.createImageData(pxSize, pxSize)
  const data = img.data
  const pure = hsvToRgb(hsv.value.h, 1, 1)
  const radius = pxSize / 2
  const aa = 1.1

  for (let py = 0; py < pxSize; py++) {
    const dy = (py + 0.5) - radius
    const ny = Math.max(-1, Math.min(1, dy / radius))
    const v = clamp01((1 - ny) * 0.5)
    const chord = Math.sqrt(Math.max(1e-4, 1 - ny * ny))
    for (let px = 0; px < pxSize; px++) {
      const dx = (px + 0.5) - radius
      const dist = Math.hypot(dx, dy)
      if (dist > radius + aa)
        continue
      const alpha = clamp01((radius + aa - dist) / (2 * aa))
      const nx = Math.max(-1, Math.min(1, dx / radius))
      const s = clamp01((nx / chord) * 0.5 + 0.5)
      const base = 1 - s
      const idx = (py * pxSize + px) * 4
      data[idx] = Math.round(v * (base + s * pure.r) * 255)
      data[idx + 1] = Math.round(v * (base + s * pure.g) * 255)
      data[idx + 2] = Math.round(v * (base + s * pure.b) * 255)
      data[idx + 3] = Math.round(alpha * 255)
    }
  }
  ctx.putImageData(img, 0, 0)
}

function capturePointer(target: HTMLElement, pointerId: number): void {
  activePointerId = pointerId
  try {
    target.setPointerCapture(pointerId)
  }
  catch {
    // Synthetic pointer events in unit/browser tests may not have an active pointer id.
  }
}

function releasePointer(target: HTMLElement | null, pointerId: number | null): void {
  if (!target || pointerId === null)
    return
  try {
    if (target.hasPointerCapture(pointerId))
      target.releasePointerCapture(pointerId)
  }
  catch {
    // Ignore release failures for synthetic pointers.
  }
}

function beginUnifiedDrag(event: PointerEvent): void {
  if (!(event.currentTarget instanceof HTMLElement))
    return
  const target = event.currentTarget
  const rect = target.getBoundingClientRect()
  const size = Math.max(1, Math.min(rect.width, rect.height))
  const dx = (event.clientX - rect.left - rect.width / 2) / size
  const dy = (event.clientY - rect.top - rect.height / 2) / size
  const r = Math.hypot(dx, dy)

  if (r > RING_OUTER_RATIO + 0.035)
    return

  const hit: 'hue' | 'sv' = activeWheelStyle.value === 'disc'
    ? (r <= DISC_RADIUS_RATIO + 0.015 || r < (RING_INNER_RATIO + DISC_RADIUS_RATIO) * 0.5 ? 'sv' : 'hue')
    : ((Math.abs(dx) <= (squareSize.value / size) * 0.5 && Math.abs(dy) <= (squareSize.value / size) * 0.5) || r < RING_INNER_RATIO - 0.025 ? 'sv' : 'hue')

  activeDrag.value = hit
  activeDragTarget = target
  lastPointerPos = { x: event.clientX, y: event.clientY }
  capturePointer(target, event.pointerId)
  updateUnifiedFromEvent(event, target, false)
  addDragListeners()
}

function beginHueDrag(event: PointerEvent): void {
  if (!(event.currentTarget instanceof HTMLElement))
    return

  activeDrag.value = 'hue'
  activeDragTarget = event.currentTarget
  lastPointerPos = { x: event.clientX, y: event.clientY }
  capturePointer(activeDragTarget, event.pointerId)
  updateHueFromEvent(event, activeDragTarget, false)
  addDragListeners()
}

function beginSvDrag(event: PointerEvent): void {
  if (!(event.currentTarget instanceof HTMLElement))
    return

  activeDrag.value = 'sv'
  activeDragTarget = event.currentTarget
  lastPointerPos = { x: event.clientX, y: event.clientY }
  capturePointer(activeDragTarget, event.pointerId)
  updateSvFromEvent(event, activeDragTarget, false)
  addDragListeners()
}

function addDragListeners(): void {
  window.addEventListener('pointermove', handlePointerMove)
  window.addEventListener('pointerup', endDrag)
  window.addEventListener('pointercancel', endDrag)
}

function removeDragListeners(): void {
  window.removeEventListener('pointermove', handlePointerMove)
  window.removeEventListener('pointerup', endDrag)
  window.removeEventListener('pointercancel', endDrag)
}

function handlePointerMove(event: PointerEvent): void {
  if (!activeDragTarget || !activeDrag.value)
    return

  const fine = event.shiftKey
  if (isUnifiedWheel.value)
    updateUnifiedFromEvent(event, activeDragTarget, fine)
  else if (activeDrag.value === 'hue')
    updateHueFromEvent(event, activeDragTarget, fine)
  else if (activeDrag.value === 'sv')
    updateSvFromEvent(event, activeDragTarget, fine)

  lastPointerPos = { x: event.clientX, y: event.clientY }
}

function endDrag(): void {
  releasePointer(activeDragTarget, activePointerId)
  activeDrag.value = null
  activeDragTarget = null
  activePointerId = null
  lastPointerPos = null
  removeDragListeners()
}

function updateUnifiedFromEvent(event: PointerEvent, target: HTMLElement, fine: boolean): void {
  const rect = target.getBoundingClientRect()
  const cx = rect.left + rect.width / 2
  const cy = rect.top + rect.height / 2
  if (activeDrag.value === 'hue') {
    updateHueFromPoint(event.clientX - cx, event.clientY - cy, fine && lastPointerPos
      ? { x: lastPointerPos.x - cx, y: lastPointerPos.y - cy }
      : null)
    return
  }

  const size = Math.max(1, Math.min(rect.width, rect.height))
  if (activeWheelStyle.value === 'disc') {
    const discR = Math.max(1, (discDiameter.value / effectiveWheelSize.value) * size * 0.5)
    if (fine && lastPointerPos) {
      const ny0 = 1 - 2 * hsv.value.v
      const chord0 = Math.sqrt(Math.max(0, 1 - ny0 * ny0))
      const nx0 = (2 * hsv.value.s - 1) * chord0
      const curX = nx0 * discR + (event.clientX - lastPointerPos.x) * 0.25
      const curY = ny0 * discR + (event.clientY - lastPointerPos.y) * 0.25
      updateDiscSvFromLocal(curX, curY, discR)
    }
    else {
      updateDiscSvFromLocal(event.clientX - cx, event.clientY - cy, discR)
    }
  }
  else {
    const sqPx = Math.max(1, (squareSize.value / effectiveWheelSize.value) * size)
    if (fine && lastPointerPos) {
      const s = clamp01(hsv.value.s + ((event.clientX - lastPointerPos.x) * 0.25) / sqPx)
      const v = clamp01(hsv.value.v - ((event.clientY - lastPointerPos.y) * 0.25) / sqPx)
      setHsv({ ...hsv.value, s, v })
    }
    else {
      const s = clamp01((event.clientX - (cx - sqPx / 2)) / sqPx)
      const v = clamp01(1 - (event.clientY - (cy - sqPx / 2)) / sqPx)
      setHsv({ ...hsv.value, s, v })
    }
  }
}

function updateDiscSvFromLocal(dx: number, dy: number, radius: number): void {
  const dist = Math.hypot(dx, dy)
  const scale = dist > radius && dist > 1e-6 ? radius / dist : 1
  const nx = Math.max(-1, Math.min(1, (dx * scale) / radius))
  const ny = Math.max(-1, Math.min(1, (dy * scale) / radius))
  const v = clamp01((1 - ny) * 0.5)
  const chord = Math.sqrt(Math.max(1e-4, 1 - ny * ny))
  const s = clamp01((nx / chord) * 0.5 + 0.5)
  setHsv({ ...hsv.value, s, v })
}

function updateHueFromEvent(event: PointerEvent, target: HTMLElement, fine: boolean): void {
  const rect = target.getBoundingClientRect()
  const cx = rect.left + rect.width / 2
  const cy = rect.top + rect.height / 2
  updateHueFromPoint(event.clientX - cx, event.clientY - cy, fine && lastPointerPos
    ? { x: lastPointerPos.x - cx, y: lastPointerPos.y - cy }
    : null)
}

function updateHueFromPoint(dx: number, dy: number, prev: Point2D | null): void {
  if (prev) {
    const delta = wrapRad(Math.atan2(dy, dx) - Math.atan2(prev.y, prev.x))
    setHsv({ ...hsv.value, h: normalizeHue(hsv.value.h + (delta * 0.25) * 180 / Math.PI) })
  }
  else {
    setHsv({ ...hsv.value, h: angleRadToHue(Math.atan2(dy, dx)) })
  }
}

function updateSvFromEvent(event: PointerEvent, target: HTMLElement, fine: boolean): void {
  const rect = target.getBoundingClientRect()
  if (fine && lastPointerPos) {
    const s = clamp01(hsv.value.s + ((event.clientX - lastPointerPos.x) * 0.25) / Math.max(1, rect.width))
    const v = clamp01(hsv.value.v - ((event.clientY - lastPointerPos.y) * 0.25) / Math.max(1, rect.height))
    setHsv({ ...hsv.value, s, v })
  }
  else {
    const s = clamp01((event.clientX - rect.left) / Math.max(1, rect.width))
    const v = clamp01(1 - (event.clientY - rect.top) / Math.max(1, rect.height))
    setHsv({ ...hsv.value, s, v })
  }
}

function onHueKeydown(event: KeyboardEvent): void {
  const step = event.shiftKey ? 10 : 1
  if (event.key === 'ArrowRight' || event.key === 'ArrowUp') {
    event.preventDefault()
    setHsv({ ...hsv.value, h: normalizeHue(hsv.value.h + step) })
  }
  else if (event.key === 'ArrowLeft' || event.key === 'ArrowDown') {
    event.preventDefault()
    setHsv({ ...hsv.value, h: normalizeHue(hsv.value.h - step) })
  }
  else if (event.key === 'Home') {
    event.preventDefault()
    setHsv({ ...hsv.value, h: 0 })
  }
  else if (event.key === 'End') {
    event.preventDefault()
    setHsv({ ...hsv.value, h: 359 })
  }
}

function onSvKeydown(event: KeyboardEvent): void {
  const step = event.shiftKey ? 0.1 : 0.02
  if (event.key === 'ArrowRight') {
    event.preventDefault()
    setHsv({ ...hsv.value, s: clamp01(hsv.value.s + step) })
  }
  else if (event.key === 'ArrowLeft') {
    event.preventDefault()
    setHsv({ ...hsv.value, s: clamp01(hsv.value.s - step) })
  }
  else if (event.key === 'ArrowUp') {
    event.preventDefault()
    setHsv({ ...hsv.value, v: clamp01(hsv.value.v + step) })
  }
  else if (event.key === 'ArrowDown') {
    event.preventDefault()
    setHsv({ ...hsv.value, v: clamp01(hsv.value.v - step) })
  }
}

function onHexInput(event: Event): void {
  const input = event.target as HTMLInputElement
  hexValue.value = input.value
  if (!isHexColor(input.value))
    return

  const next = toHex(input.value)
  const nextHsv = hexToHsv(next)
  const preservedH = nextHsv.s < 1e-4 || nextHsv.v < 1e-4 ? hsv.value.h : nextHsv.h
  const preservedS = nextHsv.v < 1e-4 ? hsv.value.s : nextHsv.s
  hsv.value = { h: preservedH, s: preservedS, v: nextHsv.v }
  model.value = next
}

function selectSwatch(color: string): void {
  const nextHsv = hexToHsv(color)
  const preservedH = nextHsv.s < 1e-4 || nextHsv.v < 1e-4 ? hsv.value.h : nextHsv.h
  const preservedS = nextHsv.v < 1e-4 ? hsv.value.s : nextHsv.s
  setHsv({ h: preservedH, s: preservedS, v: nextHsv.v })
}

function setRgbChannel(channel: keyof RgbColor, value: number): void {
  const nextRgb = { ...hexToRgb(hexValue.value), [channel]: clampByte(value) }
  const next = rgbToHex(nextRgb)
  hexValue.value = next
  const nextHsv = hexToHsv(next)
  const preservedH = nextHsv.s < 1e-4 || nextHsv.v < 1e-4 ? hsv.value.h : nextHsv.h
  const preservedS = nextHsv.v < 1e-4 ? hsv.value.s : nextHsv.s
  hsv.value = { h: preservedH, s: preservedS, v: nextHsv.v }
  model.value = next
}

function setHsv(next: HsvColor): void {
  hsv.value = {
    h: normalizeHue(next.h),
    s: clamp01(next.s),
    v: clamp01(next.v),
  }
  const nextHex = hsvToHex(hsv.value)
  hexValue.value = nextHex
  model.value = nextHex
}

function hueToAngleRad(hueDeg: number): number {
  return (normalizeHue(hueDeg) + HUE_ANGLE_OFFSET_DEG) * Math.PI / 180
}

function angleRadToHue(rad: number): number {
  return normalizeHue(rad * 180 / Math.PI - HUE_ANGLE_OFFSET_DEG)
}

function wrapRad(angle: number): number {
  let a = (angle + Math.PI) % (Math.PI * 2)
  if (a < 0)
    a += Math.PI * 2
  return a - Math.PI
}

function isLightRgb(color: RgbColor): boolean {
  const luma = (0.299 * color.r + 0.587 * color.g + 0.114 * color.b) / 255
  return luma >= 0.54
}

function toHex(value: string | number): string {
  if (typeof value === 'number')
    return `#${Math.round(value).toString(16).padStart(6, '0').slice(-6)}`

  const trimmed = value.trim()
  if (!isHexColor(trimmed))
    return '#000000'

  let hex = trimmed.replace(/^#/, '')
  if (hex.length === 3 || hex.length === 4)
    hex = hex.split('').map(char => char + char).join('')

  return `#${hex.slice(0, 6).toLowerCase()}`
}

function isHexColor(value: string): boolean {
  return /^#?(?:[0-9a-f]{3}|[0-9a-f]{4}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(value.trim())
}

function hexToHsv(hex: string): HsvColor {
  const value = Number.parseInt(hex.replace(/^#/, ''), 16)
  const r = ((value >> 16) & 0xFF) / 255
  const g = ((value >> 8) & 0xFF) / 255
  const b = (value & 0xFF) / 255
  const max = Math.max(r, g, b)
  const min = Math.min(r, g, b)
  const delta = max - min

  let h = 0
  if (delta !== 0) {
    if (max === r)
      h = 60 * (((g - b) / delta) % 6)
    else if (max === g)
      h = 60 * ((b - r) / delta + 2)
    else
      h = 60 * ((r - g) / delta + 4)
  }

  return {
    h: normalizeHue(h),
    s: max === 0 ? 0 : delta / max,
    v: max,
  }
}

function hexToRgb(hex: string): RgbColor {
  const value = Number.parseInt(toHex(hex).replace(/^#/, ''), 16)
  return {
    r: (value >> 16) & 0xFF,
    g: (value >> 8) & 0xFF,
    b: value & 0xFF,
  }
}

function hsvToRgb(hDeg: number, sRaw: number, vRaw: number): RgbColor {
  const h = normalizeHue(hDeg)
  const s = clamp01(sRaw)
  const v = clamp01(vRaw)
  const c = v * s
  const x = c * (1 - Math.abs((h / 60) % 2 - 1))
  const m = v - c

  let r = 0
  let g = 0
  let b = 0
  if (h < 60)
    [r, g, b] = [c, x, 0]
  else if (h < 120)
    [r, g, b] = [x, c, 0]
  else if (h < 180)
    [r, g, b] = [0, c, x]
  else if (h < 240)
    [r, g, b] = [0, x, c]
  else if (h < 300)
    [r, g, b] = [x, 0, c]
  else
    [r, g, b] = [c, 0, x]

  return {
    r: Math.round(clamp01(r + m) * 255),
    g: Math.round(clamp01(g + m) * 255),
    b: Math.round(clamp01(b + m) * 255),
  }
}

function hsvToHex(color: HsvColor): string {
  return rgbToHex(hsvToRgb(color.h, color.s, color.v))
}

function rgbToHex(color: RgbColor): string {
  return `#${toHexByte(color.r / 255)}${toHexByte(color.g / 255)}${toHexByte(color.b / 255)}`
}

function clampByte(value: number): number {
  return Number.isFinite(value)
    ? Math.max(0, Math.min(255, Math.round(value)))
    : 0
}

function formatRgbValue(value: number): string {
  return String(clampByte(value))
}

function toHexByte(value: number): string {
  return Math.round(clamp01(value) * 255).toString(16).padStart(2, '0')
}

function clamp01(value: number): number {
  return Math.max(0, Math.min(1, value))
}

function normalizeHue(value: number): number {
  return ((value % 360) + 360) % 360
}
</script>

<template>
  <div class="color-wheel-picker" :class="pickerClass" :data-wheel-style="activeWheelStyle">
    <div v-if="visible.wheel" class="color-wheel-picker__modes" role="tablist" :aria-label="text.wheelStyle">
      <button
        v-for="option in styleOptions"
        :key="option.id"
        class="color-wheel-picker__mode"
        :class="{ 'is-active': activeWheelStyle === option.id }"
        type="button"
        role="tab"
        :aria-selected="activeWheelStyle === option.id"
        :data-style="option.id"
        @click="selectWheelStyle(option.id)"
      >
        <svg class="color-wheel-picker__mode-icon" viewBox="0 0 12 12" aria-hidden="true">
          <circle cx="6" cy="6" r="4.8" fill="none" stroke="currentColor" stroke-width="1.2" />
          <rect v-if="option.id === 'sai2'" x="3.5" y="3.5" width="5" height="5" fill="none" stroke="currentColor" stroke-width="1" />
          <circle v-else-if="option.id === 'disc'" cx="6" cy="6" r="2.2" fill="currentColor" />
          <rect v-else x="6.5" y="3.8" width="3" height="4.4" rx="0.5" fill="currentColor" />
        </svg>
        <span>{{ option.label }}</span>
      </button>
    </div>

    <div v-if="visible.wheel && isUnifiedWheel" class="color-wheel-picker__unified-wrap">
      <div
        class="color-wheel-picker__unified"
        :class="{ 'is-dragging-hue': activeDrag === 'hue', 'is-dragging-sv': activeDrag === 'sv' }"
        :style="unifiedWheelStyle"
        @pointerdown.prevent="beginUnifiedDrag"
      >
        <div
          :id="hueId"
          class="color-wheel-picker__wheel color-wheel-picker__wheel--ring"
          role="slider"
          tabindex="0"
          :aria-label="text.hue"
          :aria-valuemin="0"
          :aria-valuemax="359"
          :aria-valuenow="Math.round(hsv.h)"
          :style="ringOuterStyle"
          @keydown="onHueKeydown"
        >
          <span
            class="color-wheel-picker__wheel-thumb"
            :class="{ 'is-light': hueThumbIsLight, 'is-active': activeDrag === 'hue' }"
            :style="hueThumbStyle"
          />
        </div>

        <div
          v-if="activeWheelStyle === 'sai2'"
          :id="svId"
          class="color-wheel-picker__sv color-wheel-picker__sv--inscribed"
          role="group"
          tabindex="0"
          :aria-label="`${text.saturation} / ${text.value}`"
          :style="unifiedSquareStyle"
          @keydown="onSvKeydown"
        >
          <span class="color-wheel-picker__sv-saturation" />
          <span class="color-wheel-picker__sv-value" />
          <span
            class="color-wheel-picker__sv-thumb"
            :class="{ 'is-light': currentThumbIsLight, 'is-active': activeDrag === 'sv' }"
            :style="svThumbStyle"
          />
        </div>

        <div
          v-else
          :id="svId"
          class="color-wheel-picker__sv color-wheel-picker__sv--disc"
          role="group"
          tabindex="0"
          :aria-label="`${text.saturation} / ${text.value}`"
          :style="discCanvasStyle"
          @keydown="onSvKeydown"
        >
          <canvas ref="discCanvas" class="color-wheel-picker__disc-canvas" />
          <span
            class="color-wheel-picker__sv-thumb"
            :class="{ 'is-light': currentThumbIsLight, 'is-active': activeDrag === 'sv' }"
            :style="svThumbStyle"
          />
        </div>
      </div>
    </div>

    <div v-else-if="visible.wheel" class="color-wheel-picker__pickers">
      <div
        :id="hueId"
        class="color-wheel-picker__wheel"
        :class="{ 'is-dragging': activeDrag === 'hue' }"
        role="slider"
        tabindex="0"
        :aria-label="text.hue"
        :aria-valuemin="0"
        :aria-valuemax="359"
        :aria-valuenow="Math.round(hsv.h)"
        :style="classicRingStyle"
        @keydown="onHueKeydown"
        @pointerdown.prevent="beginHueDrag"
      >
        <span class="color-wheel-picker__wheel-hole" />
        <span
          class="color-wheel-picker__wheel-thumb"
          :class="{ 'is-light': hueThumbIsLight, 'is-active': activeDrag === 'hue' }"
          :style="hueThumbStyle"
        />
      </div>

      <div
        :id="svId"
        class="color-wheel-picker__sv"
        role="group"
        tabindex="0"
        :aria-label="`${text.saturation} / ${text.value}`"
        :style="classicSvStyle"
        @keydown="onSvKeydown"
        @pointerdown.prevent="beginSvDrag"
      >
        <span class="color-wheel-picker__sv-saturation" />
        <span class="color-wheel-picker__sv-value" />
        <span
          class="color-wheel-picker__sv-thumb"
          :class="{ 'is-light': currentThumbIsLight, 'is-active': activeDrag === 'sv' }"
          :style="svThumbStyle"
        />
      </div>
    </div>

    <div class="color-wheel-picker__fields">
      <span
        class="color-wheel-picker__preview"
        :aria-label="text.current"
        :style="{ backgroundColor: hexValue }"
      />
      <label class="color-wheel-picker__hex">
        <span>{{ text.hex }}</span>
        <input :value="hexValue" spellcheck="false" @input="onHexInput">
      </label>
    </div>

    <div v-if="visible.rgbSliders" class="color-wheel-picker__rgb">
      <PainterSlider
        v-model="red"
        :label="text.red"
        :max="255"
        :min="0"
        :step="1"
        :format-value="formatRgbValue"
        :variant="density === 'compact' ? 'compact' : 'panel'"
      />
      <PainterSlider
        v-model="green"
        :label="text.green"
        :max="255"
        :min="0"
        :step="1"
        :format-value="formatRgbValue"
        :variant="density === 'compact' ? 'compact' : 'panel'"
      />
      <PainterSlider
        v-model="blue"
        :label="text.blue"
        :max="255"
        :min="0"
        :step="1"
        :format-value="formatRgbValue"
        :variant="density === 'compact' ? 'compact' : 'panel'"
      />
    </div>

    <div v-if="visible.palette" class="color-wheel-picker__palette" :aria-label="text.palette">
      <button
        v-for="swatch in normalizedSwatches"
        :key="swatch"
        class="color-wheel-picker__swatch"
        type="button"
        :aria-label="swatch"
        :class="{ 'is-active': swatch === toHex(model) }"
        :style="{ backgroundColor: swatch }"
        @click="selectSwatch(swatch)"
      />
    </div>
  </div>
</template>

<style scoped>
.color-wheel-picker {
  width: 100%;
  color: var(--saier-color-text, white);
  user-select: none;
}

.color-wheel-picker__modes {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 3px;
  padding: 2px;
  margin-bottom: 8px;
  border: 1px solid var(--saier-color-border, rgb(255 255 255 / 12%));
  border-radius: 6px;
  background: var(--saier-color-control-track, rgb(0 0 0 / 24%));
}

.color-wheel-picker__mode {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 3px;
  height: 22px;
  padding-inline: 4px;
  border: 1px solid transparent;
  border-radius: 4px;
  background: transparent;
  color: var(--saier-color-text-muted, rgb(255 255 255 / 72%));
  font-size: 10px;
  line-height: 1;
  cursor: pointer;
}

.color-wheel-picker__mode:hover {
  color: var(--saier-color-text, white);
}

.color-wheel-picker__mode.is-active {
  border-color: var(--saier-color-border-strong, rgb(255 255 255 / 22%));
  background: var(--saier-color-panel-raised, rgb(255 255 255 / 12%));
  color: var(--saier-color-text, white);
}

.color-wheel-picker__mode-icon {
  width: 11px;
  height: 11px;
  flex: none;
}

.color-wheel-picker__unified-wrap {
  display: flex;
  justify-content: center;
}

.color-wheel-picker__unified {
  position: relative;
  display: grid;
  place-items: center;
  touch-action: none;
  cursor: grab;
}

.color-wheel-picker__unified.is-dragging-hue {
  cursor: grabbing;
}

.color-wheel-picker__unified.is-dragging-sv {
  cursor: crosshair;
}

.color-wheel-picker__pickers {
  display: grid;
  grid-template-columns: auto minmax(92px, 1fr);
  gap: 12px;
  align-items: center;
}

.color-wheel-picker__wheel {
  position: relative;
  border-radius: 50%;
  background: conic-gradient(from 300deg, #f00, #ff0, #0f0, #0ff, #00f, #f0f, #f00);
  box-shadow: inset 0 0 0 1px var(--saier-color-border-strong, rgb(255 255 255 / 20%));
  touch-action: none;
  cursor: grab;
}

.color-wheel-picker__wheel.is-dragging {
  cursor: grabbing;
}

.color-wheel-picker__wheel--ring {
  position: absolute;
  inset: 50% auto auto 50%;
  transform: translate(-50%, -50%);
}

.color-wheel-picker__wheel--ring::after {
  content: '';
  position: absolute;
  inset: var(--wheel-ring-inset, 18px);
  border-radius: 50%;
  background: var(--saier-color-panel-raised, rgb(30 30 32));
  box-shadow: inset 0 0 0 1px var(--saier-color-border, rgb(255 255 255 / 14%));
  pointer-events: none;
}

.color-wheel-picker__wheel-hole {
  position: absolute;
  inset: var(--wheel-ring-inset, 18px);
  border-radius: 50%;
  background: var(--saier-color-panel-raised, rgb(30 30 32));
  box-shadow: inset 0 0 0 1px var(--saier-color-border, rgb(255 255 255 / 14%));
  pointer-events: none;
}

.color-wheel-picker__wheel-thumb,
.color-wheel-picker__sv-thumb {
  position: absolute;
  z-index: 3;
  width: 11px;
  height: 11px;
  border: 1.8px solid #fff;
  border-radius: 999px;
  background: transparent;
  box-shadow:
    0 0 0 1px rgb(0 0 0 / 58%),
    inset 0 0 0 1px rgb(0 0 0 / 28%);
  transform: translate(-50%, -50%);
  pointer-events: none;
  transition: transform 80ms ease;
}

.color-wheel-picker__wheel-thumb.is-light,
.color-wheel-picker__sv-thumb.is-light {
  border-color: rgb(24 26 30);
  box-shadow:
    0 0 0 1px rgb(255 255 255 / 72%),
    inset 0 0 0 1px rgb(255 255 255 / 45%);
}

.color-wheel-picker__wheel-thumb.is-active,
.color-wheel-picker__sv-thumb.is-active {
  transform: translate(-50%, -50%) scale(1.18);
}

.color-wheel-picker__wheel:focus-visible,
.color-wheel-picker__sv:focus-visible,
.color-wheel-picker__mode:focus-visible,
.color-wheel-picker__hex input:focus-visible,
.color-wheel-picker__swatch:focus-visible {
  outline: 2px solid var(--saier-color-focus, rgb(96 165 250 / 78%));
  outline-offset: 2px;
}

.color-wheel-picker__sv {
  position: relative;
  min-width: 0;
  overflow: hidden;
  border: 1px solid var(--saier-color-border-strong, rgb(255 255 255 / 22%));
  border-radius: 6px;
  touch-action: none;
  cursor: crosshair;
}

.color-wheel-picker__sv--inscribed {
  position: relative;
  z-index: 2;
  overflow: visible;
  border-radius: 1px;
}

.color-wheel-picker__sv--disc {
  position: relative;
  z-index: 2;
  overflow: visible;
  border: none;
  border-radius: 50%;
}

.color-wheel-picker__disc-canvas {
  display: block;
  width: 100%;
  height: 100%;
  border-radius: 50%;
  box-shadow: inset 0 0 0 1px var(--saier-color-border, rgb(255 255 255 / 16%));
  pointer-events: none;
}

.color-wheel-picker__sv-saturation,
.color-wheel-picker__sv-value {
  position: absolute;
  inset: 0;
  border-radius: inherit;
  pointer-events: none;
}

.color-wheel-picker__sv-saturation {
  background: linear-gradient(to right, #fff, transparent);
}

.color-wheel-picker__sv-value {
  background: linear-gradient(to top, #000, transparent);
}

.color-wheel-picker__fields {
  display: grid;
  grid-template-columns: 34px minmax(0, 1fr);
  gap: 10px;
  align-items: end;
  margin-top: 12px;
}

.color-wheel-picker__fields:first-child {
  margin-top: 0;
}

.color-wheel-picker__preview {
  width: 34px;
  height: 34px;
  border: 2px solid var(--saier-color-swatch-outline, rgb(255 255 255 / 82%));
  border-radius: 999px;
  box-shadow: inset 0 0 0 1px var(--saier-color-swatch-inset, rgb(0 0 0 / 40%));
}

.color-wheel-picker__hex {
  display: grid;
  min-width: 0;
  gap: 4px;
  color: var(--saier-color-text-muted, rgb(255 255 255 / 76%));
  font-size: 11px;
}

.color-wheel-picker__hex input {
  width: 100%;
  min-width: 0;
  height: 30px;
  border: 1px solid var(--saier-color-border, rgb(255 255 255 / 12%));
  border-radius: 6px;
  background: var(--saier-color-control-track, rgb(0 0 0 / 30%));
  color: var(--saier-color-text, white);
  font: inherit;
  padding-inline: 8px;
  text-transform: lowercase;
}

.color-wheel-picker__palette {
  display: grid;
  grid-template-columns: repeat(6, minmax(0, 1fr));
  gap: 6px;
  margin-top: 12px;
}

.color-wheel-picker__rgb {
  display: grid;
  gap: 9px;
  margin-top: 12px;
}

.color-wheel-picker__swatch {
  aspect-ratio: 1;
  min-width: 0;
  border: 1px solid var(--saier-color-border-strong, rgb(255 255 255 / 22%));
  border-radius: 6px;
  box-shadow: inset 0 0 0 1px var(--saier-color-swatch-inset, rgb(0 0 0 / 22%));
}

.color-wheel-picker__swatch.is-active {
  border-color: var(--saier-color-text, white);
  box-shadow:
    inset 0 0 0 1px var(--saier-color-swatch-inset, rgb(0 0 0 / 32%)),
    0 0 0 2px var(--saier-color-focus, rgb(96 165 250 / 70%));
}

.color-wheel-picker--compact .color-wheel-picker__modes {
  margin-bottom: 6px;
}

.color-wheel-picker--compact .color-wheel-picker__mode {
  height: 20px;
}

.color-wheel-picker--compact .color-wheel-picker__pickers {
  grid-template-columns: auto minmax(82px, 1fr);
  gap: 6px;
}

.color-wheel-picker--compact .color-wheel-picker__fields {
  grid-template-columns: 24px minmax(0, 1fr);
  gap: 6px;
  margin-top: 6px;
}

.color-wheel-picker--compact .color-wheel-picker__preview {
  width: 24px;
  height: 24px;
}

.color-wheel-picker--compact .color-wheel-picker__hex {
  gap: 3px;
}

.color-wheel-picker--compact .color-wheel-picker__hex > span {
  position: absolute;
  overflow: hidden;
  width: 1px;
  height: 1px;
  clip: rect(0 0 0 0);
  clip-path: inset(50%);
  white-space: nowrap;
}

.color-wheel-picker--compact .color-wheel-picker__hex input {
  height: 24px;
  padding-inline: 6px;
}

.color-wheel-picker--compact .color-wheel-picker__rgb {
  gap: 4px;
  margin-top: 6px;
}

.color-wheel-picker--compact .color-wheel-picker__rgb :deep(.painter-slider--compact) {
  height: 26px;
  padding-inline: 6px;
  --painter-slider-compact-track-size: 92px;
}

.color-wheel-picker--compact .color-wheel-picker__palette {
  grid-template-columns: repeat(8, 24px);
  gap: 4px;
  justify-content: start;
  margin-top: 6px;
}

.color-wheel-picker--compact .color-wheel-picker__swatch {
  border-radius: 5px;
}
</style>
