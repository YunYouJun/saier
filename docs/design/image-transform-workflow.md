---
title: Image Transform Workflow
---

# Image Transform Workflow

> Status: ✅ Implemented (consolidated from `specs/image-transform-workflow/`).

## Goal

Imported images behave like first-class raster layers and expose a predictable,
professional transform workflow without screen-space controls shrinking with the
canvas zoom.

## Requirements

### P0 — Correctness and Document Integration

- Import image pixels into a real `Document` raster layer.
- Include imported images in layer state, project serialization, thumbnails, and
  the active-layer model.
- Show transform controls only for the selected transformable layer.
- Treat a free-transform session as one undoable transaction.
- `Escape` cancels the pending transform; `Enter` or double-click confirms it.
- Removing an imported image is undoable and removes its layer and overlay
  together.

### P1 — Professional Controls

- Keep visible handles and hit targets in screen pixels across viewport zoom.
- Provide explicit hit areas and larger coarse-pointer targets.
- Provide exact X/Y/W/H/rotation editing, aspect lock, horizontal/vertical flip,
  confirm, cancel, and delete in a DOM transform bar.
- Keep destructive controls out of the canvas bounding box.

### P2 — Polish and Accessibility

- Support arrow-key nudging (1 px, Shift = 10 px), Delete/Backspace, Enter, and
  Escape while preserving editable-form behavior.
- Expose meaningful accessibility labels for canvas handles and DOM controls.
- Use a dual-contrast transform outline that remains visible on light and dark
  artwork.

## Architecture & Design

### Data Flow

1. Decode and fit the source image into premultiplied RGBA pixels.
2. Add a normal raster layer to `Document`.
3. Write pixels through the backend's region I/O contract.
4. Keep a Pixi `EditableLayer` as an interaction-only overlay bound to the
   raster layer's `LayerTransform`; it never owns the image pixels.
5. Mirror the active transform into a DOM `PainterTransformBar` for exact input.

### Coordinate Model

- Imported pixels are centered inside the document surface.
- The layer anchor is the imported content center in layer-local pixel space.
- `LayerTransform.x/y` are the anchor position in document pixel coordinates.
- The overlay lives in the same document-centered coordinate system as the
  raster display handle.
- Handle geometry is converted from screen pixels by the viewport scale.

### Transaction Model

- Selecting a transformable layer opens a transform session and captures its
  baseline transform.
- Pointer, exact-input, flip, and nudge operations update the document live.
- Confirm records one command in the unified painter history.
- Cancel restores the baseline without recording.
- Tool/document/selection changes auto-confirm the previous session.
- Import and imported-image deletion retain the compact imported pixel region so
  undo/redo does not snapshot the entire canvas.

### Package Boundaries

- `@saier/core` owns layer state and a renderer-agnostic region I/O contract.
- `@saier/pixi` implements region I/O for tile and RenderTexture backends.
- `saier` owns transform-session orchestration and the Pixi overlay.
- `@saier/vue` owns the accessible DOM transform bar.

## Acceptance & Completed Checklist

- [x] Add backend-neutral region read/write support and image pixel decoding.
- [x] Import images as real raster layers and serialize them through the normal
      project format.
- [x] Bind one selected Pixi overlay to the active raster layer transform.
- [x] Add confirm/cancel and unified undo/redo transactions.
- [x] Make imported-image deletion undoable and remove the canvas trash handle.
- [x] Add exact DOM transform controls, aspect lock, and flips.
- [x] Add explicit mouse/touch hit areas, keyboard controls, accessibility labels,
      and dual-contrast outlines.
- [x] Add unit/browser tests covering mouse, zoom, keyboard, serialization, and
      rendered UI.
