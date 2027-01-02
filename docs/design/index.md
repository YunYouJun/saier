---
title: Design Overview
---

# 设计总览：从「Graphics 画板」到「优雅的在线绘画运行时（saier）」

> 本节（`/design/`）是 **saier**（体验优雅的在线绘画运行时）架构演进的**单一事实来源（source of truth）**，
> 写给人类维护者与执行 Agent（codex / Claude）阅读和执行。
>
> - 想知道**为什么这么改**、**现状如何** → 看本页。
> - 想知道**按什么顺序做** → 看 [Roadmap](./roadmap)。
> - 想知道**接口契约** → 看 [Core Interfaces](./interfaces)。
> - 想知道**关键取舍** → 看 [Decisions](./decisions)。
> - 想知道**界面与交互如何保持一致** → 看 [UI 统一设计规范](./ui-guidelines)。
> - 想知道**怎么验收** → 看 [Testing & Determinism](./testing)。
> - 想知道**笔迹录制 / 回放怎么做** → 看 [Stroke Recording](./stroke-recording)。
> - 想知道**快速水印工作台与 PSD 互通怎么做** → 看 [Watermark Workbench](./watermark-workbench)。
> - 想知道**云端房间协作怎么做** → 看 [Cloud Rooms](./cloud-rooms)。
> - 想知道**原生极致引擎（Rust + wgpu + MCP）怎么搭** → 看 [Native Engine](./native-engine)。
> - 想知道 **Windows 原生极简壳（WinUI 3 + DX12 SwapChainPanel）怎么搭** → 看 [Windows Native Studio](./windows-native)。
> - 想知道 **iPadOS 18+ 原生工作室（SwiftUI + UIKit + Metal）与 Apple 共享层怎么搭** → 看 [iPadOS Native Studio](./ipad-native)。
> - 想知道 **云打样（YunMerch）原生客户端（Rust 核心 + SwiftUI / WinUI 3）怎么搭** → 看 [YunMerch (云打样) Native Studio](./merch-native)。
> - 想知道 **Linux 无头远端节点（`saier-studio serve`）与 Mac/Win 接入怎么做** → 看 [Remote Headless Node](./remote-headless)。
> - 想知道 **Blender 3D 联动与 3D 烫金印刷样机怎么做** → 看 [3D Reference & Blender Bridge](./3d-reference-and-blender)。
> - 想知道 **Saier Studio M5–M13 专业深度打磨待办（SAI2 级手感/性能/生态）** → 看 [Studio Pro Roadmap (M5–M13)](./studio-pro-roadmap)。
> - 想知道**云乐坊统一登录、跨端 SDK 和会员权益如何接入** → 看 [云乐坊统一账号与客户端登录](./yunlefun-account)。
> - 想知道**YunLeFun 测试账号怎么建、怎么标记、怎么清理** → 看 [YunLeFun Test Accounts](./test-accounts)。

## 给执行 Agent 的使用约定

- 这是一份**多阶段重构计划**，不是一次性任务。一次只做一个阶段（P-x），跑通验收标准再进入下一个。
- 重构期间**保持现有 demo 可运行**（`examples/vue`、`examples/react`、`site` 的 `/shodo` 页）。每个阶段结束后 demo 不能比上一阶段更差。
- 不确定的架构决策见 [Decisions](./decisions)，与维护者意见冲突时**先问再写**。
- 术语：**document space** = 画布文档像素坐标（与缩放 / 旋转无关）；**screen space** = 屏幕 / stage 坐标。**所有笔刷运算一律在 document space。**

## 现状诊断（历史基线，P0 重构前记录）

> ℹ️ 以下表格保留作为 P0 启动前的历史问题诊断背景；当前代码已演进至 `packages/{core,pixi,saier,vue,shodo}` + `crates/saier-*`，最新进度见 [Roadmap](./roadmap) 与 [Studio Pro Roadmap](./studio-pro-roadmap)。

| 维度       | 现状                                                                                                                               | 文件                                           | 问题                                                                                                                                     |
| ---------- | ---------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| 笔迹模型   | 每一笔 = 一个 `Graphics`，`pointerDown` new、`pointerMove` 里 `drawCircle`+`lineTo` 累加                                           | `packages/pixi-painter/src/brush/index.ts`     | scene graph 随笔数膨胀；无法做像素累积 / 混色 / 湿边                                                                                     |
| 图层       | 笔迹**平铺**进单个 `layersContainer`；`EditableLayer` 只是导入图片的变换手柄，不是绘画图层                                         | `canvas/index.ts`、`layers/index.ts`           | 没有真正的栅格图层栈（opacity / 锁透明 / 蒙版 / 剪贴都无处落脚）                                                                         |
| 橡皮       | 画白色圆 `0xFFFFFF`，**不是真擦除**（`BLEND_MODES.ERASE` 被注释掉）                                                                | `eraser/index.ts`                              | 透明 / 有色背景下表现错误                                                                                                                |
| 撤销       | action 回调式，brush 的 undo = `graphics.visible = false`                                                                          | `features/history.ts`、`brush/index.ts`        | 撤销的 Graphics 永不释放（长会话内存增长）；无法自然处理 fill / filter / transform                                                       |
| 输入       | 直接用 `event.pressure * size`，无曲线、无 stabilizer、无 coalesced events                                                         | `brush/index.ts`                               | 不跟手；鼠标 pressure=0.5 未特判                                                                                                         |
| 视图层     | board 平移、滚轮缩放、mask 裁剪、boundingBox、brush cursor **已完善**                                                              | `board/index.ts`、`canvas/index.ts`            | ✅ 这是要**保留**的 Pixi 显示层                                                                                                          |
| Pixi 版本  | `node_modules` 实装 **8.19.0**，但 `pixi-painter/src` 全是 **v7 API**（`new Application({view})`、`Graphics.beginFill/lineStyle`） | `painter.ts`                                   | ⚠️ **迁移债**：当前核心代码在 v8 下跑不起来，必须先迁移                                                                                  |
| `shodo` 包 | 已有**戳印式 stroke engine**：velocity→笔锋粗细、4 点滑动平均（≈stabilizer）、加速度出锋 taper、可序列化回放格式                   | `packages/shodo/src/{stroke-engine,tablet}.ts` | 从 tiny.js 移植未改完（残留 `new Tiny.Sprite`）；仍是「每 dab 一个 Sprite」= 同样的 scene-graph 爆炸。**应收割其算法，而非当 demo 扔着** |

**结论**：「每一笔一个 `Graphics`」不可持续。要迁移到 **raster / tile 模型**，让 Pixi 退居显示与交互层。

## 对原始建议的 5 点修正

原始建议方向正确（raster 化、Pixi 退居显示层），但有 5 处需要补强，这是本设计方案的增量价值：

1. **先迁移 Pixi v8，再谈 raster**。当前是 v7 代码 + v8 依赖，且 raster 方案依赖的 `ImageSource / CanvasSource / BufferImageSource`、新 `RenderTexture`、WebGPU 都在 v8。v8 迁移是 **P0 前置**，不是可选项。
2. **RenderTexture 先行，Tile 后置**。第一个里程碑用「**每图层一张 RenderTexture + 戳印渲染**」即可一次解决 Graphics 爆炸、真橡皮、笔迹累积、真图层四件事；undo 用**笔迹包围盒区域快照**（不是全画布快照）。**只有当真要做 smudge / 大画布 / 低内存撤销时再引入 tile**。两者共用同一套 `BrushEngine` 与 `SurfaceBackend` 抽象——backend 从第一天就可替换，所以不是返工。见 [Decisions · D1](./decisions#d1)。
3. **收割 `shodo`**。`stroke-engine.ts` 的速度→粗细曲线、滑动平均 stabilizer、出锋 taper，以及 `tablet.ts` 的可序列化笔迹格式，直接喂给 core 的输入层、`BrushEngine` 与未来的工程文件格式。
4. **坐标 / 变换正确性单列为硬骨头**。pointer → 图层像素空间，在 board 缩放 / 旋转 / 平移 + 图层自身 transform 叠加下极易出错，必须在 core 输入层一次性收口。见 [Interfaces · 坐标与变换](./interfaces#坐标与变换正确性)。
5. **确定性 + 测试策略**。raster 引擎可做 golden-image / 像素哈希测试；笔刷运算一律 document space、与缩放解耦，保证可复现。仓库刚删掉 `test/basic.test.ts`，需重建测试地基。见 [Testing](./testing)。

## 目标定位

不是 “A PixiJS brush library”，而是：

> **saier —— 一个体验优雅的在线绘画运行时（web painting runtime）。** Pixi 负责显示与交互；绘画数据 / 笔刷 / 图层 / 撤销放进可脱离 Pixi 的 raster engine。

定位**不是复刻单一软件**，而是融合多家之长、把「画意手感」搬到 web 上——SAI 只是参考之一：

| 参考来源               | 借鉴                              | 落到                       |
| ---------------------- | --------------------------------- | -------------------------- |
| **SAI**                | 跟手 / stabilizer、压感手感、轻量 | P3 输入                    |
| **Procreate**          | 手势、笔刷工作室、克制优雅的 UI   | P4 / P5 / D7               |
| **Krita / MyPaint**    | 笔刷引擎、混色 / smudge、`.myb`   | P4 / P7 / P9               |
| **Photoshop**          | 图层栈、混合模式、蒙版 / 剪贴     | P5 / P6                    |
| **tldraw / Concepts**  | 无限画布、矢量 overlay、顺滑      | viewport / overlay（已有） |
| **Procreate / Fresco** | 水彩 / 湿画                       | P7                         |

差异化护城河 = **画意手感**（raster 笔刷质感 + 跟手）——正是这次 raster 引擎重构的意义。在线画板虽挤（Excalidraw / tldraw / Photopea …），但它们多偏**矢量 / 协作**，绘画手感是空位。

## 目标包结构

```
packages/
  print/           # 纯 TS 制品模板、排版、参考线、刀模和 PNG 分辨率
  print-web/       # WebGL2 制品样机，仅依赖 print
  core/            # ★ 与 Pixi 无关，纯 TS，可单测
    input/                 # PointerSampler, PressureCurve, Stabilizer, coalesced events
    brush/                 # BrushEngine 接口 + SimpleBrushEngine + (收割 shodo) CalligraphyEngine
    surface/               # SurfaceBackend 接口, DirtyRect, (P2) TiledSurface/Tile
    document/              # Document, RasterLayer, LayerGroup, Mask, Selection, UndoManager
    format/                # 绘制轨迹 / 回放（saier.trajectory.v1 / saier.stroke.v1）, 工程文件
    math/                  # 坐标变换、包围盒

  pixi/            # ★ core <-> Pixi 的唯一桥
    PixiViewport           # 复用现有 board/canvas 的 pan/zoom/rotate
    PixiLayerRenderer      # RasterLayer -> Sprite/Texture
    RenderTextureBackend   # P1：SurfaceBackend 的 Pixi RenderTexture 实现
    PixiTileTextureBackend # P2：SurfaceBackend 的 tile 实现
    PixiCursorOverlay      # 复用现有 brush.circle
    PixiSelectionOverlay   # 复用现有 boundingBoxes

  saier/                   # umbrella runtime：默认装配 core + pixi + 兼容 API
  vue/                     # @saier/vue：Vue UI 面板（纯 DOM；绑定到 core controller）
  shodo/                   # @saier/shodo：CalligraphyEngine 的实验场 / 算法来源
apps/merch/                # 独立制品工坊，Vue + Vite，复用 print 和 print-web
```

主站和制品工坊共享 `@saier/print` 的模板与 `saier.print-template.v1` 数据结构。原有 `@saier/core` 和 `saier` 的制品接口保留，工程文件无需迁移。小程序等宿主可直接使用 `@saier/print`，自行实现图片解码、二维画布与保存操作。浏览器样机由 `@saier/print-web` 提供，工坊仅在切换到 3D 模式时加载。

::: tip 兼容性策略
`pixi-painter` 是历史 npm 包名。正式发布时保留为 deprecated compatibility alias，主包与文档统一使用 `saier` / `@saier/*`。
:::

## UI / 交互分层

「UI 面板交给框架」是对的，但要切清三层（详见 [Decisions · D7](./decisions#d7)）：

- **面板 / chrome**（工具栏、图层列表、笔刷滑块、取色器）→ **Vue / DOM**（`@saier/vue`）。
- **画布内 overlay**（笔刷光标、选区、变换手柄）→ **pixi**（Pixi，随缩放变换、逐帧重绘）。
- **落笔输入热路径**（`pointermove → dab`）+ **状态事实来源** → **core**（headless controller）。Vue 只做薄皮镜像，不持有事实来源。

下一步 → [Roadmap (P0–P16)](./roadmap)
