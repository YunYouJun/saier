<script setup lang="ts">
import type { Action } from '../motion/model'
import type { Composition, MotionScene } from '../motion/render'
import type { Movie } from '../motion/video'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, useTemplateRef, watch } from 'vue'
import { seconds } from '../motion/model'
import { usePlayer } from '../motion/player'
import { createScene } from '../motion/render'
import { download } from '../output'
import { showcaseContext } from '../showcase/render'
import { useShowcase } from '../showcase/settings'
import { useWorkshop } from '../workshop'

const props = defineProps<{ action: Action }>()
const ws = useWorkshop()
const studio = useShowcase()
const canvas = useTemplateRef('canvas')
const saveButton = useTemplateRef('saveButton')
const saveAgain = useTemplateRef('saveAgain')
const { pose, sound, playing, active, value, pendulum, hint, info, start, move, end, play, seek, reset, mute } = usePlayer(() => props.action)
const ready = ref(false)
const progress = ref(0)
const saved = shallowRef<Movie>()
const exporting = ref(false)
const canShare = computed(() => saved.value && typeof navigator.share === 'function' && navigator.canShare?.({ files: [saved.value.file] }))
const disabled = computed(() => !ready.value || !ws.artwork || ws.busy || ws.exporting || studio.loadingMask)
const meter = computed(() => `${pendulum.value ? value.value / 2 + 50 : value.value}%`)
const composition = computed<Composition>(() => {
  const { cutout, mask } = studio
  const alternate = cutout && !mask && ws.sampleCutout
  return {
    design: alternate ? { ...ws.design, artwork: alternate } : ws.design,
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
    scene ??= createScene(composition.value, Math.max(1.3, w / (studio.videoShape === 'square' ? 464 : 384)))
    scene.draw(showcaseContext(target, false), pose.value)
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
  const direction = pose.value
  const audio = sound.value
  ws.exporting = exporting.value = true
  saved.value = undefined
  ws.notice = ''
  progress.value = 0
  if (playing.value)
    play()
  try {
    const { makeMovie } = await import('../motion/video')
    const result = await makeMovie(input, direction, audio, fraction => progress.value = Math.floor(fraction * 100), signal)
    if (signal.aborted)
      return
    // The user may have changed the layout while the independent export was running.
    if (input === composition.value)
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
watch(pose, schedule)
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
      :aria-label="`${info.label}，${hint}`" :aria-valuemin="pendulum ? -100 : 0" :aria-valuemax="100"
      :aria-valuenow="value" :aria-valuetext="`${value}%`" aria-keyshortcuts="Space Enter Home End ArrowLeft ArrowRight"
      @pointerdown="start" @pointermove="move" @pointerup="end" @pointercancel="end" @lostpointercapture="end"
      @keydown.left.prevent="seek(value - 5)" @keydown.right.prevent="seek(value + 5)"
      @keydown.up.prevent="seek(value + 5)" @keydown.down.prevent="seek(value - 5)"
      @keydown.home.prevent="reset" @keydown.end.prevent="seek(100)"
      @keydown.enter.prevent="play" @keydown.space.prevent="play"
    />
  </div>
  <div class="motion-dock">
    <div v-if="saved" class="motion-saved acrylic" role="status">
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
      <span :class="exporting ? 'i-ph-film-strip' : 'i-ph-hand-tap'" />
      {{ exporting ? '请保持页面在前台' : hint }}
    </div>
    <div v-if="exporting" class="motion-controls rendering acrylic">
      <span role="status">生成视频 {{ progress }}%</span>
      <progress :value="progress" max="100" aria-label="视频导出进度" />
      <button class="button" aria-label="取消导出" @click="cancel">
        取消
      </button>
    </div>
    <div v-else class="motion-controls acrylic">
      <div class="transport">
        <button class="icon-button play" :disabled="!ready" :aria-label="playing ? '暂停演示' : '播放演示'" :title="playing ? '暂停演示' : '播放完整演示'" @click="play">
          <span :class="playing ? 'i-ph-pause-fill' : 'i-ph-play-fill'" />
        </button>
        <button class="icon-button" aria-label="复位" title="复位" @click="reset">
          <span class="i-ph-arrow-counter-clockwise" />
        </button>
        <button class="icon-button" :aria-pressed="sound" aria-label="音效与触感" title="音效与触感，导出时包含音效" @click="mute">
          <span :class="sound ? 'i-ph-speaker-high' : 'i-ph-speaker-slash'" />
        </button>
      </div>
      <input
        type="range" :aria-label="pendulum ? '挂件摆幅' : '互动进度'" :min="pendulum ? -100 : 0" max="100"
        :value="value" :style="{ '--progress': meter }" @input="seek(($event.target as HTMLInputElement).valueAsNumber)"
      >
      <button ref="saveButton" class="button primary" aria-label="导出视频" :disabled="disabled" @click="save">
        <span class="i-ph-film-strip" />导出视频 <small>{{ seconds }}s</small>
      </button>
    </div>
  </div>
</template>

<style scoped>
.motion-frame {
  position: absolute;
  inset: var(--room-top) 12px calc(104px + clamp(12px, 2dvh, 23px));
  container-type: size;
  display: grid;
  place-items: center;
}
canvas {
  touch-action: none;
  cursor: grab;
  width: min(100cqw, 75cqh);
  height: min(133.3333cqw, 100cqh);
  border-radius: 12px;
  box-shadow:
    0 1px 3px var(--saier-color-border-control),
    0 14px 40px -11px rgb(var(--saier-color-shade) / 30%);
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
.motion-dock {
  position: absolute;
  bottom: clamp(12px, 2dvh, 23px);
  left: 50%;
  translate: -50% 0;
  width: min(438px, 100% - 16px);
  display: grid;
  justify-items: center;
  gap: 8px;
}
.motion-hint,
.motion-saved,
.motion-controls,
.transport {
  display: flex;
  align-items: center;
}
.motion-hint {
  font-size: 13px;
  gap: 6px;
  color: var(--saier-color-text-muted);
}
.motion-hint span {
  font-size: 17px;
}
.motion-controls {
  width: 100%;
  border-radius: 16px;
  padding: 5px;
  gap: 10px;
  font-size: 13px;
  font-weight: 550;
}
.motion-controls .icon-button {
  min-width: 38px;
  min-height: 38px;
  border-radius: 11px;
}
.play,
.motion-controls [aria-pressed='true'] {
  background: var(--saier-color-active);
  color: var(--saier-color-selected-text);
}
.motion-controls input {
  height: 38px;
  flex: 1;
  width: 0;
  min-width: 38px;
  margin-right: 6px;
}
.motion-controls .button {
  font-size: 14px;
  font-weight: 600;
  min-height: 40px;
  border-radius: 11px;
  padding-inline: 12px;
}
.motion-controls small {
  font-size: 12px;
  font-weight: 500;
  opacity: 0.85;
}
.rendering {
  padding-left: 14px;
  gap: 12px;
  white-space: nowrap;
}
progress {
  flex: 1;
  width: 100%;
  height: 8px;
  accent-color: var(--saier-color-accent);
}
.motion-saved {
  gap: 8px;
  font-size: 13px;
  padding-left: 10px;
  border-radius: 12px;
  white-space: nowrap;
}
.motion-saved button {
  color: var(--saier-color-selected-text);
  min-height: 34px;
  font-weight: 600;
}
.motion-status {
  display: inline-flex;
  align-items: center;
  gap: 5px;
}
.motion-status span {
  color: var(--saier-color-positive);
}
@container (max-width: 360px) {
  .motion-controls small {
    display: none;
  }
  .motion-controls .button {
    padding-inline: 8px;
  }
  .motion-controls {
    gap: 6px;
  }
}
@container (max-height: 420px) {
  .motion-dock {
    bottom: 6px;
    gap: 4px;
  }
  .motion-frame {
    bottom: 106px;
  }
}
@container (max-height: 335px) and (max-width: 509px) {
  .motion-hint,
  .motion-saved + .motion-controls {
    display: none;
  }
  .motion-saved {
    min-height: 48px;
  }
  .motion-frame {
    inset: 54px 5px 64px;
  }
}
@container (min-width: 510px) and (max-height: 420px) {
  .motion-frame {
    inset: 8px 142px 8px 160px;
  }
  .motion-dock {
    width: 126px;
    inset: 50% 8px auto auto;
    translate: 0 -50%;
    gap: 10px;
  }
  .motion-controls {
    flex-direction: column;
    gap: 4px;
    padding: 5px;
  }
  .motion-controls input {
    width: 92%;
    flex: none;
    height: 32px;
    margin-right: 0;
  }
  .motion-controls .button {
    width: 100%;
    padding-inline: 4px;
  }
  .motion-hint,
  .motion-saved {
    text-align: center;
    font-size: 12px;
  }
  .motion-hint span {
    display: none;
  }
  .motion-saved {
    width: 100%;
    flex-wrap: wrap;
    justify-content: center;
    gap: 2px 5px;
    padding: 4px 1px;
  }
  .motion-saved .icon-button {
    min-width: 32px;
  }
  .rendering {
    gap: 10px;
  }
  progress {
    flex: none;
  }
}
@container (max-height: 215px) {
  .motion-saved + .motion-controls {
    display: none;
  }
}
</style>
