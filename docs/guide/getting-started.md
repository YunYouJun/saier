# 快速上手（Web SDK 与源码开发）

如果只想直接使用桌面端画图，请直接查看 [客户端下载 (Saier Studio)](/guide/download) 或访问 <https://saier.yunle.fun/download>。

## 接入 Web SDK

### 安装

```bash
pnpm add saier
```

`saier` 仅提供 ESM 产物并将 `pixi.js` 作为依赖。历史上曾使用 `pixi-painter` 包名，目前仅保留为兼容别名，新项目请统一安装 `saier`。

### 创建 Painter 实例

```ts
import { createPainter } from 'saier'

const painter = createPainter({
  // PIXI.Application 绑定的 canvas 元素
  view: document.querySelector('#canvas') as HTMLCanvasElement,
  // 视口画布尺寸
  size: { width: 768, height: 768 },
  // 内部可绘文档画板尺寸
  boardSize: { width: 512, height: 512 },
})

await painter.init()

// 工具类型: 'brush' | 'eraser' | 'drag' | 'selection' | 'image'
painter.useTool('brush')

// 撤销 / 重做
painter.history.undo()
painter.history.redo()
```

完整的 Vue 与 React 集成示例见仓库 [`examples/`](https://github.com/YunYouJun/saier/tree/main/examples) 目录。

---

## 本地开发本仓库

### 环境要求

- **Web / SDK**：Node.js >= 24.11 与 pnpm（仓库固定 `pnpm@12`）
- **原生引擎与客户端（可选）**：Rust 工具链（`rust-version = "1.95"`）；macOS 原生壳还需 Xcode / Swift 工具链，Windows 原生壳需 .NET 10 / Windows App SDK（Linux 桌面交互请直接使用 Web 版，无头引擎通过 CLI / MCP 运行）

### 安装依赖与启动

```bash
git clone https://github.com/YunYouJun/saier.git
cd saier
pnpm install

# 启动 Nuxt Web 工作台（含 /download 页面）
pnpm dev

# 启动带本地 HTTPS OAuth 网关的站点
pnpm dev:site:sso

# 启动轻量 Vue 示例沙盒
pnpm dev:vue

# 启动 VitePress 文档站
pnpm docs:dev

# 运行 macOS 原生 SwiftUI + Metal 桌面端（仅 macOS）
pnpm studio:macos:native

# 启动无头 MCP stdio 服务（Linux / macOS / Windows 通用）
pnpm studio:mcp
```

### 仓库目录结构

```text
saier/
├── docs/                  # VitePress 双语文档站（guide + design）
├── packages/
│   ├── saier/             # 主入口包（重导出 core + pixi）
│   ├── core/              # @saier/core — 与 Pixi 无关的光栅引擎
│   ├── pixi/              # @saier/pixi — PixiJS v8 渲染与视口桥接
│   ├── vue/               # @saier/vue — Vue 3 UI 组件库
│   └── shodo/             # @saier/shodo — 实验性书法笔迹引擎
├── crates/                # Rust 原生引擎（saier-{scene,brush,command,gpu,mcp,storage,timelapse,studio,studio-ffi}）
├── apps/                  # 原生/移动壳（macos SwiftUI+Metal、mobile）
├── addons/                # blender-saier-bridge（Blender 5.2 LTS 实时桥接扩展）
├── schemas/               # TS 与 Rust 共享的 JSON Schema（MCP、笔刷、工程、发布清单）
├── examples/              # Vue / React 集成示例
├── site/                  # Nuxt 4 Web 工作台与 /download 下载页
├── AGENTS.md / CLAUDE.md  # Coding Agent 协作指南
└── pnpm-workspace.yaml
```

### 常用校验与构建脚本

```bash
pnpm build        # 构建库与 Nuxt 站点
pnpm build:lib    # 仅构建 packages/collaboration 与 packages/saier
pnpm lint         # eslint 检查
pnpm typecheck    # tsc --noEmit
pnpm test         # vitest 单元与浏览器测试
pnpm rust:check   # cargo fmt + clippy + test --workspace
pnpm docs:dev     # 本地文档预览
pnpm docs:build   # 构建 VitePress 静态文档
```

## 延伸阅读

- [客户端下载 (Saier Studio)](/guide/download) — macOS / Windows 安装包与从源码构建
- [Saier Studio 桌面端指南](/guide/studio-guide) — 快捷键、`.saier` 自动保存与延时导出
- [MCP AI 协绘接入指南](/guide/mcp-agent) — JSON-RPC MCP 配置与工具清单
- [设计总览](/design/) 与 [原生引擎架构](/design/native-engine) — 深入系统架构与演进路线
- [自定义笔刷](/guide/custom-brushes) — 运行时预设、`.saierbrush` 打包与 `.myb` / `.abr` 导入
