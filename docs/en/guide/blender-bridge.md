---
title: Blender Bridge & 3D Foil Mockup Guide
---

# Blender Bridge & 3D Foil Mockup Guide

To keep **Saier Studio** ultra-light (~9 MB, no bundled 3D engine), 3D blockout reference, perspective sync, and physical print/foil mockups are powered by local **Blender**.

---

## 1. One-Click Blender Setup (Reuses Existing Installs)

- **Automatic detection**: If Blender is already installed (system folders, `PATH`, managed app directory, or custom path), Saier Studio reuses it directly and **never re-downloads**.
- **One-click latest LTS install (no admin needed)**:
  - Click **One-Click Install Blender LTS** inside the built-in plugin card or **Settings → On-Demand Components / Blender 3D Bridge**.
  - Tracks the latest official LTS patch per platform (`Blender 5.2 LTS` for Apple Silicon macOS, Windows x64/ARM64, and Linux x64; `Blender 4.5 LTS` for Intel macOS).
  - Uses multi-mirror fallback (`ftp.nluug.nl`, `mirrors.ocf.berkeley.edu`, `mirrors.aliyun.com`) with `.sha256` verification, then installs the `saier_studio_bridge` add-on automatically.
- **Manual extension install (optional)**: Download `saier-studio-blender-bridge.zip` from [Download Saier Studio](/en/guide/download) (or build via `pnpm blender:package`), then in Blender go to **Edit → Preferences → Get Extensions → Install from Disk...**.

---

## 2. 3D Print Mockup & Foil Preview (`studio-v0.5.5+`)

The built-in **`3D Print Mockup & Foil (Blender)`** plugin renders your 2D artwork onto procedural 3D physical merch with realistic metallic reflections and paper creases.

- **Entry**: **Filters → Extensions & Lineart Actions** menu or **Settings → Plugins**.

### Quick 3-Step Workflow

1. **Create standard layers**: Click **Create Front/Back + Foil Layer Stack** (single undo step):

| Layer Name                  | Default Visibility | Purpose                                                                                       |
| :-------------------------- | :----------------- | :-------------------------------------------------------------------------------------------- |
| `正面画面 (Mockup Front)`   | Visible            | Front artwork (all other visible 2D layers also composite onto the front)                     |
| `背面画面 (Mockup Back)`    | Hidden             | Back artwork (back UVs mirror horizontally so flipped text reads correctly)                   |
| `烫金工艺 (Foil Mask)`      | Visible            | Alpha drives metallic foil & subtle embossing (use `Front Foil` / `Back Foil` to split sides) |
| `局部UV亮膜 (Spot UV Mask)` | Visible            | Alpha drives glossy Spot UV clearcoat (`Coat Weight`)                                         |

2. **Pick template & finish**: Click **Render 3D Mockup in Blender** and choose:
   - **Template**: `Folded Card`, `Double-Sided Card`, or `Acrylic Stand`
   - **Foil finish**: `Gold`, `Silver`, `Rose Gold`, or `Holographic` (with configurable foil side)
   - **Paper stock**: `Matte Art`, `Textured Cotton`, or `Glossy Coated`
   - **Options**: Fold angle, resolution, duration, and automatic Blender LTS install toggle.
3. **Export & inspect**:
   - **Turntable `.mp4`**: H.264 flip animation via Blender's built-in FFmpeg with grazing specular foil sweep.
   - **Preview `.png`**: Crisp single-frame studio still.
   - **Interactive `.usdz`**: Packed textures ready for 60fps Quick Look / AR rotation on macOS.
   - **Open in Blender (`.blend`)**: Packed scene with full lighting and shaders for multi-item merch staging.

Finished files are automatically revealed in Finder / File Explorer (or opened in Blender for `.blend`).

---

## 3. Bidirectional Live Bridge (`127.0.0.1:47392`)

Press `N` in Blender's **3D Viewport** to open the **Saier** tab, alongside **Launch Blender Live Bridge**:

- **Blender → Saier live passes**: Push `Shaded`, `LineArt` (white-to-alpha), `Depth`, `Shadow & AO`, `Emission`, and Holdout collection passes into dedicated reference layers without disturbing Undo history.
- **1 / 2 / 3-point perspective sync**: Mirrors Blender's camera focal length, sensor size, and rotation onto Saier's horizon and vanishing points.
- **Saier → Blender pull**: Bring 2D artwork back into Blender as a depth-sliding transparent reference plane (with silhouette shadows), camera background, or projected material.

See [3D Reference & Blender Bridge](/design/3d-reference-and-blender) for full protocol details.
