# CLAUDE.md

> Guidance for coding agents (codex / Claude / etc.) working in this repo.
> `AGENTS.md` is kept identical to this file — update both together.

## Project Overview

`saier` (published as `saier`; the legacy `pixi-painter` name is kept as a deprecated alias) — **an elegant online painting runtime powered by PixiJS**.

- **Purpose**: an elegant **online painting board**. Recreates the _painterly feel_ of tools like SAI / Procreate / Krita on the web (SAI is one reference among several, not a clone). Evolving from a PixiJS brush demo into a **Pixi-agnostic raster painting engine** + a Pixi display / interaction layer.
- **Architecture**: pnpm workspace monorepo.
- **Render**: PixiJS v8 (WebGL renderer in production).
- **Build**: unbuild (libraries), Vite (site / examples), VitePress (docs).
- **Lint**: @antfu/eslint-config (flat config).
- **Test**: vitest.

## ⭐ Source of truth for the rewrite

The architecture rewrite is planned in **`docs/design/`** (a VitePress section). **Read it before making any structural change.**

- `docs/design/index.md` — overview: current-state diagnosis, target architecture, package layout
- `docs/design/roadmap.md` — the ordered execution plan (phases P0–P16, milestones M1–M12)
- `docs/design/interfaces.md` — core TS contracts (`BrushEngine` / `SurfaceBackend` / `Document`)
- `docs/design/decisions.md` — key architectural decisions (ADR, D1–D22)
- `docs/design/testing.md` — testing & determinism strategy
- `docs/design/ui-guidelines.md` — shared UI / interaction rules; read before changing DOM interfaces, including scroll edge fades
- `docs/design/native-engine.md` — Rust + wgpu + MCP native engine architecture & M1–M4 roadmap (ADR D17)
- `docs/design/remote-headless.md` — headless server, snapshot persistence and proposal review
- `docs/design/windows-native.md` — Native Windows WinUI 3 + DX12 SwapChainPanel studio architecture
- `docs/design/ipad-native.md` — Native iPadOS 18+ SwiftUI + UIKit + Metal studio architecture
- `docs/design/release-engineering.md` — cross-platform release tags, `studio-latest.json` manifest & auto-updater

**How to execute**:

1. Do **one phase (P-x) at a time**. Start at P0.
2. Satisfy that phase's **acceptance criteria** (preferably as automated tests) before moving on.
3. Keep existing demos runnable (`examples/vue`, `examples/react`, the site's `/shodo` page).
4. If a decision conflicts with the maintainer's intent, **ask before writing**.

## Commands

```bash
pnpm install
pnpm dev            # run the Nuxt site (default final experience)
pnpm dev:site       # run the Nuxt site (landing + /shodo demo)
pnpm dev:vue        # run the lightweight Vue example sandbox
pnpm docs:dev       # run the VitePress docs site
pnpm build          # build library + site
pnpm build:lib      # build packages/saier only
pnpm lint           # eslint
pnpm typecheck      # tsc --noEmit
pnpm test           # vitest
pnpm docs:build     # build docs
pnpm rust:check         # cargo fmt + clippy + test --workspace
pnpm studio:mcp                # run headless native MCP stdio server
pnpm studio:serve              # run headless Linux/remote HTTP worker node (saier.remote-headless.v1)
pnpm studio:macos:bundle       # build native SwiftUI + Metal macOS .app bundle (云绘 / Saier)
pnpm studio:macos:app          # bundle and launch native SwiftUI + Metal macOS .app
pnpm studio:macos:native       # build FFI & run native macOS SwiftUI app
pnpm studio:macos:native:bundle # alias of studio:macos:bundle
pnpm studio:macos:native:app   # alias of studio:macos:app
pnpm studio:win:test            # run Windows clippy + native desktop/MediaFoundation/COM tests
pnpm studio:win:desktop         # build FFI & launch native Windows WinUI 3 + DX12 studio (primary)
pnpm studio:win:native          # alias of studio:win:desktop
pnpm studio:win:native:bundle   # package self-contained WinUI 3 portable .zip and NSIS setup.exe
pnpm studio:win:native:release  # build release self-contained WinUI 3 portable .zip and NSIS setup.exe
pnpm studio:win:bundle          # alias of studio:win:native:bundle
pnpm studio:win:release         # alias of studio:win:native:release
```

## Repository Layout

```
packages/
  saier/          # umbrella library (painter, board, brush, eraser, layers, history; re-exports core + pixi)
  core/           # @saier/core — Pixi-agnostic raster engine
  pixi/           # @saier/pixi — Pixi backends (RenderTexture + tile) + viewport
  vue/            # @saier/vue — Vue UI
  shodo/          # @saier/shodo — experimental calligraphy stroke engine (algorithms to harvest)
crates/           # Rust native engine workspace (saier-{scene,brush,command,gpu,mcp,storage,timelapse,studio,studio-ffi})
apps/macos/       # Native macOS SwiftUI + AppKit + Metal desktop shell (links saier-studio-ffi)
apps/windows/     # Native Windows WinUI 3 + Fluent 2 + DX12 SwapChainPanel shell (links saier-studio-ffi)
addons/           # Blender 5.2 LTS live bridge extension (addons/blender-saier-bridge)
schemas/          # Shared TS <-> Rust JSON schemas (MCP tools, presets, trajectory, project, release manifest)
examples/         # vue / react integrations
site/             # Nuxt landing + interactive demos
docs/             # VitePress documentation (guide + design/roadmap)
```

Target packages introduced by the rewrite (see `docs/design/`): **`core`** (Pixi-agnostic) and **`pixi`**.

## Conventions

- ESM only (`"type": "module"`).
- Strict TypeScript.
- Follow @antfu/eslint-config defaults (no prettier, no semicolons, single quotes). Run `pnpm lint` before finishing.
- Target **PixiJS v8** APIs (decision D3). **P0–P5 are implemented and committed** (`9152804`), and **D8 restructure / rename is complete** (`353722a`): packages now live at `packages/{core,pixi,saier,vue,shodo}` with `saier`, `@saier/core`, `@saier/pixi`, and `@saier/vue` as the active package names. The raster paint pipeline, real eraser, bbox/tile undo, headless controller, input feel (sampler / stabilizer / pressure curves), brush family (pen / pencil / marker / airbrush / calligraphy), layer stack, and shared `usePainter()` are in place. The old per-stroke `Graphics` brush/eraser are gone. Check `git status` before assuming a clean working tree.
- All brush math in **document space**, independent of zoom / DPR (decision D2).
- Avoid `Date.now()` / `Math.random()` in brush / stabilizer logic — use injectable seeds (determinism; see `docs/design/testing.md`).
- Standalone JSON trajectory files across Web, Rust, Desktop, and MCP MUST follow `schemas/trajectory.v1.json` (`schema: "saier.trajectory.v1"`, extension `.saier.trajectory.json`): document-space float coordinates, brush diameter `size` (`2 * radius`), straight sRGB `color`, camelCase `blendMode`, deduplicated `assets.{brushes,bitmaps}`, and dual import modes (`replay_only` vs atomic undoable `redraw_to_canvas`). Keep `.saier` SQLite `trajectory.zstd_blob` (`Vec<RecordedStroke>`) untouched for internal storage and `SaierStrokeCommit` (`saier.stroke.v1`) for live Web runtime events / cloud rooms.
- Native engine (`crates/saier-studio` headless CLI/MCP/bridge + `crates/saier-studio-ffi` for macOS SwiftUI/Metal and Windows WinUI 3/DX12, plus `crates/saier-gpu`): always acquire a `wgpu::SurfaceTexture` and bind it via `PresentRenderer::begin_frame()` before any `queue.write_*` upload, handle every `wgpu::CurrentSurfaceTexture` variant exhaustively (never call `surface.configure()` on `Occluded` or `Timeout`), and pace occluded/minimized/idle loops through `DesktopFramePacer` + `wait_event_timeout` to avoid unsubmitted Metal staging buffer leaks and idle CPU spin.

## Code Style

- Type-first: explicit types on exports; JSDoc on public APIs.
- Keep new code consistent with surrounding files.
- Do **not** commit or push unless the maintainer asks.
