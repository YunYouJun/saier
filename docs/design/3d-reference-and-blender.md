---
title: Blender 3D Integration & Bidirectional Live Bridge
---

# 统一 Blender 3D 联动、按需安装与双向图层融合

> 本文档定义 `Saier Studio` 面向 3D 白模、透视辅助与 2D/3D 层级融合的 **Blender 唯一驱动架构**（协议契约：[schemas/blender-bridge.v1.json](https://github.com/YunYouJun/saier/blob/main/schemas/blender-bridge.v1.json)）。决策背景见 [Decisions · D19](./decisions#d19)。

## 一、为什么全面依赖 Blender

高品质的 3D 白模辅助与空间海报合成依赖 Workbench Cavity / Shadow、EEVEE / Cycles 全局光照、倒角与曲线排版、以及 Holdout 精确遮挡切分。为避免在 2D 绘画软件内重复建设臃肿的 3D 渲染器，`Saier Studio` 移除自研 3D 引擎，**将所有 3D 建模、灯光与渲染统一交由本地 Blender 承担**，Saier 聚焦两件事：

1. **零门槛安装与拉起 Blender**（`crates/saier-studio/src/blender_runtime.rs`）。
2. **2D ↔ 3D 双向空间对齐、多层穿插与光影后期融合**（`crates/saier-studio/src/bridge.rs` + `addons/blender-saier-bridge/`）。

---

## 二、内置检测与一键按需安装（`blender_runtime`）

- **快速自动探测**：支持读取自定义路径、环境变量覆盖（`SAIER_BLENDER_PATH` / `SAIER_DISABLE_BLENDER_DETECT`）、应用私有目录托管安装、操作系统常见安装路径（如 `/Applications/Blender.app`）及 `PATH`。
- **一键按需安装**：本地未找到 Blender 时，可在桌面 UI 一键下载对应平台的**官方最新 LTS 补丁版本**到 `app_data_dir()/blender/`（Apple Silicon macOS / Windows x64 / Windows ARM64 / Linux x64 自动追踪 `Blender 5.2 LTS` 最新补丁，Intel macOS 自动追踪 `Blender 4.5 LTS` 最新补丁；动态查询官方镜像目录 `ftp.nluug.nl` / `mirrors.ocf.berkeley.edu` / `mirrors.aliyun.com` 并自动回退，下载后校验 `.sha256`，全程无需管理员权限）。macOS 自动挂载 `.dmg` 并拷贝 `Blender.app`，Windows 解压便携 `.zip`，Linux 解压 `.tar.xz`，升级时自动清理旧版本解压目录。
- **自动部署官方扩展**：二进制内嵌最新版 `saier_studio_bridge` 源码并在需要时即时打包 `.zip`，通过 `blender --command extension install-file -r user_default -e ...`（带 `--background` 回退）静默完成扩展安装与启用。
- **一键联动启动**：支持直接打开空工程或指定 `.blend` 文件，并在启动后自动连回当前 Saier Bridge 端口、同步画布比例并拉取 2D 图层到 3D 视口。

---

## 三、双向实时桥接与 2D ↔ 3D 层级融合（`saier.blender-bridge.v1`）

### 1. HTTP 端点契约

| 端点                                                  | 方向            | 用途                                                                                                                              |
| :---------------------------------------------------- | :-------------- | :-------------------------------------------------------------------------------------------------------------------------------- |
| `GET /v1/health`                                      | Blender → Saier | 握手探测协议版本、画布尺寸与累计同步次数                                                                                          |
| `POST /v1/sync`                                       | Blender → Saier | 推送 `Shaded` / `LineArt` / `Depth` / `Normal` / `ShadowAo` / `Emission` / Holdout `col:*` 通道及相机外参、`ref_plane_depth_norm` |
| `GET /v1/canvas?mode=all_2d\|composite\|active_layer` | Saier → Blender | 导出纯 2D 作品图（剔除 Blender 参考层）、全画布合成图或活动图层 PNG                                                               |

### 2. Saier → Blender：2D 角色进驻 3D 空间

- Blender 插件点击 **Pull from Saier**（默认 `mode=all_2d`、`apply_as=REF_PLANE`）时，自动创建对齐当前相机视锥的透明 2D 卡片 `Saier_RefPlane`（`Transparent BSDF + Emission` 按 Alpha 混合）。
- **深度滑动不缩尺（`ref_plane_distance`）**：画师在 Blender 侧栏拖动卡片深度滑块时，平面沿相机视线前后穿行于 3D 物体之间，同时自动按视距等比缩放尺寸以锁定屏幕上的视觉大小，所见即所得地调整前后遮挡与踩地位置。
- **剪影投影（`ref_plane_cast_shadow`）**：在 EEVEE / Cycles 下隐藏 `Saier_RefPlane` 相机可见性的同时保留 `visible_shadow`，使 2D 角色剪影自然将透视阴影投射到 3D 地面或墙面上。

### 3. Blender → Saier：多层级夹住 2D 角色与光影合成

- **Holdout 精准分集合（`Split Collections` + `use_holdout_collections`）**：相机渲染模式下自动将非目标 Collection 设为 Holdout 挖空遮罩，`FG_*` / `FRONT_*` / `TOP_*` / `前景*` 集合自动插入 2D 绘画层之上，避免深度阈值硬切的锯齿与溢色。
- **自动深度对齐（`Depth` + `ref_plane_depth_norm`）**：当启用深度切片时，插件自动计算 `Saier_RefPlane` 在场景相机景深中的归一化位置传给 Saier，一键将 Blender 场景拆为 `BG` 与 `FG` 夹住 2D 角色，并可拖动滑块微调。
- **光影后期通道**：支持导出 `Shadow / AO`（默认 `Multiply`，`opacity=0.45`，置于 2D 层之上）与 `Emission`（默认 `Screen`，`opacity=0.85`，置于 2D 层之上）。
- **相机透视尺与海报后处理**：`saier_studio::perspective::compute_perspective_guide` 自动投影 1/2/3 点灭点与地平线，结合 `GradientMap` 配色预设、`DropShadow`、`FilmGrain`、`ChromaticAberration` 与 `HalftoneDots` 完成海报成品化。

---

## 四、3D 印刷样机与烫金预览（`saier_print_mockup`）

为避免在 Saier 主包内引入自研 3D 渲染器而导致体积膨胀，同人折页、双面小卡与亚克力立牌等**实体制品 3D 样机 + 烫金/局部 UV 材质预览**同样由本地 Blender 后台无头渲染驱动（`addons/blender-saier-bridge/mockup_render.py`，纯 Python 内嵌于 `saier-studio`）：

- **一键下载安装 Blender LTS**：内置插件卡片、macOS SwiftUI 组件面板（`PluginAndComponentViews.swift`）及 Windows WinUI 3 设置页（`StudioSettingsDialog.cs` 的 Blender 桥接与按需组件页签）均提供**「一键下载安装 Blender LTS」**按钮；渲染样机时若本地未检测到 Blender 且开启「缺少 Blender 时自动下载安装 LTS」，后台任务会先完成托管安装并自动安装 `saier_studio_bridge` 扩展，随后继续渲染。
- **标准图层命名与单步宏（`setup_print_mockup_stack`）**：一键在单步撤销内创建：
  - `正面画面 (Mockup Front)`（默认可见）
  - `背面画面 (Mockup Back)`（默认隐藏）
  - `烫金工艺 (Foil Mask)`（Alpha 通道驱动 `Principled BSDF` 的 `Metallic`、`Roughness` 与轻度压凹凹凸贴图）
  - `局部UV亮膜 (Spot UV Mask)`（Alpha 通道驱动 `Coat Weight` 清漆亮膜）
  - 亦支持按 `正面烫金 / Front Foil`、`背面烫金 / Back Foil` 显式区分双面烫金遮罩，背面 UV 自动水平镜像确保翻面后文字方向正确。
- **支持模板与工艺**：
  - 样机模板：`folded_card`（双面对折折页）、`double_sided_card`（双面明信片/小卡）、`acrylic_stand`（亚克力立牌）。
  - 金属烫印：`gold`（烫金）、`silver`（烫银）、`rose_gold`（玫瑰金）、`holographic`（镭射幻彩）。
  - 纸张预设：`matte_art`（哑粉艺术纸）、`textured_cotton`（棉纹特种纸）、`glossy_coated`（光面铜版纸）。
- **多种输出形式**：
  - `turntable_mp4`：Blender 内置 FFmpeg 输出 H.264 翻面旋转展示视频（兼容 Blender 4.5 LTS `FFMPEG` 与 Blender 5.x `media_type = 'VIDEO'`）；
  - `preview_png`：单帧高清棚拍预览图；
  - `usdz_3d`：打包贴图导出 `.usdz`，便于在 macOS Quick Look / AR 中 60fps 交互旋转查看；
  - `open_blender`：打包贴图生成 `.blend` 并直接通过 `launch_blender_with_bridge` 打开，供进阶布光与多件周边摆拍。

---

## 五、打包与发布

- **本地一键打包扩展**：`pnpm blender:package` 生成 `dist/saier-studio-blender-bridge.zip`；桌面应用构建亦已在 Rust 源码中内嵌同步该扩展内容（含 `mockup_render.py`）。
- **原生应用打包**：`pnpm studio:macos:release`（及 Windows 安装包流程）生成完整原生应用并包含本地检测与按需安装流程。
