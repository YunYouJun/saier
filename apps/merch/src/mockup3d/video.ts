import type { DieCutContourResult } from '@saier/print'
import type { AcrylicPrintMode, PrintCraftFinish } from '@saier/print-web'
import type { VideoShape } from '../motion/model'
import type { Movie, VideoJob } from '../videoEncode'
import type { Design } from '../workshop'
import type { TurntablePreset, TurntableSpeed } from './animation'
import { createPrintMockup3DRenderer, resolvePrintMockupPreset } from '@saier/print-web'
import { fps, videoSizes } from '../motion/model'
import { renderSheet } from '../render'
import { encodeCanvasVideo } from '../videoEncode'
import { sampleTurntablePose, turntableDuration } from './animation'

export interface MockupVideoInput {
  design: Design
  contour: DieCutContourResult | null
  thicknessMm: number
  preset: TurntablePreset
  speed: TurntableSpeed
  shape: VideoShape
  anchorYaw: number
  anchorPitch: number
  finish: PrintCraftFinish
  printMode: AcrylicPrintMode
  proof: boolean
  dark: boolean
  demo: boolean
}

function createMockupJob(
  input: MockupVideoInput,
  scale: number,
  progress: VideoJob['progress'],
  signal: AbortSignal,
): VideoJob & { dispose: () => void } {
  signal.throwIfAborted()
  const canvas = document.createElement('canvas')
  const [width, height] = videoSizes[input.shape]
  canvas.width = Math.max(2, Math.round(width * scale))
  canvas.height = Math.max(2, Math.round(height * scale))
  const renderer = createPrintMockup3DRenderer(canvas)
  if (!renderer)
    throw new Error('当前浏览器无法使用 WebGL2，无法导出 3D 展示视频。')

  const texture = document.createElement('canvas')
  renderSheet(texture, input.design, 'texture', [1024, 1024])
  const duration = turntableDuration(input.speed)
  const spec = input.design.spec
  const preset3d = resolvePrintMockupPreset(spec)

  return {
    canvas,
    duration,
    fps,
    baseName: `${spec.id}-3d-${input.preset}-${input.shape}`,
    demo: input.demo,
    progress,
    signal,
    draw(time: number) {
      const phase = ((time / duration) % 1 + 1) % 1
      const pose = sampleTurntablePose(
        input.preset,
        phase,
        input.anchorYaw,
        input.anchorPitch,
        1,
      )
      renderer.render({
        preset: preset3d,
        template: spec,
        contour: input.contour,
        thicknessMm: input.thicknessMm,
        yaw: pose.yaw,
        pitch: pose.pitch,
        finish: input.finish,
        spineMm: spec.spine_width_mm ?? 0,
        softProof: input.proof,
        isDark: input.dark,
        timeSec: pose.shimmerTime,
        artworkSource: texture,
        artworkVersion: 1,
        acrylicDieCut: input.design.dieCut,
        acrylicMarginMm: spec.bleed_mm,
        acrylicPrintMode: input.printMode,
      })
    },
    dispose() {
      renderer.dispose()
      texture.width = texture.height = 1
      canvas.width = canvas.height = 1
    },
  }
}

export function makeMockupMovie(
  input: MockupVideoInput,
  progress: VideoJob['progress'],
  signal: AbortSignal,
): Promise<Movie> {
  return encodeCanvasVideo(scale => createMockupJob(input, scale, progress, signal))
}
