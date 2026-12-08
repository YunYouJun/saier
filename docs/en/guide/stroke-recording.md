---
title: Stroke Recording & Replay
---

# Stroke Recording & Replay

Saier project files persist final pixels, whereas a stroke log (`saier.stroke-log.v1`) records _how_ the artwork was drawn: document coordinates, pressure, tilt, timestamps, brush snapshots, and target layer IDs. Use project files for reliable recovery, and stroke logs for teaching playback, bug reproduction, or collaborative replay.

## Using Recording in the Web Studio

1. Click the record toggle on the toolbar (`Start stroke recording` → `Stop stroke recording`).
2. Paint normally. Only strokes committed while recording is active enter the current log.
3. Click stop recording before making unrelated edits you do not want appended.
4. On the replay bar, click **Seek to start** then **Play**, or scrub/step stroke-by-stroke and adjust playback speed.
5. Replay renders inside an isolated preview canvas using the original point timestamps without mutating your working canvas or undo stack. Click **Close preview** to return to editing.

## Export & Import

- **Export stroke log** writes `.saier.strokes.json`. Because logs record deltas rather than full baseline pixels, keep the matching `.saier` project snapshot from when recording started for faithful cross-device replay.
- **Import stroke log** uses your currently open project as the baseline and falls back missing layer targets to the active drawable layer.

## Runtime API

### Stroke Count & Commit Events

```ts
const count = painter.getStrokeCount()
const anotherDocumentCount = painter.getStrokeCount(documentId)
```

Subscribe with `{ detail: 'summary' }` for lightweight counters or telemetry without capturing full patches:

```ts
const dispose = painter.onStrokeCommitted((event) => {
  console.log(event.strokeNumber, event.tool, event.dirtyRect)
}, { detail: 'summary' })

dispose()
```

Collaboration, replay, or patch consumers can subscribe with `{ detail: 'full' }` (the default):

```ts
const dispose = painter.onStrokeCommitted(({ commit, patch }) => {
  persistStroke(commit, patch)
}, { detail: 'full' })
```

Recording is opt-in:

```ts
const painter = createPainter({ view: canvas, backend: 'tiled' })
await painter.init()

painter.strokeRecording.setEnabled(true)
// User draws here; canonical post-stabilizer events are recorded.
painter.strokeRecording.setEnabled(false)

const log = painter.strokeRecording.getLog()
```

Replay into a dedicated preview `Painter` rather than mutating the live editor:

```ts
previewPainter.strokeRecording.replayLog(log, { recordHistory: false })

await previewPainter.strokeRecording.replayStrokeTimed(stroke, {
  speed: 1,
  recordHistory: false,
  signal: abortController.signal,
})
```

See [Stroke Recording Design](/design/stroke-recording) for schema and determinism contracts.
