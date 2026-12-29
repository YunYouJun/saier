import type { Movie, VideoJob } from '../videoEncode'
import type { Direction } from './model'
import type { Composition } from './render'
import { showcaseContext } from '../showcase/render'
import { encodeCanvasVideo } from '../videoEncode'
import { soundtrack } from './feedback'
import { fps, perform, seconds, videoSizes } from './model'
import { createScene } from './render'

export type { Movie }

function frameSource(
  input: Composition,
  direction: Direction,
  sound: boolean,
  scale: number,
  progress: VideoJob['progress'],
  signal: AbortSignal,
): VideoJob & { dispose: () => void } {
  signal.throwIfAborted()
  const canvas = document.createElement('canvas')
  const [width, height] = videoSizes[input.poster.shape]
  canvas.width = width * scale
  canvas.height = height * scale
  const ctx = showcaseContext(canvas, false)
  const scene = createScene(input, canvas.width / (input.poster.shape === 'square' ? 464 : 384))
  return {
    canvas,
    draw: t => scene.draw(ctx, perform(input.action, t, direction)),
    duration: seconds,
    fps,
    baseName: [input.design.spec.id, input.action, input.poster.shape].join('-'),
    demo: input.poster.demo,
    audioBuffer: sound ? () => soundtrack(input.action) : undefined,
    signal,
    progress,
    dispose() {
      scene.dispose()
      canvas.width = canvas.height = 1
    },
  }
}

/** Keep the chosen edge, but always start from an intact product independent of screen size. */
export function makeMovie(
  input: Composition,
  direction: Direction,
  sound: boolean,
  progress: VideoJob['progress'],
  signal: AbortSignal,
): Promise<Movie> {
  return encodeCanvasVideo(scale => frameSource(input, direction, sound, scale, progress, signal))
}
