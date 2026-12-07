# Saier Studio Bridge (Blender 5.2 LTS / 4.5 LTS+)

Official pure-Python-stdlib Blender Extension connecting **Blender** with **Saier Studio** (`云绘 / Saier`) over `http://127.0.0.1:47392`.

## Features

- **One-click & Debounced Live Sync (Blender → Saier)**:
  - Captures fast OpenGL Viewport or Scene Render passes (`shaded` + optional Freestyle `lineart` with automatic white-to-alpha).
  - Updates dedicated `SemanticRole::Reference` layers in Saier Studio in place without cluttering the layer stack or breaking Undo.
- **Automatic 1/2/3-Point Perspective Guide**:
  - Syncs camera focal length, sensor dimensions, and world rotation matrix so Saier's horizon line and vanishing points align 1:1 with Blender's camera or viewport.
- **Bidirectional Pull (Saier → Blender)**:
  - Pull flattened canvas or active layer back into Blender as a **Camera Background**, **Camera-aligned Reference Plane**, or **Camera-Projected Material** (`Window` coords + `UV_PROJECT`).

## Installation in Blender 5.2 LTS

1. Package the extension zip from the repository root:
   ```bash
   pnpm blender:package
   ```
   This outputs `dist/saier-studio-blender-bridge.zip`.
2. In Blender (`4.5 LTS` / `5.2 LTS` / `5.3+`):
   - Open **Edit → Preferences → Get Extensions**.
   - Click the top-right dropdown menu → **Install from Disk...**.
   - Select `dist/saier-studio-blender-bridge.zip`.
3. Press `N` in the **3D Viewport** and select the **Saier** tab.
