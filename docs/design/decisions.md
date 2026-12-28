---
title: Decisions (ADR)
---

# 关键架构决策（ADR）

> 这些是会影响多个阶段、且不易回退的取舍。与维护者既有计划冲突时，**先确认再动手**。

## 决策速查

| #   | 决策                             | 推荐                                                                                                      | 备选 / 触发切换的条件                                                   |
| --- | -------------------------------- | --------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------- |
| D1  | 显示 / 存储后端                  | **P1 用每图层 RenderTexture；P2 再上 256×256 tile**                                                       | 若一开始就要 20k×20k 画布 / smudge，则直接上 tile（更重）               |
| D2  | 笔刷运算坐标系                   | **一律 document space**，与 zoom / DPR 解耦                                                               | 无                                                                      |
| D3  | Pixi 版本                        | **先迁 v8（WebGL renderer 生产稳定）**                                                                    | WebGPU 仅作实验开关                                                     |
| D4  | 撤销粒度                         | P1 笔迹区域快照；**P2 tile before / after patch**                                                         | 单张全画布快照 = 禁止                                                   |
| D5  | backend 可替换                   | `SurfaceBackend` 接口从 P1 就抽象出来                                                                     | 无（这是不返工的关键）                                                  |
| D6  | 输入采集                         | Pixi federated event 够用；**另留 DOM `getCoalescedEvents()` 接入点**给极致采样                           | 无                                                                      |
| D7  | UI 分层                          | **面板→Vue/DOM；overlay→pixi；输入+状态→core(headless controller)**                                       | UI 状态的事实来源禁止搬进框架响应式                                     |
| D8  | 品牌 / 包分层                    | ✅ **已落地**：中文产品名 = 云绘，英文 / 开源品牌 = `saier`；scope 统一 `@saier/*`                        | 旧 npm `pixi-painter` deprecated alias 仍属首次 republish 的发布期工作  |
| D9  | 蒙版语义                         | **图层蒙版按灰度亮度（luminance）显隐；剪贴（clip）按下层 alpha**                                         | 纯 alpha 蒙版与主流软件相反、无法表达灰阶柔边                           |
| D10 | 取色读回路径                     | ✅ **已定**：`SurfaceSampler.sampleRegion` 注入笔刷、CPU tile 原生实现、逐 dab 交错采                     | 纯协调器交错为备选（业界均逐 dab 串行）                                 |
| D11 | 混色后端                         | ✅ **已定（方案 A）**：**tile 升为默认绘画后端**；CPU tile = 像素真相、GPU 仅显示                         | GPU 混色须自研 renderer（见[末尾](#何时才值得彻底脱离-pixi纯原生重写)） |
| D12 | 平台 shell                       | ✅ **已定**：Web / Electron / Capacitor 只接 UI shell + platform adapter，不改 core                       | 若 native 功能需要改工程格式，先新增 adapter / capability，不改 painter |
| D13 | 云端房间协作                     | ✅ **已定**：server authoritative op log + snapshot，不做像素级 CRDT                                      | 真正离线多人编辑再评估 CRDT / OT，但不作为在线绘画 v1                   |
| D14 | 房间 API 边界                    | ✅ **已定**：Saier 房间使用独立 HTTP Bearer API（`NUXT_PUBLIC_SAIER_ROOMS_API`），不共用其他产品 room API | 有第二个本地消费者后再抽共享 package                                    |
| D15 | 笔迹录制 / 回放                  | ✅ **已定**：snapshot 为主真相，stroke log 为语义 sidecar，录制 canonical replay events                   | 跨 engine major 漂移时用 patch fallback / checkpoint snapshot 对齐      |
| D16 | 房间玩法权威链路                 | ✅ **已定**：数据库事务是真相，outbox + cursor recovery 保证可恢复，Redis 只加速                          | 未知第三方代码需要独立沙箱与公开 SDK，v1 不开放                         |
| D17 | 原生极致引擎与 Polyglot Monorepo | ✅ **已定**：仓内 `crates/` 搭建 Rust + `wgpu` 原生引擎（与 `packages/*` Web 栈并行，共享协议/Schema）    | 桌面端独立高频发版时再拆仓                                              |
| D18 | 跨端笔刷契约、便携包与开源生态   | ✅ **已定**：`schemas/brush-preset.v2.json` + `.saierbrush` 自包含包 + 诚实 S 线预览 + 可插拔开源市场     | 早期不做付费分账商城，优先免费与开源署名生态                            |

## D1 — RenderTexture 先行，Tile 后置 {#d1}

**背景**：原始建议直接上 tile surface。tile 是正确的终局（大画布 / 低内存 undo / CPU 混色），但作为**起点**过重。

**决策**：P1 用「每图层一张 RenderTexture + 戳印渲染」，P2 才引入 256×256 tile。

**理由**：

- RenderTexture 方案在现有 Pixi 栈上**增量最小**，却已一次性解决：Graphics 爆炸、真橡皮、笔迹累积、真图层。
- 因为 [`SurfaceBackend`](./interfaces#表面后端-surface-backend) 接口从第一天抽象，换 tile 不返工。
- 让执行 Agent 能更早交付可用线稿工具（M2），降低风险。

**触发改为 tile-first**：若产品目标明确包含 20k×20k 级画布、或一开始就要 smudge / 水彩。→ 这会重排 [P1 / P2](./roadmap) 工作量分配。

## D2 — 笔刷运算一律 document space {#d2}

所有 dab 的位置 / 半径都在文档像素坐标。缩放画布只改显示，不改笔刷的文档尺寸；导出按文档分辨率。这是[确定性测试](./testing)的前提，也避免 DPR / zoom 串味。

## D3 — 先迁 Pixi v8 {#d3}

依赖已是 v8.19 且 `build:lib` 能过。但**运行**仍坏在一处真·breaking：v8 `Application` 是 async-init，`new Application(options)` 只警告、不建 renderer，而当前构造函数同步读 `app.renderer` → throw。（注意：v7 的 `beginFill / drawCircle`、`app.view` 在 v8 是 deprecated 垫片，**能跑、非阻断**——别误以为整个 v7 API 面都坏了。）raster 方案依赖的 `ImageSource / CanvasSource / BufferImageSource`、新 `RenderTexture` 都在 v8。**生产用 WebGL renderer**（稳定），WebGPU 仅作实验开关。所以 [P0](./roadmap#p0-pixi-v8-迁移-测试地基前置必做) 的硬核 = 修 Application init + 测试地基（不是全面 API 迁移）。

## D4 — 撤销粒度：禁止全画布快照 {#d4}

- P1：截取受影响**包围盒**的 before / after 位图（区域快照）。
- P2：tile before / after patch，撤销只恢复脏 tile。
- **禁止**：单张整画布快照做 undo（内存爆炸、长会话不可用）。

## D5 — backend 从第一天就可替换 {#d5}

`SurfaceBackend` 是 core 与 Pixi 之间唯一的像素接口。core 不依赖任何 Pixi 类型（`getDisplayHandle` 返回 `unknown`）。这让未来可以同时支持：

```
Canvas2D backend
Pixi RenderTexture backend   // P1
Pixi tile texture backend    // P2
WebGL framebuffer backend
WebGPU backend
WASM brush backend
```

## D6 — 输入采集双通道 {#d6}

Pixi 的 federated event（带 pressure / tilt / pointerType）作为通用交互路径保留；同时在 DOM 层留 `pointermove` + `getCoalescedEvents()` 接入点，给绘画提供更细粒度的原始点（更平滑曲线）。两者都支持。

## D7 — UI 分层：面板交给框架，画布与状态留在 core {#d7}

**背景**：「UI 面板交互层直接交给 Vue」是对的，但「UI / 交互」常把三件不同的东西混在一起，必须按归属切清。

| 这层是什么                                                    | 归谁                          | 为什么                                                                        |
| ------------------------------------------------------------- | ----------------------------- | ----------------------------------------------------------------------------- |
| 面板 / chrome：工具栏、图层列表、笔刷滑块、取色器、菜单、弹窗 | **Vue / DOM**（`@saier/vue`） | 排版 / 文本输入 / 无障碍 / 主题，DOM 完胜；用 Pixi 画面板是反模式             |
| 画布内 overlay：笔刷光标、选区蚂蚁线、变换手柄、吸管预览      | **pixi**（Pixi）              | 活在 document / screen 空间，随缩放 / 平移变换、逐帧重绘                      |
| 落笔输入热路径：`pointermove → dab`                           | **core**                      | Vue 响应式 / 事件**绝不能**夹在指针与笔刷引擎之间，否则延迟 + GC 毁掉「跟手」 |

**状态边界**：core 暴露 headless controller（命令式 setter + emitter / 可观察快照），Vue 只做薄皮镜像：

```ts
// core（框架无关）
painter.setTool('brush')
painter.brush.setColor('#f70a8d')
painter.on('brush:change', (snap) => { /* ... */ })

// @saier/vue（Vue 薄皮）
export function usePainter(painter: Painter) {
  const brush = reactive({ size: 10, color: '#000' })
  painter.on('brush:change', s => Object.assign(brush, s)) // core → UI
  watch(() => brush.size, v => painter.brush.setSize(v)) // UI → core
  return { brush }
}
```

**当前需修复的泄漏**（rewrite 时清理，见 [Roadmap P1/P5](./roadmap)）：

- `packages/controls` 的 `PainterControls.vue` 用 `v-model="PainterBrush.color"`、`PainterOptionsBar.vue` 直接写 `PainterBrush.enablePressure` —— UI 在操纵库的**静态内部状态**，应改走 controller API。
- `examples/vue` 的 `usePixiPainter` 直接读 `painter.canvas.container.children` 当图层数据 —— rewrite 后应读 `document.layers`（框架无关模型），而非 Pixi 场景图。

**禁止**：把 UI 状态的**事实来源**搬进框架响应式（Vue ref / React state）。core 保持框架无关（成本≈0，`Painter` 本就是带 emitter 的普通类），这样 Vue 面板与未来的 React `usePainter` 是同一 core 的两张皮。

## D8 — 包分层与命名：UI 是包，不是 `site` 的私产 {#d8}

**背景**：「支持用户直接使用的 UI 都放在 `site` 里吗？」——**不应该**。现在 UI 是散的：可复用组件在 `packages/controls`（Vue），组装好的编辑器散落在 `examples/vue` 与 `site/`，而 `site/` 同时扛「落地页 + 文档 + 交互 demo」。把可用 UI 埋进 `site` 会让它**无法发布、无法复用**。

**决策**：按「库 / 应用 / 展示」三类分层——

- **可发布的库（SDK）**：`@saier/core`（引擎，无 Pixi）、`@saier/pixi`（Pixi 后端）、`@saier/vue`（UI 面板组件）、可选 `@saier/react`。
- **展示 / 应用**：`site`（落地 + 交互 demo，**只消费** `@saier/vue`，不自己定义面板）、`examples/*`（最小集成片段）、`docs`（VitePress 书面文档）。
- 原则：**可复用 UI = 包**；`site` 只组装与展示。一个开箱即用的整装编辑器 = `saier`（umbrella，re-export core + pixi + 默认装配）。

**命名（已决定）**：中文产品名 = **云绘**，归属云乐坊品牌；英文名与开源品牌继续使用 **Saier / `saier`**。此命名只调整中文用户界面与对外表达，不改变 npm 包、`@saier/*` scope、API、存储 key 或文件格式标识。

| 包             | 角色                                                                  | 状态                                                            |
| -------------- | --------------------------------------------------------------------- | --------------------------------------------------------------- |
| `saier`        | 英文 / 开源品牌与 umbrella 整装包（re-export core + pixi + 默认装配） | **已由 `pixi-painter` 迁移**；过渡期仅保留旧 npm alias 发布策略 |
| `@saier/core`  | 引擎，**无 Pixi**                                                     | P1 新建                                                         |
| `@saier/pixi`  | Pixi 后端（与未来 `@saier/canvas` / `webgpu` 并列）                   | P1 新建                                                         |
| `@saier/vue`   | Vue UI 面板                                                           | **已由 `@pixi-painter/controls` 迁移**                          |
| `@saier/shodo` | 书法引擎                                                              | **已改名**（原 `plugin-shado` 拼写错）                          |

目录约定 `packages/{core,pixi,vue,shodo,saier}`（dir 与包名后缀一致）。**品牌张力已消解**：核心刻意与 Pixi 无关，而 `saier` 本就不含 pixi，名实相符。

**执行进度**：① shodo 包名**已修** → `@saier/shodo`（安全、零引用）；② 全部设计文档已统一到 `@saier/*` 口径；③ 新包 `@saier/core` / `@saier/pixi` 在 [P1-01](./tasks/P1-01-scaffold-packages) 建包时落地；④ **已发布包的实际改名已完成**：`packages/pixi-painter → packages/saier`（包名 `pixi-painter → saier`）、`packages/controls → packages/vue`（`@pixi-painter/controls → @saier/vue`），全仓引用 / 别名 / CI 发布路径已切换，typecheck·lint·test·build 全绿。**遗留**：npm 上 `pixi-painter` 的 deprecate alias 包仍待在首次 republish 时发布（纯发布期工作）。

**包拆分（已决定）**：**最小拆分 + lockstep 版本**。只拆承重的一刀——`@saier/core`（无 pixi 依赖）⊥ `@saier/pixi`，让**依赖图**强制"核心与 Pixi 解耦"这个命题（比 lint 可靠）；`core` 内再加 ESLint `no-restricted-imports` 禁 `pixi.js` 作双保险。其余不过度拆：`@saier/shodo` 已是包、`@saier/vue` 可晚点独立、`saier`(umbrella) re-export 串起来。全部 **lockstep 一起 bump**（像 `@vue/*`），消掉独立版本负担、可后续再调。→ [P1-01](./tasks/P1-01-scaffold-packages) 维持原样（core + pixi 两包）。

## D9 — 图层蒙版按灰度亮度显隐，剪贴按下层 alpha {#d9}

**决策**：图层蒙版（layer mask, [P6-04](./tasks/P6-04-layer-mask)）的露出系数取蒙版像素的**灰度亮度**（BT.601 加权 `reveal = dot(maskRGB, vec3(0.299, 0.587, 0.114))`），而**非**直接取蒙版 alpha；剪贴层（clipping, [P6-03](./tasks/P6-03-clipping-layers)）维持**按下层 alpha** 裁切。二者在 `RenderTextureBackend.computeMaskedDisplay` 内按 `DisplayMaskMode`（`'luminance'` / `'alpha'`）分流，由 `painter.syncDisplayMasks` 在 `mask.enabled` / `clip` 分支分别注入。

**理由**：

- **对齐行业心智**：Photoshop / Procreate / SAI2 / Krita（透明度蒙版）/ Clip Studio 的图层蒙版一律「白显、黑遮、灰=部分」的灰度语义，可在蒙版里画灰阶柔边。若改用 alpha，则「在蒙版上画黑色不透明」会变成全显（alpha=1），与所有参考软件相反、违反直觉。
- **与剪贴正交**：剪贴已按下层 **alpha / 形状** 裁切；蒙版若也用 alpha，则两者语义重叠、难以区分。用亮度让「蒙版=灰度调制」与「剪贴=下层形状」职责清晰。
- **预乘下天然成立**：Pixi 预乘纹理中蒙版像素 `m=(R·a,G·a,B·a,a)`，`dot(m.rgb, w) = a·straightLuminance`（权重和=1），已把蒙版自身 alpha 折入——「画黑」与「擦空（a=0 ⇒ rgb=0）」都落到 `reveal=0`，两条隐藏路径统一，shader 内无需 un-premultiply。
- **显示是纯 alpha 衰减**：`out = content × reveal` 等价于内容直 alpha × reveal、直 rgb 不变，非破坏、不改本色，可单 pass GPU 合成。

**实现**：单 pass 全屏 quad（`Mesh` + 自定义 `Shader`，仅 `glProgram`，生产 WebGL renderer 够用）采样 content + mask 两张 committedRT，输出 `content × reveal` 进派生 RT，仍 `extract` / 导出安全；剪贴沿用原双 pass erase 合成。自定义 vertex 直接写 clip-space `gl_Position`、绕过 Pixi projection，故 quad 的 UV 行序需匹配 Pixi 其它 RenderTexture 朝向（已用 y 方向单测兜底）。

**代价 / 备选**：纯 alpha 蒙版实现更简单，但与主流软件相反且无法表达灰阶柔边——仅在未来需要「通道 / 矢量蒙版」时再作为独立特性引入。

## D10 — 取色混合的读回路径：SurfaceSampler {#d10}

> ✅ **已定（2026-06-29，据 Krita / MyPaint / SAI 的工业实践）**。涉及 [P7-03](./tasks/P7-03-surface-sampler) / [P7-04](./tasks/P7-04-smudge-engine)。

**背景**：smudge / 取色混合必须**读回画布**（取笔下区域的平均色），但 [`BrushEngine`](./interfaces#笔刷-brush) 的契约是「只产 dab、不知后端」。读回能力要既不污染该契约、又保持 core 与 Pixi 无关（[D5](#d5)）、还可确定性单测。

**业界对照**：MyPaint / Krita / SAI 的混色引擎都**直接读 tile surface**（`get_color()` 取笔下圆盘平均色）、维护一个颜色桶（MyPaint `smudge_state = state·smudge_length + sample·(1−smudge_length)`）、并**逐 dab 串行**取色→混合→落笔。saier 用「注入 `SurfaceSampler`」替代「引擎直接耦合后端」，是保留可测性的等价适配；逐 dab 串行则与业界完全一致（非可选项）。

**决策**：

1. 在 `SurfaceBackend` 增**可选** `sampleRegion?(layerId, rect): RGBA`（返回去预乘的直通色），core 不依赖 Pixi 类型；CPU `TiledSurface` 用现成 `readRegion` 原生实现，GPU 后端不实现（见 [D11](#d11)）。
2. smudge 引擎通过注入的 `SurfaceSampler` 取色（而非自己持后端句柄），从而可用 fake sampler 纯逻辑单测。
3. 集成层对 smudge 走**逐 dab 交错**（`sample → mix → paintDab`），让第 N+1 dab 的取色能看到第 N dab 刚落的像素——否则同一 `addPoint` 批内取色读到旧像素，快速描边「拖不动色」。

**理由**：把「读」收口成一个可选纯接口，既不破坏笔刷契约，又让 CPU tile 零成本提供、GPU 显式不提供；逐 dab 交错是「拖色」正确性的必要条件。**确定性**成立：采样是 surface 状态的纯函数，surface 状态确定演化。

**备选**：纯协调器模式（引擎只产「位置 + 动态」，颜色全由协调器采样后填）——更彻底但改动面更大；先用注入式，必要时再演进。

## D11 — tile 升为默认绘画后端，混色在 CPU tile 上做 {#d11}

> ✅ **已定（方案 A，2026-06-29）**。涉及 [P7-00](./tasks/P7-00-tile-default-backend) / [P7-04](./tasks/P7-04-smudge-engine) / [P7-07](./tasks/P7-07-presets-and-ui)。

**背景**：当前默认后端是 GPU `RenderTextureBackend`（tile 后端 `backend: 'tiled'` 为 P2-06 引入的**可选**项）。GPU 后端无廉价像素读回，逐 dab GPU→CPU readback 会毁掉「跟手」。

**业界对照**：与 saier 架构最像、且可考据的桌面绘画引擎——**Krita / MyPaint / SAI——混色全在 CPU tile 上做、GPU 只负责显示**。在 GPU 上做混色的（Photoshop Mixer / Procreate）都各自维护**自研渲染器**（Mercury / Metal，可控 framebuffer ping-pong / compute），不在 Pixi 之上可行。

**决策（方案 A）**：**tile 升为默认绘画后端**——CPU tile 是像素真相、GPU 仅作显示。混色 / smudge / 水彩在 tile 上逐 dab 读-改-写（与 [D1](#d1)「要 smudge 就上 tile」一致）。`RenderTextureBackend` 保留为显式可选 / 实验；若显式选了非 tile 后端，混色笔刷禁用。

**连带工作（已排期为 [P7-00](./tasks/P7-00-tile-default-backend)）**：P6 的剪贴 / 蒙版**显示重算**目前仅接在 `RenderTextureBackend`（`painter.syncDisplayMasks` 内 `instanceof RenderTextureBackend` 门控）。tile 升为默认前，须把剪贴 / 蒙版显示移植到 tile 路径（CPU 合成脏 tile → 上传显示，符合「tile = 真相」），保证切默认后端 P6 不回归。锁透明已是两后端 parity（P6-02），无需移植。

**触发改为 GPU 混色**：满足 [decisions 末尾](#何时才值得彻底脱离-pixi纯原生重写)「自定义 GPU blend / compute brush」条件、且愿维护自研 renderer 时再议。

## D12 — 平台感知 UI shell 与 native packaging 边界 {#d12}

> ✅ **已定（2026-07-07）**。涉及 [P11-00](./tasks/P11-00-platform-shell-contract) / [P11-01](./tasks/P11-01-desktop-shell-split) / [P11-02](./tasks/P11-02-mobile-shell-skeleton) / [P12-00](./tasks/P12-00-platform-adapter-contract) / [P12-01](./tasks/P12-01-electron-packaging-spike)，后续 Capacitor 打包继续进入 P12 spike。
> ℹ️ **2026-12 更新**：PC 桌面端已由 [D17](./decisions#d17) 纯 Rust + `wgpu` 原生引擎（`crates/saier-studio`、`apps/macos`）承接，原 P12-01 的 `apps/electron` 实验壳已清理移除；本决策的 UI shell 与 `SitePlatformAdapter` 边界继续服务 Web 与 Capacitor 移动端。

**背景**：站点入口 `/` 已是完整绘画工作台，后续要支持移动端 app-like UI、Electron 桌面客户端和 Capacitor/Ionic 移动端 app。如果直接在现有桌面浮动面板上做响应式，移动端会被桌面布局牵制；如果先做 native packaging，又会过早引入文件系统、生命周期、构建产物路径等复杂度。

**决策**：

1. `/` 仍是唯一主入口。入口层按 `SitePainterShellMode = 'desktop' | 'mobile'` 选择 shell；P11-02 起按 viewport / pointer 自动选择。
2. 当前桌面浮动面板系统命名为 `SiteDesktopPainterShell`，不再把 “SitePainterShell” 等同于桌面布局。
3. shell contract 是 site 内部边界：固定 slots（account / menubar / toolbar / documents / canvas / options / controls / layers / navigator / diagnostics）、固定 props/events（文案、loading、preview、panel visibility、panel labels、`setPanelVisible` / `toggleLocale` / `closePreview`）。
4. Electron / Capacitor 只通过 platform adapter 接入 native 能力：文件打开/保存、窗口菜单、状态栏、安全区、app lifecycle、分享/下载等。**不得**要求 `@saier/core`、`@saier/pixi`、`saier` 或 `@saier/vue` 引入 native runtime 依赖。
5. MobileShell 可以大胆不同于 DesktopShell，但复用同一 painter 状态编排、工程格式、云同步、草稿恢复和 shell slot contract。
6. `SitePlatformAdapter` 是 site 内部边界。Web 默认 adapter 使用浏览器文件选择 / 下载 / share / beforeunload；Electron / Capacitor 后续通过注入 adapter 替换这些能力，`/` 页面不直接检测 native runtime。

**理由**：core 已经是普通 TS runtime，站点页面也已经承担 orchestration。把平台差异限制在 shell + adapter 层，可以同时保留桌面专业工具布局、移动端 app-like 布局和 native 打包能力，而不污染绘制热路径。

**非目标**：P11 不引入 Electron / Capacitor / Ionic 依赖，不做 native 打包脚手架；这些进入 P12 spike。P11-02 只落移动 shell 骨架和 slot 承载，不重写最终移动端触控面板组件。P12-00 只定义并接入 adapter contract。P12-01 只验证 Electron shell、preload adapter 和 native open/save，不产出签名安装包。

## D13 — 云端房间共享画布协议边界 {#d13}

> ✅ **已定（2026-07-07）**。涉及 [P13-00](./tasks/P13-00-collaboration-protocol) 和 [Cloud Rooms](./cloud-rooms)，后续按 P13-01..06 逐步实现。

**背景**：P10 已经完成账号级项目 / 笔刷云同步，但云同步是文件状态同步，不是多人实时协作。共享画布需要房间、成员、权限、实时消息、服务端排序、快照和断线恢复。如果直接把协作逻辑塞进 painter core 或像素层，会污染绘制热路径，也会让 Electron / mobile shell 难以复用。

**决策**：

1. 协作采用 **server authoritative operation log**。客户端提交带 `clientOpId + baseRevision` 的操作，服务端分配单调递增 `revision` 后广播。
2. 不做像素级 CRDT。绘画操作按服务端顺序 replay；smudge / water / sampler 类笔刷必须严格按 revision 顺序应用。
3. Snapshot 使用现有 `SaierProjectFile`，存入 shared storage 或 room 专用 storage。加入 / 重连流程是“最近 snapshot + snapshot 后增量 ops”。
4. 持久化 op 与临时 presence 分离。光标、视口、在线状态、in-progress stroke preview 不进入持久 log。
5. 第一版功能顺序是：只读房间 snapshot viewer → 房主绘制广播 → layer / document command 同步 → 断线重连和 snapshot 压缩 → 多人编辑权限。
6. 协作层属于 site / platform adapter / 独立房间 HTTP 服务（`NUXT_PUBLIC_SAIER_ROOMS_API`），不得要求 `@saier/core`、`@saier/pixi`、`saier` 或 `@saier/vue` 引入 YunLeFun / 网络传输 / WebSocket 依赖。

**理由**：raster 绘画的状态演化高度依赖操作顺序，尤其是混色和取色笔刷。服务端排序 + deterministic replay 比像素级 CRDT 更贴近绘画软件的实际成本；snapshot checkpoint 则避免长房间无限重放。把协作放在 orchestration 和平台 adapter 层，可以复用 Web / Electron / mobile shell，也能保持 painter core 的纯 TS 可测性。

**非目标**：P13-00 不实现实时后端，不接 WebSocket，不开放多人编辑 UI，不支持离线多人合并。真正离线合并或像素 CRDT 只有在产品明确需要“多人离线编辑同一图层再合并”时重新评估。

## D14 — 云端房间独立 HTTP API，不共用其他产品 room API {#d14}

> ✅ **已定**。涉及 Saier 房间 HTTP 服务（`NUXT_PUBLIC_SAIER_ROOMS_API`）与其他 YunLeFun 应用的房间能力。

**背景**：其他 YunLeFun 应用的房间语义与 Saier 不同；Saier 房间需要 project snapshot、revisioned operation log、committed stroke patch、图层 / 文档命令 replay 和绘画权限。二者都叫“room”，但产品语义和数据生命周期不同。

**决策**：

1. 各产品保留独立房间 API 入口和数据命名空间：Saier 前端通过 `site/app/utils/roomsApi.ts` 与 `NUXT_PUBLIC_SAIER_ROOMS_API` 发起标准 HTTP Bearer JSON 请求，不与其他产品耦合房间接口。
2. 可复用层只抽通用房间 primitive：调用者 uid 归一化、room error code、invite/share URL、hash/random id、严格参数解析、snapshot 预签名上传/下载适配。
3. 不把 Saier 的 `stroke:commit`、tile patch、`SaierProjectFile` snapshot、layer/document command schema 放入通用层。
4. 房间服务后端与前端通过标准 HTTP JSON + Bearer Token 契约解耦，便于在 `YunLeFun/api` 独立演进和部署。

**理由**：共享一个大而全的 `room-api` 会把产品协议、权限矩阵、索引和迁移耦合在一起，后续难以独立演进。保持独立 HTTP API 和最小共享 primitive 既能复用基础设施，又保留每个产品的协议自主权。

**非目标**：不把其他产品的 room API 改造成 Saier 后端，不要求 Saier 兼容其他产品的 room schema。

## D15 — 笔迹录制是语义 sidecar，不是工程文件唯一真相 {#d15}

> ✅ **已定（2026-07-08）**。涉及 [Stroke Recording](./stroke-recording)、[P8-03](./tasks/P8-03-stroke-replay-format) 与 [P13-02](./tasks/P13-02-host-stroke-broadcast)。

**背景**：P8 已有 shodo `{X,Y,T,P}` 回放雏形，P13 协作也需要 `stroke:commit`。如果让工程文件只保存笔迹、不保存像素，会把打开文件的正确性绑死在 brush engine、混色 sampler、版本和执行顺序上；反过来如果只同步 tile patch，又会丢掉教学回放、问题复现、带宽优化和协作语义。

**决策**：

1. `SaierProjectFile` 的 tile pixels / snapshot 仍是工程打开的主事实来源。
2. stroke log 是可选语义 sidecar：用于 replay、timelapse、协作优化、测试和诊断。
3. 默认录制点位是 document space、压感归一、stabilizer 处理之后、`BrushEngine.addPoint()` 之前的 canonical replay events。
4. 回放不再运行 `PointerSampler` / `Stabilizer`，而是直接喂 `BrushEngine`；airbrush 等 tickable engine 必须记录 `tick` event。
5. 每笔固化 `brushEngine id/version`、`brushPresetSnapshot`、`brushContextSnapshot` 和可选 seed；缺失 engine 或不兼容版本时明确失败。
6. `patchHash` 只做一致性检查。语义 replay 漂移时，优先使用 committed patch fallback；没有 fallback 时请求 checkpoint snapshot。
7. **跨端统一独立文件格式**为 `saier.trajectory.v1`（推荐后缀 `.saier.trajectory.json`，单一事实来源 [`schemas/trajectory.v1.json`](https://github.com/YunYouJun/saier/blob/main/schemas/trajectory.v1.json)），同时支持 **载入回放（`replay_only`）** 与 **原子重绘到画布（`redraw_to_canvas`）**；运行时事件与云协作房间继续复用 `saier.stroke.v1`（`SaierStrokeCommit`），`.saier` SQLite 内部仍保留紧凑 `zstd` blob，`ShodoStrokeRecord` 仅作为历史兼容 codec。

**理由**：这保留了绘画软件文件的可靠性，同时给协作和回放留下语义层。录制 canonical replay events 可以避开浏览器事件差异、viewport / DPR 差异和未来 stabilizer 改动；snapshot checkpoint 则避免长会话无限重放和跨版本漂移。

**非目标**：不录制原始 DOM/Pixi 事件作为权威数据；不把本地 undo stack 当持久历史；不承诺跨 brush engine major version 逐像素一致；不在 v1 处理离线多人合并。

## D16 — 房间玩法采用事务权威状态与第一方 Activity 边界 {#d16}

> ✅ **已定（2026-07-15）**。涉及 [P13-07 / P14](./tasks/P13-07-authoritative-realtime-activities)、[Cloud Rooms](./cloud-rooms) 与 `@saier/collaboration`。

**背景**：你画我猜同时包含公开状态、题目 secret、实时笔迹、计分、断线恢复和 deadline。WebSocket/Redis Pub/Sub 都不能提供权威持久性；如果玩法直接复用主工程 canvas，也可能把临时笔迹写入用户工程。

**决策**：

1. 每条权威命令在同一数据库事务中提交 public projection、secret、public event、command dedupe 和 outbox；HTTP 与 WebSocket 共用同一个 command service。
2. `activityEpoch + roundId + phaseEpoch + controllerEpoch` 是 fencing token；`eventSeq + canvasSeq` 是恢复游标；`gameRevision` 只用于非交换状态修改的乐观并发控制。
3. 权威数据库保存 phase/deadline 真相。Redis 只做通知、presence、限流和 deadline sorted-set 加速；Pub/Sub 丢消息由 outbox、5 秒 watermark 和 delta/snapshot 恢复弥补。
4. 玩法画布是结构独立的 `ActivityDocument`、repository、collection 和 storage prefix。activity API 无法接收主工程 document id；宿主权限、权威角色和工具 allowlist 取交集。
5. v1 只加载同 bundle 的第一方 `RoomActivityExtension`。package exports、restricted imports、冻结 facade 和 disposer 检查是架构隔离，不宣称是恶意代码安全沙箱。
6. Pictionary 使用根绘画界面的按需 Activity 插件宿主和轻量 activity room。`SitePainterApplication` 始终挂载，Activity 以独立临时 workspace tab 接入；切换回工程 tab 只隐藏 Activity 并保持房间会话，关闭 Activity tab 才卸载插件。插件仍使用独立 `ActivityDocument`，不会把游戏笔迹接入主工程 repository。
7. 第一方 Activity 通过显式 manifest registry 注册菜单、文案、图标、懒加载入口和呈现方式；shell、菜单、workspace tabs 与路由只消费通用描述符，不得按玩法 id 增加分支。普通 `/` 流程不加载插件 chunk，也不创建 activity Painter、定时器或网络连接；旧房间路由只做兼容跳转。v1 同时只承载一个 live Activity tab。

**理由**：事务边界保证并发、重试和进程崩溃时不会重复计分或泄露答案；持久游标保证漏掉最后一条 Pub/Sub 仍能发现；物理 canvas 隔离让“游戏不修改主工程”成为类型和存储层约束，而不是调用约定；临时 workspace tab 保留主工程、历史和面板状态，同时让 Activity Painter 与工程保存 / dirty / undo / 云同步语义完全分开；显式 registry 既是扩展点也是第一方安全白名单。

**非目标**：v1 不提供第三方插件 SDK、游客、语音、全球匹配、离线多人合并或 Redis Streams 第二套真相。生产 realtime 资源、Redis/VPC 与双实例启用仍须通过独立 rollout gate。

---

## 明确的非目标 / 暂不做

- 不在早期做 16-bit / float / HDR 管线、不自研 WebGL / WebGPU renderer（满足「放弃 Pixi」条件前不碰）。
- 不把绘制核心搬进 Worker（P7 之后再评估）。
- 不追求 PSD 完整兼容（P8 仅可选导出）。
- 不做离线多人协作合并（P13 先做在线房间 + 服务端排序）。
- 不在 P1 引入 tile（避免过度工程，按 D1）。

### 何时才值得彻底脱离 Pixi、纯原生重写

满足下列多条时再考虑（否则现在纯重写大概率是亏的）：

1. 要做 16-bit / float / HDR 绘画管线；
2. 要完全自定义 GPU blend / compute brush simulation；
3. 要把绘制核心放 Worker、主线程只显示；
4. 要非常大的画布（20k×20k、几十上百图层）；
5. 需要确定性像素输出，不想被 Pixi premultiplied alpha / texture format 影响；
6. 准备长期维护自己的 WebGL / WebGPU renderer。

## D17 — 原生极致引擎（Rust + wgpu）与 Polyglot Monorepo 边界 {#d17}

> ✅ **已定（2026-12-07）**。详见 [Native Engine (Rust + wgpu + MCP)](./native-engine)。

**背景**：在 `saier` 走向专业桌面级绘画体验（120Hz–240Hz 超低延迟跟手、16-bit 线性色彩、8K 多层大画布）以及 AI Agent 原生协同（MCP 协议直连画布内核）时，上文列出的「彻底脱离 Pixi、纯原生重写」6 条触发条件已全部命中。同时，仓库内现有的 `packages/*`（`@saier/core`、`@saier/pixi`、`saier`、`@saier/vue`）、`site/` 与 `apps/*` 仍承担在线即用、云端房间协作和移动端落地。

**决策**：

1. **仓内 Polyglot Monorepo 并行演进**：在现有 pnpm monorepo 下新增 Rust Cargo Workspace（`crates/saier-{scene,brush,command,gpu,mcp,studio}`）与共享协议目录 `schemas/`，**不破坏、不替换**既有 Web / Pixi 包与站点交付。
2. **核心架构锁定**：采用「不可变混合场景图（`Arc` 元数据树 + 256×256 CoW Linear 16-bit `TilePool`）+ 冷热双轨 Command Bus（瞬态热路径与抬笔原子指令）+ MVCC 影子分支与 3-Way 瓦片合并 + 进程内原生 MCP Server」。
3. **混合执行与读隔离**：高频印章与合成走 WGSL Compute（M2）；强顺序混色/水彩/封闭填色走 CPU SIMD + `rayon`；AI 后台渲染与截图自检走无头 CPU 合成器读取不可变 `DocumentSnapshot`，避免 `wgpu` 单队列争抢主渲染帧时间。
4. **工程隔离**：ESLint / `lint-staged` 忽略 `crates/**` 与 `Cargo.*`；CI 统一由 `.github/workflows/ci.yml` 通过 `scripts/ci-detect-changes.py` 按模块分流并调用可复用的 `.github/workflows/rust.yml`。
5. **拆仓退出条件**：当桌面端需要独立的安装包发布流水线与发版节奏时，再通过 `git subtree` 拆分。

**非目标**：M1 阶段不引入 `SDL3` / `wgpu` / GUI 窗口绑定，先在纯 Rust 核心完成 CoW 瓦片、MVCC 三方合并与无头 MCP 路由的 100% 确定性验证；不要求现有 `@saier/*` npm 包同步改写为 Rust。

## D18 — 跨端笔刷契约、便携资源包与开源笔刷生态 {#d18}

> ✅ **已定（2026-12-07）**。详见 [Brush Studio & Marketplace](./brush-ecosystem)。

**背景**：此前 Web 端仅支持 3 种程序化笔尖且无自定义位图笔尖，Rust 原生端 `BrushPreset` 与 Web 端未共享 Schema，P10-01 的 256KiB 个人云同步排除了位图笔尖与 Brush Studio，且缺少可跨平台交换的笔刷包格式与公开分享闭环。

**决策**：

1. **Schema 单一事实来源**：在 `schemas/brush-preset.v2.json` 与 `schemas/brush-package.v1.json` 定义跨 TS / Rust 的笔刷与资源包契约（动力学、自定义灰度位图笔尖/纸纹、能力声明、作者与开源协议）。
2. **诚实确定性预览**：所有预览均由 `@saier/core` 的 `renderBrushPreview` 用同一标准压感 S 形轨迹在离屏 `TiledSurface` 真实光栅化，禁止手绘“照骗”示例图。
3. **三层低门槛分享**：`.saierbrush` 自包含包（兼容 `.myb` 与 `.abr` 灰度笔尖导入）、带内置 `tEXt` 数据块与二维码的 PNG 分享卡、`?tryBrush=` / `?brush=` Web 即时试画链接。
4. **开源优先的市场边界**：通过 `BrushMarketplaceProvider` 接口对接静态 Git/PR 开源目录与社区扩展，所有二改自动保留 `remixedFrom` 溯源，市场层不侵入 `@saier/core` 绘制热路径。

**非目标**：首期不做重型商业化支付分账与闭源 DRM 加密笔刷。

## D19 — 统一 Blender 3D 联动、按需安装与双向图层融合 {#d19}

> ✅ **已定（2026-12-07；2026-12-08 架构收口）**。详见 [Blender 3D Integration & Live Bridge](./3d-reference-and-blender)。

**背景**：早期设计曾并行保留内置纯 Rust CPU 3D 光栅器（`crates/saier-3d`）与 Blender 桥接。但在实际海报/白模工作流中，高质量白模与立体场景依赖 Workbench Cavity/Shadow、EEVEE/Cycles 光照、倒角、曲线字效与 Holdout 分层遮挡——在绘画软件内部重新造轮子复刻完整 3D 渲染管线复杂度失控且画质远逊于 Blender。

**决策**：

1. **全面以 Blender 为唯一 3D 引擎，移除内置 3D 渲染器**：删除 `crates/saier-3d` 及其内置人偶/场景/海报舞台渲染代码，仅保留极简零依赖的 `saier_studio::perspective`（Z-up 相机灭点求解 + 深度图前后景切分），将核心研发聚焦在 2D 绘画引擎与平面海报后处理。
2. **开箱即用生命周期（检测 / 一键按需安装 / 自动装扩展）**：`saier_studio::blender_runtime` 自动探测系统 Blender（macOS `.app` / Windows / Linux `PATH`），未安装时支持从官方镜像按需下载便携包至 `app_data_dir()/blender`（无需管理员权限），通过内嵌打包与 Blender CLI 自动部署 `saier_studio_bridge` 扩展，并支持一键拉起 pre-wired Blender 工程。
3. **双向 2D ↔ 3D 层级摆放与光影融合（`saier.blender-bridge.v1`）**：
   - **Saier → Blender（2D 透明卡片对齐）**：通过 `GET /v1/canvas?mode=all_2d` 导出纯 2D 创作层（排除已有 Blender 槽位），在 Blender 中生成视角锁定的带透明通道 `Saier_RefPlane`（支持调节景深前滑/后滑而锁定屏幕尺度，并可开启剪影投射阴影到 3D 场景地面/墙面）。
   - **Blender → Saier（Holdout 分层与光影通道）**：支持 Collection **Holdout 精准遮挡拆分**（`FG_*` 自动置于 2D 角色之上）、`ref_plane_depth_norm` 自动对齐深度切分阈值、以及 `Shadow/AO`（`Multiply`）与 `Emission`（`Screen`）光影融合通道回传。

**非目标**：不在 `Saier Studio` 内自研通用 3D 网格光栅器、阴影贴图、材质节点编辑或 3D 骨骼编辑器。

## D20 — 原生应用按需组件与声明式扩展边界 {#d20}

> ✅ **已定（2026-12-11；经 Codex 架构审阅收口）**。执行跟踪见 [Studio Pro Roadmap · M11](./studio-pro-roadmap#m11)。

**背景**：`Saier Studio` 原生主包当前维持极轻体量（约 8–10 MB），而未来离线 AI 模型权重（100 MB–4 GB+）、FFmpeg 全编解码器（30–90 MB）、Blender 3D 运行时（300 MB+）、大型漫画网点/高清纸纹/商业 CJK 字体包与冷门重格式解析器若直接打包进主程序，会彻底破坏轻量原生体验。另一方面，仓内同时维护 macOS 原生 SwiftUI（`apps/macos` + `saier-studio-ffi`）与跨平台 SDL3/egui 双桌面壳，且受 macOS Hardened Runtime / Library Validation 与 Windows SmartScreen 签名约束，不能贸然公开不稳定的进程内 C-ABI 动态库或过早引入重型第三方运行时。

**决策（方案 E：官方按需组件 + 声明式资源/宏 + MCP 外部自动化）**：

1. **拆分「体积瘦身」与「第三方代码插件」两个目标**：
   - **主包边界**：保留原生笔刷引擎、内置 GPU 实时预览、文档历史与 OS 原生硬件视频编码（`avconvert` / `MediaFoundation`），严禁将百兆级模型权重、GPL 编解码器、重型第三方格式 C/C++ 库或大型素材/字体包塞入默认安装包。
   - **第一方按需组件（Components）**：重体积功能以独立签名/校验的进程外组件形态按需下载至 `<app_data_dir>/components/`（复用 `.part` 流式下载 + SHA-256 校验、独立签名清单、原子激活与回滚、离线优雅回退），逐步统一托管 `FFmpeg`、`Blender`、未来离线 AI 推理引擎/权重、重格式转换器与大型资产包。
   - **第三方首发扩展边界**：优先开放零崩溃风险且可跨 Web/原生共享的**声明式资产包**（`.saierbrush`、纸纹、主题、内置滤镜参数预设）、固定 `KernelCommand` 动作宏，以及用户主动启用的 `saier-mcp` 外部自动化协议。
2. **四条必须遵守的架构红线**：
   - **派发期固定 MVCC 基线**：异步扩展/组件任务必须在派发时锁死 `(document, base_commit, layer_id, selection, ROI + halo)`；验收时复查图层锁与并发改动，冲突则提示重算或另存新层，并由宿主以单步 `Transaction` 合并支持一键撤销。
   - **`TilePool` 独占归属宿主**：单张 `256×256` 线性预乘 RGBA `u16` 瓦片占 512 KiB，跨进程/跨边界优先采用 ROI 与有界瓦片批次传输（显式约定端序、行跨度、工作色域与预乘 Alpha），由宿主校验像素后分配 `TileId`；仅在实测证明必要时再引入共享内存（SHM）。
   - **进程隔离、图层锁与签名各自落地**：进程内动作必须通过与标准滤镜一致的图层锁与可编辑性校验；进程外任务必须限制输出/时长/资源并在取消时回收整棵进程树与临时文件；macOS 走 Developer ID + Hardened Runtime + Notarization，Windows 对安装器与可执行组件做 Authenticode 签名。
   - **双壳受限原生表单**：Rust 内核仅下发版本化动作与有限参数表单描述（先支持数值、枚举、开关），由 SwiftUI 与 egui 各自以原生控件呈现；焦点与快捷键归宿主，工程文件仅持久化标准图层像素，卸载组件后文档仍可无损打开。

**非目标 / 远期观察项**：

- **不公开进程内稳定 C-ABI 动态库（`.dylib`/`.dll`）给第三方**（macOS 默认 Library Validation 要求同 Team ID 签名，且长期 ABI/内存所有权成本过高）。
- **暂不引入内嵌脚本引擎（方案 D：Lua/Luau/QuickJS/Python）与第三方自定义 WGSL/WASM 运行时**：先以「固定命令宏 + `saier-mcp`」覆盖画师自动化与极客脚本需求；仅当社区出现大量需要条件循环与即时画布弹窗交互的真实用例，且 8K 画布峰值内存/帧时间 P95/P99 指标达标后，再评估在 D20 同一套 Rust 接口上薄挂轻脚本或 WASM。

## D21 — Linux 纯无头引擎与远端工作节点协议（`saier-studio serve`） {#d21}

> ✅ **已定（2026-12-25）**。协议与使用手册见 [Remote Headless Node](./remote-headless)。

**背景**：正式桌面版已收敛为 macOS（SwiftUI + Metal）与 Windows（WinUI 3 + DX12），Web / Mobile 提供浏览器与跨平台交互入口。继续在 `crates/saier-studio` 中维护 `SDL3 + egui` 第三套桌面壳会背负约 3.7 万行旧代码、迫使 CI 额外下载 SDL3，并因 `egui-wgpu` 锁死 `wgpu 30` 而阻碍核心引擎升级 `wgpu 31`。同时，拥有大 GPU / 大内存的 Linux 主机仍是非常有价值的无头工作节点（运行 AI/MCP Agent、批处理、Blender 3D 渲染与 `.saier` 存储）。

**决策**：

1. **下线 `SDL3 + egui` 桌面壳**：彻底移除 `desktop` feature、`egui` / `egui-wgpu` / `sdl3` 依赖与旧桌面源码，`saier-studio` 专注无头 CLI（`self-check`、`mcp-stdio`、`bridge-serve`、`serve`、`export-icon`），并升级至 `wgpu 31`。Linux 图形界面交互直接使用 Web 端。
2. **模式 A（远端工作节点，画图保持本地）**：新增 `saier-studio serve` HTTP/1.1 守护进程（协议 `saier.remote-headless.v1`，默认监听 `127.0.0.1:47393`），零新增第三方依赖：
   - 数位板压感与实时绘制始终留在 macOS Metal / Windows DX12 本地完成，避免网络延迟破坏跟手体验。
   - Linux 无头节点承载 MCP 工具调用（`POST /v1/mcp`）、实时低开销 PNG 预览（`GET /v1/preview`）、Proposal 审阅（`POST /v1/proposal/{accept,discard}`）、`.saier` 工程推拉（`GET/POST /v1/project`）与轨迹导出（`GET /v1/trajectory`）。
3. **默认安全边界**：默认仅绑定回环地址 `127.0.0.1`（推荐经 SSH 隧道连接）；绑定非回环地址时强制要求 `--token` / `SAIER_REMOTE_TOKEN`（常量时间校验）或显式 `--allow-insecure-no-auth`。macOS / Windows 原生客户端仅持久化地址，不将 Bearer Token 明文落盘。

**非目标**：

- 不做“远端光栅 + 每笔画面回传”的瘦客户端模式；后续如需工程常驻 Linux、多端实时编辑，将在 `saier.remote-headless.v1` 之上按增量脏瓦片（zstd）与单写锁/协作协议演进。

## D22 — iPadOS 18+ 原生工作室、Apple 共享包分层与画廊存储模型 {#d22}

> ✅ **已定（2026-12-28；经 Codex 架构审阅收口）**。详细设计与 M0–M4 里程碑见 [iPadOS Native Studio](./ipad-native)。

**背景**：在 `apps/macos`（SwiftUI + AppKit + Metal）与 `apps/windows`（WinUI 3 + DX12）稳定运行同一套 Rust 引擎与 `saier-studio-ffi` 后，需要规划原生 iPadOS 客户端以获得 120Hz ProMotion、240Hz Apple Pencil 压感/倾斜/悬停/桶滚体验（而非 Web + Capacitor 的 `apps/mobile` 实验壳），并最大化复用现有 Rust 内核与约 3.1 万行 Swift 业务层。

**决策**：

1. **基线与路线**：锁定 **iPadOS 18.0+**，走 Rust + `wgpu`/Metal + SwiftUI/UIKit 原生路线，保留 `apps/mobile` 供 Capacitor 实验，互不耦合。
2. **平级共享目录 + 应用层独立链接（优于单一巨型 `apps/apple/Package.swift`）**：
   - 新增纯共享 Swift Package `apps/apple-core/`（`CSaierStudioFFI` 仅声明头文件与 modulemap，不带 `unsafeFlags`；拆分 `SaierEngine` / `SaierAppleCore` / `SaierCloud`）。
   - 保留 `apps/macos/` 路径不动，显式链接 `libsaier_studio_ffi.a` 静态库并由 `otool -L` 白名单门禁保障；新增 `apps/ipad/`（XcodeGen 工程），直接链接双 slice 静态 `SaierStudioFFI.xcframework`（`aarch64-apple-ios` + `aarch64-apple-ios-sim`，关闭 Embed）。
   - 通过可选 `.xcworkspace` 提供单窗口联调体验；发版周期各自独立（macOS `studio-v*` vs iPadOS Archive / TestFlight / App Store）。
3. **Apple `cfg` 与单一头文件契约**：`wgpu` Metal 后端、`attach_metal_layer` 与 Apple 沙盒目录统一使用 `target_vendor = "apple"`；`crates/saier-studio-ffi/include/saier_studio_ffi.h` 与 `CSaierStudioFFI` 副本由自动化单元测试校验逐字节一致并覆盖全部 `extern "C"` 导出；iOS 禁用桌面会话探测、自动更新与 FFmpeg 子进程。
4. **Procreate 式内置画廊与持久化**：不复用 `recent_artworks`（容量 16 且自动裁剪），以独立的 `Application Support/Saier/Gallery.sqlite` + `Artworks/<UUID>.saier` + `Recovery/` + `SyncQueue/` 与 `Caches/Saier/Thumbnails/` 维护文档身份；自动保存采用笔触提交后防抖 + `willResignActive` 强制落盘，Files 首版采用导入/导出副本。
5. **实施顺序**：M1 先跑通 iPad 真机垂直闭环（Metal 首帧 → Pencil 压感绘画 → Gallery 保存 → 杀进程恢复 → Files 导出 → macOS 打开同一 `.saier`），再在 M2 大规模抽离 `apps/apple-core/` 与接入云双向同步。

**非目标**：

- 不使用 `DocumentGroup` 直接托管工程目录；不在共享 Swift Package 中声明 `.binaryTarget` 或 `unsafeFlags`；不在 iOS 上引入外部子进程（FFmpeg / Blender / 本地 CLI AI 清理）。
