import type { Action, Pose } from './model'
import { fps, perform, seconds, starDrop } from './model'

const sampleRate = 48000
type Cue = 'link' | 'paper' | 'film' | 'glue' | 'snap' | 'spring'

/** Trigger on crossings, so holding the pointer still never repeats a sound. */
function crossing(action: Action, before: Pose, after: Pose): Cue | undefined {
  const a = before.amount
  const b = after.amount
  if (action === 'shaker') {
    const crossed = (a < 0 && b >= 0) || (a > 0 && b <= 0)
    const z = before.depth ?? 0
    const nextZ = after.depth ?? 0
    const crossedDepth = (z < 0 && nextZ >= 0) || (z > 0 && nextZ <= 0)
    return (crossed && Math.abs(after.velocity) > 2) || (crossedDepth && Math.abs(after.depthSpeed ?? 0) > 2) ? 'spring' : undefined
  }
  if (action === 'swing') {
    if (Math.abs(after.velocity) > 0.62 && starDrop(after).touching && !starDrop(before).touching)
      return 'link'
    return
  }
  const limit = action === 'tear' ? 0.77 : action === 'open' ? 0.52 : 0.84
  if ((a < limit && b >= limit) || (action === 'peel' && a > 0.025 && b <= 0.025))
    return 'snap'
  const steps = action === 'tear' ? 33 : 21
  if (Math.floor(a * steps) === Math.floor(b * steps) || Math.min(a, b) > limit)
    return
  return action === 'peel' ? 'glue' : action === 'open' ? 'film' : 'paper'
}

function duration(cue: Cue): number {
  return cue === 'link' ? 0.19 : cue === 'spring' ? 0.14 : 0.095
}

// Short filtered noise bursts and inharmonic metal transients. No microphone or audio assets.
function writeCue(samples: Float32Array, offset: number, cue: Cue, amount: number): void {
  const metal = cue === 'link'
  const end = Math.min(samples.length - offset, Math.floor(sampleRate * duration(cue)))
  let seed = 4531 + Math.round(amount * 439)
  let low = 0
  const speed = cue === 'glue' ? 26 : cue === 'snap' ? 71 : 48
  const gain = cue === 'glue' ? 0.079 : cue === 'snap' ? 0.34 : 0.15
  // A short descending metallic twang as the spring crosses its centre.
  const level = cue === 'spring' ? 0.085 * Math.min(1, Math.abs(amount) / 8) : 0
  const tau = 2 * Math.PI
  for (let i = 0; i < end; i++) {
    const t = i / sampleRate
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0
    const noise = seed / 2147483648 - 1
    low += (noise - low) * (cue === 'film' ? 0.45 : 0.16)
    const air = low + (noise - low) * (cue === 'paper' ? 0.32 : 0.09)
    let sample: number
    if (cue === 'spring') {
      const phase = tau * (460 * t + 9 * (1 - Math.exp(-38 * t)))
      sample = level * (Math.sin(phase) + 0.35 * Math.sin(phase * 2.42)) * Math.exp(-38 * t)
    }
    else if (metal) {
      sample = (Math.sin(9880 * t) + 0.48 * Math.sin(21360 * t) + 0.35 * noise) * 0.067 * Math.exp(-35 * t)
    }
    else {
      sample = air * gain * Math.exp(-speed * t)
    }
    samples[offset + i] += sample * Math.min(1, i / (cue === 'spring' ? 6 : 30), (end - i) / 60)
  }
}

/** Replay the same sound cues at exact film timestamps. */
export function soundtrack(action: Action): AudioBuffer {
  const buffer = new AudioBuffer({ sampleRate, length: sampleRate * seconds, numberOfChannels: 1 })
  const channel = buffer.getChannelData(0)
  let previous = perform(action, 0)
  for (let i = 1; i < fps * seconds; i++) {
    const pose = perform(action, i / fps)
    const cue = crossing(action, previous, pose)
    if (cue)
      writeCue(channel, i * sampleRate / fps, cue, cue === 'spring' ? pose.velocity : pose.amount)
    previous = pose
  }
  return buffer
}

export class Feedback {
  private context?: AudioContext

  enable(): void {
    if (typeof AudioContext === 'undefined')
      return
    try {
      this.context ??= new AudioContext()
      void this.context.resume().catch(() => {})
    }
    catch {
      // Audio sessions can be unavailable even though exporting an offline track works.
      this.context = undefined
    }
  }

  play(action: Action, before: Pose, after: Pose, touch: boolean): void {
    const cue = crossing(action, before, after)
    if (!cue)
      return
    if (touch && (cue === 'link' || cue === 'snap' || cue === 'spring'))
      navigator.vibrate?.(cue === 'spring' ? 5 : 9)
    const context = this.context
    if (!context || context.state !== 'running')
      return
    const source = context.createBufferSource()
    source.buffer = context.createBuffer(1, 9600, sampleRate)
    writeCue(source.buffer.getChannelData(0), 0, cue, cue === 'spring' ? Math.hypot(after.velocity, after.depthSpeed ?? 0) : after.amount)
    source.connect(context.destination)
    source.start()
  }

  close(): void {
    void this.context?.close().catch(() => {})
    this.context = undefined
  }
}
