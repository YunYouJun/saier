---
name: saier-painting
description: >-
  Structured digital painting, reference-study, and timelapse illustration workflow
  for Saier's headless MCP engine (saier-studio mcp-stdio). Use whenever asked to
  paint, draw, sketch, illustrate, color, or copy/recreate a reference image on
  a Saier canvas—routes by art style (cel anime, painterly anime, impasto lineless,
  watercolor sketch, or ink calligraphy) and enforces pro illustrator layer order,
  silhouette blocking, shading, lineweight modulation, and live/replay QA.
---

# Saier Multi-Style Painting Workflow

Paint through Saier's real vector/raster primitives (`vector_draw_strokes`, `raster_draw_strokes`, `raster_fill_shape`, `smart_flood_fill`) inside `saier-studio mcp-stdio`. Never treat painting as one flat loop: **classify the art style first**, load the matching playbook, build the semantic layer stack before laying down ink or paint, and verify both live capture and trajectory replay.

## Non-Negotiable Rules

1. **No pixel pasting shortcuts**: Never use `raster_apply_patch` to copy/paste a target image onto the canvas during painting or study workflows. Always construct artwork through real strokes and fills.
2. **Keep scratch files out of git**: Put study scripts, reference grids, `.saier` project files, and `.png`/`.mp4` exports in the conversation scratch directory (or `/tmp`), never inside the workspace repository.
3. **Preserve documentation & commit atomicity**: Group logical drawing stages via `batch_execute` so undo history and `timelapse.mp4` frames stay meaningful and clean.
4. **Verify live vs replay parity**: Inspect `canvas_capture_view` mid-way and compare the final live render against `recording_export(kind="trajectory_replay_frame", progress=1.0)` before declaring done.
5. **Fast iteration & zero external image-lib assumptions**: Support a `--skip-video` flag in study scripts for quick 2–3s visual preview passes before exporting final MP4s, and composite/tile comparison PNGs using pure Python `zlib`/`struct` or `ffmpeg` (do not assume Pillow `PIL` is installed).
6. **Clean cursor choreography**: Order strokes within each batch by spatial proximity rather than jumping wildly corner-to-corner so hover-travel lines in trajectory replay feel natural and calm.

---

## Step 0: Style Router (Read Only the Matching Playbook)

Inspect the prompt and/or reference image, pick **1 primary style** (optionally 1 secondary style for hybrid pieces), and read:

1. [MCP Primitives & Calibration](./references/mcp-primitives.md) (read once per session for exact tool schemas, brush `spacing`/`opacity` math, and `BlendMode` names)
2. **Only the matching style guide** below before creating layers:

| Target Style | Visual Signature | Primary Layer & Fill Strategy | Style Playbook |
| :--- | :--- | :--- | :--- |
| **Cel Anime / Cartoon / Rough Chibi**<br>赛璐璐 / 平涂 / 粗线Q版 | Clean closed outlines or textured `crayon`/`charcoal` chibi contours, uniform flat fills, hard-edged 1–2 tone shadows, sharp white highlights | Vector `LineArt` on top (`pen`, or `crayon`/`charcoal` + `sharp_corners` / `smooth: false`); closed shapes via multi-seed `smart_flood_fill` (`expand_px=1..2`, `close_gap_px=2..3`) or `raster_fill_shape` | [cel-anime.md](./references/styles/cel-anime.md) |
| **Painterly Anime**<br>日系半厚涂 / 清透插画 | Open or color-zoned thin lines, soft airbrushed gradients inside shapes, luminous eyes & rim glow | **Silhouette-first** `raster_fill_shape` base layers + `clipping_mask` soft `airbrush` + `AddGlow` + colored `LineArt` | [painterly-anime.md](./references/styles/painterly-anime.md) |
| **Impasto / Lineless**<br>厚涂 / 无边界插画 | No black ink outline; volume carved by value planes, warm/cool brushwork, lost-and-found edges | `raster_fill_shape` big value silhouettes + `marker`/`airbrush` sculpting under `lock_alpha` & `clipping_mask` | [impasto-lineless.md](./references/styles/impasto-lineless.md) |
| **Watercolor & Pencil**<br>水彩 / 铅笔淡彩 | Visible paper grain, soft bleeding color washes, preserved white paper, delicate pencil lines | Loose `pencil` underdrawing + feathered `raster_fill_shape` / `Multiply` `airbrush` washes + `pencil` accents | [watercolor-sketch.md](./references/styles/watercolor-sketch.md) |
| **Ink & Calligraphy**<br>水墨 / 国风 / 黑白线稿 | Dramatic thick-thin brush cadence, stark negative space, dry chisel strokes, minimal ink wash | Bold `keypoint_pressures` `vector_draw_strokes` + `marker` accents + optional sparse `Multiply` wash | [ink-calligraphy.md](./references/styles/ink-calligraphy.md) |

---

## Universal 7-Stage Pro Illustrator Backbone

All 5 style playbooks follow this execution skeleton (varying layer order and brush mix per style):

1. **Reference Deconstruction & Grid Calibration**
   - Overlay a coordinate grid (`grid_step_px`) on the target or generate a reference grid in scratch space (`min(w, h) / 8`, e.g., `64 px` on `512×512`, `96 px` on `768×768`).
   - Record concrete landmarks before coding strokes: canvas centerlines, head circle + jaw apex, eye top/bottom/pupil centers, brow/nose/mouth anchors, shoulder slope, hair bun/bang envelopes, primary light direction, and a palette swatch table (cool shadow vs warm bounce).
2. **Z-Ordered Layer Stack Creation & Two-Pass Order**
   - Create all semantic layers via `layer_mutate(action="create")` upfront (back-to-front order, attaching `clipping_mask`, `blend_mode`, `opacity`, and `semantic_role`).
   - Remember `DocumentStore::new` initializes only `Root (NodeId 0)`—never assume layer `1` already exists before creating your bottom-most base layer.
   - **Decouple layer `z` order from drawing chronology**: Saier's trajectory replay composites by `layer_z` at every frame. For illustrated styles (`painterly-anime`, `cel-anime`, `watercolor-sketch`), sketch/ink the **primary contour and facial landmarks early on the top `LineArt` layer** so viewers watch the drawing take shape stroke-by-stroke, then block shapes and shadows underneath, and finally return to `LineArt` & `Highlight` for secondary colored accents, translucent details, and glow.
3. **Big Shapes & Silhouette Blocking**
   - Block large masses first (`BackHair`, `Skin`, `Clothes`, `FrontHair`, background) from back to front.
   - Prefer `raster_fill_shape` for open/lineless contours; reserve `smart_flood_fill` for strictly closed lineart regions.
4. **Mid-Stage Structure Check (`canvas_capture_view`)**
   - After blocking base shapes (or primary construction lines), capture `canvas_capture_view(grid_step_px=..., include_png_base64=true)` and visually inspect proportions against the reference grid. Fix landmark drift before adding detailed shading.
5. **Form, Shadow & Temperature Pass**
   - Paint shadows on `clipping_mask: true` layers (or `lock_alpha: true` on the base layer) so gradients never bleed onto the paper background.
   - Shift shadow hue toward ambient cool/warm instead of adding pure black.
6. **Lineart Refinement, Focal Detail & Glow Pass**
   - Modulate line weight with `keypoint_pressures` (heavier at outer contours and occlusion corners, lighter on inner folds and backlit edges).
   - Separate line hues by material (dark navy/indigo for cool hair, warm brown for skin, tinted cyan/sky blue for lit strands). Render translucent features (e.g., eyebrows under bangs) with low per-dab `opacity` (`0.08–0.15`).
   - Layer focal eye irises, deep pupil cores, and `AddGlow` catchlights/rim light last.
7. **Dual-Verification QA & Recording Export**
   - Inspect live canvas (`canvas_capture_view`), mid-progress replay (`trajectory_replay_frame` with `progress=0.5`), and final replay (`trajectory_replay_frame` with `progress=1.0`, `show_cursor=false`) side-by-side in PNG before finishing.
   - Confirm clipped gradients do not spill, `AddGlow`/`Multiply` blend modes match, and exported `trajectory-replay.mp4` + `timelapse.mp4` succeed cleanly with visible progressive linework and accurate duration (`~target_seconds + 0.5s`).
