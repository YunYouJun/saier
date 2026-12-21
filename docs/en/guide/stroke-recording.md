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

## Export & Import (Unified `.saier.trajectory.json`)

Across Web, native desktop apps (macOS / Windows / egui), and MCP, Saier uses the unified **`saier.trajectory.v1`** JSON format (**`.saier.trajectory.json`**):

- **Export trajectory JSON** writes canvas size, paper background, layer metadata, deduplicated brush/bitmap assets, and the ordered operation stream (strokes, hover travel, fills, layer clear/delete/dry, impasto lighting).
- **Dual import modes**:
  - **Load for replay (`replay_only`)**: loads into the recording buffer and starts isolated playback without mutating the live canvas or undo history.
  - **Redraw to canvas (`redraw_to_canvas`)**: renders the trajectory into canvas layers as a single undoable commit (and can resize a blank canvas to match `canvas.width × canvas.height`).
- **MCP tools**: `recording_export(kind = "trajectory_json")` emits `saier.trajectory.v1`; `recording_import(path | trajectory, mode = "replay_only" | "redraw_to_canvas", append, resize_canvas)` imports or redraws headlessly.

Because trajectory JSON does not embed full baseline pixels, keep the matching `.saier` project file for reliable final-artwork recovery.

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
