# Saier MCP Painting Primitives & Engine Calibration

Exact contracts from `crates/saier-mcp`, `crates/saier-brush`, and `crates/saier-scene`.

## Session & Batching

- Launch headless server (timelapse & trajectory recording are enabled by default; pass `--no-timelapse`, `--no-trajectory`, or `--no-hover` only when disabling them, and `--timelapse-max-dim <px>` to cap timelapse frame size):
  ```bash
  saier-studio mcp-stdio --width 768 --height 768 --project /tmp/study.saier --autosave
  ```
- JSON-RPC 2.0 over newline-delimited stdin/stdout (`initialize` -> `notifications/initialized` -> `tools/call`).
- Wrap logical painting phases (e.g., "Primary LineArt Sketch", "Block Base Silhouettes", "Shading Pass", "Fine Lineart & Glow") inside `batch_execute(branch="main", label="...", operations=[...])`. Failed operations inside a batch roll back cleanly; successful batches squash into a single undo commit and clean timelapse keyframe.
- When doing multi-pass visual self-review in Python scripts, expose a `--skip-video` CLI flag for 2–3s preview renders and only encode MP4s once the final pass is verified. Do not assume `PIL` (Pillow) exists in system Python—stick to `struct`+`zlib` PNG helpers or `ffmpeg`.

## Layer Stack & Blend Modes

- `DocumentStore::new` only creates `Root` (`NodeId(0)`). Create your own layers bottom-to-top using `layer_mutate(action="create", kind="raster" | "vector", ...)`.
- `clipping_mask: true` clips a layer strictly to the alpha of the nearest preceding **unclipped** sibling layer. Multiple consecutive clipped layers all share that same base silhouette.
- Supported `blend_mode` values:
  - Commonly used in painting: `Normal`, `Multiply`, `AddGlow`, `Overlay`, `SoftLight`, `Screen`, `ColorDodge`, `ColorBurn`, `LinearBurn`, `HardLight`, `Darken`, `Lighten`.
  - Additional modes: `ShadeShine`, `Hue`, `Saturation`, `Color`, `Luminosity`, `Erase`, `PassThrough`.
- Supported `semantic_role` values: `LineArt`, `BaseColor`, `Shadow`, `Highlight`, `Background`, `AiDraft`, `Reference` (plus `Unspecified`).

## Brush Presets & `opacity` Calibration

`BrushPreset::from_id(id, radius)` defines exact dab spacing and hardness:

| `brush_preset` | Spacing | Hardness | Default Opacity | Best Use |
| :--- | :--- | :--- | :--- | :--- |
| `pen` | `0.10` | `0.90` | `1.0` (`round-hard`) | Crisp ink lineart, cel details, catchlights |
| `airbrush` / `soft` | `0.12` | `0.15` | `0.35` (`airbrush-soft`) | Clipped gradients, blush, ambient glow, soft washes |
| `pencil` | `0.14` | `0.62` | `0.68` (`PaperGrain`) | Construction sketches, textured lineart, dry accents |
| `marker` | `0.10` | `0.78` | `0.85` (`marker-chisel`, roundness `0.45`) | Painterly planar strokes, ribbon/bow strokes, chisel fills |
| `charcoal` | `0.14` | `0.38` | `0.92` (`CharcoalGrain`, `texture_edge_only=0.20`, `size_jitter=0.22`, `scatter=0.16`) | Dry grainy sketches, soft textured inner lines, expressive rough tones |
| `crayon` / `rough_pen` / `rough` | `0.15` | `0.50` | `0.96` (`CharcoalGrain`, `texture_edge_only=0.65`, `size_jitter=0.20`, `scatter=0.14`) | Solid-core fuzzy chibi ink outlines, textured cel contours, rough brush strokes |
| `watercolor` / `wash` | `0.11` | `0.35` | `0.42` (`WatercolorColdPress`, `wet_edge=0.55`, `dilution=0.25`) | Translucent cold-press pigment washes, soft luminous hair/skin layering |
| `sai_watercolor_blend` | `0.11` | `0.38` | `0.82` | Soft skin-tone blending with a broad minimum radius |
| `sai2_watercolor` | `0.11` | `0.38` | `0.82` | Tablet watercolor with lighter pickup strokes and a stronger full-pressure color load |

For these two presets, use `raster_draw_strokes` on the **same raster layer** as the paint you want to pick up. Pass `points[].pressure` or `keypoint_pressures` in [0, 1]. Try [0.08, 0.45, 1, 0.45, 0.08] for a tapered wash. At the default settings, `sai2_watercolor` picks up existing color without adding new pigment through 10% pressure. Start above 10% to paint on blank paper. Each stroke starts with a fresh color bucket. Vector strokes and erasing skip wet pickup.

### Crucial Per-Dab Opacity Rule

`opacity` on `vector_draw_strokes` and `raster_draw_strokes` overrides **`preset.opacity` per dab**, NOT whole-stroke flat alpha. Because `pen` stamps ~10 overlapping dabs along the stroke spine (`spacing = 0.10`):

- Passing `opacity: 0.50` on `pen` accumulates to `1 - 0.5^10 ≈ 0.999` (visually opaque).
- **For truly translucent ink lines** (e.g., eyebrows peeking through bangs, sketch underdrawing): pass `opacity: 0.06` to `0.15` on `pen`, or use `pencil` at `0.15` to `0.35`.
- **For buttery soft airbrush shading**: pass `opacity: 0.08` to `0.22` with large `radius` (`30–120` px) on a `clipping_mask` layer.

### Stroke Path Modes & Brush Dynamics Overrides

Both `vector_draw_strokes` and `raster_draw_strokes` support sharp/hybrid paths and per-stroke brush dynamics (all captured into `RecordedBrushOverrides` for exact live & trajectory replay parity):

- **Sharp polyline (`smooth: false`)**: Linearly samples consecutive keypoints without Catmull-Rom rounding—use for 4-point sparkles, stars, straight cuff seams, and architectural corners.
- **Hybrid spline with crisp corners (`sharp_corners: [idx, ...]`)**: Breaks Catmull-Rom tangent continuity at listed keypoint indices (`0`-based) on `vector_draw_strokes`, `raster_draw_strokes`, and `raster_fill_shape`. Use this whenever curved hair locks or collars converge to sharp tips so silhouettes and outlines follow the exact same apex with zero spline overshoot or corner gaps.
- **Per-stroke overrides**: `hardness` (on both `vector_draw_strokes` and `raster_draw_strokes`), `texture_kind` (`"none"`, `"paper_grain"`, `"watercolor_cold_press"`, `"canvas_weave"`, `"charcoal_grain"`), `texture_strength` (`0..1`), `texture_scale` (`0.1..16`), `texture_edge_only` (`0..1`, keeps the dab core opaque and pushes paper grain toward the outer rim—great for solid-core rough ink), `wet_edge` (`0..1`), `dilution` (`0..1`), `size_jitter` (`0..1`), `scatter` (`0..4`), `roundness` (`0.05..1`), and `rotation` (radians; fixes bristle/chisel angle and disables `angle_follow`).
- **Keeping rough grain visible**: For `crayon`/`charcoal` lines, keep clean smooth keypoints and tune `opacity` (`0.85–0.96`), `texture_edge_only` (`0.60–0.95` for solid ink center + fuzzy edges), `size_jitter` (`0.08–0.22`), `texture_strength` (`0.70–0.90`), and `texture_scale` (`0.8–1.5`) instead of perturbing keypoints with artificial high-frequency sine waves.

## Shape Filling vs Flood Filling

- **`raster_fill_shape` (Preferred for open/lineless shapes)**:
  - Rasterizes a closed smooth Catmull-Rom spline (`smooth: true`, default) or sharp polygon (`smooth: false`) with 2x2 supersampled anti-aliasing and optional `feather_px`.
  - Never leaks across open line gaps and replays with a deterministic RLE spread animation plus exact fractional coverage (`mask_alpha_rle`) for clean anti-aliased & feathered replay parity.
  - Note: Requires `>= 3` keypoints in `[[x, y], ...]`.
- **`smart_flood_fill` (Best for enclosed vector/ink pockets)**:
  - Floods from `seed_points` bounded by `reference_layers`.
  - Use multiple `seed_points` inside tricky regions (stray seeds touching opaque ink are automatically ignored when `reference_layers` is non-empty; each color group floods independently).
  - Set `close_gap_px: 2..4` and `expand_px: 1..2` to prevent anti-aliased halos against outlines, and pass `roi` on large canvases (`>= 1024px`) for speed and tight replay bounds.

## Modulated Linework (`keypoint_pressures`)

Both `vector_draw_strokes` and `raster_draw_strokes` accept `keypoint_pressures` (`[f32]` matching `keypoints.len()` in `[0.0, 1.0]`):

- Works alongside `envelope` (`Constant`, `TaperBoth`, `TaperIn`, `TaperOut`) to give true thick-to-thin taper at turns and tips.
- Prefer `color_space: "srgb"` with normalized RGBA `[r, g, b, a]` in `[0.0, 1.0]`.

## Recording Export & Verification Contract

- Exact `recording_export` `kind` values:
  - `trajectory_replay_frame` — uses **`progress`** in `[0.0, 1.0]` (NOT `progress_01`), `show_cursor`, `include_hover`, `animate_fills`, `paper_rgba`, optional `max_dim`, `include_png_base64`, optional `output_path`.
  - `trajectory_video` — uses `max_dim`, `target_seconds`, optional `end_hold_secs` (`0..10`, final completed-canvas freeze hold; defaults to `0.5`s—set `1.2–1.8`s for X/social showcase videos), `fps`, `show_cursor`, `include_hover`, `animate_fills`, `paper_rgba`, required `output_path`.
  - `timelapse_video` — uses `target_seconds`, `fps`, required `output_path`.
  - `timelapse_png_sequence` — required directory `output_path`.
  - `trajectory_json` — emits unified `saier.trajectory.v1` JSON (`.saier.trajectory.json`); optional `output_path` (omitting returns inline `trajectory`).
  - `trajectory_zstd` — optional `output_path` (omitting returns inline `data_base64`).
- `recording_import(path | trajectory, mode = "replay_only" | "redraw_to_canvas", branch = "main", append = false, resize_canvas = false)`: imports a validated `saier.trajectory.v1` document either into the branch trajectory buffer (`replay_only`) or by atomically committing rendered sparse layers onto the canvas (`redraw_to_canvas`, single undo step).
- Exact `recording_get_status` key fields:
  - `timelapse.recorded_frames` (NOT `frame_count`), `timelapse.dropped_frames`
  - `trajectory.stroke_count`, `trajectory.hover_segment_count`, `trajectory.total_points`
- Inspect `recording_export(kind="trajectory_replay_frame", progress=0.5, include_png_base64=true)` and `(progress=1.0, show_cursor=false, include_png_base64=true)` after painting to verify that `clipping_mask`, `blend_mode`, layer z-order, fractional fill AA, and progressive strokes match `canvas_capture_view`.
