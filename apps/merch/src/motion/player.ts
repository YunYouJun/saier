import type { Action, Pose } from './model'
import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue'
import { Feedback } from './feedback'
import { actions, clamp, isPendulum, perform, rest, seconds, smooth, swing } from './model'

interface Drag {
  id: number
  touch: boolean
  x: number
  y: number
  start: Pose
  moved: boolean
  pause: boolean
  timeline: boolean
  tick: number
}

/** Pointer, keyboard and automatic playback all drive one pose outside document history. */
export function usePlayer(action: () => Action) {
  const feedback = new Feedback()
  const sound = ref(false)
  const pose = shallowRef(rest())
  const playing = ref(false)
  // Manual gestures change the material's displacement. Playback has a distinct,
  // linear clock even when the sticker rolls back or the charm crosses zero.
  const timeline = shallowRef(false)
  const active = ref(false)
  const reduced = matchMedia('(prefers-reduced-motion: reduce)')
  const pendulum = computed(() => isPendulum(action()))
  const info = computed(() => actions.find(item => item.id === action())!)
  const value = computed(() => Math.round(pose.value.amount * 100))
  const hint = computed(() => {
    if (playing.value)
      return '正在演示 · 轻点暂停'
    if (timeline.value && pose.value.time > 0 && pose.value.time < seconds)
      return '轻点继续，或拖动进度条'
    if (!pendulum.value && value.value === 100)
      return '轻点还原，或反向拖动'
    if (action() === 'open' && value.value >= 52)
      return '向下拉开包装袋'
    return `轻点播放，或${info.value.hint}`
  })
  let drag: Drag | undefined
  let frame = 0
  // The hand-driven shaker keeps redrawing while its beads are still tumbling.
  let live = 0
  let lingering = 0
  let applied = 0

  function linger(): void {
    if (action() !== 'shaker')
      return
    lingering = performance.now() + 2600
    live ||= requestAnimationFrame(pulse)
  }

  function pulse(now: number): void {
    live = 0
    if (playing.value || timeline.value || now > lingering)
      return
    if (now - applied > 12)
      apply({ ...pose.value })
    live = requestAnimationFrame(pulse)
  }

  function mute(): void {
    sound.value = !sound.value
    if (sound.value)
      feedback.enable()
    else
      feedback.close()
  }

  function apply(next: Pose, touch = false): void {
    if (sound.value)
      feedback.play(action(), pose.value, next, touch)
    pose.value = next
    applied = performance.now()
  }

  function stop(): void {
    cancelAnimationFrame(frame)
    playing.value = false
    active.value = false
    drag = undefined
  }

  function reset(): void {
    stop()
    timeline.value = false
    // The last film frame is the resting pile, so the shaker's beads snap back onto their seats.
    pose.value = action() === 'shaker' ? { ...rest(), time: seconds } : rest()
  }

  function seek(percent: number): void {
    stop()
    timeline.value = false
    apply({ ...pose.value, amount: clamp(percent / 100, pendulum.value ? -1 : 0, 1), velocity: 0, time: 0 })
    linger()
  }

  function scrub(time: number): void {
    stop()
    timeline.value = true
    pose.value = perform(action(), clamp(time, 0, seconds), pose.value)
  }

  function play(): void {
    if (playing.value) {
      stop()
      return
    }
    stop()
    if (sound.value)
      feedback.enable()
    playing.value = true
    const direction = pose.value
    const from = timeline.value && direction.time < seconds ? direction.time : 0
    timeline.value = true
    const start = performance.now() - from * 1000
    pose.value = perform(action(), from, direction)
    function step(now: number): void {
      const time = clamp((now - start) / 1000, from, seconds)
      apply(perform(action(), time, direction))
      if (time < seconds) {
        frame = requestAnimationFrame(step)
      }
      else {
        playing.value = false
      }
    }
    frame = requestAnimationFrame(step)
  }

  function settle(goal: number, touch: boolean): void {
    timeline.value = false
    const from = { ...pose.value, time: 0 }
    const start = performance.now()
    const duration = reduced.matches ? 1 : 170 + 530 * Math.abs(from.amount - goal)
    function step(now: number): void {
      const t = clamp((now - start) / duration)
      apply({ ...from, amount: from.amount + (goal - from.amount) * smooth(t), velocity: 0 }, touch)
      if (t < 1)
        frame = requestAnimationFrame(step)
    }
    frame = requestAnimationFrame(step)
  }

  function releaseCharm(touch: boolean): void {
    if (reduced.matches)
      return
    let last = performance.now()
    function tick(now: number): void {
      const next = { ...pose.value }
      swing(next, clamp((now - last) / 1000, 0, 0.1))
      last = now
      if (Math.abs(next.amount) + Math.abs(next.velocity) < 0.005) {
        pose.value = rest()
        linger()
        return
      }
      apply(next, touch)
      frame = requestAnimationFrame(tick)
    }
    frame = requestAnimationFrame(tick)
  }

  function start(e: PointerEvent): void {
    if (!e.isPrimary || e.button !== 0 || drag)
      return
    const pause = playing.value
    stop()
    active.value = true
    drag = {
      x: e.clientX,
      y: e.clientY,
      id: e.pointerId,
      start: pose.value,
      touch: e.pointerType === 'touch',
      tick: e.timeStamp,
      moved: false,
      pause,
      timeline: timeline.value,
    }
    const target = e.currentTarget as HTMLCanvasElement
    target.setPointerCapture(e.pointerId)
  }

  function move(e: PointerEvent): void {
    if (!drag || e.pointerId !== drag.id)
      return
    const d = drag
    const rect = (e.currentTarget as HTMLCanvasElement).getBoundingClientRect()
    const dx = (e.clientX - d.x) / rect.width
    const dy = (e.clientY - d.y) / rect.width
    if (!d.moved && Math.hypot(dx, dy) * rect.width < 4)
      return
    const next = { ...pose.value, time: 0 }
    if (!d.moved) {
      d.moved = true
      timeline.value = false
      const x = (d.x - rect.left) / rect.width - 0.5
      const y = (d.y - rect.top - rect.height * 0.46) / rect.width
      if (d.start.amount < 0.12) {
        next.side = Math.abs(x) < 0.13 ? (Math.sign(dx) || 1) : -Math.sign(x)
        next.angle = (Math.hypot(x, y) < 0.105 ? Math.atan2(-dy, -dx) : Math.atan2(y, x)) + 0.067
      }
    }
    if (pendulum.value) {
      next.amount = clamp(d.start.amount + dx * 4.4, -1, 1)
      const speed = (next.amount - pose.value.amount) * 1000 / Math.max(8, e.timeStamp - d.tick)
      next.velocity = clamp(pose.value.velocity * 0.45 + speed * 0.55, -6, 6)
    }
    else {
      const axis = next.angle - 0.067
      let distance = -dx * Math.cos(axis) - dy * Math.sin(axis)
      if (action() !== 'peel') {
        distance = next.side * dx + dy * (action() === 'tear' ? 0.91 : d.start.amount >= 0.52 ? 1.22 : -0.35)
      }
      if (d.start.amount > 0.96)
        distance = -Math.hypot(dx, dy)
      next.amount = clamp(d.start.amount + distance * (action() === 'peel' ? 2.1 : 1.61))
    }
    d.tick = e.timeStamp
    apply(next, d.touch)
    if (pendulum.value)
      linger()
  }

  function end(e: PointerEvent): void {
    if (!drag || e.pointerId !== drag.id)
      return
    const d = drag
    drag = undefined
    active.value = false
    const t = pose.value.amount
    if (e.type !== 'pointerup') {
      pose.value = d.start
      timeline.value = d.timeline
      if (d.pause)
        play()
    }
    else if (!d.moved) {
      if (!d.pause) {
        if (t === 1 && !pendulum.value && (!timeline.value || pose.value.time === seconds))
          settle(0, d.touch)
        else
          play()
      }
    }
    else if (pendulum.value) {
      if (e.timeStamp - d.tick > 90)
        pose.value = { ...pose.value, velocity: 0 }
      releaseCharm(d.touch)
      linger()
    }
    else if (action() === 'open' && t > 0.39 && t < 0.68) {
      settle(0.58, d.touch)
    }
    else if (t < 0.16 || t > 0.62) {
      settle(t > 0.62 ? 1 : 0, d.touch)
    }
  }

  watch(action, reset)
  onBeforeUnmount(() => {
    stop()
    cancelAnimationFrame(live)
    feedback.close()
  })
  return { pose, sound, playing, active, value, timeline, pendulum, hint, info, start, move, end, play, seek, scrub, reset, mute }
}
