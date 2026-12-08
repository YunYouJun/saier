---
title: Blender 5.2 Live Bridge Guide
---

# Blender 5.2 Live Bridge Guide

**Saier Studio Bridge** is the official pure-Python-stdlib Blender Extension connecting Blender and Saier Studio over `http://127.0.0.1:47392` for 3D blockout reference, perspective alignment, and bidirectional texture projection.

## 1. Install the Extension

1. **Download the Extension**: Grab `saier-studio-blender-bridge.zip` from [Download Saier Studio](/en/guide/download) (or build from source via `pnpm blender:package` → `dist/saier-studio-blender-bridge.zip`).
2. **Install in Blender (`4.5 LTS` / `5.2 LTS` / `5.3+`)**:
   - Open **Edit → Preferences → Get Extensions**;
   - Open the top-right dropdown menu → **Install from Disk...**;
   - Select `saier-studio-blender-bridge.zip`.
3. Press `N` in the **3D Viewport** and open the **Saier** tab.

---

## 2. Core Live Bridge Features

- **One-Click & Debounced Live Sync (Blender → Saier)**:
  - Captures OpenGL Viewport or Scene Render passes (`shaded` + optional Freestyle `lineart` with automatic white-to-alpha).
  - Updates dedicated `SemanticRole::Reference` layers in Saier Studio in place without cluttering your painting stack or breaking undo history.
- **Automatic 1 / 2 / 3-Point Perspective Guides**:
  - Syncs camera focal length, sensor dimensions, and world rotation matrix so Saier's horizon line and vanishing points match Blender's camera or viewport 1:1.
- **Bidirectional Pull (Saier → Blender)**:
  - Pull your flattened canvas or active layer back into Blender as a **Camera Background**, **Camera-aligned Reference Plane**, or **Camera-Projected Material**.

See [3D Reference & Blender Bridge](/design/3d-reference-and-blender) for protocol details.
