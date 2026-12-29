<script setup lang="ts">
import type { Action } from '../motion/model'
import type { Composition, MotionScene } from '../motion/render'
import type { Movie } from '../motion/video'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, useTemplateRef, watch } from 'vue'
import { clamp, seconds } from '../motion/model'
import { usePlayer } from '../motion/player'
import { createScene } from '../motion/render'
import { homeView } from '../motion/standee3d'
import { download, loadMovieEncoder } from '../output'
import { showcaseContext } from '../showcase/render'
import { useShowcase } from '../showcase/settings'
import { useWorkshop } from '../workshop'
import MotionPicker from './motion/MotionPicker.vue'
import MotionTransport from './motion/MotionTransport.vue'

const props = defineProps<{ action: Action, dock: string }>()
defineEmits<{ select: [action: Action] }>()
const ws = useWorkshop()
const studio = useShowcase()
const canvas = useTemplateRef('canvas')
const saveButton = useTemplateRef('saveButton')
const saveAgain = useTemplateRef('saveAgain')
const spatial = ref(false)
const orbit = ref(false)
const view = shallowRef(homeView)
let turn: { id: number, x: number, y: number, width: number, initial: typeof homeView } | undefined
const { pose, sound, playing, active, value, timeline, pendulum, hint, info, start, move, end, play, seek, scrub, reset, mute } = usePlayer(() => props.action, () => spatial.value ? (view.value.pitch < 0 ? -1 : 1) : 0)
const rotating = computed(() => spatial.value && orbit.value)
const cameraText = computed(() => `水平 ${Math.round(view.value.yaw * 180 / Math.PI)}°，俯仰 ${Math.round(view.value.pitch * 180 / Math.PI)}°`)
const ready = ref(false)
const progress = ref(0)
const saved = shallowRef<Movie>()
const exporting = ref(false)
const canShare = computed(() => saved.value && typeof navigator.share === 'function' && navigator.canShare?.({ files: [saved.value.file] }))
const disabled = computed(() => !ready.value || !ws.artwork || ws.busy || ws.exporting || studio.loadingMask)

const composition = computed<Composition>(() => {
  const { cutout, mask } = studio
  const alternate = cutout && !mask && ws.sampleCutout
  const sample = alternate && (props.action === 'shaker' ? ws.springSample : { artwork: alternate })
  return {
    design: sample ? { ...ws.design, ...sample } : ws.design,
    mask,
    action: props.action,
    cutout,
    poster: { ...studio.poster, shape: studio.videoShape },
    styling: { ...studio.styling },
    thickness: ws.thickness,
  }
})
let scene: MotionScene | undefined
let job: AbortController | undefined
let resize: ResizeObserver
let frame = 0

function release(): void {
  scene?.dispose()
  scene = undefined
}

function draw(): void {
  frame = 0
  const target = canvas.value
  if (!target || !ws.artwork)
    return
  const { width, height } = target.getBoundingClientRect()
  if (!width || !height)
    return
  const ratio = Math.min(2.25, Math.max(1.5, devicePixelRatio), 1536 / height)
  const w = Math.round(width * ratio)
  const h = Math.round(height * ratio)
  if (target.width !== w || target.height !== h) {
    target.width = w
    target.height = h
    release()
  }
  try {
    scene ??= createScene(composition.value, Math.max(1.3, w / (studio.videoShape === 'square' ? 464 : 384)), true)
    spatial.value = scene.spatial
    scene.draw(showcaseContext(target, false), spatial.value ? { ...pose.value, camera: view.value } : pose.value)
    ready.value = true
  }
  catch {
    ready.value = false
    ws.notice = '互动预览绘制失败，请尝试缩小图片后重新导入。'
  }
}

function schedule(): void {
  if (!frame)
    frame = requestAnimationFrame(draw)
}

function pointerDown(e: PointerEvent): void {
  if (!spatial.value || !(orbit.value || e.shiftKey)) {
    start(e)
    return
  }
  if (!e.isPrimary || e.button !== 0)
    return
  const target = e.currentTarget as HTMLCanvasElement
  turn = { id: e.pointerId, x: e.clientX, y: e.clientY, width: target.clientWidth, initial: view.value }
  target.setPointerCapture(e.pointerId)
  active.value = true
}

function rotate(yaw: number, pitch: number): void {
  view.value = { yaw: yaw % (2 * Math.PI), pitch: clamp(pitch, -Math.PI / 2, Math.PI / 2) }
}

function pointerMove(e: PointerEvent): void {
  if (!turn)
    return move(e)
  if (e.pointerId !== turn.id)
    return
  const scale = Math.PI / turn.width
  rotate(turn.initial.yaw - (e.clientX - turn.x) * scale * 2, turn.initial.pitch + (e.clientY - turn.y) * scale)
}

function pointerEnd(e: PointerEvent): void {
  if (!turn)
    return end(e)
  if (e.pointerId !== turn.id)
    return
  if (e.type === 'pointerup')
    pointerMove(e)
  else
    view.value = turn.initial
  turn = undefined
  active.value = false
}

function adjust(x: number, y: number): void {
  if (rotating.value)
    rotate(view.value.yaw - x * Math.PI / 12, view.value.pitch + y * Math.PI / 12)
  else
    seek(value.value + (x - y) * 5)
}

function restore(): void {
  reset()
  turn = undefined
  orbit.value = false
  view.value = homeView
}

watch(view, () => {
  saved.value = undefined
  schedule()
})
watch(() => props.action, () => {
  turn = undefined
  orbit.value = false
  view.value = homeView
  spatial.value = false
})

function cancel(): void {
  job?.abort()
}

async function save(): Promise<void> {
  if (disabled.value)
    return
  const controller = new AbortController()
  job = controller
  const { signal } = controller
  const input = composition.value
  const direction = spatial.value ? { ...pose.value, camera: view.value } : pose.value
  const audio = sound.value
  ws.exporting = exporting.value = true
  saved.value = undefined
  ws.notice = ''
  progress.value = 0
  if (playing.value)
    play()
  try {
    const { makeMovie } = await loadMovieEncoder()
    const result = await makeMovie(input, direction, audio, fraction => progress.value = Math.floor(fraction * 100), signal)
    if (signal.aborted)
      return
    // The user may have changed the layout while the independent export was running.
    if (input === composition.value && audio === sound.value && (!direction.camera || view.value === direction.camera))
      saved.value = result
    download(result.file.name, result.file)
    if (audio && !result.sound)
      ws.notice = '已导出视频。当前设备无法编码音效，已保留静音画面。'
  }
  catch (error) {
    if (!signal.aborted)
      ws.notice = error instanceof Error ? error.message : '视频导出失败，请稍后重试。'
  }
  finally {
    job = undefined
    ws.exporting = exporting.value = false
    await nextTick()
    if (!document.activeElement || document.activeElement === document.body)
      (saveAgain.value ?? saveButton.value)?.focus({ preventScroll: true })
  }
}

async function share(): Promise<void> {
  if (!saved.value)
    return
  try {
    await navigator.share({ files: [saved.value.file] })
  }
  catch (error) {
    if (!(error instanceof DOMException && error.name === 'AbortError'))
      ws.notice = '当前浏览器无法直接分享，请保存视频后分享。'
  }
}

defineExpose({ save })
watch(composition, () => {
  release()
  saved.value = undefined
  schedule()
})
watch(() => ws.artwork, () => {
  cancel()
  reset()
})
watch(sound, () => { saved.value = undefined })
// Queue the draw before the next physics tick. A deferred watcher can otherwise
// see the previous draw still pending and skip every second animation frame.
watch(pose, schedule, { flush: 'sync' })
onMounted(() => {
  resize = new ResizeObserver(schedule)
  resize.observe(canvas.value!)
})
onBeforeUnmount(() => {
  cancel()
  resize.disconnect()
  cancelAnimationFrame(frame)
  release()
})
</script>

<template>
  <div class="motion-frame" :class="studio.videoShape">
    <canvas
      ref="canvas" role="slider" tabindex="0" :class="{ active }"
      :aria-label="rotating ? '转视角，左右旋转，上下俯仰' : `${info.label}，${hint}`"
      :aria-valuemin="rotating ? -360 : pendulum ? -100 : 0" :aria-valuemax="rotating ? 360 : 100"
      :aria-valuenow="rotating ? Math.round(view.yaw * 180 / Math.PI) : value" :aria-valuetext="rotating ? cameraText : `${value}%`" aria-keyshortcuts="Space Enter Home End ArrowLeft ArrowRight ArrowUp ArrowDown"
      @pointerdown="pointerDown" @pointermove="pointerMove" @pointerup="pointerEnd" @pointercancel="pointerEnd" @lostpointercapture="pointerEnd"
      @keydown.left.prevent="adjust(-1, 0)" @keydown.right.prevent="adjust(1, 0)"
      @keydown.up.prevent="adjust(0, -1)" @keydown.down.prevent="adjust(0, 1)"
      @keydown.home.prevent="restore" @keydown.end.prevent="rotating ? rotate(Math.PI, 0) : seek(100)"
      @keydown.enter.prevent="!$event.repeat && play()" @keydown.space.prevent="!$event.repeat && play()"
    />
    <div v-if="spatial" class="view-controls" role="group" aria-label="3D 摇摇乐">
      <button aria-label="拨动" :aria-pressed="!orbit" @click="orbit = false">
        <span class="i-ph-hand-grabbing" />拨动
      </button>
      <button aria-label="转视角" :aria-pressed="orbit" @click="orbit = true">
        <span class="i-ph-cube" />转视角
      </button>
      <button aria-label="恢复初始视角" title="恢复初始视角" @click="view = homeView">
        <span class="i-ph-arrow-counter-clockwise" />
      </button>
    </div>
  </div>
  <div v-if="saved" class="motion-saved" role="status">
    <span class="motion-status">
      <span class="i-ph-check-circle-fill" />已生成 {{ saved.file.type === 'video/mp4' ? 'MP4' : 'WebM' }}
    </span>
    <button ref="saveAgain" @click="download(saved.file.name, saved.file)">
      再次保存
    </button>
    <button v-if="canShare" @click="share">
      分享
    </button>
    <button class="icon-button" aria-label="关闭视频提示" @click="saved = undefined">
      <span class="i-ph-x" />
    </button>
  </div>
  <div v-else class="motion-hint">
    <span class="motion-hint-pill">
      <span :class="exporting ? 'i-ph-film-strip' : 'i-ph-hand-tap'" />
      {{ exporting ? '请保持页面在前台' : rotating ? '左右旋转 · 上下俯仰' : hint }}
    </span>
  </div>

  <!-- Keep playback, pointer and export state in one place as the dock changes grid areas. -->
  <Teleport defer :to="`#${dock}`">
    <div class="player-strip" :class="{ exporting }">
      <div class="player-heading">
        <h3>试玩动效</h3>
        <span>不改变印刷稿</span>
      </div>
      <MotionPicker :action="action" @select="$emit('select', $event)" />
      <MotionTransport
        :playing="playing" :sound="sound" :disabled="!ready || exporting" :action="action"
        :time="timeline ? pose.time : null" :amount="value"
        @play="play" @reset="restore" @mute="mute" @seek="seek" @scrub="scrub"
      />
      <div v-if="exporting" class="movie-progress">
        <progress :value="progress" max="100" aria-label="视频导出进度" />
        <span role="status">生成视频 {{ progress }}%</span>
        <button class="button" aria-label="取消导出" @click="cancel">
          取消
        </button>
      </div>
      <button v-else ref="saveButton" class="button export-video" :aria-label="`导出完整视频 · ${seconds} 秒`" :disabled="disabled" @click="save">
        <span class="i-ph-film-strip" />
        <span>导出<span class="full-label">完整</span><span class="video-label">视频</span><span class="duration"> · {{ seconds }} 秒</span></span>
      </button>
    </div>
  </Teleport>
</template>

<style scoped>
.motion-frame {
  position: absolute;
  inset: calc(var(--motion-bar) + clamp(10px, 3cqh, 24px)) clamp(10px, 2cqw, 28px) clamp(46px, 7cqh, 60px);
  container-type: size;
  display: grid;
  place-items: center;
}
canvas {
  touch-action: none;
  cursor: grab;
  width: min(100cqw, 75cqh);
  height: min(133.3333cqw, 100cqh);
  border-radius: 10px;
  box-shadow:
    0 0 0 1px var(--saier-color-border),
    0 3px 8px -2px rgb(var(--saier-color-shade) / 10%),
    0 18px 38px -10px rgb(var(--saier-color-shade) / 24%);
}
.view-controls {
  position: absolute;
  top: 6px;
  display: flex;
  gap: 2px;
  padding: 3px;
  border: 1px solid var(--saier-color-border);
  border-radius: 20px;
  background: var(--saier-color-panel);
  box-shadow: var(--saier-shadow-control);
}
.view-controls button {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  min-height: 30px;
  min-width: 30px;
  padding-inline: 8px;
  border-radius: 16px;
  font-size: 12px;
}
.view-controls [aria-pressed='true'] {
  color: var(--saier-color-accent);
  background: color-mix(in srgb, currentColor 12%, transparent);
}
@media (pointer: coarse) {
  .view-controls button {
    min-width: 44px;
    min-height: 44px;
    border-radius: 22px;
  }
  .view-controls {
    border-radius: 26px;
  }
}
.view-controls span {
  font-size: 16px;
}
@container (max-height: 315px) {
  .view-controls {
    top: 0;
    right: 0;
    flex-direction: column;
  }
  .view-controls button {
    font-size: 0;
    gap: 0;
  }
}
@container stage-motion (max-height: 290px) {
  .view-controls {
    top: auto;
    bottom: 0;
    right: -44px;
  }
}
canvas.active {
  cursor: grabbing;
}
.square canvas {
  height: min(100cqw, 100cqh);
  width: min(100cqw, 100cqh);
}
.story canvas {
  width: min(100cqw, 56.25cqh);
  height: min(177.7778cqw, 100cqh);
}
.motion-hint,
.motion-saved,
.motion-status,
.player-heading,
.movie-progress {
  display: flex;
  align-items: center;
}
.motion-hint,
.motion-saved {
  position: absolute;
  inset: auto 0 0;
  justify-content: center;
  gap: 7px;
  min-height: clamp(44px, 6.8cqh, 58px);
  color: var(--saier-color-text-muted);
  font-size: clamp(13px, 2cqw, 14px);
}
.motion-hint-pill {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 5px 14px;
  border-radius: 999px;
  background: color-mix(in srgb, var(--saier-color-panel) 88%, transparent);
  border: 1px solid var(--saier-color-border);
  box-shadow: var(--saier-shadow-control);
}
.motion-hint-pill span {
  color: var(--saier-color-accent);
  font-size: 17px;
}
.motion-saved {
  background: var(--saier-color-panel);
  border-top: 1px solid var(--saier-color-border);
  box-shadow: 0 -2px 12px -4px rgb(var(--saier-color-shade) / 12%);
  white-space: nowrap;
}
.motion-saved button {
  color: var(--saier-color-selected-text);
  min-height: 44px;
  min-width: 44px;
  padding-inline: 12px;
  border-radius: 999px;
  font-weight: 600;
}
.motion-status {
  gap: 5px;
}
.motion-status span {
  color: var(--saier-color-positive);
}
@container (max-width: 325px) {
  .motion-saved {
    gap: 3px;
    font-size: 12px;
  }
}
@container (max-height: 290px) {
  .motion-frame {
    inset: 8px 49px 33px;
  }
  .motion-frame:has(+ .motion-saved) {
    bottom: 48px;
  }
  .motion-hint {
    min-height: 32px;
    font-size: 12px;
  }
  .motion-hint-pill {
    padding: 2px 10px;
  }
}
@container (max-height: 164px) {
  .motion-hint {
    display: none;
  }
  .motion-frame {
    bottom: 6px;
  }
}
/* Only the wide desktop inspector and focus mode have room for a 2×2 ticket. */
.player-strip {
  --motion-cell: clamp(56px, 50cqh - 94px, 104px);
  --motion-symbol: clamp(26px, 10cqh, 37px);
  --motion-label-gap: clamp(2px, 1cqh, 6px);
  height: 100%;
  max-width: 560px;
  margin: auto;
  padding: 0 clamp(12px, 6cqw, 26px);
  display: flex;
  flex-direction: column;
  justify-content: center;
  gap: clamp(8px, 3.5cqh, 18px);
}
.player-heading {
  justify-content: space-between;
  font-size: 12px;
  color: var(--saier-color-text-muted);
}
.player-heading span {
  font-size: 11px;
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--saier-color-surface);
}
.player-heading h3 {
  margin: 0;
  font-size: 16px;
  font-weight: 650;
  letter-spacing: 0.04em;
  color: var(--saier-color-text);
}
.movie-progress,
button.export-video {
  min-height: 48px;
  white-space: nowrap;
}
button.export-video {
  background: linear-gradient(180deg, var(--motion-cta-top), transparent 72%), var(--motion-press);
  border-color: transparent;
  color: var(--motion-on-press);
  box-shadow:
    inset 0 1px 0 var(--motion-cta-top),
    var(--motion-cta-shadow);
  padding-inline: 6px;
  gap: 9px;
  font-size: 15px;
  letter-spacing: 0.04em;
  font-weight: 650;
  border-radius: 11px;
}
.export-video .i-ph-film-strip {
  font-size: 21px;
}
@media (hover: hover) {
  button.export-video:hover:enabled {
    background: linear-gradient(180deg, var(--motion-cta-top), transparent 72%), color-mix(in srgb, var(--motion-press), var(--motion-on-press) 10%);
    border-color: transparent;
  }
}
@media (prefers-reduced-motion: no-preference) {
  button.export-video {
    transition: transform 140ms cubic-bezier(0.22, 1, 0.36, 1), box-shadow 140ms ease;
  }
  button.export-video:active:enabled {
    transform: translateY(1px) scale(0.99);
  }
}
.movie-progress {
  position: relative;
  justify-content: space-between;
  font-size: 13px;
  font-weight: 600;
}
.movie-progress button {
  min-height: 44px;
}
progress {
  flex: 1;
  min-width: 0;
  width: 0;
  margin-right: 8px;
  height: 9px;
  accent-color: var(--saier-color-accent);
}
.movie-progress span {
  margin-right: 12px;
}
@container player (min-height: 370px) {
  .motion-controls {
    border-top: 1px solid var(--saier-color-border);
    padding-top: clamp(8px, 2.3cqh, 14px);
  }
}
@container player (max-height: 262px) {
  .player-strip {
    --motion-cell: clamp(50px, 100cqh - 162px, 68px);
    --motion-symbol: clamp(26px, 100cqh - 190px, 31px);
    --motion-caption: 13px;
    --motion-label-gap: 2px;
    padding-inline: clamp(12px, 4cqw, 20px);
    gap: clamp(3px, 10cqh - 13px, 10px);
  }
  .player-heading span {
  font-size: 11px;
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--saier-color-surface);
}
.player-heading h3 {
    font-size: 14px;
  }
}
@container player (max-height: 195px) {
  .player-strip {
    gap: 4px;
  }
  .movie-progress,
  button.export-video {
    min-height: 44px;
  }
}
@container player (max-height: 179px) {
  .player-heading {
    display: none;
  }
}
@container player (max-height: 152px) {
  .player-strip {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    grid-template-rows: auto 44px;
    align-content: center;
    gap: 5px;
    padding-inline: 8px;
  }
  .motion-modes {
    grid-column: 1 / -1;
  }
  .export-video .i-ph-film-strip,
  .duration,
  .motion-controls:has(+ .movie-progress) {
    display: none;
  }
  .movie-progress {
    grid-column: 1 / -1;
  }
  button.export-video {
    width: 112px;
    font-size: 14px;
    letter-spacing: 0;
  }
}
@container player (max-height: 152px) and (max-width: 310px) {
  .full-label {
    display: none;
  }
  button.export-video {
    width: 76px;
  }
}
@container player (max-height: 152px) and (max-width: 260px) {
  .video-label {
    display: none;
  }
  button.export-video {
    width: 48px;
  }
}
</style>
