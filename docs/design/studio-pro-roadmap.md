---
title: Studio Pro Roadmap (M5–M10)
---

# Saier Studio 专业路线图（M5–M10）

> 本文档承接 [Native Engine (M1–M4)](./native-engine)，把 **SAI2 级专业护城河与核心工程门槛**拆解为可逐项交付、可自动化验收的 `M5–M10` 执行待办。
> 决策背景见 [Decisions](./decisions)；Web 线（`P0–P16`）演进见 [Roadmap (P0–P15)](./roadmap)。

## 一、定位与执行约定

- **承接关系**：`M1–M4` 已完成纯内核场景图、冷热双轨命令总线、MVCC 合并、Live MCP Server、`.saier` 持久化与双桌面壳基础；`M5–M10` 聚焦**画师日常手感、超大画布 GPU 管线、原生压感、专业生态迁移、物理光学混色与 AI 清稿勾线协同**。
- **执行节奏**：**每次只推进一项（`M*-*`）**。每一项必须补齐对应的自动化测试或性能基准验证，确认双桌面壳行为不退化后再推进下一项。
- **双壳一致边界**：目前同时维护 macOS 原生旗舰壳（`apps/macos`）与跨平台桌面壳（`crates/saier-studio`）。所有画布交互命中测试、拖拽状态机、Overlay 几何原语与核心渲染逻辑**优先下沉至 Rust 内核层（`StudioController` / `saier-gpu` / `saier-brush`）**，两端外壳只负责输入转发与渲染呈现，避免双端割裂。
- **状态图例**：`⬜ 待开始` · `🟡 进行中` · `✅ 已完成`

---

## 二、已落地的 M4 能力基线（避免重复建设）

核对仓内现有实现，以下 SAI2 高频能力已在 `M1–M4` 阶段落地并投入使用：

- **23 级双模防抖与跟手输入**：`0..=15` 加权平均 + `S-1..S-7` 牵引绳防抖及收笔回追（`crates/saier-brush/src/input.rs`、`crates/saier-brush/src/predictor.rs`）。
- **分屏视图与参考图辅助**：支持 `CanvasPreview`（画布预览）、`CanvasMirror`（镜像对称观察）、`ReferencePane`（参考图分屏）以及混色草稿纸（`crates/saier-studio/src/prefs.rs`、`crates/saier-studio/src/scratchpad.rs`）。
- **线稿提取与图层纹理/水彩边缘**：支持亮度转透明（`luminance_to_alpha`）、图层级水彩边缘（`watercolor_fringe`）与程序化纸纹（`paper_texture`）（`crates/saier-scene/src/node.rs`、`crates/saier-scene/src/compositor.rs`）。
- **自由变换与网格变形**：支持 `ScaleRotate`、透视变形（`PerspectiveDeform`）与网格变形（`MeshWarp`）（`crates/saier-studio/src/controller.rs`）。
- **完整选区工具链**：选区笔、套索、魔棒、选区扩缩与羽化（`crates/saier-scene/src/selection.rs`）。
- **矢量线稿与交点擦除**：支持 Catmull-Rom 矢量锚点增删/尖角、局部笔压修改及 CSP 风格交点擦除（`crates/saier-brush/src/vector_edit.rs`、`crates/saier-brush/src/vector_eraser.rs`）。
- **原生延时摄影与硬件导出**：Commit 驱动后台录制，macOS 已支持内置 `/usr/bin/avconvert`（VideoToolbox 硬件 H.264）与按需 `ffmpeg`（`crates/saier-timelapse/src/video_io.rs`）。

---

## 三、总览与推荐执行顺序

| 编号     | 里程碑                        | 待办事项                                                           | 前置依赖             | 状态      |
| :------- | :---------------------------- | :----------------------------------------------------------------- | :------------------- | :-------- |
| `M5-01`  | M5 · 视图与画布交互           | 画布缩小与旋转高质量抗锯齿（Mipmap + 高质量下采样）                | M2 `PresentRenderer` | ✅ 已完成 |
| `M5-02`  | M5 · 视图与画布交互           | 独立透视尺 / 椭圆尺的画布直接交互手柄                              | M4 尺规内核          | ✅ 已完成 |
| `M5-03`  | M5 · 视图与画布交互           | 笔锋倾斜角（Tilt / Azimuth）笔刷动力学闭环                         | M2 输入采集          | ✅ 已完成 |
| `M6-01`  | M6 · GPU 瓦片与大画布性能     | 真正 GPU Tile Atlas 分块合成 + 瓦片 LZ4 压缩与磁盘换出             | M5-01                | ✅ 已完成 |
| `M6-02`  | M6 · GPU 瓦片与大画布性能     | 纹理 / 自定义位图笔尖与大尺寸湿画混色（200px+）GPU Compute 化      | M6-01                | ✅ 已完成 |
| `M6-03`  | M6 · GPU 瓦片与大画布性能     | 重型滤镜与液化 / 网格变形实时 GPU 预览                             | M6-01                | ✅ 已完成 |
| `M7-01`  | M7 · 硬件驱动、排版与色彩     | 真正的 Windows 原生 Wintab（`wintab32.dll`）对接与多设备回归       | M2 输入线程          | ✅ 已完成 |
| `M7-02`  | M7 · 硬件驱动、排版与色彩     | 画布内直接编辑文字体验（光标/选区/IME/旋转缩放框/富排版）          | M4 `TextLayerSpec`   | ✅ 已完成 |
| `M7-03`  | M7 · 硬件驱动、排版与色彩     | 全链路色彩管理（ICC Profile / Display P3 真渲染 / CMYK 软打样）    | M6-01                | ✅ 已完成 |
| `M7-04`  | M7 · 硬件驱动、排版与色彩     | Windows / Linux 零依赖原生视频编码（MediaFoundation）              | M4 `saier-timelapse` | ✅ 已完成 |
| `M7-05`  | M7 · 硬件驱动、排版与色彩     | Windows 原生系统体验收口（COM 对话框、透明剪贴板、单实例与发版）   | M4 / M7-01           | ✅ 已完成 |
| `M8-01`  | M8 · 老用户迁移生态           | `.sai2` 原生工程只读导入（一阶段：栅格层、分组、蒙版与混合模式）   | M4 PSD 互通          | ✅ 已完成 |
| `M8-02`  | M8 · 老用户迁移生态           | `.sai2` 矢量线稿层与透视尺导入（及写回可行性评估）                 | M8-01                | ✅ 已完成 |
| `M9-01`  | M9 · 次世代物理笔刷与色彩     | 6 波段光谱 Kubelka-Munk 光学混色笔刷引擎（CPU + GPU + 预设）       | M6-02                | ✅ 已完成 |
| `M9-02`  | M9 · 次世代物理笔刷与色彩     | 真实水彩干湿纸面扩散与厚涂堆积（Impasto / Water Diffusion）        | M9-01                | ✅ 已完成 |
| `M9-03`  | M9 · 次世代物理笔刷与色彩     | 动态笔刷色彩动力学与双笔刷（Color Dynamics / Dual Brush）          | M6-02                | ✅ 已完成 |
| `M10-01` | M10 · AI 清稿勾线与大模型协同 | 外部多模态大模型 / 本机 Agent 清稿勾线工作流（ROI + 影子分支预览） | M4 MCP / MVCC        | ✅ 已完成 |
| `M10-02` | M10 · AI 清稿勾线与大模型协同 | 清稿结果矢量化与原生笔刷重绘（`Raster → VectorLayer` + 压感拟合）  | M10-01 / M4 矢量线稿 | ✅ 已完成 |

---

## 四、详细里程碑拆解（M5–M10）

### M5 · 视图质量与画布直接交互（最快见效、画师体感最直观）

#### `M5-01` 画布缩小与旋转高质量抗锯齿（Mipmap + 高质量下采样）

- **现状基线**：`crates/saier-gpu/src/engine.rs` 中 `committed_tex` 等合成纹理 `mip_level_count` 固定为 `1`；`crates/saier-gpu/src/shaders/canvas_present.wgsl` 仅在 `zoom >= 2.5` 时启用像素级平滑放大，在 `zoom < 1.0`（如 25%–66% 缩略视图）或旋转画布下只做单层双线性采样，细线稿容易闪烁、断线或发糊。
- **目标范围**：
  - 为 `committed_tex`（及后续 Tile Atlas）建立增量更新的 Mipmap 金字塔（Compute 生成，仅重算脏区域覆盖的 mip 区域）。
  - 在 `canvas_present.wgsl` 根据当前缩放比与屏幕像素导数选择合适的 Mipmap 层级或 Area / Lanczos 滤波核。
  - 确保 CPU 软件缩略/导出下采样与 GPU 实时视图在细线保留上表现一致。
- **验收标准**：
  - 4096×4096 画布上绘制 1px–2px 斜线稿，在 `zoom = 0.25 / 0.33 / 0.5 / 0.66` 与 15°/45° 旋转下无明显摩尔纹或断线；
  - 单次局部落笔引发的 Mipmap 增量更新耗时 `< 0.5ms`（性能基准测试记录）。
- **明确不做**：不在此阶段引入完整 GPU Tile Atlas 虚拟分页（留待 `M6-01`）。

#### `M5-02` 独立透视尺 / 椭圆尺的画布直接交互手柄

- **现状基线**：`crates/saier-studio/src/rulers.rs`、`crates/saier-studio/src/perspective.rs` 与 `crates/saier-scene/src/node.rs` 已支持直尺、椭圆尺、1/2/3 点透视尺类型切换与笔迹吸附，但调整参数仍主要依赖侧栏面板或 Blender 相机同步，缺乏画布内直接交互。
- **目标范围**：
  - 在 `StudioController`（`crates/saier-studio/src/controller.rs`）中建立统一的尺规画布命中测试（hit-test）与拖拽状态机，通过 Overlay 视图模型同时驱动 `apps/macos` 与 `crates/saier-studio` 双壳绘制。
  - 支持在画布上直接拖拽 **VP1 / VP2 / VP3 消失点**（支持 Shift 锁定角度 / 吸附水平垂直）、**拖动与旋转地平线**。
  - 支持在画布上直接拖拽**椭圆尺中心、长短轴与倾角手柄**。
  - 支持多透视尺共存时的焦点切换、消失点网格密度与角度微调，并全部纳入撤回/重做历史。
- **验收标准**：
  - 鼠标/压感笔在画布直接拖动消失点、地平线与椭圆轴向时实时重算导引线与吸附，且可单步 `Ctrl+Z` 撤回；
  - 补齐 `controller_tests` 状态机单测，验证 macOS SwiftUI 壳与 SDL3 壳共用同一份命中测试与手柄几何。
- **明确不做**：不重构现有的 3D Blender Bridge 相机同步协议。

#### `M5-03` 笔锋倾斜角（Tilt / Azimuth）笔刷动力学闭环 `✅ 已完成`

- **现状基线**：`crates/saier-studio/src/desktop.rs` 与 `crates/saier-brush/src/input.rs` 已完整采集、平滑并插值 `tilt_x` / `tilt_y` 字段，但 `crates/saier-brush/src/stroke.rs` 光栅化 dab 时尚未将倾斜角接入笔刷动力学映射。
- **目标范围**：
  - 在 `BrushPreset` 与笔刷动力学评估中接入 `tilt_x` / `tilt_y` 计算倾角幅度（Altitude）与方位角（Azimuth）。
  - 支持倾斜角驱动笔尖扁率（侧锋铺调子）、方位角跟随笔杆转向、以及与压感耦合的散射/纹理浓度曲线。
  - 同步更新 `schemas/brush-preset.v2.json` 与铅笔/炭笔/平头刷默认预设。
- **验收标准**：
  - 注入确定性 `tilt_x` / `tilt_y` 轨迹序列时，输出像素与方位角旋转/侧锋拉宽预期严格一致（确定性黄金图单测通过）；
  - 无倾斜硬件（鼠标或基础数位板 `tilt = 0`）行为完全向后兼容。
- **明确不做**：不实现非物理的多自由度毛刷三维力学模拟。

---

### M6 · GPU 瓦片管线与超大画布性能（拉开与普通绘画软件的架构代差）

#### `M6-01` 真正 GPU Tile Atlas 分块合成 + 瓦片 LZ4 压缩与磁盘换出

- **状态**：✅ 已完成（2026-12-09：完成 `saier-scene` 纯 Rust LZ4 块编解码与 `TilePool` 三级 LRU 驻留状态机 `CpuResident -> CompressedLz4 -> Evicted` + `DocumentStore` 自动预算回收，落地 `saier-gpu` 物理显存 `texture_2d_array` Tile Atlas + GPU 页表缓冲 + `canvas_present.wgsl` 视口间接寻址与低分辨率概览回退 + `saier-studio` / `saier-studio-ffi` 视口可见瓦片流式上传与 `10000×10000` 免全图密集缓存）

- **现状基线**：`crates/saier-gpu/src/engine.rs` 的 `committed_tex` / `overlay_tex` / `live_stroke_tex` 仍为整张画布的单一 2D 纹理，受 GPU `max_texture_dimension_2d` 限制；`crates/saier-gpu/src/tile_atlas.rs` 仅用于脏瓦片计数与 LRU 遥测；`crates/saier-scene/src/tile.rs` 虽声明了 `TileResidency::{CompressedLz4, GpuResident, Evicted}`，实际仍常驻 `CpuResident`。
- **目标范围**：
  - 用真正的物理显存 `TileAtlas` 页表纹理 + 逻辑索引缓冲替换全图单体纹理，`canvas_present.wgsl` 通过视口可见瓦片间接寻址合成，突破单纹理尺寸限制。
  - 落地 `TilePool` 三级驻留状态机：高频活跃瓦片驻留 GPU/CPU，冷历史快照瓦片按 LRU 压缩为 `CompressedLz4`，超阈值时换出至临时缓存目录（`Evicted`）并支持按需透明换入。
- **验收标准**：
  - 在 10000×10000 画布、50+ 图层与 100 步深撤销栈场景下，常驻内存与显存保持在设定预算内且不因 `max_texture_dimension_2d` 报错；
  - 视口平移缩放与局部涂抹保持稳定帧率，无全图上传卡顿。
- **明确不做**：不将云端协作房间（Web 版 `P13`）迁移到原生 GPU Tile Atlas。

#### `M6-02` 纹理 / 自定义位图笔尖与大尺寸湿画混色（200px+）GPU Compute 化

- **状态**：✅ 已完成（2026-12-10：统一 64 字节 `GpuLiveDab` 并升级 `brush_stamp.wgsl` / `live_dab.wgsl`，落地旋转椭圆、自定义位图笔尖、自定义纸纹、4 种程序化纹理、湿边、`dilution` 与二值笔及多瓦片一次提交批处理；新增 `shaders/wet_mix.wgsl` + `GpuWetMixSession` 持久稀疏 GPU 瓦片槽位池与 `sample_and_mix_bucket` / `stamp_mixed_dab` / `blit_wet_mix_to_committed` 三段式零停顿混色管线，并在 `StudioController` / SDL3 / macOS FFI 与 `4096×4096` 250px 基准测试中完成接入与容差校验）

- **现状基线**：`crates/saier-gpu/src/engine.rs` 中的 WGSL Compute 热路径仅加速「圆形、无纹理、非二值」dab；凡开启 `smudge`/水彩混色、纸纹或自定义位图笔尖（`.saierbrush` / `.abr`），均回退至 CPU 瓦片光栅化路径，在 200px–500px 大笔刷下帧率压力显著高于 SAI2。
- **目标范围**：
  - 扩展 WGSL Compute 笔刷管线，支持笔尖纹理图集采样、圆度/切线旋转、纸纹调制、散射与确定性抖动。
  - 设计 GPU Compute 湿画混色管线（Ping-Pong 局部工作块 / 瓦片邻域采样），处理 `color_amount` / `dilution` / `persistence` / `smudge` / `wet_edge`，消除逐 dab CPU-GPU 往返读回 stall。
  - 保持与 `crates/saier-brush` CPU 确定性实现的可控容差对齐，仅在抬笔提交阶段回写权威 `TilePool`。
- **验收标准**：
  - 4096×4096 画布使用 250px 水彩/厚涂混色笔刷连续快速涂抹，目标端到端延迟与帧率达标（在 `perf_tests` 建立量化基线）；
  - GPU 纹理笔刷与混色输出通过与 CPU 参考实现的容差一致性测试。
- **明确不做**：不移除 CPU 确定性渲染路径（MCP 后台截图与无头 CI 测试仍依赖 CPU 路径）。

#### `M6-03` 重型滤镜与液化 / 网格变形实时 GPU 预览

- **状态**：✅ 已完成（2026-12-10：在 `saier-gpu` 新增 `filter_preview.wgsl`、`liquify.wgsl`、`transform_preview.wgsl` 与 `preview.rs`，支持全部 11 种滤镜的视口 ROI 复用 GPU 实时预览、`Liquify` 5 种模式持久稀疏瓦片变形与抬笔单步 Undo 回读、以及 `ScaleRotate` / `PerspectiveDeform` / `MeshWarp` 直写 `overlay_tex` 零 CPU 双线性光栅化预览；同步为 `filters.rs` CPU 空间滤镜落地瓦片对齐稀疏 ROI 优化；已接入 `StudioController`、SDL3 `desktop` 与 macOS `saier-studio-ffi` 并通过 8192×8192 性能基线：`Blur_warm=4.52ms/f`、`HueSat_warm=1.08ms/f`、`Liquify_steady=0.80ms/f`、`MeshWarp=0.40ms/f`）

- **现状基线**：`crates/saier-studio/src/filters.rs`（高斯模糊、色调曲线、描边、阴影、色散、半调网点等）以及 `Liquify` / `PerspectiveDeform` / `MeshWarp` 均在 CPU 遍历瓦片计算，在 4K–8K 画布实时拖拽参数或大笔径液化时延迟较高。
- **目标范围**：
  - 为高频滤镜与变形工具建立基于当前视口 ROI 的 GPU Compute 实时预览路径。
  - 拖拽滑块或笔刷时仅实时更新预览纹理；点击确定或抬笔提交时再异步/并行写回权威 16-bit 线性瓦片并记录单步 Undo。
- **验收标准**：
  - 8K 画布拖动高斯模糊或色相饱和度滑块时实时预览流畅不掉帧；
  - 提交后的权威像素结果与预览结果色差在 16-bit/8-bit 精度预期内。
- **明确不做**：不引入节点式非破坏滤镜图（本阶段保持现有破坏式/调整层结构）。

---

### M7 · 硬件驱动、画布直编文字与专业色彩管理（解决主力画师与商稿痛点）

#### `M7-01` 真正的 Windows 原生 Wintab（`wintab32.dll`）对接与多设备回归 `✅ 已完成`

- **已落地范围**：
  - 在 `crates/saier-studio/src/windows_tablet.rs` 通过动态加载 `wintab32.dll`（`WTInfoW` / `WTOpenW` / `WTPacketsGet` / `WTEnable` / `WTOverlap` / `WTQueueSizeSet`）与 `SetWindowSubclass` 接管原生 Wintab 1.4 数据包队列（压感、倾角/方位角、旋转、橡皮端、侧键、热插拔与虚拟桌面多屏坐标映射），并直连无锁 `SpscRingBuffer`。
  - Windows Ink 模式接入 `WM_POINTER` + `GetPointerPenInfoHistory` 按时间顺序展开 200–500Hz 合并历史采样点，并通过 `MicrosoftTabletPenServiceProperty` 屏蔽系统长按右键圆环、水波纹、Barrel 反馈与 Flicks 干扰。
  - 在 `crates/saier-studio/src/stylus_backend.rs`、`controller.rs` 与 `ui_egui.rs` 开放 `Auto / Windows Ink / Wintab` 热切换，缺失 `wintab32.dll` 或未插数位板时无崩溃优雅回退 Windows Ink，并在设置栏与 `DiagnosticSnapshot` 暴露实时驱动状态与实测采样率（Hz）。
- **实机设备回归清单（Wacom / XP-Pen / Huion & 混合 DPI）**：
  - 按住笔杆侧键切换 `Wintab` / `Windows Ink` 时无需重启即可热切换且正确释放残留手势；拔掉多板之一或卸载 Wintab 驱动时实时重校验活动句柄并平滑回退，弹窗/画布无报错或卡死；
  - 单屏 150% / 200% 及双屏混合 DPI（如副屏在主屏左侧负坐标区 `100% + 150%`）下，指针落点、橡皮端与 `M5-03` 侧锋倾角方向精确对齐。
- **明确不做**：不修改 macOS（原生 `NSEvent` / Metal）与 Linux（SDL3 / libinput）输入栈。

#### `M7-02` 画布内直接编辑文字体验

- **现状基线**：`crates/saier-scene/src/node.rs`（`TextLayerSpec`）与 `crates/saier-studio/src/text_render.rs` 已支持字体、字号、描边与横竖排渲染，但交互上仍依赖侧栏文本框，缺少画布内直接点选与排版操作。
- **目标范围**：
  - 支持在画布上点击文字图层进入编辑态：显示闪烁光标、支持鼠标拖拽局部选中、双击选词、方向键/快捷键选区及系统 IME 组合态（Preedit）实时上屏。
  - 提供画布内文本框四周控制手柄，支持直接拖动、缩放框区与旋转文本框角度。
  - 补全富排版属性：字重（Bold/Regular 等）、斜体、左/中/右对齐、字距（Tracking）与行距（Leading）精细控制，并持久化至 `TextLayerSpec`。
- **验收标准**：
  - 中文/日文/英文 IME 在画布直接输入、选区替换、旋转文本框后实时光栅化对齐，支持单步 Undo/Redo 与 `.saier`/PSD 导出；
  - 命中测试与编辑态状态机下沉 Rust 内核，macOS 壳与 SDL3 壳均可用。
- **明确不做**：不做复杂的多样式富文本混排（单图层内逐字不同字体/颜色）或路径文字排版。
- **已落地实现与验证（`M7-02` ✅）**：
  - 在 `crates/saier-scene/src/node.rs` 扩展 `TextLayerSpec`（后向兼容 `#[serde(default)]`）：新增 `TextAlign`（`Left` / `Center` / `Right`）、`font_weight`、`italic`、`align`、`box_width`、`box_height`。
  - 在 `crates/saier-studio/src/text_render.rs` 实现多行换行、`TextAlign` 对齐、字距/行距、`skrifa` 可变 `wght` 字重轴与合成加粗/斜体错切、文档空间命中测试、`text_hit_test_byte_index`、光标线段/选区高亮 Quad 几何与旋转角/包围框计算。
  - 在 `crates/saier-studio/src/text_edit.rs` 与 `controller.rs` 实现内核级 `TextEditSession` 状态机：支持画布直接点击进入编辑、拖拽选区、双击选词、三击全选、方向键/Home/End/换行退格、角点缩放框（Shift 等比缩放字号）/旋转手柄（Shift 15° 吸附）、单步 Undo/Redo 与空层自动清理。
  - 在 `crates/saier-studio/src/desktop.rs` 接入 SDL3 `SDL_StartTextInput` / `SDL_SetTextInputArea`、`Event::TextEditing` Preedit 组合预览、`Event::TextInput` 上屏及 `Cmd/Ctrl+A/C/X/V/Z/Y` 剪贴板快捷键屏蔽画布单键工具误触；在 `crates/saier-studio/src/ui_egui.rs` 渲染闪烁光标、选区/Preedit 下划线、控制手柄、底部浮动排版条与右侧多行富排版面板。

#### `M7-03` 全链路色彩管理（ICC Profile / Display P3 真渲染 / CMYK 软打样）

- **现状基线**：`crates/saier-scene/src/types.rs` 与 `crates/saier-storage/src/psd.rs` 虽声明了 `ColorGamut::DisplayP3`，但合成器、`canvas_present.wgsl` 与图像导入导出仍按隐式 sRGB 曲线处理，尚未落地真实的 ICC 色彩转换与印刷打样。
- **目标范围**：
  - 接入轻量 ICC Profile 解析与 3D LUT / 矩阵色域转换，支持在 PNG / JPEG / PSD 导入导出时读取与嵌入 ICC Profile。
  - 在 macOS `CAMetalLayer`（Extended sRGB / Display P3）与支持广色域的桌面输出上打通真实 Display P3 渲染管线。
  - 提供可开关的 **CMYK 软打样（Soft Proofing）** 与色域溢出警告视图，辅助同人志/商稿印刷校色。
- **验收标准**：
  - 导入带 Display P3 或 Adobe RGB ICC 的 PNG/PSD 时色彩还原准确，导出后在系统预览与 Photoshop 中比对无明显色偏；
  - 开启 CMYK 软打样时画布高饱和霓虹色域按选定印刷配置文件实时衰减模拟，且不影响导出原图真实像素。
- **明确不做**：不直接支持原生 CMYK 通道编辑（底层文档仍保持高精度线性 RGB 工作空间）。
- **已落地实现与验证（`M7-03` ✅）**：
  - 在 `crates/saier-scene/src/types.rs` 与 `color.rs` 实现标准 CIE xy 色度与 Bradford D65↔D50 色适应矩阵、工作色域转换（`sRGB` / `Display P3` / `Adobe RGB (1998)` / `Rec.2020`）、传输曲线（sRGB / Adobe RGB `563/256` / BT.2020）、轻量 **ICC v2/v4 解析器（`curv`/`para`/`rXYZ`/`gXYZ`/`bXYZ`/`desc`/`mluc`）与 ICC v2.4 二进制生成**，以及 **16 项 Neugebauer 印刷模型 CMYK 软打样与色域溢出判断**。
  - 在 `crates/saier-command` 新增可撤销 `KernelCommand::SetColorProfile`；在 `crates/saier-storage`（`image_io.rs`、`psd.rs`）落地 **PNG `iCCP`、JPEG `APP2`（`ICC_PROFILE\0`）与 PSD `0x040F`** 导入导出 ICC 识别嵌入及原像素精确转换。
  - 在 `crates/saier-gpu`（`engine.rs`、`canvas_present.wgsl`）与 `apps/macos`（`MetalCanvasView.swift`、`saier-studio-ffi`）打通 `SurfaceColorSpace::DisplayP3` 与 `CAMetalLayer.colorspace = .displayP3` 广色域表面协商，并在呈现片元着色器内实时完成线性工作色域到显示色域变换、CMYK 软打样（Japan Color 2001 / FOGRA39 / SWOP v2 / Uncoated Newsprint，含纸白模拟与渲染意图）与非破坏性色域溢出警告叠加。
  - 在 `crates/saier-studio`（`controller.rs`、`desktop.rs`、`ui_menu.rs`、`ui_egui.rs`）开放「视图 → 色彩管理与校样」完整控制与状态栏快捷开关，导入/转换/软打样/ICC 导出全链路已通过端到端测试与 GPU 读回一致性验证。
  - **Windows DX12 / `egui-wgpu` 广色域边界**：`saier-gpu::new_for_surface` 为共享 `egui` 桌面 Swapchain 有意保留非 sRGB 8-bit 格式（`Bgra8Unorm`），因为 `egui-wgpu` 会在 `!format.is_srgb()` 时走 `fs_main_gamma_framebuffer`；若在未拆分线性/Gamma UI Pass 的情况下直接切至 `Rgba16Float` + `ExtendedSrgbLinear` 会导致 `egui` 双重 Gamma 偏色（留待后续独立 UI/画布拆分管线再开启 Windows ACM/HDR 16F 输出）。

#### `M7-04` Windows / Linux 零依赖原生视频编码（MediaFoundation） `✅ 已完成`

- **已落地范围**：
  - 在 `crates/saier-timelapse/src/windows_mf.rs` 零新增 Cargo 依赖动态加载系统 `ole32.dll` / `mfplat.dll` / `mfreadwrite.dll`，通过 COM `IMFSinkWriter`（NV12 BT.709 输入 + H.264 Main Profile）与流式 `+faststart` (`moov`-before-`mdat`) 重排实现 Windows 零依赖硬件/系统 MP4 原生导出，并在无硬件 MFT 时自动回退软件 H.264 MFT，对齐 macOS `avconvert` 体验。
  - 在 `crates/saier-timelapse/src/video_io.rs` 与 `trajectory.rs` 打通 PNG 延时帧与流式 RGBA 轨迹回放直写 `WindowsMfMp4Writer`，保留 `ffmpeg` 作为 Tier 1 高级编码与 Linux 回退路径。
  - 在 `crates/saier-studio/src/ui_egui.rs` 与用户/设计文档同步更新状态徽章与三层零捆绑导出说明。

#### `M7-05` Windows 原生系统体验收口（COM 文件对话框、透明剪贴板、单实例与发版闭环） `✅ 已完成`

- **已落地范围**：
  - **Win32 COM 原生文件对话框**：在 `crates/saier-studio/src/native_dialog.rs` 用零依赖 COM `IFileOpenDialog` / `IFileSaveDialog`（`FOS_PICKFOLDERS`、扩展名过滤器、`HWND` 模态挂靠）彻底替换 `powershell.exe` 子进程，消除打开/保存/选目录的冷启动与终端闪烁；
  - **Win32 系统透明剪贴板**：新增 `crates/saier-studio/src/os_clipboard.rs` 并接入 `StudioController`，支持 `"PNG"` 注册格式与 `CF_DIBV5`（32-bit BGRA Alpha）无损透明双向互贴，并兼容第三方 32-bit `BI_RGB` / `BI_BITFIELDS` / 24-bit DIB 导入；
  - **单实例与发版闭环**：新增 `crates/saier-studio/src/single_instance.rs`，通过会话隔离的 Named Pipe + 互斥锁将资源管理器双击 `.saier` / `.saierbrush` / `.psd` / 图片路由至已有窗口新开标签页；统一 `.github/workflows/studio-release.yml` 复用 WinUI 3 打包链路 `scripts/bundle-windows-native.ps1` 与 `scripts/windows-winui-installer.nsi` 同时产出便携 `.zip` 与自包含 NSIS `setup.exe`（补齐 `.saier` / `.saierbrush` / `.psd` / `.sai2` 关联、`windowsX64Installer` 清单字段及 `package.json` `studio:win*` 脚本）。
  - **Windows 自动化验证矩阵与实机边界**：Windows 原生验证矩阵（clippy、MediaFoundation H.264 MP4、COM 文件对话框、PNG/`CF_DIBV5` 透明剪贴板、Named Pipe 单实例、Wintab ABI、DX12 GPU parity 与性能基准）现已通过 `pnpm studio:win:test`（`-IncludeGpu` 含 GPU/性能回归）与 `.github/workflows/rust.yml` 自动化覆盖；物理数位板硬件回归（Wacom/XP-Pen/Huion + 混合 DPI）与 CJK IME 候选框定位仍作为实机手工清单保留。

---

### M8 · `.sai2` 老用户原生工程迁移生态（降低核心受众切换成本）

#### `M8-01` `.sai2` 原生工程只读导入（一阶段：栅格层、分组、蒙版与混合模式）

- **图层合成空间**：SAI2 导入采用工作色域的编码 RGB 值合成图层。预乘线性 RGBA16 瓦片仍负责存储、笔刷与滤镜运算。合成空间随 `.saier` 的文档快照保存，旧工程和普通新工程默认使用线性 RGB 合成。依赖线性合成的 GPU 笔触、滤镜和液化预览在编码 RGB 文档中走 CPU 合成路径。PSD 导入继续沿用线性合成，待 Photoshop 实际导出夹具验证后再确定兼容规则。

- **状态**：✅ 已完成（2026-12-10：在 `crates/saier-storage/src/sai2.rs` 新增纯 Rust `.sai2`（`SAI-CANVAS-TYPE0`）只读解析器与 `Sai2ImportReport` 结构化兼容性诊断报告，支持画布尺寸/DPI、32×32 稀疏 `lpix` / `mpix` 14-bit DPCM 解码与严格 `intg` 256×256 合并图回退、独立 `mask` 选区解码、栅格层、迭代式深层目录校验、图层组、不透明度、锁透明、剪贴蒙版、水彩边缘与 21 种混合模式映射，落实文件大小与块/蒙版预算上限、导入缩略图缓存失效、未保存态标记及诊断面板透出，并在 `saier-studio`、`ui_menu`/`macos_menu`/`ui_egui`/`ui_welcome` 及 `apps/macos` 完成导入与拖放接线及回归单测；待后续补充实机 SAI2 真实工程样本交叉验证）

- **现状基线**：`crates/saier-storage/src/psd.rs` 已具备与 SAI2 通过 `.psd` 互通的基础能力，但尚不能直接解析 `.sai2` 原生二进制源文件。
- **目标范围**：
  - 在 `crates/saier-storage` 新增 `.sai2` 解析器（基于独立格式文档与样本工程回归测试）。
  - 一阶段支持画布尺寸/DPI、普通栅格图层、图层组（文件夹）、图层透明度、不透明度锁定、剪贴蒙版、选区/图层蒙版以及 SAI2 特色混合模式（如发光、阴影、阴暗/高光等）的无损或等价映射。
  - 对暂不支持的特性生成结构化兼容性诊断报告（与 PSD 导入体验一致，不静默丢数据）。
- **验收标准**：
  - 多组常见 `.sai2` 样本工程可正确解析并还原图层层级、混合视觉效果与像素校验；
  - 畸形或损坏的 `.sai2` 文件返回明确 `StorageError`，不发生 panic 或内存越界。
- **明确不做**：此阶段先不做 `.sai2` 文件写回覆盖导出。

#### `M8-02` `.sai2` 矢量线稿层与透视尺导入（及写回可行性评估）

- **状态**：✅ 已完成（2026-12-10：在 `crates/saier-storage/src/sai2.rs` 扩展 `liwk` 钢笔矢量线稿块解析（`strk`/`scol`/`inkd`/64 字节三次 Bezier 锚点与 24 字节附加笔压控制点），借助 `saier_brush::rasterize_vector_strokes_to_tiles` 预光栅化并映射为可继续进行锚点拖拽与交点矢量橡皮擦编辑的原生 `NodeContent::Vector` 图层；同步扩展 `pers` 透视尺 TLV 块解析（支持 1P/2P/3P 透视消失点、椭圆与平行标尺及网格密度/吸附映射至 `NodeContent::Ruler(RulerLayerSpec)`），对未公开变体记录 `perspective_ruler_unsupported_variant` 诊断告警且不阻断导入；已覆盖 `saier-storage` 与 `saier-studio` 回归单测，待后续补充 Windows 实机 `.sai2` 真实样本验证）
- **`.sai2` 写回可行性与风险评估结论（只读导入决策）**：
  - **结论**：**保持 `.sai2` 只读导入，不开放 `.sai2` 原文件写回或覆盖保存**；导入后统一以 Saier 原生 `.saier`（或 `.psd` 互通导出）承接后续编辑与持久保存。
  - **风险与工程成本依据**：
    1. `.sai2` 为闭源私有二进制格式且无官方公开规范，SAI2 不同 Preview 版本（2017–2025）在 `liwk` 笔刷扩展参数、`pers` 高级网格与 `tlyr`/散点笔刷/画纸纹理/私有校验字段上存在未公开差异；
    2. 在未覆盖全量私有扩展块校验逻辑前强行写回或覆盖原文件，极易导致老用户在 SAI2 客户端重新打开工程时静默丢层、状态错乱或崩溃；
    3. 构建并长期跟踪闭源格式写回器的逆向与回归成本极高，后续仅在收集 Windows 实机 SAI2 真实样本后持续补强**只读导入兼容覆盖率**。

- **现状基线**：Saier 已有原生的 `VectorStroke`（锚点/笔压/尖角）与独立透视尺数据结构，具备承接 SAI2 钢笔层与透视尺数据的基础。
- **目标范围**：
  - 解析 `.sai2` 钢笔（矢量）图层中的控制点坐标、局部粗细/笔压、笔刷类型与曲线插值参数，无损转换为 Saier 原生 `Vector` 图层（保留可继续用锚点编辑与交点橡皮擦修改的能力）。
  - 解析 `.sai2` 独立透视尺（1/2/3 点消失点与辅助线配置），映射为 Saier 原生尺规对象。
  - 在完成只读全覆盖验证后，输出 `.sai2` 写回格式的风险与工程成本评估结论。
- **验收标准**：
  - 导入含钢笔图层与透视尺的 `.sai2` 工程后，线条轮廓与原图基本一致，且可直接在画布上继续拖拽矢量锚点与透视消失点。
- **明确不做**：在未完全掌握 `.sai2` 全部私有扩展块校验机制前，不默认开放 `.sai2` 覆盖原文件保存（保护老用户工程安全）。

---

---

### M9 · 次世代物理笔刷与色彩动力学引擎

#### `M9-01` 6 波段光谱 Kubelka-Munk 光学混色笔刷引擎（CPU + GPU + 预设） `✅ 已完成`

- **状态**：✅ 已完成（2026-12-10：在 `saier-brush` 完成 6 波段平滑光谱 Kubelka-Munk 内核与预设/包往返基础上，完成 `saier-gpu` WGSL Compute、`StudioController` 与 `saier-timelapse` 全链路同步——复用 `WetMixParamsGpu` 96B 槽位传入 `pigment_mix` / `pigment_luminance_preserve` 并在 `GpuLiveDab::from_brush_dab` 64B `flags` `bits 8..=23`（中 16 位）量化打包，抽取 `pigment_common.wgsl` 公共光谱模块供 `wet_mix.wgsl` 与 `brush_stamp.wgsl` 共用双 `vec3<f32>` 零纹理查表同构算法、关闭时（`pigment_mix <= 1e-4`）100% 走原算术直通且 `can_start_gpu_live_stroke` 自动规避固定混合预览；通过 CPU/GPU `<= 2/255` 像素、黄+蓝混绿及轨迹回放一致性验收；ABBA ×4（`n=128`，≥150ms 预热、全覆盖瓦片无 `PAGE_UNMAPPED`）公平实测 `4096×4096` 250px `ColdPress+bristle+wet_edge` 4 dab/帧：`StandardRgb` 中位 `1.395 ms`（均值 `1.557 ms`）vs `Pigment KM` 中位 `1.181 ms`（均值 `1.501 ms`），增量 `-0.215 ms`（`-15.4%`，ALU 开销完全被瓦片访存带宽掩蔽），满足 60fps 实时预算）

- **选型与算法**：采用零第三方依赖、纯公共领域物理公式的 **6 波段平滑可见光光谱 Kubelka-Munk（`K/S = (1 - R)^2 / (2R)`）+ 线性残差保真（`res = rgb - P * S_clamped`）+ Rec.709 相对亮度校正（`luminance_preserve`）**。6 波段三原色反射光谱每波段之和严格等于 `1.0`（纯白精确映射为 `[1; 6]`），配合最小二乘伪逆矩阵 `P = (S^T S)^{-1} S^T` 与奇点保护下界 `REFLECTANCE_EPS = 0.005`，确保黄+蓝光学混合呈高饱和绿色且任意自混色（含纯黑）零色偏。
- **目标范围**：
  - `saier-brush` 纯 CPU 确定性引擎（`pigment.rs`、`stroke.rs`、`smudge.rs`、`package.rs`）与 `pigment_watercolor` / `pigment_oil` 内置预设，关闭时（`pigment_mix <= 1e-4`）100% 走原快路径与原算术（bit-exact），零回归与零性能开销；
  - `schemas/brush-preset.v2.json` 新增 `pigmentMix` 与 `pigmentLuminancePreserve` 字段；
  - `saier-gpu` 抽取 `pigment_common.wgsl` 公共光谱模块并打通 `brush_stamp.wgsl` / `wet_mix.wgsl` Compute 管线，`StudioController` 与 `saier-timelapse` 完整透传颜料参数与回放合成。
- **验收标准**：
  - `P * S == I_3`（误差 `< 1e-5`）、自混色 `mix(c, c, t) == c`、黄+蓝混合呈绿色（HSV 色相 `90°..165°` 且饱和度显著高于 RGB 线性混色）；
  - `pigment_mix = 0.0` 与标准 RGB 混色逐像素完全一致；涂抹工具 `apply_mixing_dab` 开启后呈现绿色过渡且 `.saierbrush` 往返保留参数。
- **明确不做**：不引入任何第三方专有混色库或专利 LUT（100% 自主公共领域物理公式）。

#### `M9-02` 真实水彩干湿纸面扩散与厚涂堆积（Impasto / Water Diffusion） `✅ 已完成`

- **状态**：✅ 已完成（2026-12-10：在 `saier-scene` / `saier-command` / `saier-storage` 新增稀疏 4 通道 `SceneNode::media_tiles`（`R=height / G=wetness / B=gloss / A=presence` 复用 `TilePool` 稀疏不变式与 `.saier` SQLite 兼容持久化）、文档级可撤销 `ImpastoLighting`（方位角/仰角/强度/高光，支持拖拽实时预览不刷爆撤销栈）与无瓦片接缝的 3×3 Sobel 法线 + Blinn-Phong 非破坏性厚涂浮雕合成；在 `saier-brush` 新增 `media_physics.rs` 纯 Rust 确定性水彩各向异性纸纹毛细扩散（支持 `M9-01` 6 波段光谱混色传输、纸纹凹谷沉淀 `granulation` 与干湿交界咖啡环水痕回流 `backrun_strength`）、厚涂笔触脊线/刚毛槽纹堆积、刮刀（Palette Knife）高度场重排与「吹干图层」(`dry_media_tile_buffer`)，并内置 `wet_watercolor` / `impasto_oil` / `palette_knife` 预设与 `schemas/brush-preset.v2.json` / `@saier/core` / `.saierbrush` 6 字段往返；在 `saier-gpu` 落地 `media_physics.wgsl` + `media.rs` 分块光晕（chunked halo）扩散与设备限额保护 Compute 管线并通过 CPU/GPU `<= 2/255` 一致性校验（512×512 实测 4 步水彩扩散+沉淀+回流 `10.03 ms`、厚涂浮雕 `3.30 ms`）；在 `saier-timelapse`、`saier-studio`（含实时 `live_media_tiles` 预览、单步 `Transaction` 原子提交撤销、复制/清空/向下合并/裁切与几何变换/自由变换/剪切/锁透明/选区轨迹回放对齐与大 ROI GPU 自动加速）以及 SDL3 + macOS 原生 SwiftUI 双壳完成全链路对齐验收）
- **目标范围**：在 `M9-01` 光学混色基础上引入画布水份场与纸纹高度场交互、毛细扩散边缘与厚涂法线凹凸浮雕效果。
- **验收标准**：水彩停留与重叠产生自然水痕边界，厚涂笔触具有可调高光立体堆积质感。

#### `M9-03` 动态笔刷色彩动力学与双笔刷（Color Dynamics / Dual Brush） `✅ 已完成`

- **状态**：✅ 已完成（2026-12-11：在 `saier-brush` 实现确定性 HSL 色彩动力学（随机色相/饱和度/明度抖动、前背景色混合抖动 `fg_bg_jitter`、压感/速度色彩偏移 `color_pressure_shift` / `color_velocity_shift`，由可复现种子驱动并与 `add_point_with_secondary` / `finish_stroke_with_secondary` 联动）与双笔刷主副双笔尖纹理裁剪（4 种混合模式 `Multiply` / `Subtract` / `Min` / `Overlay`，支持缩放/散射/旋转/强度控制及内置 `speckle` / `charcoal_rough` 笔尖与 `foliage_dynamics` / `dual_chalk` 预设）；在 `saier-command`、`saier-gpu`（WGSL live stroke / tile compute / wet mix）、`saier-timelapse`（轨迹录制 `secondary_color_srgb` 与回放）、`schemas/brush-preset.v2.json`、`@saier/core`、`.saierbrush`（含自定义副笔尖嵌入往返）及 `saier-studio` / `saier-studio-ffi` / SDL3+egui & macOS SwiftUI 双壳完成 CPU/GPU 容差 `<= 2/255` 一致性与确定性轨迹回放验证）
- **目标范围**：支持压感/速度/随机驱动的色相/明度/饱和度抖动以及主副双笔尖叠加纹理裁剪。
- **验收标准**：色彩抖动与双笔刷在 CPU/GPU 双管线均具备确定性随机种子并可完整保存至 `.saierbrush`。

---

### M10 · AI 清稿勾线与大模型协同管线（远期规划，不膨胀客户端体积）

> **核心策略**：优先面向**外部多模态 / 图像编辑大模型与本机 Agent（如 Codex / Antigravity / 自定义 API / ComfyUI）**设计统一 Provider 接口，充分利用大模型在草稿语义理解、杂线甄别与结构整理上的上限，同时确保 `Saier Studio` 基础安装包保持极致轻量（绝不内置数百 MB 权重文件）。所有结果必须**隔离预览、可回退、可继续二次手绘编辑**，不覆盖原草稿。

#### `M10-01` 外部多模态大模型 / 本机 Agent 清稿勾线工作流（ROI + 影子分支预览） `✅ 已完成`

- **状态**：✅ 已完成（2026-12-11：新增零外部 Cargo 依赖的 `crates/saier-studio/src/ai_cleanup.rs`，默认关闭可选开启 `AiAssistPrefs`（`enabled = false`，零未授权外发、不把 API Key 写入配置/工程/日志）；落地系统原生凭据托管（macOS Keychain `security -i` / Windows Win32 `CredReadW`/`CredWriteW` / Linux `secret-tool` + `GEMINI_API_KEY` 环境变量兜底）；抽象统一 `CleanupProvider` 与 `HttpTransport`（管道流式 `curl` + `0o600` 临时头配置文件 + 30ms 取消轮询），内置 **Gemini（`gemini-nano-banana-3` 原生 RGBA 透明背景 + `1K/2K/4K` + Visual Thinking / `gemini-nano-banana-2.1` / 自定义 Base URL）**、**本机 Codex CLI（`--ephemeral --ignore-user-config --ignore-rules -s read-only -c model_reasoning_effort="low"` 结构化矢量笔触输出，实测 ~13s 完成）** 及确定性 **`MockCleanupProvider`**；实现智能选区/草稿包围盒 + 18% 上下文外扩 + 无畸变纵横比填充 + 纯 Rust Sobel 边缘粗精互相关 ±12px 自动防漂移对齐 + 原生 Alpha/亮度转透明净化；在 `saier-gpu` (`canvas_present.wgsl`) 落地 120Hz 原生 GPU **红蓝叠图对比（`PROPOSAL_MODE_RED_BLUE`：青蓝草稿 + 朱红 AI 新线稿 + 叠合加深）** 并通过双格式 GPU 像素读回测试；在 `StudioController`、`desktop.rs`、`saier-studio-ffi` 及 SDL3 egui + macOS 原生 SwiftUI 双桌面壳完成可选设置页、AI 清稿面板、非阻塞进度胶囊/ROI 高亮、红蓝/叠加/卷帘对比条、像素偏移微调与单步 `Transaction` 验收）
- **目标范围**：
  - 抽象统一的「清稿推理 Provider」协议，支持按用户自带配置（BYOK）接入云端/局域网图像编辑多模态大模型（如支持图生图/线稿精修的模型端点）以及本机已登录 Agent 协同（通过 `saier-mcp` 对接 Codex / Antigravity 等工具）。
  - 支持**跟随画师设定与线风偏好**：将画师当前的笔刷特征（笔刷类型、基础线宽、二值/柔边/铅笔质感）、线稿风格约束（如赛璐璐严格闭口、外粗内细、交点闭塞卡点、保留手绘松弛感）以及自然语言补充要求注入清稿上下文；当选区周边已有画师手勾线稿时，借助 ROI 外扩上下文让大模型直接对齐画师本人的笔触习惯续勾。
  - 支持**整层**或**选区 ROI 局部清稿**（自动裁切选区 + 适度上下文外扩边距，降低分辨率损耗与结构漂移风险，并将返回结果按像素对齐回贴）。
  - 复用 `proposal/<id>` MVCC 影子分支与亮度转透明（`luminance_to_alpha`），提供**红蓝叠图 / 滑杆前后对比**预览；确认后以单步 `Transaction` 生成独立透明线稿层，拒绝或 `Ctrl+Z` 零成本回退，绝不污染原草稿层。
  - **严格控制体积与隐私边界**：主安装包不捆绑任何模型权重；清晰提示数据流向（仅在用户主动触发且显式配置外部端点时才外发所选区域）。
- **验收标准**：
  - 可通过 mock Provider 与真实外部模型端点跑通「选区草稿 → 外部清稿 → 影子分支红蓝对比 → 单步提交/撤回」闭环；
  - 局部 ROI 贴回无偏移、透明背景提取干净；不配置任何 AI Provider 时对基础安装包体积、冷启动与离线绘画体验零影响。
- **明确不做**：不将大型神经网络推理运行时或本地权重内置到 `Saier Studio` 主安装包（后续若有纯离线轻量模型需求，仅作为同接口的可选外置插件按需挂载）。

#### `M10-02` 清稿结果矢量化与原生笔刷重绘（`Raster → VectorLayer` + 压感拟合） `✅ 已完成`

- **状态**：✅ 已完成（2026-12-11：在 `crates/saier-brush/src/vectorize.rs` 实现零第三方依赖、100% 确定性的纯 Rust 线稿矢量化管线：Felzenszwalb-Huttenlocher 精确可分离 2D 欧氏距离变换（EDT）测局部线宽 + Zhang-Suen 骨架细化 + 交叉点（T/X-junction）切向连续性续连合并 + 宽度感知 RDP 简化与尖角 `corner` 标记 + 局部线宽→压感 `[0.12..1.0]` 拟合 + 按「主外轮廓 → 内部结构 → 细节短线」的画师笔顺排序；在 `StudioController` 及双桌面壳打通 **Proposal 一键「转为矢量重绘」** 与 **图层菜单离线「矢量化栅格图层（当前笔刷重绘）」**，并内置可选 1.8s **逐笔勾线演示动画（支持点击/空格秒跳过、重播及可选写入 `saier-timelapse` 轨迹）**；同步在 `crates/saier-mcp` 与 `schemas/mcp-tools.v1.json` 暴露 `raster_vectorize_to_layer` 原语（MCP 原生工具增至 22 个），通过 `saier-brush`、`saier-mcp`、`saier-studio`、`saier-studio-ffi` 与 macOS SwiftUI 全量测试）
- **目标范围**：
  - 在 `saier-brush` 新增确定性纯 Rust 线稿矢量化后处理管线：对 AI 清稿产出的透明栅格线稿（或普通手绘栅格线稿）执行去噪、中心线骨架提取、Catmull-Rom 曲线简化拟合与局部线宽 → 笔压/起收笔包络映射。
  - 将清稿结果直接转为 Saier 原生可编辑 `VectorLayer`，**强制用画师当前选定的真实笔刷预设（含笔尖纹理、纸纹、二值/抗锯齿、压感曲线与颜色）重新渲染**，确保 AI 清稿与画师手绘线条质感 100% 统一；事后可随时零成本切换笔刷预设或缩放整体线宽（无需重跑 AI），并无缝衔接锚点拖拽、局部笔压调整、CSP 风格交点橡皮与 `smart_flood_fill` 闭口铺底色。
  - 同步将该矢量化算子暴露为 `saier-mcp` 工具，方便外部 Agent 直接产出可编辑矢量线稿。
- **验收标准**：
  - 输入标准清晰线稿栅格图后，生成的 `VectorLayer` 轮廓误差在可控像素容差内，且可正常执行锚点编辑与交点擦除；
  - 纯 Rust 确定性单测覆盖不同分辨率与笔压分布，无第三方重量级依赖。

---

## 五、对外文档联动清单（超越 SAI2 特性验收后同步）

> 原则：**只宣传已落地并经过验收的能力，不提前对外写未实现特性占位**；每当对应里程碑验收通过后，同步更新 `docs/guide/comparisons.md`、`docs/en/guide/comparisons.md`、`docs/guide/studio-guide.md`、`docs/en/guide/studio-guide.md` 与 `README*.md`。

| 里程碑          | 超越 SAI2 的对外展示要点                                                                                                                           | 联动状态  |
| :-------------- | :------------------------------------------------------------------------------------------------------------------------------------------------- | :-------- |
| `M5-01`         | Mipmap 金字塔 + 物理像素级旋转/缩小细线稿抗锯齿                                                                                                    | ✅ 已同步 |
| `M5-02`         | 画布内直接拖拽透视消失点 / 地平线 / 椭圆尺手柄（且支持单步 Undo）                                                                                  | ✅ 已同步 |
| `M5-03`         | 完整笔锋倾斜角（Tilt / Azimuth）侧锋动力学                                                                                                         | ✅ 已同步 |
| `M6-01`         | GPU Tile Atlas + 三级 LZ4 压缩与磁盘换出，10000×10000 多层超低内存占位                                                                             | ✅ 已同步 |
| `M6-02`         | 纹理 / 自定义位图笔尖与 200px+ 大尺寸湿画混色 GPU Compute 化                                                                                       | ✅ 已同步 |
| `M6-03`         | 重型滤镜与液化 / 透视 / 4×4 网格变形实时 GPU 预览                                                                                                  | ✅ 已同步 |
| `M7-01`         | Windows 原生 `wintab32.dll` + Windows Ink 高频历史点双栈热切换 + 系统圈/水波纹自动屏蔽                                                             | ✅ 已同步 |
| `M7-02`         | 画布内直接编辑文字（光标/拖拽选区/IME Preedit/可变字重/旋转缩放手柄）                                                                              | ✅ 已同步 |
| `M7-03`         | 全链路色彩管理（PNG/JPEG/PSD ICC v2/v4 导入导出 + Display P3 真渲染 + 实时 CMYK 软打样与色域溢出警告）                                             | ✅ 已同步 |
| `M7-04`         | Windows 零 FFmpeg 捆绑、MediaFoundation 原生硬件 MP4 纯净延时导出（体量仍维持 ~9 MB）                                                              | ✅ 已同步 |
| `M7-05`         | Windows 毫秒级 COM 文件对话框 + 完整 Alpha 透明系统剪贴板互通（告别拷贝变黑/白底）                                                                 | ✅ 已同步 |
| `M8-01 / M8-02` | `.sai2` 原生工程只读导入（栅格层/分组/蒙版/21 种混合模式/`liwk` 矢量线稿/`pers` 透视尺 + 兼容性报告；不覆盖写回）                                  | ✅ 已同步 |
| `M9-01`         | 6 波段光谱 Kubelka-Munk 光学颜料混色引擎（CPU + GPU 同构、零专有 LUT、黄+蓝自然混绿）                                                              | ✅ 已同步 |
| `M9-02`         | 真实水彩干湿纸面扩散（毛细晕染 / 凹谷沉淀 / 水痕回流 / 吹干图层）与非破坏性厚涂法线浮雕（含刮刀与实时可调光照）                                    | ✅ 已同步 |
| `M9-03`         | 动态笔刷色彩动力学（随机/压感/速度/前背景色混色抖动）与双笔刷（CPU/GPU 主副双笔尖 4 模式裁剪与 `.saierbrush` 往返）                                | ✅ 已同步 |
| `M10-01`        | 默认关闭、零权重体积的可选 AI 清稿勾线工作流（统一 Provider：Gemini Nano Banana 3 原生透明线稿 + 本机 Codex CLI + 120Hz GPU 红蓝对比与防漂移对齐） | ✅ 已同步 |
| `M10-02`        | 纯 Rust 确定性线稿矢量化（EDT 测宽 + 骨架细化 + 交叉点续连 + 压感拟合）、当前笔刷重绘、逐笔勾线演示与 `raster_vectorize_to_layer` MCP 原语         | ✅ 已同步 |

---

### M11 · 原生旗舰发版闭环、双壳对齐与按需组件体系（待办 / 推进中） {#m11}

> 架构决策依据见 [Decisions · D20](./decisions#d20)。发版流水线及双壳既有滤镜对齐已接入。候选包的签名、公证、安装与更新，以及画师真机测评和真实 `.sai2` 样本抽检见 [v0.3.0 画师内测与发版验收](./v0.3.0-artist-beta-checklist)。

| 编号     | 优先级 | 待办事项                                                                                           | 触发/验收重点                                                                                                                                                                                                                                                                                                                                                         | 状态                                                      |
| :------- | :----- | :------------------------------------------------------------------------------------------------- | :-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :-------------------------------------------------------- |
| `M11-01` | **P0** | macOS 原生旗舰壳（`SaierNative.app`）正式接入发版 CI、`studio-latest.json`、自动更新与签名公证链路 | `macos-native` CI 作业（`fun.yunle.saier`，已退役 macOS SDL3 兼容壳）、`macosNativeArm64Dmg/Zip` 清单、SwiftUI 更新闭环、Apple Developer ID/Hardened Runtime/Notarization + `webcredentials:saier.yunle.fun` 描述文件 + Google Drive OAuth plist 注入与 R2 `studio-prerelease.json` 校验（Windows Authenticode 待证书接入）                                           | `studio-v0.5.2-rc.2` 签名公证预发布已验签，待真机实测转正 |
| `M11-02` | **P1** | 双壳标准滤镜/插件动作对齐与安全修复（`PluginHost` 图层锁校验 + SwiftUI 线稿提取/内置扩展接线）     | 锁定图层拒绝像素修改、macOS 滤镜菜单与设置页完整可用（物理数位板/SAI2 实机样本保留为手工清单）                                                                                                                                                                                                                                                                        | ✅ 已完成                                                 |
| `M11-03` | **P2** | 统一第一方按需组件管理器（方案 E：`ComponentManager` + 签名目录 + 原子激活/回滚 + MVCC 异步调度）  | 已落地 `schemas/component-catalog.v1.json`、`crates/saier-studio/src/components.rs` 与 `saier_timelapse::set_managed_ffmpeg_bin_dir`，支持目录解析/安全校验、SHA-256 校验、`current/` ↔ `previous/` 原子切换与回滚、FFmpeg/Blender 统一状态面板、WinUI 3 下载进度条与离线回退（三壳 SwiftUI / WinUI 3 / egui + FFI 已接线）                                           | ✅ 已完成                                                 |
| `M11-04` | **P3** | 声明式扩展包（`.saierext`：笔刷/纸纹/主题/内置算子预设/固定命令宏）与可观测性能门禁                | 已落地 `schemas/extension-package.v1.json`、纯 Rust 有界 ZIP/JSON/目录加载器、路径越界/符号链接/内置 ID 冲突防护、参数化原生表单（SwiftUI / WinUI 3 `PluginActionDialog` / egui）、17 种滤镜管线、单步可撤销原子命令宏、`saier_workflow_macros` 内置示例、示例模板导出以及 macOS/Windows `.saierext` 文件关联与外部打开/拖放安装（8K 性能门禁与远期脚本评估保留观察） | ✅ 已完成                                                 |

---

### M12 · SAI2 完美平替专项闭环（SAI2 Parity & Artist Migration） {#m12}

> 聚焦画师从 PaintTool SAI 2 迁移至 Saier Studio 的核心阻力：**质感细节对齐、资产迁移闭环、高频绘画心流与双端/Windows 实机打磨**。每次推进一项，每项需通过自动化验证与 Codex Review。

| 编号     | 优先级 | 待办事项                                                                                   | 触发/验收重点                                                                                                                                                            | 状态      |
| :------- | :----- | :----------------------------------------------------------------------------------------- | :----------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :-------- |
| `M12-01` | **P0** | 图层水彩边缘升级（`1..15px` 宽度 + 色素浓缩染色）与画纸质感双壳控制补齐                    | CPU 合成器与 GPU `wet_mix.wgsl` 1..15px 可分离高斯 + Beer-Lambert 色素浓缩（含向后兼容 `1px` 迁移、半透明/分组按瓦片有界 PSD 烘焙、双壳边缘宽度与纸纹缩放/强度滑块对齐） | ✅ 已完成 |
| `M12-02` | **P1** | 双壳 UI 对齐与高频绘画心流（`S-1..S-7`、油漆桶拖拽连填、长按临时切工具、矢量手绘补齐）     | macOS `0..15 / S-1..S-7` 展示与全工具导轨、油漆桶拖拽连续填色单步 Undo、矢量 `Alt` 删点/删除选中线/交点橡皮连擦                                                          | ✅ 已完成 |
| `M12-03` | **P1** | `.sai2` 深度导入补齐（`frng`/`peff` 宽度、`texn`/`texp` 画纸质感、`sel ` 选区层、`pers`）  | 消除 `layer_texture_not_mapped`，导入水彩边缘宽度、画纸质感与独立选区图层并保持只读安全边界                                                                              | ✅ 已完成 |
| `M12-04` | **P0** | SAI2 招牌笔刷手感校准与 8 支盲测迁移套组（真 `1px` / 轻压收尖 / 二值笔 / 模糊 / 涂抹）     | 真 `1px` 与亚像素轻压收尖、二值笔全透明度可用、模糊/涂抹压感响应与 8 支 SAI2 经典预设校准及画质回归测试                                                                  | ✅ 已完成 |
| `M12-05` | **P1** | 笔刷资产生态迁移与 SAI2 精简自组织面板（`.abr` / SAI2 笔刷材质配置 / 多笔刷包 / 分组排序） | Rust 原生 `.abr` 与 SAI2 `.ini`+贴图导入、原生文件选择器多笔刷包导入、自定义笔刷增删改排组及 SAI2 精简视图开关                                                           | ✅ 已完成 |
| `M12-06` | **P1** | 商业交付 PSD 互通加固（PS / CSP / Live2D）                                                 | 12 字节 `lsct` 组混合模式、`lspf` 锁定标志、`default_color=255` 蒙版、负 `layer_count`、紧凑包围盒与 ZIP 通道解码                                                        | ✅ 已完成 |
| `M12-07` | **P1** | 永不丢稿加固（增量异步防崩自动保存 + 多标签启动恢复 + macOS FFI Panic Hook）               | 后台线程增量自动保存、多崩溃标签恢复列表保留原路径、macOS FFI Panic Hook 接入与生命周期保存触发                                                                          | ✅ 已完成 |
| `M12-08` | **P1** | Windows 主战场体验打磨与文档收口（HiDPI IME / 全量字体发现 / 光标缩放 / CI 矩阵）          | Windows HiDPI IME 候选框与 egui TextEdit IME/剪贴板对齐、HiDPI 光标、字体发现补全及文档同步                                                                              | ✅ 已完成 |

### M12-08 Windows 验收记录

上表记录代码与文档进度。2026-12-15 在 Windows x64 上验证。以下实机验收单独跟踪，自动化测试只覆盖列出的部分。

| 项目           | 本轮结果                                                                                                 | 仍需实机确认                                                                                                                           |
| -------------- | -------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| 双屏数位笔     | 检测到 Wacom 和 HID 手写笔，已跑 WinTab 与 Ink 输入回归                                                  | 两种驱动分别检查笔尖对齐、轻压、侧键、倾斜、150% ↔ 100% 拖窗与 Alt-Tab                                                                 |
| 中文与日文 IME | 通过四档坐标换算、画布选区与 egui 组合串取消、提交、剪切及粘贴测试。本机索引 236 个字体面、94 个家族     | 各缩放档用微软拼音、小狼毫、搜狗及日文输入法检查画布、图层名、笔刷名和新建画布对话框的候选框、取消与选区替换                           |
| 大画布与恢复   | 3000 × 4000 合成压测通过。40 层笔、二值笔和水彩笔绘制及两次自动保存约 5.1 秒，复用 67 个瓦片，恢复库可读 | 3000 × 4000、40 层以上真实插画检查 1 px 轻压收尖、二值笔、混色、1–15 px 边缘、连填、长按 E / I、自动保存帧耗时与强杀后多标签原路径冲突 |
| 跨软件交付     | Photoshop 2024（25.2.0）实开两份测试 PSD，确认正片叠底组、中日文名称、透明度锁定、整层锁定与用户蒙版存在 | PS 仍需核对反色与白底蒙版像素。Cubism 4.2 停在未注册启动界面，CSP 未测。                                                               |
| Windows 包     | ZIP 与 NSIS 分目录解包，四个文件逐字节一致。两份程序均通过 MCP 初始化和桌面窗口响应检查                  | 在隔离用户环境中确认安装、启动和文件关联打开                                                                                           |

### M13 · 专业绘画稳定性与性能 {#m13}

- [x] M13-01 大画布控制器基准。运行 `pnpm studio:bench`（PowerShell 7、Rust Release），默认每档独立启动三次。用 `pnpm studio:bench -Runs 1` 快速检查，原始 JSON 保存在 `target/studio-bench/`。
- [ ] M13-02 长会话内存趋势、呈现帧耗时与自动保存卡顿定位。
- [x] M13-03 异常退出、多标签恢复与写入失败回归。
- [x] M13-04 合成 PSD 像素核对与 SAI2 自动化回归。
- [ ] M13-05 Windows 数位板、输入法与跨屏实测，沿用 M12-08 清单。
- [ ] M13-06 候选包安装、文件关联实开与完整创作验收。

#### M13-01 复测方法

3000 × 4000 和 6144 × 8192 各画 40 个稀疏图层。每层一笔，轮换笔、二值笔和水彩笔，固定压力曲线与 16 次移动。第 20 层异步保存，第 40 层等待前次保存完成后再保存。要求复用已有瓦片，且重新读出的主分支快照尺寸正确、40 个图层均有瓦片。最后各执行一次撤销和重做，两者可能触发额外草稿写入。

- `down_ms`、`move_ms`、`up_ms` 按最近秩报告控制器调用耗时。每轮移动 640 次，落笔和收笔各 40 次，后两者的 P99 等于最大值。
- `paint_ms` 包含建层、切换工具、绘画与首次保存入队（`enqueue_ms`）。`drain_ms` 是画完后等待首次保存的剩余时间，`save_ms` 是第二次入队至完成，`restore_ms` 是只读打开数据库至取得快照。
- 每 20 ms 读取测试进程的峰值工作集，可能遗漏退出前的最后一次增长。用同机、同电源模式、相同构建配置下各轮指标的中位数比较。此场景未覆盖 GPU 呈现、真实笔延迟或满幅铺色。

2026-12-15 Windows x64 Release 三轮中位数：3000 × 4000 和 6144 × 8192 的移动 P95 分别为 0.544 和 0.954 ms，第二次保存分别耗时 1.50 和 5.96 s，恢复快照分别耗时 70 和 120 ms。这是优化前的基线，8K 首次入队只需 0.131 ms。

#### M13-02 至 M13-06 验收记录（2026-12-15，Windows x64）

**M13-02** 自动保存等待录像帧生成。长边超过 4096 的普通平铺图层改为按瓦片采样，沿用原中心点与混色计算。复杂效果回退到逐点合成。逐像素对照通过。相同 40 层负载复测三轮，8K 第二次保存中位数降至 235 ms，移动 P95 为 0.934 ms。3000 × 4000 保留面积缩放，第二次保存约 1.53 s。

运行 `pnpm studio:bench -Soak -Runs 1`，每 100 笔保存一次，每 250 ms 记录一次工作集。一次 8K 加速输入共 1000 笔，绘画和保存约 8.77 s，末段工作集约 570 MiB，含最后重读工程的进程峰值 1438 MiB。首末两次保存分别耗时 640 和 1076 ms。此项保留撤销历史，尚需长时间真实绘画和窗口呈现测试。独立 GPU 短笔测试中，4096²、250 px 水彩笔 36 笔收笔 P95 为 5.11 ms，开启 0.75 水彩边缘后为 13.14 ms。

**M13-03** 运行 `cargo test -p saier-studio --test studio_tests -- m13_03 m12_07`。覆盖双标签草稿落盘后子进程跳过析构退出、恢复后的原路径冲突、取消写入、损坏草稿、写入失败后无新编辑重试。子进程测试在保存完成后退出，未模拟物理断电。

**M13-04** 两份 128 × 128 合成 PSD 的图层、蒙版数量与 32768 个 RGBA 像素通过核对，参照为 Pillow 读取的内嵌合成图。18 项 SAI2 回归通过。本轮验收不包含画师真实稿件。

**M13-05** `pnpm studio:win:test -IncludeGpu` 覆盖 WinTab / Ink、混合 DPI、输入法坐标和 GPU。自动化已通过，物理笔、跨屏和各输入法候选窗仍按 M12-08 逐项实测。

**M13-06** 用 `pnpm studio:win:release -Candidate` 在 `dist/candidate-*` 单独打包。Release 打包时校验暂存程序的 Windows GUI 子系统，避免同路径的无界面测试程序进入安装包。已验证 ZIP 和 NSIS 解包文件一致、便携版绘画保存后用 NSIS 解出的程序重开、传入 PSD 路径后桌面窗口响应。隔离账户安装、文件关联双击、卸载及画师完整创作仍待验证。

## 六、云乐坊统一账号与客户端登录 {#client-login}

- [x] 按[账号接入方案](./yunlefun-account)复用云乐坊 Apple SDK，上线 `saier-macos` 登记、AASA 与 `/auth/macos/callback`，接入原生平台登录、会话恢复、切换和本机退出。
- [x] 对齐长期架构：单 `saier-macos` 多资源增量授权（不再维护两套 `client_id` 与双回调）、`YunleStorageClient` 可复用公共存储层、完全遵循服务端通用云乐坊会员 `quota.singleFileLimitBytes`（取消 macOS/Web 200 MiB 客户端硬截断），以及 `CloudArtworkProviderBackend` 抽象云盘层（云乐坊 COS 默认可用 + 会员专属 Google Drive）与 Rust 非侵入 `.saier` 快照导出/打开全量测试（`schemas/studio-cloud-sync.v1.json`）。
- [x] 已在 `YunLeFun/api` 生产环境为 `saier-macos` / `saier-web` 启用 `storage.yunle.fun` 多受众许可与 `studio-project` 策略（清理旧 `saier-storage-web`），完成 Apple Explicit App ID `fun.yunle.saier`（Associated Domains）与 Developer ID 描述文件（`SAIER_MACOS_PROFILE_BASE64`）、Google Drive iOS PKCE OAuth 客户端及 `studio-v0.5.2-rc.2` 签名公证预发布验签。
- [ ] 用已公证签名包（`studio-v0.5.2-rc.2`）在 macOS 15+ 真机完成真实账号首次同意、取消、重启恢复、切号、退出、COS 云画稿同步与会员 Google Drive 同步全链路验收，通过后转正发布 `studio-v0.5.2`。
- [ ] 按需扩展至 Windows / Linux 跨平台桌面端统一账号与云画稿同步（并将 `YunleStorageClient` 迁入 `YunLeFun/ylf`）。

## 七、未排期待办

### 云乐坊会员 AI 操作助手（macOS） {#member-operation-assistant}

- [x] 本地检索在打开助手时读取工作台菜单树和工具栏定义。已有菜单下的新命令自动索引当前语言的路径与快捷键，工具支持双语名称和当前绑定。支持方向键选择、回车执行、Esc 关闭及最近使用。删除、清空、合并等操作需确认。菜单调用回到原窗口后重新检查路径和可用状态。
- [ ] 评估 DeepSeek 对本地检索的增益与免配 API Key 对会员的价值。会员托管接入暂缓。

[操作助手](../guide/studio-guide#让画布回正与查找操作)的本地目录包含动态菜单。自配 Key 的 DeepSeek Flash 仅接收原有 8 个内置条目和本次问题。以下为本地回归用例，云端增益尚未实测。

| 问法                             | 本地预期                     |
| -------------------------------- | ---------------------------- |
| 只回正画面，不改变缩放和位置     | 重置旋转角度                 |
| 画面斜了，别动我放大的那一块     | 重置旋转角度                 |
| 不是要画布居中，我只想把画面摆正 | 只推荐重置旋转角度           |
| 帮我把网格画进图层               | 返回空结果，避免误推预览命令 |

**如何验证**

1. 经画师同意，整理脱敏问法。将同一问题的不同说法归为一组，按组留出盲测题。用其余问法补条目和别名，然后固定目录、样本量和判分规则，为盲测题标注期望操作或「目录不支持」。仅将获准发给模型的问法用于云端评测。
2. 对同一批留出题，盲评纯本地结果和点击「问 DeepSeek」后的合并结果。记录首项正确率、目录外问题的正确拒答率，以及本地首项原本正确却被 AI 排错的比例。违反明确限制、混淆预览与写入均算严重误推荐。
3. 从点击到显示结果计时。用全部模型费用（含失败和重试）除以净增答对题数，估算每多解决一问的成本。净增不为正就暂停。另估 macOS 登录、鉴权和维护成本，向多位反复遇到检索困难的画师验证免配 Key 是否影响开通或续费意愿。

**何时开 Issue**

建议先用自配 Key 原型初筛。若首项正确率净增至少 **15 个百分点**、未出现严重误推荐、95% 的查询在 **3 秒**内返回，且有重复需求、会员付费意愿和明确的试点预算上限，再附评测结果开接入 Issue。以上为建议门槛，试点时需复测托管服务。未达标则继续完善本地检索。

**建议的试点范围**

- 所有人都能离线用 `⌘K` 查步骤、快捷键并执行已有操作。仅有效会员可用托管服务。发送前说明数据去向，用户主动点击「问 AI」才发送本次问题和内置操作目录，不附带画布、工程或历史记录。服务日志不记录问题原文。
- macOS 单独接入云乐坊登录，为助手配置独立的会员额度，不沿用 Web 水印分析的扣点规则。由云乐坊 AI Runtime 托管密钥，逐次校验会员、账号额度和总预算。校验失败不调用模型，离线或超时仍可本地搜索。
- 模型只推荐目录中的操作 ID。客户端过滤未知 ID，展示本地步骤，用户逐次点击「执行」才调用命令。意图不清时先请用户澄清。
