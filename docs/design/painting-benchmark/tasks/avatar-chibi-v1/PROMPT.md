# Saier Flagship Avatar Benchmark Protocol (Clean Pastel Edition)

Paint the target illustration (`ref.jpg` + 96px coordinate guide `ref-grid.png`) from scratch inside your isolated `RUN_DIR` using **Saier Headless MCP (`saier-studio mcp-stdio`)**.

## Subject & Style Notes

- Clean bright pastel background (soft ice-blue polygon splash `#DFE9FB`, scattered small translucent sky-blue/coral geometric triangles & white circles, faint diagonal geometric linework—no dark Matrix rain).
- Chibi white/lavender-silver-haired girl winking (`>` left eye closed, sparkling sky-blue open right eye with deep plum-brown upper lash), open smiling mouth with tiny fang, thumbs-up hand (`👍` with rounded puffy sleeve cuff & cyan `<1><0><1>` data pills + soft mini clouds), twin hair buns, curving ahoge, diamond `<G>` hairclip, and crisp white/sky-blue sailor uniform with lanyard cord & blue tie.

## Shared Rules (Identical Across All Models)

1. **Read skills first**:
   - `<REPO_ROOT>/.agents/skills/saier-painting/SKILL.md`
   - `<REPO_ROOT>/.agents/skills/saier-painting/references/mcp-primitives.md`
   - `<REPO_ROOT>/.agents/skills/saier-painting/references/styles/painterly-anime.md`
2. **Strict fair-play constraints**:
   - Canvas size: **768x768**.
   - **NEVER** call `raster_apply_patch` (neither directly nor nested inside `batch_execute`).
   - **NEVER** run automated image-tracing, pixel-sampling/contour extraction scripts, or read `ref.jpg` / `ref-grid.png` pixels programmatically to generate strokes. Inspect the images visually and author all strokes, fills, palettes, and layers intentionally by hand in `RUN_DIR/paint.ts`.
3. **Engine features available**:
   - Presets: `pen`, `airbrush`/`soft`, `pencil`, `charcoal`, `crayon`, `marker`, `watercolor`/`wash`.
   - Per-stroke options on `vector_draw_strokes` / `raster_draw_strokes`: `smooth`, `sharp_corners`, `keypoint_pressures`, `hardness`, `texture_kind`, `texture_strength`, `texture_scale`, `texture_edge_only`, `wet_edge`, `dilution`, `size_jitter`, `scatter`, `roundness`, `rotation`.
   - Shape fills (`raster_fill_shape`) support `smooth`, `sharp_corners`, and `feather_px`.
   - Blend modes (`Normal`, `Multiply`, `AddGlow`, `SoftLight`, etc.) + `clipping_mask: true`.
   - `recording_export(kind="trajectory_video")` supports `end_hold_secs: 1.5`.
4. **Illustrator Workflow & Time Discipline (12-minute cap)**:
   - Construct clean z-ordered semantic layers (`Background`, `BackHairBase`/`BackHairShade`, `SkinBase`/`SkinShade`, `EyesBase`/`EyesGlow`, `ClothesBase`/`ClothesShade`, `FrontHairBase`/`FrontHairShade`, `Accessories`, `ForegroundFX`, `RimHighlight`, `LineArt`).
   - Paint in **Two-Pass LineArt order**: lay down `01 Primary Contour LineArt` early on `LineArt`, block silhouettes & clipped shading underneath, then finish fine inner hair strands, low-opacity eyebrows peeking under bangs (`opacity=0.08–0.22`), blush hatches, `<G>` pin, floating pills/clouds, and `AddGlow` highlights.
   - Support `--skip-video` in `paint.ts` for ONE fast 2–4s visual self-check (`canvas_capture_view(grid_step_px=96)`), refine any proportion/alignment drift once, then immediately run the full export (`--skip-video` omitted) and verify `final-canvas.png` & `replay-100.png` before finishing. Do not over-loop past 10 minutes.

## Required Driver & Artifacts in `RUN_DIR`

Author `RUN_DIR/paint.ts` as native Node.js TypeScript ESM (`node RUN_DIR/paint.ts [--skip-video]`; avoid TS `enum`, `namespace`, and constructor parameter properties so Node's strip-types executes it directly). Import the shared stdio client from `<REPO_ROOT>/scripts/painting-benchmark/mcp-client.ts`:

```ts
import { join } from 'node:path'
import { SaierMcpClient } from '<REPO_ROOT>/scripts/painting-benchmark/mcp-client.ts'

const mcp = new SaierMcpClient({
  bin: '<SAIER_STUDIO_BIN>',
  width: 768,
  height: 768,
  projectPath: join(import.meta.dirname, 'study.saier'),
  autosave: true,
})
await mcp.init()
```

Execute against `<SAIER_STUDIO_BIN> mcp-stdio --width 768 --height 768 --project <RUN_DIR>/study.saier --autosave` and produce:

- `RUN_DIR/paint.ts`
- `RUN_DIR/study.saier`
- `RUN_DIR/final-canvas.png` (768x768 RGBA composited over white)
- `RUN_DIR/replay-100.png` (`recording_export` `trajectory_replay_frame`, `progress=1.0`, `show_cursor=false`, `paper_rgba=[255,255,255,255]`)
- `RUN_DIR/trajectory-replay.mp4` (`max_dim=768`, `target_seconds=12`, `end_hold_secs=1.5`, `fps=30`, `show_cursor=true`, `include_hover=true`, `animate_fills=true`, `paper_rgba=[255,255,255,255]`)
- `RUN_DIR/timelapse.mp4` (`target_seconds=5`, `fps=30`)
- `RUN_DIR/recording-status.json`
- `RUN_DIR/meta.json` containing:
  ```json
  {
    "model_id": "<id>",
    "model_label": "<Display Label>",
    "elapsed_secs": 0.0,
    "batches": 0,
    "fills": 0,
    "strokes": 0,
    "layers": 0
  }
  ```
