# Style Playbook: Impasto / Lineless Painterly

**Target look**: Sculpted 3D form built from value planes, hard/soft edge contrast ("lost-and-found edges"), textured brushwork, and zero black outlines (semi-realistic portraits, concept art, painterly props & environments).

## Recommended Layer Stack (Bottom -> Top)

1. `EnvironmentBg` (`raster`, `Background`) — atmospheric tonal gradient establishing overall light key.
2. `DraftConstruction` (`vector` or `raster`, `AiDraft`, optional, hide or delete/paint over before final) — loose proportion landmarks.
3. `SilhouetteBase` (or split `BodyBase`, `HeadBase`, `HairBase`, `raster`, `BaseColor`, `lock_alpha: true` after filling) — solid opaque value silhouettes defining clear read.
4. `MultiplyShadow` (`raster`, `Shadow`, `clipping_mask: true`, `blend_mode: Multiply`, `opacity: 0.45–0.75`) — unified shadow shape grouping (separates light family vs shadow family).
5. `PlaneSculpting` (`raster`, `BaseColor`, `clipping_mask: true`) — chisel `marker` and soft `airbrush` strokes carving cheekbones, nose bridge, brow ridge, collarbone, hair locks.
6. `SubsurfaceBounce` (`raster`, `Highlight`, `clipping_mask: true`, `blend_mode: SoftLight` or `Overlay`, `opacity: 0.3–0.55`) — warm terminator glow where light meets shadow.
7. `PaintOver` (`raster`, `BaseColor`, unclipped!) — intentional impasto overlaps breaking rigid edges (stray locks catching air, painterly rim strokes bridging foreground and background).
8. `SpecularRim` (`raster`, `Highlight`, `blend_mode: AddGlow`, `opacity: 0.65–0.9`) — sharp eye/lip/metal specular accents.

## Execution Workflow

### 1. Value-First Silhouette Blocking
- Never start impasto/lineless painting with wire-thin outlines.
- Carve each major form with `raster_fill_shape` using mid-value local tones so you can verify silhouette clarity at thumbnail scale immediately (`canvas_capture_view(max_dim=256)`).

### 2. Two-Value Grouping Before Detail
- Establish one clear shadow mask (`MultiplyShadow`, cool or complementary hue) across half-lit forms using `raster_fill_shape(feather_px=2..4)` + `airbrush`.
- Only move to sculpting after the 2-value light/shadow read looks convincing from afar.

### 3. Sculpt Planes with Edge Control (`marker` + `airbrush`)
- Use **`marker`** (`radius: 8–28`, `opacity: 0.35–0.7`) to lay down directional planar facets (cheek plane, hair chunk mass, cloth fold).
- Use **`airbrush`** (`radius: 25–70`, `opacity: 0.08–0.18`) to lose edges on round transitions (cheek-to-jaw, forehead, shoulder curve) while keeping cast-shadow edges crisp ("lost-and-found").
- Add saturated subsurface hue (`SoftLight`/`Overlay` or low-opacity orange-pink `airbrush`) narrowly along the light-shadow terminator.

### 4. Unclipped `PaintOver` & Tight Speculars
- Once planes read cleanly, step onto the unclipped `PaintOver` layer to break overly sterile silhouette edges with tapered stray brush marks (`marker`/`pencil`) and small negative-space cutouts.
- Reserve near-white high-contrast highlights exclusively for the focal zone (iris catchlight, nose tip/lip sheen, key rim edge).

## Common Pitfalls to Avoid

- Rendering micro-pores or eyelashes before core value planes and light direction agree.
- Overusing `airbrush` everywhere (causes "plastic airbrushed doll" blur); balance `airbrush` transitions with directional `marker` planes.
- Forgetting `clipping_mask` / `lock_alpha` on internal sculpting layers before stepping onto the intentional `PaintOver` pass.
