# Style Playbook: Watercolor & Pencil Wash

**Target look**: Translucent pigment glazes overlapping like real wet-on-dry / wet-on-wet washes, visible pencil tooth, gentle edge pooling, and untouched bright white paper serving as highlights (storybook illustrations, botanical/food/travel sketches).

## Recommended Layer Stack (Bottom -> Top)

1. `PaperTone` (`raster`, `Background`, optional warm cream/off-white tint `#FCFBF7` or leave white `[255,255,255]` in paper composite) — preserves breathing room.
2. `WashUnderlay` (`raster`, `BaseColor`, `blend_mode: Multiply`) — broad wet-on-wet atmospheric gradients (`raster_fill_shape(feather_px=4..10)` + large `airbrush`).
3. `PrimaryWash` (`raster`, `BaseColor`, `blend_mode: Multiply`, `opacity: 0.85–0.95`) — main translucent color shapes built from overlapping glazes.
4. `GlazeShadow` (`raster`, `Shadow`, `blend_mode: Multiply`, `opacity: 0.45–0.75`) — second and third wet-on-dry transparent shadow passes.
5. `EdgeBloom` (`raster`, `BaseColor`, `clipping_mask: true` or `Multiply`, `opacity: 0.25–0.45`) — darkened pigment rim accents where watercolor puddles dry.
6. `PencilSketch` (`vector` or `raster`, `LineArt`, `blend_mode: Multiply`) — organic `pencil` (`PaperGrain`) contour and cross-hatch accents.

## Execution Workflow

### 1. Loose Textured Pencil Underdrawing
- Sketch light, slightly broken contour lines using `brush_preset: "pencil"` (`radius: 1.5–2.5`, `opacity: 0.30–0.55` in warm sepia, slate brown, or muted indigo rather than pure black).
- Avoid rigid mechanical geometric loops; split long contours into natural overlapping segments (`keypoint_pressures` varying `0.3–0.8`).

### 2. Translucent Multi-Pass `Multiply` Washes
- **Preserve white paper highlights intentionally**: unlike opaque styles, do not fill white highlights back in at the end unless strictly needed for opaque gouache specks—leave highlights unpainted from the start!
- Lay down light first-wash fills via `raster_fill_shape(feather_px=3..8)` with low alpha (`color[3] = 0.25–0.55`) on `Multiply` layers so overlapping colors mix naturally like transparent pigment.
- Sweep `airbrush` (`opacity: 0.08–0.18`, `radius: 30–80`) across wash interiors for subtle granulation/hue temperature shift (warm yellow drifting to cool rose or cerulean).

### 3. Dry-Brush Borders & Pigment Pooling
- Add thin irregular strokes (`marker` or narrow `pencil`/`pen` at `opacity: 0.12–0.22`) along the outer boundary of dry shadow shapes to mimic watercolor drying edges ("cauliflower / edge bloom").
- Keep contrast concentrated in a small focal cluster while letting peripheral shapes dissolve gracefully into unpainted paper.

### 4. Final Accent Pencil & Crisp Details
- Strengthen key occlusion accents (pupil core, lip corner, foliage stems, deep contact shadows) with sharp `pencil` strokes (`opacity: 0.55–0.85`).

## Common Pitfalls to Avoid

- Painting opaque `1.0`-alpha flat fills over everything (destroys luminosity and paper translucency).
- Drawing sterile closed outlines everywhere (breaks hand-sketched watercolor charm).
- Putting highlights on an `AddGlow` neon layer—use untouched paper brightness for authentic watercolor light.
