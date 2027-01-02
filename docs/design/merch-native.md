---
title: YunMerch (云打样) Native Studio (Rust Core + SwiftUI / WinUI 3)
---

# 云打样（YunMerch）原生客户端设计文档（Rust 共享核心 + SwiftUI / WinUI 3）

> 本文档定义**云打样（YunMerch）**独立原生客户端（原称制品工坊，覆盖 **iOS / iPadOS / macOS / Windows**）的产品定位、Monorepo 分层边界、Rust 共享核心与 FFI 契约、各平台原生交互规格、`.saiermerch` 工程格式、跨端一致性验收集及 M0–M4 实施路线图。
>
> - **品牌与发布入口约定**：
>   - 中文名：**云打样**（与「云绘」形成品牌对仗）；副标题：`吧唧、立牌与同人周边印前 3D 工坊`
>   - 英文名：**YunMerch**（海外同人圈零撞名，避免占用 `Craft` 通用大词）；副标题：`Print-Ready Merch & 3D Mockups`
>   - **URL 与发布策略**：
>     - 官网 `canonical` 落地页、下载入口与 App Store / Microsoft Store 统一外链：<https://www.yunle.fun/apps/yunmerch>（保留 `/apps/merch` → `/apps/yunmerch` 301 兜底；不开设四级域名 `merch.saier.yunle.fun`）
>     - 上架与发版分层（双层结合）：通过云乐坊后台（`admin.yunle.fun/apps`）发布官方记录（`marketShortName: yunmerch`，配置 `clients.releasePrefix: yunmerch` 自动读取 `dl.yunle.fun/yunmerch/clients-latest.json`，日常发版免重部署主站），同时在 `www.yunle.fun` 保留一方精选外壳（亮点、使用指南、`/changelog` 及后续专属交互 Showcase）
>     - 在线试玩版：<https://saier.yunle.fun/merch/>（`canonical` 指向自身，与 `/apps/yunmerch` 双向导流）
>   - 内部标识符保持稳定：Rust crate `saier-merch-*`、Bundle ID `fun.yunle.saier.merch*`、工程后缀 `.saiermerch`
> - 既有 Web 独立站：`apps/merch/README.md`（线上地址 <https://saier.yunle.fun/merch/>）
> - 跨端模板契约：`schemas/print-template.v1.json`
> - 纯 TS 几何与印前参考实现：`packages/print`
> - Windows 原生管线与打包基建参考：[Windows Native Studio](./windows-native)

## 一、产品定位与核心架构决策

### 1.1 独立产品，不与 Skykeeper 合并

制品工坊与 Skykeeper（云绘工具箱）虽然同属二次元与插画创作生态，但目标用户、使用时机与技术基因完全不同，**产品与代码库保持彻底独立**：

| 维度         | Skykeeper（云绘工具箱）                                 | 制品工坊原生客户端                                           |
| ------------ | ------------------------------------------------------- | ------------------------------------------------------------ |
| **核心受众** | Windows 重度桌面画师（SAI2 / Krita 等）                 | 全平台画师（含大量 iPad Procreate）+ **约稿单主** + 同人摊主 |
| **使用场景** | **作画中**（开机托盘常驻 3–8 小时）                     | **完稿后 / 筹备宣图 / 送印前**（阶段性、强分享传播）         |
| **技术路线** | `.NET 9 + WinUI 3` 双进程，极致低内存、强依赖 Win32/WGC | `Rust + wgpu 31` 共享核心 + Apple SwiftUI / Windows WinUI 3  |
| **平台基因** | 天然 Windows 优先                                       | **移动端与桌面端并重**（iOS / iPadOS / macOS / Windows）     |

- **商业权益互通**：两者可独立买断或订阅，也可通过云乐坊账号（见 [云乐坊统一账号与客户端登录](./yunlefun-account)）或全家桶捆绑包打通权益；Skykeeper 仅在合适的完成节点提供轻量快捷跳转入口，不内置制品工坊运行时。

### 1.2 Web 漏斗与原生客户端分工

- **保留 Web 独立站（`apps/merch`）**：继续承担零门槛在线试玩、社交平台裂变（例如 `#motion/peel`、`#motion/swing` 直达链接）与客户端导流漏斗。
- **原生客户端承接付费与重体验**：重点解决网页端做不到或受限的痛点：
  - **本地多工程持久化**（解决 Web 刷新即丢失）；
  - **原生体感与高刷手势**（120Hz 跟手拖拽、Apple `CoreHaptics` 精细触感震动）；
  - **稳定硬件视频导出**（直调 VideoToolbox / Media Foundation，绕开浏览器 WebCodecs 兼容差异）；
  - **突破浏览器画布上限**（Web 端受限于单边 8192 px / 总计 33,554,432 px）；
  - **更顺畅的正版售卖路径**（App Store `StoreKit 2`、Microsoft Store / 官网安装包与云乐坊账号体系）；
  - **后续硬核印前 Pro 能力**（真 CMYK、PDF 矢量刀线、PSD 直接解析、批量拼版）。

### 1.3 为什么采用「Rust 共享核心 + 各端纯原生 UI」

- **避免算法与渲染漂移**：制品工坊的核心资产不是表单界面，而是 21+ 模板几何、192×192 透明度自动刀模提取、印前检查、烫金/幻彩反光、摊位场景与 4 种互动试玩物理。若在 TS、Swift、C# 中各自维护一套实现，每次上新谷子品类或工艺 Shader 都会产生肉眼可见的多端差异。
- **避免 WebView 套壳上限**：纯原生 UI 壳不仅能完整吃满系统材质、快捷键、拖拽、`CoreHaptics` 与硬件编码，也避开 App Store 4.2 对套壳应用的审核风险。
- **直接复用既有工程积累**：本仓库已在 [Native Engine](./native-engine) 与 [Windows Native Studio](./windows-native) 中跑通 `wgpu 31` 对接 macOS `CAMetalLayer` 与 Windows `SwapChainPanel` 的零拷贝管线，新核心可直接复用这套成熟模式。

## 二、Monorepo 目录布局、依赖红线与 Open Core 边界

### 2.1 目标目录布局

在当前 `saier` monorepo 内新增独立 crate 与客户端目录，复用工作区 `Cargo.toml` 依赖（`wgpu 31`、`png`、`serde`、`serde_json`、`thiserror`、`bytemuck`）及 `schemas/print-template.v1.json`：

```text
crates/
  saier-merch-core/       # 纯 CPU：模板几何、排版、自动刀模、印前检查、.saiermerch 工程、PNG/SVG/CMYK/PDF 导出
  saier-merch-render/     # wgpu 31 统一舞台渲染：3D 样机、实物工艺、同人摊位、尺寸对比、互动试玩物理与渲染
  saier-merch-ffi/        # 极薄 C-ABI / FFI 层：产出 Apple .xcframework 与 Windows saier_merch_ffi.dll
fixtures/
  print-golden/           # TS (@saier/print) 与 Rust (saier-merch-core) 共用的确定性黄金测试集
apps/
  merch/                  # 既有 Vue + Vite Web 独立站（免费试玩与裂变漏斗）
  merch-apple/            # 一套 SwiftUI 工程同时覆盖 iOS + iPadOS + macOS（静态链接 .xcframework）
  merch-windows/          # WinUI 3 + Fluent 2 + DX12 SwapChainPanel（加载 saier_merch_ffi.dll）
```

### 2.2 单向依赖红线（预留零痛拆仓）

- `saier-merch-core`、`saier-merch-render`、`saier-merch-ffi` **严禁反向依赖** `saier-brush`、`saier-scene`、`saier-command`、`saier-storage`、`saier-timelapse`、`saier-mcp`、`saier-studio` 等画板重型 crate。
- 允许反向单向复用：待 `saier-merch-core` 稳定后，`saier-studio` 主画板可单向引入 `saier-merch-core`，升级其内置的制品模板与印前校验能力。
- 维持该边界后，若未来需要将制品工坊迁出为独立仓库，可零重构整体拆离。

### 2.3 开源协议与商业发布边界

- 当前仓库主协议为 **`MPL-2.0`**。开源本身不影响在 App Store / 桌面端通过买断、便利服务、同步或商业扩展收费；核心计算、渲染与 Web 端可继续在本仓库内公开演进（Open Core）。
- 若商业上架需要隔离闭源资产（例如 StoreKit 商品配置、签名证书流程、云乐坊鉴权密钥配置或独家商业素材/工艺预设），可在私有发布仓以 submodule 或版本化产物引用本仓产出的 `saier-merch-ffi`（`.xcframework` / `.dll`）。

## 三、核心分层职责与 FFI 契约边界

### 3.1 职责划分总表

| 能力域                                                      | 归属层               | 说明                                                                    |
| ----------------------------------------------------------- | -------------------- | ----------------------------------------------------------------------- |
| 模板规格、mm↔DPI、出血/安全/折线/打孔/插槽几何              | `saier-merch-core`   | 消费 `schemas/print-template.v1.json`，零 OS/GPU 依赖                   |
| 图片排版变换、192×192 自动刀模、插脚槽宽校验                | `saier-merch-core`   | 与 `@saier/print` 严格对齐，通过 Golden Fixtures 锁死                   |
| 印前检查（有效 PPI、出血覆盖、安全边距、刀线）              | `saier-merch-core`   | 输出结构化问题码与严重等级，文案与交互由各端 UI 呈现                    |
| 印刷稿 / 成品裁切 / 校对图 PNG 与毫米画幅 SVG 导出          | `saier-merch-core`   | 写 PNG `pHYs` DPI；印刷稿绝不写入辅助线、遮罩或示例元数据               |
| `.saiermerch` 工程包读写                                    | `saier-merch-core`   | 自包含归档，管理不可变设计撤销栈与图像引用                              |
| 真 CMYK ICC、PDF 矢量刀线、PSD 直读、批量拼版（Pro）        | `saier-merch-core`   | 远期桌面/原生付费核心护城河                                             |
| 3D 样机、实物工艺、同人摊位、尺寸对比渲染                   | `saier-merch-render` | 一套 WGSL Shader，Apple 走 Metal、Windows 走 DX12                       |
| 4 种互动试玩时间轴与物理步进                                | `saier-merch-render` | 确定性 `perform(action, t)`、`swing` 阻尼积分、`starDrop` 碰撞检测      |
| 展示图标题/署名文字排印                                     | **原生层**           | Apple `CoreText` / Windows `DirectWrite` 光栅化为透明 RGBA 贴图上传合成 |
| 导航、面板、快捷键、手势、深浅色与系统材质                  | **原生层**           | SwiftUI（iOS / iPadOS / macOS）与 WinUI 3（Windows）                    |
| 触感震动与音效                                              | **原生层**           | 消费 Rust 返回的事件时间点，Apple 用 `CoreHaptics` + AVAudioEngine      |
| 视频硬编、相册保存、文件选择器、系统分享、iCloud、内购/登录 | **原生层**           | AVAssetWriter / Media Foundation、`StoreKit 2` / 云乐坊 DPoP            |

### 3.2 `saier-merch-core`（纯 CPU）

核心模块直接对照 `packages/print` 与 `apps/merch/src/preflight.ts` 移植：

- **模板与规格**：完整覆盖 21+ 内置模板与自定义规格，支持 `badge` / `book` / `acrylic` / `paper` 分类、`rect` / `rounded_rect` / `circle` / `heart` 轮廓、展开书封 `spine_width_mm`、`punch_hole_mm`、`standee_slot_mm`、`safe_margin_bottom_mm`。
- **排版与自动刀模**：以含出血的完整纸张为坐标系，`offsetX / offsetY` 按纸张宽高比例存储，`rotation` 为顺时针角度，`scale` 以未旋转铺满为 `1`；透明图按 192×192 RGBA 网格提取轮廓并合并孤立区域，支持 `sheet`（对齐模板插槽）与 `base`（3D 底座）双模式。
- **印前检查**：区分实时计算的有效 PPI 与需要采样图的出血覆盖、安全区、刀线退化/自交/越界/槽宽校验（槽宽偏差阈值保留 2 个轮廓网格）。
- **导出管线**：平面三类 PNG（印刷稿、成品裁切图、校对图）写入 `pHYs` 物理分辨率，原生端默认放开浏览器 `33,554,432` px 上限（仅按设备可用内存给出安全告警）；SVG 仅输出毫米画幅刀线与参考线，不嵌入图片。

### 3.3 `saier-merch-render`（`wgpu 31` 统一舞台渲染）

- **舞台视图全覆盖**：统一承载 3D 样机、实物工艺预览（`gloss / matte / holo` + `none / gold / silver / rose` 局部烫印与自定义烫印遮罩）、同人摊位（`card` 背卡 / `bag` 帆布包 + `sakura / sky / oat` 配色）、尺寸对比正交投影（2019/1999 一元硬币与 ISO/IEC 7810 ID-1 银行卡、实测厚度），以及 4 种互动试玩（`peel` / `open` / `tear` / `swing`）。
- **确定性时间轴与事件输出**：复刻 `apps/merch/src/motion/model.ts` 的 `perform(action, t)`（6 秒 30fps 默认曲线）、固定步长阻尼积分 `swing` 与 `starDrop` 碰撞检测；每一帧渲染同步返回轻量化事件列表（如 `touching` 金属碰撞、撕裂进度区间、撕开瞬间），供原生层驱动 `CoreHaptics` 与本地音效。
- **中文字体排印策略**：不在 Rust 内部硬扛复杂 CJK 排版与生僻字回退。展示图与视频中的标题、署名统一由宿主原生层（Apple `CoreText` / Windows `DirectWrite`）按导出分辨率光栅化为透明 RGBA 贴图，经 FFI 上传给 `wgpu` 合成，保证字体锐利度与系统字库一致性。
- **GPU 表面安全红线**：严格遵守仓库 `AGENTS.md` 约束——所有 `queue.write_*` 上传前必须先获取 `wgpu::SurfaceTexture` 并绑定到帧上下文；穷举处理 `wgpu::CurrentSurfaceTexture` 全部变体（`Occluded` / `Timeout` 严禁调用 `surface.configure()`）；窗口或视图销毁前必须先调用 `merch_detach_surface`，再调用 `merch_engine_destroy`。

### 3.4 粗粒度 FFI 契约原则

不将细碎的 UI 按钮与控件状态铺满 FFI，接口分为四组：

1. **生命周期与表面挂载**
   - `merch_engine_create(config_json) -> *mut MerchEngine`
   - `merch_engine_destroy(engine)`
   - `merch_attach_metal_layer(engine, ca_metal_layer, pixel_w, pixel_h, logical_w, logical_h) -> bool`（Apple）
   - `merch_attach_swapchain_panel(engine, swapchain_panel, pixel_w, pixel_h, logical_w, logical_h) -> bool`（Windows，`ISwapChainPanelNative*`）
   - `merch_detach_surface(engine)`
   - `merch_resize_viewport(engine, pixel_w, pixel_h, logical_w, logical_h)`
2. **控制面（JSON 命令 + `state_revision` 快照）**
   - `merch_dispatch_command(engine, command_json) -> result_json`（模板切换、参数修改、撤销/重做、视图模式、工艺/摊位配置、工程打开/保存、导出触发）
   - 宿主仅在 `state_revision` 递增时按需拉取状态快照，避免无意义 JSON 往返。
3. **交互热路径（零 JSON、纯标量参数）**
   - 手势拖拽/缩放/旋转/摆角/时间步进直接走数值函数（例如 `merch_pointer_update`、`merch_tick_motion(dt)`），返回当前姿态与触感/音效事件掩码，确保 120Hz 零分配跟手。
4. **图像与离屏帧通道**
   - 原图、烫印遮罩、原生光栅化的标题/署名贴图经字节缓冲上传（避免无谓 Base64 膨胀）；
   - 导出 6 秒 30fps 视频（`1080×1440` / `1080×1080` / `1080×1920`）时，由原生层循环驱动 `merch_render_motion_frame(t, out_rgba_ptr, out_len)` 获取离屏帧，直喂平台硬件编码器，同时读取该帧对应的碰撞/撕裂事件以对齐本地音轨合成。

## 四、各平台原生 UI 与系统体验规格

### 4.1 Apple 端（`apps/merch-apple`：SwiftUI + Metal）

一套 SwiftUI 工程同时覆盖 **iOS / iPadOS / macOS**，按尺寸类与平台语义做原生适配：

- **自适应信息架构**
  - **iPhone**：底部可折叠抽屉面板 + 单手拇指可达工具栏（对齐 Web 移动端「模板 / 工艺 / 灯光 / 版式」心智），舞台占满安全区。
  - **iPadOS**：`NavigationSplitView` 双栏布局，支持 Stage Manager、外接键盘快捷键、触控板双指缩放与 Apple Pencil 精细微调。
  - **macOS**：原生菜单栏、右侧检查器与完整快捷键（`⌘O` 导入、`⌘Z` / `⌘⇧Z` 撤销重做、`F` 收起面板、`Esc` 返回上一视图）。
- **核心差异化体验：`CoreHaptics`**
  - 为 **揭贴纸**（阻尼连续微震）、**拆包装**（沿封条滑开的细腻颗粒震动）、**撕卡片**（纸纤维断裂脉冲）与 **摇挂件**（星坠碰主链的清脆瞬态冲击）分别编排独立 CHHapticPattern。
  - 严格尊重系统「减少动态效果」与静音/震动总开关。
- **系统集成**
  - `PhotosPicker` 与系统拖放导入原图 / 烫印遮罩；
  - `DocumentGroup` 接入 `.saiermerch` 文件与 **iCloud Drive** 多设备无缝同步（iPad 做完直接 iPhone 摇挂件发宣图）；
  - `ShareLink` / 相册直存导出成品图、展示图与视频；
  - `AVAssetWriter` + VideoToolbox 硬件编码 H.264 MP4；
  - **`StoreKit 2`** 原生一次性买断或 Pro 内购解锁。

### 4.2 Windows 端（`apps/merch-windows`：WinUI 3 + Fluent 2 + DX12）

- **复用既有原生工程基建**：沿用 [Windows Native Studio](./windows-native) 的 `SwapChainPanel` 绑定方式（`ISwapChainPanelNative`）、`Microsoft.WindowsAppSDK.WinUI` 自包含发布配置、`-C target-feature=+crt-static` 零 VC++ Redistributable 依赖、NSIS 安装包 + 绿色便携 ZIP（以及可选 Microsoft Store MSIX 分发）。
- **系统与界面适配**：遵循 Fluent 2 与中性工作台规范（菜单/浮条可使用适度 Mica/亚克力层次，主画布与校色预览区域保持中性实色底避免串色）。
- **桌面工作流强化**：
  - 原生文件拖拽（同时支持原图、烫印层与 `.saiermerch` 工程文件）与文件关联双击打开；
  - 高 DPI / 大画幅无浏览器内存上限导出；
  - **Media Foundation**（`MediaStreamSource` / `SinkWriter`）H.264 MP4 硬件编码导出；
  - 复用云乐坊 **DPoP 离线会员验签**（见 [云乐坊统一账号与客户端登录](./yunlefun-account)）。

## 五、本地工程文件（`.saiermerch`）与商业化功能切分

### 5.1 `.saiermerch` 自包含工程格式

解决 Web 版刷新即丢失的痛点，设计为单一版本化归档包（ZIP 或目录包，后续可扩展）：

- `manifest.json`：格式版本（`schema: "saier.merch-project.v1"`）、当前模板 `PrintTemplateSpec`、排版变换 `offsetX / offsetY / scale / rotation`、参考线可见性与自动刀模开关、按模板记忆的实测厚度、实物工艺参数（`finish / foil / shadow / ring / yaw / gloss`）、摊位版式（`scene / palette / shape / title / author`）、试玩默认偏好（`action / cutout / videoShape`）；
- `assets/artwork.*`：原始插画字节（保留透明通道与原始分辨率）；
- `assets/foil-mask.*`（可选）：用户导入的局部烫印透明图层；
- `preview.png`（可选）：用于 Finder / 资源管理器缩略图与工程列表快览。

**状态与导出安全约束**：

- **撤销栈与展示偏好分离**：沿用 Web 版设计，仅将不可变印刷设计参数与图像引用压入撤销栈（默认上限 40 步），绝不存画布像素快照；厚度、视角、工艺光泽与摊位文案独立保存，不污染印刷撤销记录。
- **导出零污染**：生成印刷稿 PNG 时绝不写入参考线、遮罩或工艺预览效果；自行导入的作品导出展示图/视频时绝不写入示例插画信息或本地文件名。

### 5.2 Web 免费版与原生付费版功能切分建议

| 能力                                                | Web 免费版（引流漏斗）         | 原生客户端 / Pro（付费价值）                |
| --------------------------------------------------- | ------------------------------ | ------------------------------------------- |
| 21+ 基础模板排版、刀模与印前检查                    | ✅ 免费                        | ✅ 包含                                     |
| 3D 样机 / 实物工艺 / 尺寸对比 / 互动试玩            | ✅ 基础在线体验                | ✅ 120Hz 原生渲染 + `CoreHaptics` + 音效    |
| 平面稿 / 成品图 / 校对图 / SVG 导出                 | ✅ 受浏览器 33M 像素上限限制   | ✅ 突破浏览器上限、批量导出                 |
| 动态展示视频导出                                    | ✅ WebCodecs（依赖浏览器支持） | ✅ 原生硬件编码 30/60fps 稳定导出、直存相册 |
| 本地多工程 `.saiermerch` 与 iCloud 同步             | ❌ 刷新即失                    | ✅ 完整工程管理与多端同步                   |
| 进阶工艺 / 摊位 / 互动模板包                        | 部分免费示例                   | ✅ 持续上新 Pro 主题与高阶材质              |
| 真 CMYK ICC、PDF 矢量刀线、PSD 直读、批量拼版（M4） | ❌                             | ✅ 核心生产力卖点                           |

> 具体定价（例如 Apple 端一次性买断或免费试用 + 一次解锁 Pro）与免费额度边界，在 M3 上架前结合内测转化数据最终敲定。

## 六、跨端一致性与确定性验收策略（Golden Fixtures）

在 `fixtures/print-golden/` 维护一套 TS（`@saier/print`）与 Rust（`saier-merch-core`）共同消费的黄金测试集，每次改动模板、几何或算法必须双端同时跑通：

1. **模板与几何基准**：21+ 内置模板的 `printTemplatePixelSize`、展开书封总宽、`bleed / trim / safe / fold / hole / slot` 点集与闭合标记（浮点误差 `≤ 1e-4`）。
2. **自动刀模基准**：固定一组 192×192 透明样本（正常立绘、孤立噪点、纯透明、全不透明、带插槽立牌），断言轮廓点序列、回退行为（`null`）与立牌插脚槽宽检测结果一致。
3. **印前检查矩阵**：覆盖高/低 PPI、图片放大插值、出血不足、满版边缘透明、拍立得底部安全区、书脊两侧安全区与刀线异常问题码集合。
4. **互动试玩确定性**：固定时间点采样 `perform(action, t)`（`peel / open / tear / swing`）、固定步长 `swing` 阻尼结果及 `starDrop` 碰撞布尔标记。
5. **离屏黄金图回归**：对关键渲染场景（平面印刷稿、成品裁切、3D 样机默认视角、亮面/磨砂/幻彩 + 烫金、4 种试玩关键帧）保存基准图与允许误差阈值，防止 Shader 改造引入隐性视觉退化。

## 七、分阶段实施路线图（M0–M4）

| 阶段                                            | 核心交付                                                                                                                                                         | 验收标准                                                                                                           |
| ----------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------ |
| **M0 · 设计与基准定稿**                         | 本文档落地；梳理并生成 `fixtures/print-golden/` 初始测试数据                                                                                                     | `pnpm docs:build` 通过；黄金测试集覆盖 21+ 模板、刀模样本与印前矩阵                                                |
| **M1 · `saier-merch-core` 闭环**                | 移植 `@saier/print` 核心、印前检查、PNG(`pHYs`)/SVG 导出与 `.saiermerch` 工程包读写                                                                              | `cargo test -p saier-merch-core` 100% 通过 Golden Fixtures；与 TS 端误差 `≤ 1e-4`；不依赖任何画板重型 crate        |
| **M2 · `saier-merch-render` 与 FFI**            | `wgpu 31` 统一舞台（3D / 实物 / 摊位 / 尺寸对比 / 互动试玩）、原生文字贴图合成接口、离屏帧读取与 `saier-merch-ffi`                                               | 在 Apple Metal 与 Windows DX12 后端均完成离屏黄金图校验；表面挂载/遮挡/销毁安全检查通过                            |
| **M3 · Apple 原生首发（iOS / iPadOS / macOS）** | `apps/merch-apple` 一套 SwiftUI 壳、`.xcframework` 静态链接、`CoreHaptics`、`DocumentGroup` + iCloud、`AVAssetWriter` 硬编、`StoreKit 2`                         | 真机（iPhone / iPad / Mac）验证 120Hz 手势、震动、6s MP4 导出与工程跨端打开；完成 TestFlight / App Store 提审准备  |
| **M4 · Windows 原生发布与 Pro 印前扩展**        | `apps/merch-windows`（WinUI 3 + DX12 + Media Foundation + DPoP 登录 + NSIS/ZIP/MSIX）；在 `saier-merch-core` 中统一交付真 CMYK、PDF 矢量刀线、PSD 导入与批量拼版 | 复用 `verify-windows-bundle.py` 与冒烟启动校验；同一 `.saiermerch` 在 macOS / iOS / Windows 往返打开与渲染结果一致 |
