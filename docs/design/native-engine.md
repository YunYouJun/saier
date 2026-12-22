---
title: Native Engine (Rust + wgpu + MCP)
---

# 原生极致引擎架构与路线图（Saier Studio / Rust + wgpu + MCP）

> 本文档定义 `saier` 仓内原生引擎线（**Saier Studio**）的目标架构、Polyglot Monorepo 组织边界与 M1–M4 里程碑。
> 决策背景见 [Decisions · D17](./decisions#d17)。

## 一、愿景与双轨定位

`saier` 仓库采用**双轨并进、核心共享规范**的 Polyglot Monorepo 架构：

1. **Web / 在线协作线（`packages/*` + `site/` + `apps/*`）**：保持轻量、零安装即用的在线绘画工作台、云端房间协作、Pictionary 玩法与水印工作台，继续由 TypeScript / PixiJS / Vue 驱动。
2. **原生极致引擎线（`crates/*`，目标产品 `Saier Studio`）**：面向桌面专业创作者与 AI Agent 深度协同，目标同时满足：
   - **人类手绘热路径**：超越 SAI2 的 120Hz–240Hz 原生跟手感（200Hz–500Hz 采样输入、目标端到端延迟 `< 4ms`、落笔无全局锁、无 JSON 序列化与整层拷贝）。
   - **AI Agent 协同路径（MCP）**：0.2Hz–2Hz 低频离散事务、结构化语义视图、确定性原生引擎工具调用、MVCC 影子分支试错与单步原子回滚。

两条线共享 `docs/design/` 架构演进规范、`schemas/` 协议与预设 Schema，并在核心算法成熟后通过 `crates/saier-wasm` 反哺 `@saier/core`。

---

## 二、Polyglot Monorepo 组织架构

### 目录布局

```text
saier/
├── Cargo.toml                  # Rust Workspace 根配置
├── crates/                     # 原生极致引擎（纯 Rust）
│   ├── saier-scene/            # M1: 不可变 Scene Graph、256×256 CoW TilePool、Linear 16-bit、CPU 合成与点查
│   ├── saier-brush/            # M1/M2: 压感曲线、防抖器、Dab 生成、Catmull-Rom 矢量拟合、CPU/SIMD 混色
│   ├── saier-command/          # M1: 冷热双轨 Command Bus、LiveStrokeSession、History DAG、MVCC 3-Way Merge
│   ├── saier-gpu/              # M2: wgpu 抽象、WGSL Compute 笔刷、Tile Atlas 合成与低延迟 Swapchain
│   ├── saier-mcp/              # M1/M3: 无头 & JSON-RPC stdio MCP Server、PNG/包围盒截图与原生协同原语
│   ├── saier-storage/          # M4: SQLite WAL + zstd 内容寻址增量 `.saier` 工程持久化
│   ├── saier-timelapse/        # M4: CommitObserver 驱动的 Procreate 风格后台原生录制
│   ├── saier-studio/           # M2/M4: 跨平台核心控制器 + 桌面壳层（SDL3 压感笔 + wgpu + egui）与自检入口
│   ├── saier-studio-ffi/       # C-ABI 桥接层：向原生平台壳暴露 StudioController 与 CAMetalLayer/wgpu 渲染
│   └── saier-wasm/             # 远期: 给 Web 版 @saier/core 复用的 WASM 桥
├── schemas/                    # TS 与 Rust 共享的 JSON Schema（MCP 工具契约 / BrushPreset / Project）
├── packages/                   # 现有 TS SDK：@saier/core, @saier/pixi, saier, @saier/vue, @saier/shodo
├── apps/                       # 原生桌面与移动壳（macos 原生 SwiftUI+AppKit / mobile）
├── site/                       # 现有 Nuxt 在线工作台
└── docs/                       # VitePress 设计文档与任务卡
```

### Crate 依赖有向图（严格单向）

```text
saier-scene
   ▲
   ├── saier-brush
   │      ▲
   └──────┴── saier-command ◄── saier-mcp / saier-storage / saier-timelapse
                     ▲               ▲
saier-gpu ───────────┴───────────────┴── saier-studio
```

- `saier-scene`、`saier-brush`、`saier-command` 与窗口、GPU 驱动和网络传输完全解耦，可在无显卡 CI 环境 100% 确定性运行。
- `eslint.config.js` 显式忽略 `crates/**`、`target/**`、`Cargo.toml`、`Cargo.lock`，保证 `pnpm lint` 与 `lint-staged` 对 Rust 代码零干扰。
- 统一入口 `.github/workflows/ci.yml` 通过 `scripts/ci-detect-changes.py` 按模块精细分流，仅在原生/核心 crate 变更时调用可复用的 `.github/workflows/rust.yml`，避免前端、文档或 `saier-wasm` 改动拖慢 CI 或争抢托管 macOS/Windows runner。
- **未来拆仓退出条件**：当 `crates/` 进入高频桌面安装包（DMG / MSI / AppImage）独立发版周期时，再使用 `git subtree` 拆出独立仓库。

---

## 三、核心架构（四大支柱 + 五项工程修正）

### 1. 不可变混合场景图（Immutable Hybrid Scene Graph）

将**轻量 CPU 元数据树**与**重型 CoW 瓦片像素池**彻底解耦：

- **O(1) 零拷贝快照（`DocumentSnapshot`）**：`nodes` 由 `Arc<BTreeMap<NodeId, Arc<SceneNode>>>` 承载。冻结整张 8K 画布给 AI 读取或后台渲染只需克隆 `Arc` 引用，微秒级完成，绝不阻塞主画布手绘。
- **写时复制稀疏瓦片池（`TilePool`）**：以 `256×256` 为单位存储预乘线性 16-bit RGBA（`LinearRgba16`，`[u16; 4]`），避免 8-bit sRGB 混色发灰与多层半透明色带；完全透明的空白瓦片不进入稀疏映射（Sparse Invariant）。
- **瓦片显存驻留状态机（修正坑 1）**：8K × 8K × `RGBA16F` × 50 层满画布约 25 GB，不可全部常驻显存。`TileEntry` 内置 `TileResidency`（`CpuResident | CompressedLz4 | GpuResident | Evicted`），配合 LRU 策略做显存换出与压缩驻留。
- **同一份数据，两套投影视图**：
  - `to_outline()`：剥离全部 `TileId` 映射，生成极简 `SceneOutline` JSON（`id / name / kind / bounds / semantic / blend_mode / clipping_mask`）供 AI 低 Token 感知全图结构；
  - `query_point(x, y)`：按可见层自上而下采样非透明像素与语义角色，消除 AI 盲猜图层归属。

### 2. 冷热双轨指令引擎（Dual-Track Command Bus）

严格区分“落笔瞬态过程”与“抬笔提交边界”，所有操作归入三层：

| 层级                                     | 负责对象               | 频率与延迟目标     | 撤销栈               | 核心机制                                                                                              |
| ---------------------------------------- | ---------------------- | ------------------ | -------------------- | ----------------------------------------------------------------------------------------------------- |
| **1. 瞬态热路径（Live Stroke Session）** | 仅人类手绘             | 200–500Hz，`< 4ms` | **否**               | 无锁 SPSC Ring Buffer → `ScratchTileMap` 懒克隆脏瓦片 → 独立 `Active Overlay` 立即上屏 + 1 帧轨迹预测 |
| **2. 内核原子指令（KernelCommand）**     | 人类抬笔 & AI 执行     | 0.5–10Hz           | **是（唯一真相源）** | `PatchRasterTiles` / `MutateVectorStrokes` / `MutateSceneTree`，撤销仅交换 `TileId` 指针              |
| **3. 语义事务包（Transaction）**         | AI 工具链 & 复杂宏操作 | 低频离散           | **是（单步 Undo）**  | 打包多条原子指令（如“建层 + 设剪贴蒙版 + 矢量铺阴影”），人类一次 `Ctrl+Z` 完整撤回                    |

**双执行后端原则（修正坑 1）**：

- **GPU Compute 热路径（WGSL）**：常规圆笔/纹理印章、喷枪、矢量光栅化、图层合成。
- **CPU SIMD + `rayon` 热路径**：物理混色（Smudge / 水彩）、液化、封闭填色等强顺序读-改-写算法（第 N+1 个 dab 必须读第 N 个 dab 写入的平均色，避免 GPU 逐 dab 读回 stall）。

**低延迟管线硬要求（修正坑 2）**：

- 独立高优数位板采集线程（`SDL3` `SDL_EVENT_PEN_*` / 原生压感事件）+ 低队列深度 Swapchain（`Mailbox` / `CAMetalLayer` / `DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT`）+ 瞬态层 1 帧预测轨迹（下一帧真实采样到达时自动覆写）。

### 3. MVCC 并发控制与 3-Way 瓦片合并

- **读隔离（Zero-Stall Render，修正坑 3）**：由于当前 `wgpu` 每个 `Device` 仅暴露单一 `Queue`，AI 的 `canvas_capture_view`（ROI 裁剪 + 坐标系网格叠加）与 `smart_flood_fill` 直接在后台线程运行 **CPU 确定性软件合成器** 读取历史 `DocumentSnapshot`，做到**零抢占主 GPU 帧时间**且 CI 无头可测。
- **写隔离（AI 影子分支）**：`main` 永远由人类画师独占优先权；AI 默认在 `proposal/<id>` 分支作画。
- **瓦片级三方合并（3-Way Tile Merge，修正坑 5）**：基于历史 DAG 查找最近公共祖先（LCA），按 `TileCoord` 对比脏瓦片集合：
  - 人类改左上角、AI 改右下角 → **无冲突自动合并**；
  - 同一瓦片双方均修改且 `TileId` 不同 → 根据 `MergeStrategy` 报错或自动分叉为旁路 `AiDraft` 图层（绝不悄无声息覆盖人类笔迹）；
  - 合并落盘为单条 `KernelCommand::Transaction`，一键 `Ctrl+Z` 即可整包撤回。

### 4. 原生 MCP 协议层

契约见 [`schemas/mcp-tools.v1.json`](https://github.com/YunYouJun/saier/blob/main/schemas/mcp-tools.v1.json)，暴露四类原语：

1. **Inspect（结构感知）**：`scene_get_outline`、`scene_query_point`
2. **Observe（带标尺的视觉自检）**：`canvas_capture_view`（支持 ROI 局部高清裁剪与坐标系网格叠加）
3. **Act（原生引擎工具复用）**：`layer_mutate`、`vector_draw_strokes`（支持 Catmull-Rom 关键点拟合 + 起收笔压感包络模板 `PressureEnvelope`，让 VLM 无需手算三次贝塞尔手柄即可画出真实笔触）、`smart_flood_fill`、`raster_apply_patch`
4. **Branch（提案隔离）**：`proposal_begin`、`proposal_commit`、`proposal_discard`

### 5. Procreate 风格原生绘制录制（Event-Driven Timelapse）

原生延时摄影录制不走屏幕录屏，而是直接复用“不可变快照 + 双轨提交”架构，并与 [Stroke Recording（ADR D15）](./stroke-recording) 双模互补：

- **Commit 驱动、零热路径开销**：绝不在 240Hz 落笔过程采集帧；仅在 `main` 分支产生新 `CommitId`（人类抬笔 `PatchRasterTiles`、图层结构变更或 `proposal_commit`）时，通过 `CommitObserver` 将 O(1) 的 `Arc<DocumentSnapshot>` 投递给低优先级后台 `TimelapseWorker` 有界队列（支持背压丢帧合并，绝不阻塞主绘制线程）。
- **纯净画布、硬件增量编码**：后台合成器直接渲染无缩放、无旋转、无 UI 面板遮挡的整图标准帧（1080p / 2K / 4K），并交由平台硬件编码器（macOS VideoToolbox / Windows MediaFoundation / Linux VAAPI）增量追加到 `.saier` SQLite 工程容器的视频轨道（HEVC / H.264 / AV1），实现 Procreate 级“30 秒 / 完整版 MP4 秒级导出”，且不随未来笔刷算法升级而画面漂移。
- **AI 协同天然适配**：AI 的尝试发生在 `proposal/*` 分支，默认录制流只消费 `main` 提交——被 `Reject` 的试错不会污染延时成片，只有最终 `Accept` 的结果才进入画面演变（亦可选开启分步回放或人机贡献角标）。
- **与 ADR D15 双模互补**：后台关键帧编码负责“零损耗延时摄影与一键成片”，而跨端统一的绘制轨迹格式（`saier.trajectory.v1` / `.saier.trajectory.json`）及 MCP `recording_export` / `recording_import`（`replay_only` / `redraw_to_canvas`）继续负责“教学逐笔拆解、跨端导入重绘、云协作同步与确定性回归测试”。

---

## 四、分阶段里程碑（M1–M4）

### M1 — 纯内核与不可变状态机（无 UI、无传输层）✅ 已完成

- **范围**：`saier-scene`、`saier-brush`、`saier-command`、`saier-mcp`（无头 `McpToolRouter`）、`saier-gpu` / `saier-studio` M2 骨架。
- **验收标准**：
  - 8K × 8K 画布零拷贝 `DocumentSnapshot` 克隆与指针共享验证；
  - 稀疏瓦片不变式（擦除全透明后自动回收瓦片索引）；
  - `LiveStrokeSession` 与 `Transaction` 单步瞬时 Undo / Redo；
  - MVCC 3-Way Tile Merge（不重叠自动合并、重叠冲突检测与 `ForkConflictingLayerToAiDraft`、丢弃分支后 `gc_unreachable_tiles` 回收）；
  - 无头 `McpToolRouter` 端到端全链路测试（`proposal_begin → outline → layer_mutate → vector_draw_strokes → query_point → capture_view → proposal_commit → undo`）。

### M2 — 热路径手绘引擎（`SDL3` + `wgpu 30` + WGSL Compute）✅ 已完成

- **范围**：`saier-gpu` 实现 WGSL Compute 戳印笔刷（与 CPU 光栅化逐像素校验对齐）、`PresentRenderer`（Committed + Active Overlay + Proposal 叠加/分屏对比）、`TileAtlasManager` LRU 与 `FrameTelemetry`；`saier-brush` 实现无锁 `SpscRingBuffer` 与 1 帧 `StrokePredictor`；`saier-studio --features desktop` 接入 `SDL3`（`SDL_EVENT_PEN_*` 压感事件）+ `wgpu` + `egui` 桌面壳层。
- **验收标准**：WGSL Compute 笔刷与 CPU 像素对齐测试通过，桌面壳层 `clippy --features desktop` 零警告通过。

### M3 — 活体 MCP Server 与全套原生协同原语 ✅ 已完成

- **范围**：`saier-mcp` 实现 JSON-RPC 2.0 `serve_stdio`（`saier-studio mcp-stdio`）、PNG 编码与下采样（`max_dim`）、图层包围盒视觉叠加（`draw_bounds_overlay`），并补齐 `smart_flood_fill`、`raster_apply_patch` 与 `vector_erase_intersection` 共 11 个原语。
- **验收标准**：全链路 `serve_stdio` 端到端会话测试通过。

### M4 — 人机协同 UX、专业绘画工具、持久化与原生录制 ✅ 已完成

- **范围**：桌面端 AI 提案半透明/分屏对比与一键 Accept / Fork / Reject 栏、参考图层封闭填色（`smart_flood_fill`）、CSP 风格矢量线稿交点擦除（`erase_vector_strokes_at`）、CPU 顺序混色涂抹（`apply_smudge_dab`）、SQLite WAL + `zstd` 内容寻址增量 `.saier` 工程持久化（`saier-storage`）、Commit 驱动 Procreate 风格后台原生绘制录制（`saier-timelapse` 接入 `CommitObserver`），以及中英文 UI 多语言支持与 macOS `.app` 本地化打包（`LSHasLocalizedDisplayName`、`云绘` / `Saier` 双语显示名与原生 Liquid Glass `AppIcon.icon` -> `Assets.car` + `AppIcon.icns`）。
- **后续演进**：M4 已覆盖核心引擎与原型桌面验证；引擎架构确立为 **Rust 核心内核（`saier-{scene,brush,command,gpu,mcp,storage,timelapse}` + `StudioController`）+ 多桌面薄壳并存**：
  - **macOS 原生旗舰壳（`crates/saier-studio-ffi` + `apps/macos`）**：SwiftUI + AppKit 原生壳（Unified Toolbar、`NSMenu`、`.inspector()`、CoreText、SF Symbols），画布 `NSView` 直接将 `CAMetalLayer` 绑定给 Rust `wgpu` 与 `CADisplayLink` 按需渲染，兼顾 240Hz 数位笔热路径与完整 Apple Pro Apps 体验（含 AI 提案对比栏、参考图浮窗、3D 人偶与 Blender 桥接浮窗、延时录制与回放、对称/尺规、图层蒙版与滤镜调色，通过 `pnpm studio:macos:native:app` / `studio:macos:native:release` 构建分发）。
  - **跨平台通用壳（`crates/saier-studio`：`SDL3 + wgpu + egui`）**：继续服务 Windows / Linux 及无 Xcode 环境的跨平台桌面交付；后续引擎侧继续推进系统硬件视频编码（VideoToolbox / MediaFoundation）、GPU 常驻瓦片直绘与数位板压感深度增强。

### M5–M8 后续专业深度打磨

M1–M4 完成之后，针对 SAI2 级专业绘画体验的剩余核心门槛（画布缩放 Mipmap 抗锯齿、透视尺画布手柄、Tilt 动力学、GPU Tile Atlas + 200px+ 湿画混色 GPU 化、Windows 原生 `wintab32.dll`、画布直编文字、ICC/Display P3 色彩管理及 `.sai2` 工程导入）已拆解为可依次推进的 4 个里程碑，详见 [Studio Pro Roadmap (M5–M8)](./studio-pro-roadmap)。
