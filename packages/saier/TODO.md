# TODO

## Current Follow-Ups

- [ ] Layer effects / layer styles
- [ ] Multi-layer selection and joint transforms
- [ ] Elliptical dabs under non-uniform layer transforms. The current rasterizer approximates the radius with the average scale.
- [ ] In-progress stroke previews in cloud rooms. Presence and committed patches already sync.
- [ ] A real `MyPaintBrushEngineWasm` and pixel-level `.myb` compatibility. The current importer maps supported settings to Saier presets.
- [ ] PSD compatibility beyond the current raster and watermark workflows, including round-trip checks in Photoshop

## Implemented in the Web editor

- [x] Open images from the picker, desktop drop or clipboard and place them as layers
- [x] Export PNG / JPEG using the document name and original dimensions
- [x] Select the active layer
- [x] Preview 3D print mockups and export a PNG in WebGL2
- [x] Add local PNG / JPEG / WebP watermarks without signing in and save them in a portable workfile

## Implemented in the rewrite

- [x] undo / redo
- [x] canvas raster layers
- [x] layer opacity
- [x] layer blend mode
- [x] layer visibility
- [x] layer lock alpha
- [x] layer mask
- [x] layer group
- [x] layer transform painting
