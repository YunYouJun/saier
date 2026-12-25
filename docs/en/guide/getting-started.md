# Getting Started

Want to use the desktop painting app directly? See [Download Saier Studio](/en/guide/download) or visit <https://saier.yunle.fun/download>.

## Use the Web SDK

### Install

```bash
pnpm add saier
```

`saier` ships ESM and lists `pixi.js` as a dependency. The previous `pixi-painter` package name is kept only as a deprecated compatibility alias; new projects should install `saier`.

### Create a Painter

```ts
import { createPainter } from 'saier'

const painter = createPainter({
  // PIXI.Application view
  view: document.querySelector('#canvas') as HTMLCanvasElement,
  // viewport canvas size
  size: { width: 768, height: 768 },
  // inner drawable document size
  boardSize: { width: 512, height: 512 },
})

await painter.init()

// tools: 'brush' | 'eraser' | 'drag' | 'selection' | 'image'
painter.useTool('brush')

// undo / redo
painter.history.undo()
painter.history.redo()
```

See the [`examples/`](https://github.com/YunYouJun/saier/tree/main/examples) directory for full Vue and React integrations.

---

## Develop This Repo

### Prerequisites

- **Web / SDK**: Node.js >= 24.11 and pnpm (this repo pins `pnpm@12`)
- **Native Studio (optional)**: Rust toolchain (`rust-version = "1.95"`), plus Xcode / Swift toolchain on macOS for `apps/macos` or .NET 10 / Windows App SDK on Windows for `apps/windows` (on Linux, use the Web edition for interactive painting and headless CLI / MCP for engine workflows)

### Install & Run

```bash
git clone https://github.com/YunYouJun/saier.git
cd saier
pnpm install

# run the Nuxt site (Web workspace + /download)
pnpm dev

# run behind local HTTPS OAuth gateway
pnpm dev:site:sso

# run the lightweight Vue example sandbox
pnpm dev:vue

# run this VitePress docs site
pnpm docs:dev

# run the native macOS SwiftUI + Metal app (macOS only)
pnpm studio:macos:native

# run the headless native MCP stdio server (Linux / macOS / Windows)
pnpm studio:mcp
```

### Repository Layout

```text
saier/
├── docs/                  # VitePress bilingual documentation site
├── packages/
│   ├── saier/             # main umbrella package (re-exports core + pixi)
│   ├── core/              # @saier/core — Pixi-agnostic raster engine
│   ├── pixi/              # @saier/pixi — PixiJS v8 backends & viewport
│   ├── vue/               # @saier/vue — Vue 3 UI controls
│   └── shodo/             # @saier/shodo — calligraphy stroke engine
├── crates/                # Rust native engine (saier-{scene,brush,command,gpu,mcp,storage,timelapse,studio,studio-ffi})
├── apps/                  # macos (SwiftUI+Metal) and mobile shells
├── addons/                # blender-saier-bridge (Blender 5.2 LTS extension)
├── schemas/               # Shared TS <-> Rust JSON schemas (MCP, presets, release manifest)
├── examples/              # Vue / React integration examples
├── site/                  # Nuxt 4 Web painting studio & /download portal
├── AGENTS.md / CLAUDE.md  # instructions for coding agents
└── pnpm-workspace.yaml
```

### Common Scripts

```bash
pnpm build        # build library + site
pnpm build:lib    # build packages/collaboration and packages/saier
pnpm lint         # eslint
pnpm typecheck    # tsc --noEmit
pnpm test         # vitest
pnpm rust:check   # cargo fmt + clippy + test --workspace
pnpm docs:dev     # docs dev server
pnpm docs:build   # build VitePress docs
```

## Next Steps

- [Download Saier Studio](/en/guide/download)
- [Saier Studio Desktop Guide](/en/guide/studio-guide)
- [MCP AI Collaboration Guide](/en/guide/mcp-agent)
- [Design Overview](/design/) & [Native Engine](/design/native-engine)
- [Custom Brushes](/en/guide/custom-brushes)
