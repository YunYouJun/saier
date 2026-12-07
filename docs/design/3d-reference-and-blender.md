---
title: 3D Reference Engine & Blender 5.2 LTS Live Bridge
---

# 原生 3D 辅助参考引擎与 Blender 5.2 LTS 实时桥接

> 本文档定义 `Saier Studio` 原生桌面端面向插画与场景辅助的双支柱架构：**Blender 5.2 LTS 双向实时桥接**（[协议契约](https://github.com/YunYouJun/saier/blob/main/schemas/blender-bridge.v1.json)）与 **内置纯 Rust 3D 场景/人偶参考引擎 `saier-3d`**。决策背景见 [Decisions · D19](./decisions#d19)。

## 一、双支柱定位

插画与原画创作对 3D 辅助有两类核心诉求：

1. **深度建模与布光场景（Blender 5.2 LTS 实时联动）**：画师在 Blender 中搭建建筑、室内场景、道具或复杂角色绑定与灯光，通过零依赖官方扩展实时同步到 `Saier Studio`，自动分离为参考图层并校准 1/2/3 点透视尺；画师在 Saier 细化的草图或上色稿也可随时回传 Blender 作为相机参考或投射贴图。
2. **开箱即用的人体与场景白模（内置 `saier-3d` 引擎）**：无需启动外部软件，直接在 `Saier Studio` 内置 3D 浮窗中拖入 `.obj` / `.glb` / `.gltf` / `.vrm` 模型，或使用内置 **15+ 关节 FK 可调人偶**与 **室内/街角/静物场景块**，调整镜头焦距、光源与渲染风格（白模 / 赛璐璐二分 / 透明底线稿 / 法线），一键落地为 `Reference` 参考图层并开启透视辅助线。

---

## 二、支柱 A：Blender 5.2 LTS 双向实时桥接（`saier.blender-bridge.v1`）

### 1. 通信拓扑与线程安全边界

- **纯本地回环**：`Saier Studio` 在桌面端启动时于独立后台线程监听 `127.0.0.1:47392`（支持 `SAIER_BRIDGE_PORT` 覆盖，零第三方网络依赖，纯 `std::net::TcpListener` HTTP/1.1）。
- **零阻塞热路径**：PNG Base64 解码与重采样全部在后台工作线程完成，UI / 主渲染线程仅通过非阻塞 `mpsc` 通道接收已解码像素并提交 `KernelCommand::PatchRasterTiles`，绝不抢占 120–240Hz 手绘帧时间，也不会违背 `DesktopFramePacer` 的帧调度原则。
- **非破坏性原地刷新**：Blender 同步进来的通道按固定插槽（`blender:shaded`、`blender:lineart`、`blender:depth`、`blender:normal`）写入 `SemanticRole::Reference` 参考图层，**原地刷新像素而不堆积垃圾图层**；画师满意后可一键执行「固化为普通图层（Freeze）」，切断同步覆盖并保留完整绘画与撤销记录。

### 2. HTTP 端点契约

| 端点                                          | 方向            | 用途                                                                                       |
| --------------------------------------------- | --------------- | ------------------------------------------------------------------------------------------ |
| `GET /v1/health`                              | Blender → Saier | 握手探测协议版本、画布尺寸与累计同步次数                                                   |
| `POST /v1/sync`                               | Blender → Saier | 推送多通道 PNG（Shaded / LineArt / Depth / Normal）及相机内参/外参矩阵，支持白底自动透明化 |
| `GET /v1/canvas?mode=composite\|active_layer` | Saier → Blender | 导出当前画布合成图或活动图层透明 PNG，供 Blender 贴图回传                                  |

### 3. 相机透视灭点自动对齐

Blender 推送 `CameraPayload`（`focal_length_mm`、`sensor_width_mm`、`sensor_height_mm`、`rotation_matrix_3x3`、`resolution`，Z-up 坐标系）后，`saier-3d::perspective::compute_perspective_guide` 自动计算：

- **地平线（Horizon Line）**：世界垂直方向在相机空间的法平面与画布矩形的交线（严格处理高角度俯视与低角度仰视）。
- **1 / 2 / 3 点灭点（Vanishing Points）**：将世界 `X / Y / Z` 三轴方向投影到文档像素坐标，使用 Liang-Barsky 裁剪输出屏幕内收敛辅助线与灭点标记。
- 画布视图发生平移、缩放、旋转或水平镜像（`flip_h`）时，透视辅助线随 `doc_to_screen` 实时同步变换。

### 4. Blender 5.2 LTS 扩展（`addons/blender-saier-bridge/`）

- 遵循 Blender 4.5+ / 5.2 LTS 新一代 Extension 规范（`blender_manifest.toml`，`schema_version = "1.0.0"`，仅声明本地网络与磁盘权限，无任何外部 pip 依赖）。
- 支持 **一键推送**（视口 OpenGL 抓帧 / 正式渲染 + 可选线稿通道）、**Live Sync 防抖跟随**（旋转视口或调整骨骼停手约 200ms 后自动增量推送），以及 **反向拉取 Saier 画布**（写入相机背景参考图、对齐相机参考平面、或为选中网格建立相机投射材质）。

---

## 三、支柱 B：内置 `saier-3d` 确定性参考引擎

`crates/saier-3d` 完全独立于窗口系统与 GPU 驱动，可在无显卡 CI 环境 100% 确定性运行：

- **外部模型格式支持**：
  - Wavefront `.obj`（支持负索引、多边形三角扇切分与自动法线计算）；
  - glTF 2.0 `.glb` / `.gltf` 与二次元角色标准 **`.vrm`**（解析节点变换层级、索引/顶点步长与 `VRM` / `VRMC_vrm` 人形骨骼清单）。
- **内置可动人偶与程序化场景**：
  - **可动素体人偶（Mannequin）**：15+ 关节 FK 骨架 + 带眉弓/鼻梁/下颌结构面的头部体块 + 6 组预设姿势（站姿 / 对立平衡 / 挥拳动态 / 坐姿 / 跳跃 / 回眸）+ 头身比（5.0–8.5 头身）与肩宽比例调节；
  - **内置场景块**：`InteriorRoom`（室内房间与桌椅透视体块）、`StreetCorner`（街角建筑与路灯）、`StillLifePrimitives`（素描石膏几何静物台）。
- **四档画师向着色模式**：
  - `Clay`（柔光灰模素描体块）、`CelToon`（赛璐璐硬边二分明暗交界线）、`LineArt`（基于对数深度 + 法线夹角梯度的透明底线稿提取）、`Normal`（世界法线着色）。
- **同一透视内核**：内置 3D 视口复用与 Blender 完全一致的 `compute_perspective_guide` 求解器，一键「同步到画布」或「烘焙透明线稿图层」时自动附带对齐的透视辅助线。

---

## 四、打包与 Tag 自动发布

- **本地一键打包**：`pnpm blender:package` 生成 Blender 5.2 LTS 扩展包 `dist/saier-studio-blender-bridge.zip`；`pnpm studio:macos:release` 生成免装依赖的自包含 `Saier.app`（`.zip` + `.dmg`）。
- **CI Tag 发布**：[.github/workflows/studio-release.yml](https://github.com/YunYouJun/saier/blob/main/.github/workflows/studio-release.yml) 监听 `studio-v*` / `v*` tag（亦支持 `workflow_dispatch`），自动构建并上传 macOS `.app`、Linux/Windows 无头 MCP+Bridge CLI、Blender 扩展 zip 与 `SHA256SUMS.txt` 到 GitHub Release。
