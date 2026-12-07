---
title: Brush Studio & Open-Source Marketplace
---

# 笔刷工作室、便携资源包与开源共享生态

> 设计目标：补齐 Web 引擎（`@saier/core`）与原生引擎（`crates/saier-brush`）之间的笔刷能力断层，对标 Procreate Brush Studio / Clip Studio ASSETS / ibisPaint 二维码分享卡的行业上限，并构建**免下载直试、自包含可移植、开源溯源**的笔刷共享与市场体系。

## 1. 跨端单一契约（Brush Preset v2）

TS（`@saier/core`）与 Rust（`crates/saier-brush`）共享 [`schemas/brush-preset.v2.json`](../../schemas/brush-preset.v2.json)：

- **几何与动力学**：`roundness`（圆度 `0.05..1`）、`rotation`（固定旋转）、`angleFollow`（沿笔迹切线旋转）、`scatter` / `scatterAlong`（垂直/切向散布）、`sizeJitter`、`opacityJitter`、`angleJitter`、`hueJitter` / `saturationJitter` / `lightnessJitter`、`seed`（确定性 PRNG 种子）。
- **自定义位图资产**：`tipId` 既可指向内置程序化笔尖（`round-hard` / `flat-bristle` / `charcoal-rough` / `speckle-scatter` 等），也可指向用户上传或导入的 `512×512` 以内灰度位图笔尖（`shape: 'bitmap'`）；`paperTextureId` 同样支持内置或自定义平铺灰度纸纹 + `paperTextureScale`。
- **能力协商（Capability Negotiation）**：每个 preset 可携带 `capabilities`（如 `bitmap-tip`、`dynamics-jitter`、`smudge`、`wet-edge`），Web 端与原生端可据此展示特性徽章并在缺失能力时优雅降级。

## 2. 确定性动力学管线

所有动力学都在 **document space**（ADR D2）运行，严禁 `Math.random()` / `Date.now()`：

- 使用可注入种子的 Mulberry32（TS）与 SplitMix64（Rust）PRNG，在 `beginStroke` 时重置，确保同点位同种子 100% 可复现。
- `SimpleBrushEngine` 与 `SmudgeEngine` 共享同一套切线计算、散布偏移、HSL 色彩抖动与圆度/旋转输出。
- `TiledSurface` 光栅化器对自定义位图笔尖与纸纹统一采用**双线性插值**，放大不糊齿、缩放不闪烁。

## 3. 自包含便携笔刷包（`.saierbrush` / `.saierbrushes`）

对应 [`schemas/brush-package.v1.json`](../../schemas/brush-package.v1.json)，格式标识为 `saier.brush-package.v1`：

- 内联预设列表、引用的灰度位图笔尖与纸纹资产（`raw-gray8-base64` / `png-base64`，尺寸限制 `<= 512×512`，单包资产 `<= 32` 个，总大小 `<= 4 MiB`）、内容摘要（`sha256` / 确定性校验指纹）与作者/开源协议/Remix 来源。
- 支持从第三方开源格式导入：
  - **MyPaint `.myb`**（`parseMyPaintBrushPreset`）
  - **Photoshop `.abr`**（纯 TS 解析 v6/v10 `8BIMsamp` 8-bit 灰度样本，支持 PackBits RLE 解压并自动规范化为 Saier `BrushTip` + `BrushPreset`）
  - **Saier 分享卡片 `.png`**（把完整 `saier.brush-package.v1` JSON 嵌入 PNG `tEXt` chunk `saier-brush-package`，拖入画布或导入对话框即可离线还原含位图笔尖的完整笔刷）

## 4. 防“照骗”的诚实预览（Canonical Preview）

`renderBrushPreview(preset)` 在离屏 `TiledSurface` 上使用**同一条标准 S 形压感轨迹**（起笔轻压 → 饱满中段 → 轻提收腰 → 二次重压 → 柔和出锋）实际光栅化渲染预览图；对 `smudge` 混色笔刷，预先铺设双色渐变底带并走逐 dab 采样混合，确保笔刷选择器与市场卡片所见即所得。

## 5. Brush Studio 与三层分享体系

1. **Brush Studio（定制工作台）**：左侧分「笔尖与形状 / 笔触与动态 / 纸纹与混色 / 信息与分享」四栏，支持图片自动转灰度笔尖与反相；右侧内置基于 `@saier/core` 引擎的实时交互试画板（支持压感、深浅/网格底色切换与顶部 S 形预览条实时联动）。
2. **轻量裂变分享**：
   - **分享卡片 PNG**：生成带 S 形真实笔触、笔尖缩略图、作者、开源协议、核心参数与二维码的卡片图，同时内置 PNG `tEXt` 离线数据包；
   - **Web 即时试画链接（`?tryBrush=...` / `?brush=...`）**：打开网页即可在交互沙盒里直接试画并一键安装，无需先下载客户端。
3. **开源笔刷市场（Open-Source Marketplace）**：
   - 采用可插拔 `BrushMarketplaceProvider` 契约：默认内置 Git/静态目录（`site/public/brushes/catalog.json`）+ 本地发布扩展，无需重型服务端即可通过 PR 贡献开源笔刷，也可无缝对接 YunLeFun CloudBase 云端市场接口。
   - **Remix 溯源**：基于任意市场笔刷二改时自动记录 `remixedFrom`（原笔刷 ID、名称、作者与包摘要），显式遵循 `CC0-1.0` / `CC-BY-4.0` / `CC-BY-SA-4.0` / `MPL-2.0` 等开源协议。
