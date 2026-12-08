# Style Playbook: Cel Anime / Flat-Shaded Character

**Target look**: Clean closed vector lineart, flat uniform base fills, razor-sharp 1–2 tone cel shadows, crisp hair shine bands and eye catchlights (classic TV anime, Doraemon, mascot/sticker/chibi avatars).

## Recommended Layer Stack (Bottom -> Top)

1. `Background` (`raster`, `Background`) — subtle tint, pattern, or soft gradient backdrop.
2. `FlatBase` or region-split bases (`SkinBase`, `ClothesBase`, `HairBase`, `raster`, `BaseColor`) — flat opaque colors.
3. `CelShadow` (`raster`, `Shadow`, `clipping_mask: true` or `blend_mode: Multiply`, `opacity: 0.35–0.65`) — crisp hard-edged shadows.
4. `SecondShadow` (`raster`, `Shadow`, `clipping_mask: true`, optional) — deep ambient occlusion in neck, hair undercuts, collar folds.
5. `Eyes` (`raster`, `BaseColor` + optional `AddGlow` `Highlight`) — sclera, iris gradient/block, dark pupil, crisp highlight shapes.
6. `Highlight` (`raster`, `Highlight`, `clipping_mask: true` or `Normal`) — sharp anime hair highlight zigzag/arcs.
7. `LineArt` (`vector`, `LineArt`) — closed, uniform-or-tapered ink lines on top of all color fills.

*Tip*: Put distinct base layers (`SkinBase`, `HairBase`, `ClothesBase`) below their own clipped shadow layers when shading needs separate clipping per material; or share one `FlatBase` + color-coded `CelShadow` (`Multiply`) for simple mascots.

## Execution Workflow

### 1. Construct Clean Closed Lineart First
- Draw silhouette and major costume partitions on `LineArt` (`vector_draw_strokes`, `pen`, `radius: 2.0–4.0`).
- **Strictly close loops** where fill regions meet (or tuck ends slightly past adjacent strokes) so flood fill has no escape gaps.
- For rounded props (eyes, buttons, bell, scarf dots), use `closed: true` or 5–8 well-spaced keypoints with `TaperBoth(0.85)` or `Constant`.
- Vary lineweight cleanly: thicker (`3.0–4.5`) outer silhouette vs thinner (`1.5–2.2`) collar seams, blush hatches, inner wrinkles.

### 2. Fill Flat Regions Without Halos
- **Closed ink pockets**: Use `smart_flood_fill` referencing `LineArt`, setting:
  - `close_gap_px: 2` (or `3` on thin lines)
  - `expand_px: 1` (or `2` to tuck cleanly under anti-aliased ink without leaving white fringes)
  - Multiple `seed_points` covering pinched corners.
- **Unclosed or layered cutouts** (overlapping hair locks, scarf ends): Use `raster_fill_shape(smooth=true)` on the appropriate base layer instead of risking a flood leak.

### 3. Paint Crisp Cel Shadows
- Use `raster_fill_shape(feather_px=0.0)` for large curved cast shadow zones (chin cast onto neck, bangs cast onto forehead, sleeve underarms), clipped to the base layer (`clipping_mask: true`).
- Use `pen` strokes (`hardness: 0.9–1.0`) for smaller sharp shadow wedges around ear hollows, nose underside, and skirt/collar pleats.
- Keep shadow edges crisp—avoid muddying cel shading with over-blended `airbrush` gradients.

### 4. Finish Eyes & Sharp Highlights
- Layer sclera -> upper eyelid shadow crescent -> iris base -> darker upper iris crescent -> pupil -> bright lower bounce -> hard white specular circles (`pen` / `raster_fill_shape`).
- Use vector `erase_intersection` if any overlapping construction line crosses a silhouette boundary cleanly.

### 5. Rough-Line Chibi / Textured Cel Variant
When a chibi or sticker piece uses thick fuzzy charcoal/crayon linework rather than clean digital `pen` ink:
- **Use native textured brushes (`crayon` / `charcoal`)**: Draw crisp architectural keypoints on `LineArt` with `brush_preset="crayon"` (`opacity: 0.88–0.94`, `texture_scale: 0.9–1.3`, `size_jitter: 0.10–0.18`) for outer contours and `brush_preset="charcoal"` (slightly thinner radius, `opacity: 0.78–0.88`) for inner folds, cuffs, and overlapping bangs. Avoid injecting manual zigzags/sine noise into keypoints.
- **Unify curved-to-point hair locks with `sharp_corners`**: Pass the same `sharp_corners` tip indices to both `raster_fill_shape` (`FrontHairBase`) and `vector_draw_strokes` (`LineArt`) so curved bangs terminate cleanly at sharp points with zero fill-under-line gap.
- **Keep geometric props crisp (`smooth: false`)**: Draw 4-point sparkles, star accents, and folded cuffs with `smooth: false` on both `raster_fill_shape` and `vector_draw_strokes` so corners stay needle-sharp instead of turning into rounded diamonds.
- **Bleed cropped torsos off-canvas**: For cropped busts or arms touching frame borders, extend fill & outline coordinates `15–40 px` past the canvas edge (`-20`, `height + 25`) rather than closing along the border pixels.
- **Clipped flat shadows & lineless mouths**: Put neck/collar/bang/eye-band cel shadows on `clipping_mask: true` layers so edge pixels never bleed outside skin or hair fills, and use a lineless `raster_fill_shape` (plus optional lighter inner tongue wedge) for thick stylized mouths.

## Common Pitfalls to Avoid

- Leaving 2px unclosed corner gaps at hair-meets-shoulder before calling `smart_flood_fill` (leads to background floods).
- Forgetting `expand_px: 1`, producing a 1px white halo inside dark outlines.
- Mixing soft muddy airbrush smudges across flat cel shadows unless specifically targeting a semi-cel hybrid.
