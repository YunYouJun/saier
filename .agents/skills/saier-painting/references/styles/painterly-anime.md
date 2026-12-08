# Style Playbook: Painterly Anime / Luminous Illustration

**Target look**: Airy, semi-transparent Japanese illustration style with soft internal gradients, translucent overlapping hair, luminous jewel-like eyes, and delicate multi-colored lineart (open sketch energy paired with polished color luminosity).

## Recommended Layer Stack (Bottom -> Top)

Group each major depth plane with its own unclipped base silhouette followed immediately by clipped shading/lighting layers:

1. `BackHairBase` (`raster`, `BaseColor`) — outer back silhouette + buns + loose back tails (`raster_fill_shape`)
2. `BackHairShade` (`raster`, `Shadow`, `clipping_mask: true`) — soft ice-blue/violet/warm edge bounce gradients (`airbrush`)
3. `SkinBase` (`raster`, `BaseColor`) — neck + face + ears (`raster_fill_shape`)
4. `SkinShade` (`raster`, `Shadow`, `clipping_mask: true`) — soft cheek blush, nose bridge glow, chin/neck core shadow, under-bang cast shadow (`airbrush`)
5. `EyesBase` (`raster`, `BaseColor`) — sclera, warm upper lid shadow, multi-hue iris (`raster_fill_shape` + `pen`/`airbrush`)
6. `EyesGlow` (`raster`, `Highlight`, `blend_mode: AddGlow`) — luminous lower-iris caustics + crisp catchlights
7. `ClothesBase` (`raster`, `BaseColor`) + `ClothesShade` (`raster`, `Shadow`, `clipping_mask: true`) — collar, inner shirt, stripes, ribbon/bow
8. `FrontHairBase` (`raster`, `BaseColor`) — bangs + side locks (`raster_fill_shape`, **drawn above skin & eyes so hair naturally overlaps brow/temples**)
9. `FrontHairShade` (`raster`, `Shadow`, `clipping_mask: true`) — cool crown/temple depth + subtle rim glow
10. `Accessories` (`raster`, `BaseColor`) — hair clips, hair ties, earrings (`raster_fill_shape` / `pen`)
11. `LineArt` (`vector`, `LineArt`) — multi-hue pressure-modulated lineart on top
12. `RimHighlight` (`raster`, `Highlight`, `blend_mode: AddGlow`, `opacity: 0.7–0.9`) — subtle stray catchlights and ambient bounce

## Execution Workflow (Two-Pass Lineart / Pro Illustrator Order)

Because Saier replays by **`layer_z`** rather than stroke timestamp, place `LineArt` at `z = 11` from the beginning, **draw primary contours early** so the replay shows clear progressive sketching, paint silhouettes and clipped shading underneath, and finish with secondary colored line accents and `AddGlow`:

### 1. Sketch Primary Contour & Facial Landmarks on Top `LineArt` First
- Draw the outer crown arch, ear buns, face jaw & neck contours, upper lashlines, pupil outlines, nose dot, smile, collar V-line, and bow/earring main edges on `LineArt` (`vector_draw_strokes`, `keypoint_pressures`, color-zoned: deep indigo/slate hair, warm brown face/lashes).
- Doing this primary contour pass *first* makes both `timelapse.mp4` and `trajectory-replay.mp4` open like a real human illustrator blocking structural linework cleanly instead of floating amorphous blobs.

### 2. Block Base Silhouettes Underneath with `raster_fill_shape`
- **Do NOT draw temporary dark closed loops just to flood-fill open shapes.** In painterly anime, outer edges are frequently open or soft-colored (collar bottom, translucent white hair tips, loose bang strands).
- Trace each major mass (`BackHairBase`, `SkinBase`, `EyesBase`, `ClothesBase`, `FrontHairBase`, `Accessories`) smoothly with `raster_fill_shape(smooth=true)` so every downstream `clipping_mask` gradient stays strictly confined beneath the already-drawn primary linework.

### 3. Sculpt Soft Volume Inside Clipping Masks & Luminous Eyes
- Use large-radius (`35–95 px`), low-opacity (`0.10–0.22`) `airbrush` sweeps on each `clipping_mask` layer:
  - **Hair**: Pool cool cyan/periwinkle/lavender near hair tips and beneath ear buns; drop crisp secondary color accents (e.g., chartreuse/peach bounce light) only at outer tips.
  - **Skin**: Blend warm peach/coral blush along cheekbones and ear tips, plus a subtle forehead cast shadow directly beneath the `FrontHair` bangs silhouette.
  - **Clothes**: Add soft sky-blue ambient folds beneath the chin and collar flaps, then crisp `marker` / `pen` stripes clipped cleanly to `ClothesBase`.
- Paint layered dark-navy -> saturated cyan/teal -> bright lower crescent inside `EyesBase`, dark pupil cores, and 2–3 asymmetrical catchlights on `EyesGlow (AddGlow)`. Keep sclera slightly cool off-white at the top third so eyeballs feel spherical.

### 4. Finish Color-Zoned Fine Lineart, Translucent Details & Rim Glow
- Return to `LineArt` and `RimHighlight (AddGlow)` for the final polish:
  - **Inner bang strands & lit hair grooves**: light cool blue (`radius: 1.1–1.7`, tapered tips `min_end: 0.1`), grouped locally per side/lock to avoid long cursor jumps across the face.
  - **Eyebrows peeking through bangs**: paint directly on `LineArt` using `vector_draw_strokes` with `opacity: 0.08–0.14` (`pen`) and light tapered `keypoint_pressures`.
  - **Blush hatch marks & stray hair wisps**: warm coral cheek ticks + `RimHighlight (AddGlow)` specular dots/arcs.

## Common Pitfalls to Avoid

- Putting `FrontHairBase` underneath `Eyes` or `Skin`—bangs must sit above forehead shadows and eye tops.
- Setting `opacity: 0.5` on a `pen` eyebrow stroke (`pen` `spacing=0.10` accumulates to ~99% solid; use `0.08–0.14`).
- Forgetting `clipping_mask: true` on `airbrush` shadow layers (creates soft cloudy halos outside hair/neck silhouettes).
