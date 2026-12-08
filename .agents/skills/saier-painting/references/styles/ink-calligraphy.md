# Style Playbook: Ink & Calligraphy / High-Contrast Linework

**Target look**: Expressive East Asian sumi-e ink brush rhythm, bold manga/comic ink contrast, kinetic thick-to-thin calligraphy cadence, deliberate negative space, and optional restrained ink wash or cinnabar seal accent.

## Recommended Layer Stack (Bottom -> Top)

1. `PaperGrainBg` (`raster`, `Background`, optional warm rice-paper tint `#FBF8F1`) — generous negative space (`>= 35%` untouched canvas).
2. `InkWash` (`raster`, `Shadow`, `blend_mode: Multiply`, `opacity: 0.35–0.65`) — subtle diluted ink gradients (`airbrush` / `marker`) defining atmosphere before heavy ink.
3. `MidWash` (`raster`, `BaseColor`, `blend_mode: Multiply`, `opacity: 0.5–0.8`) — secondary mid-tone ink shapes (`raster_fill_shape(feather_px=2..5)` or broad `marker`).
4. `InkCalligraphy` (`vector`, `LineArt`) — primary dynamic brush lines using aggressive `keypoint_pressures`.
5. `InkBlocks` (`raster`, `LineArt`) — deep solid black silhouette masses, garment shadows, hair mass chunks (`pen` / `raster_fill_shape`).
6. `SealOrSpotAccent` (`raster` or `vector`, `Highlight`) — optional single-hue accent (e.g., vermilion stamp seal `#C83228` or pale gold tint) kept strictly focal.

## Execution Workflow

### 1. Plan Ink Balance & Negative Space First
- Map major light vs heavy black clusters ("notan" 2-value balance) on the grid before touching ink: decide which areas carry solid dark ink mass and which areas breathe purely through white space.
- Avoid uniform line density across the whole frame.

### 2. Lay Soft Ink Wash (`Multiply`) Underneath (Optional for Sumi-e)
- If doing ink-wash painting, sweep diluted cool/warm ink grey (`[0.18, 0.19, 0.21, 0.35]`) with broad `marker` (`radius: 18–45`, `opacity: 0.25–0.5`) and `airbrush` (`opacity: 0.10–0.20`) before final sharp strokes so dark crisp calligraphy sits cleanly over wet atmosphere.

### 3. Drive Every Stroke with Aggressive `keypoint_pressures`
- Calligraphy and sumi-e live or die by stroke entry, pause, turn, and flick exit:
  - Always supply explicit `keypoint_pressures` on `vector_draw_strokes` / `raster_draw_strokes`: e.g., `[0.25, 0.95, 0.55, 0.90, 0.08]` with `envelope: { "kind": "TaperOut", "min_end": 0.05 }`.
  - Use higher `radius` (`3.5–9.0` for calligraphy focal strokes, `1.2–2.5` for whisper-thin inner folds) so `0.08 -> 0.95` pressure variation produces dramatic thick-to-hairline contrast.
- Combine round **`pen`** fluid strokes with **`marker`** (`chisel`) for angular architectural, rock, armor, or leaf strokes.

### 4. Anchor Contrast with Deliberate Dark Masses & One Stamp Accent
- Spot solid ink blacks behind focal edges to pop light silhouettes cleanly.
- If adding a red seal or single accent color, keep it small, crisp, and asymmetrically balanced away from the main center.

## Common Pitfalls to Avoid

- Leaving default uniform pressure (`Constant` without `keypoint_pressures`), which makes calligraphy look like a technical CAD diagram.
- Over-rendering every texture everywhere instead of letting empty rice paper suggest mist, light, or cloth.
- Using saturated neon colors instead of ink warmth/coolness variation (`#16181D` cool ink vs `#221C18` warm sumi ink).
