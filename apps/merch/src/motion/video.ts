import type { Direction } from './model'
import type { Composition } from './render'
import { showcaseContext } from '../showcase/render'
import { soundtrack } from './feedback'
import { clamp, fps, perform, seconds, videoSizes } from './model'
import { createScene } from './render'

export interface Movie {
  file: File
  sound: boolean
}

interface Job {
  canvas: HTMLCanvasElement
  draw: (time: number) => void
  progress: (fraction: number) => void
  signal: AbortSignal
}

const unavailable = '当前浏览器无法导出视频。请用新版 Safari 或 Chrome 打开工坊，或在同人摊位导出展示图。'
const unsupported = '视频编码失败，请关闭其他预览后重试，或换用支持视频导出的浏览器。'

function movie(input: Composition, parts: BlobPart[], mp4: boolean, sound: boolean): Movie {
  const ext = mp4 ? 'mp4' : 'webm'
  const name = `${[input.design.spec.id, input.action, input.poster.shape].join('-')}.${ext}`
  const file = new File(parts, name, { type: `video/${ext}` })
  if (!file.size)
    throw new Error(unsupported)
  return { file, sound }
}

/** The muxer is loaded only on export. Feed the encoder at fixed timestamps, respecting backpressure. */
async function encode(job: Job, input: Composition, sound: boolean): Promise<Movie | undefined> {
  const { canvas, progress, signal, draw } = job
  const { AudioBufferSource, BufferTarget, CanvasSource, Mp4OutputFormat, Output, Quality, WebMOutputFormat, canEncodeAudio, canEncodeVideo } = await import('mediabunny')
  const quality = new Quality({ bitrate: 7_500_000 })
  const audio = { numberOfChannels: 1, sampleRate: 48000, quality: new Quality({ bitrate: 96000 }) }

  for (const codec of ['avc', 'vp9', 'vp8'] as const) {
    signal.throwIfAborted()
    if (!await canEncodeVideo(codec, { width: canvas.width, height: canvas.height, frameRate: fps, quality }).catch(() => false))
      continue
    const mp4 = codec === 'avc'
    const target = new BufferTarget()
    const format = mp4 ? new Mp4OutputFormat({ fastStart: 'in-memory' }) : new WebMOutputFormat()
    const output = new Output({ target, format })
    const video = new CanvasSource(canvas, { codec, quality, keyFrameInterval: 1 })
    output.addVideoTrack(video, { frameRate: fps })
    const audioCodec = mp4 ? 'aac' : 'opus'
    const track = sound && await canEncodeAudio(audioCodec, audio).catch(() => false)
      ? new AudioBufferSource({ codec: audioCodec, quality: audio.quality })
      : undefined
    if (track)
      output.addAudioTrack(track)
    if (input.poster.demo) {
      output.setMetadataTags({
        artist: 'Ai_Floverse',
        description: 'Xiao Yun illustration commissioned by YunYouJun. Adapted for a merchandise preview. https://github.com/YunYouJun/yun',
        comment: 'Adapted from https://github.com/YunYouJun/yun by Ai_Floverse. CC BY-NC-SA 4.0 https://creativecommons.org/licenses/by-nc-sa/4.0/',
      })
    }
    try {
      await output.start()
      if (track) {
        await track.add(soundtrack(input.action))
        track.close()
      }
      const count = seconds * fps
      let last = performance.now()
      for (let i = 0; i < count; i++) {
        signal.throwIfAborted()
        draw(i / fps)
        await video.add(i / fps, 1 / fps)
        // Fast encoders may resolve synchronously. Give progress and cancel a chance to paint.
        if (performance.now() - last > 44) {
          progress(i / count)
          await new Promise(resolve => setTimeout(resolve, 0))
          last = performance.now()
        }
      }
      video.close()
      signal.throwIfAborted()
      await output.finalize()
      if (target.buffer?.byteLength)
        return movie(input, [target.buffer], mp4, !!track)
    }
    catch {
      signal.throwIfAborted()
      // Some hardware advertises a codec it cannot start at this resolution.
    }
    finally {
      if (output.state === 'started' || output.state === 'pending')
        await output.cancel().catch(() => {})
    }
  }
}

/** Older browsers can still record just the render canvas, without screen or microphone permissions. */
async function record(job: Job, input: Composition): Promise<Movie> {
  const { canvas, progress, signal, draw } = job
  if (typeof MediaRecorder === 'undefined' || !canvas.captureStream)
    throw new Error(unavailable)
  const type = ['video/mp4;codecs=avc1.42E028', 'video/mp4', 'video/webm;codecs=vp8', 'video/webm']
    .find(t => MediaRecorder.isTypeSupported(t))
  if (!type)
    throw new Error(unavailable)
  signal.throwIfAborted()
  const stream = canvas.captureStream(fps)
  let frame = 0
  try {
    const recorder = new MediaRecorder(stream, { mimeType: type, videoBitsPerSecond: 7_500_000 })
    const parts: Blob[] = []
    const result = await new Promise<Movie>((resolve, reject) => {
      function stop(): void {
        cancelAnimationFrame(frame)
        signal.removeEventListener('abort', stop)
        document.removeEventListener('visibilitychange', hide)
        if (recorder.state !== 'inactive')
          recorder.stop()
      }
      function hide(): void {
        if (document.hidden) {
          reject(new Error('录制已中断，请保持工坊在前台并重新导出。'))
          stop()
        }
      }
      recorder.ondataavailable = (e) => {
        if (e.data.size)
          parts.push(e.data)
      }
      recorder.onerror = () => {
        reject(new Error(unsupported))
        stop()
      }
      recorder.onstop = () => {
        stop()
        if (signal.aborted)
          reject(signal.reason)
        else if (!parts.length)
          reject(new Error(unsupported))
        else
          resolve(movie(input, parts, (parts[0]!.type || recorder.mimeType || type).startsWith('video/mp4'), false))
      }
      draw(0)
      recorder.start()
      signal.addEventListener('abort', stop, { once: true })
      document.addEventListener('visibilitychange', hide)
      if (document.hidden) {
        hide()
        return
      }
      const start = performance.now()
      function tick(now: number): void {
        const time = clamp((now - start) / 1000, 0, seconds)
        try {
          draw(time)
          progress(time / seconds)
          if (time < seconds)
            frame = requestAnimationFrame(tick)
          else
            stop()
        }
        catch (error) {
          reject(error)
          stop()
        }
      }
      frame = requestAnimationFrame(tick)
    })
    return result
  }
  finally {
    stream.getTracks().forEach(track => track.stop())
  }
}

function frameSource(input: Composition, direction: Direction, scale: number, progress: Job['progress'], signal: AbortSignal): Job & { dispose: () => void } {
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
    signal,
    progress,
    dispose() {
      scene.dispose()
      canvas.width = canvas.height = 1
    },
  }
}

/** Keep the chosen edge, but always start from an intact product independent of screen size. */
export async function makeMovie(input: Composition, direction: Direction, sound: boolean, progress: Job['progress'], signal: AbortSignal): Promise<Movie> {
  if (typeof VideoEncoder !== 'undefined' && typeof VideoFrame !== 'undefined') {
    const job = frameSource(input, direction, 1, progress, signal)
    try {
      const result = await encode(job, input, sound)
      if (result)
        return result
    }
    catch {
      signal.throwIfAborted()
      // A blocked codec module or partial WebCodecs implementation can still record the canvas.
    }
    finally {
      job.dispose()
    }
  }
  progress(0)
  const job = frameSource(input, direction, 2 / 3, progress, signal)
  try {
    return await record(job, input)
  }
  finally {
    job.dispose()
  }
}
