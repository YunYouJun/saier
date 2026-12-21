---
title: Windows Native Studio (WinUI 3 + DX12 SwapChainPanel)
---

# Windows 原生极简工作室设计文档（WinUI 3 + DX12 SwapChainPanel）

> 本文档定义 `apps/windows`（**WinUI 3 + Fluent 2**）原生 Windows 桌面壳的架构、FFI 扩展契约、SAI2 极简工作台布局及 M0–M3 里程碑。
> 与 `apps/macos`（SwiftUI + Metal）共享同一套 `crates/saier-studio-ffi` 引擎桥与协议；通用视觉准则见 [UI 统一设计规范](./ui-guidelines)。

## 一、目标与双壳对称架构

- **100% 复用现有 Rust 引擎**：`saier-scene`、`saier-brush`、`saier-command`、`saier-gpu`（`wgpu` DX12）、`saier-storage`、`saier-timelapse` 与 `StudioController` 全部复用，零业务重写。
- **与 `apps/macos` 对称**：
  - `apps/macos`：SwiftUI + AppKit + `CAMetalLayer` → `saier_studio_attach_metal_layer`（staticlib `libsaier_studio_ffi.a`）
  - `apps/windows`：WinUI 3 + Fluent 2 + `SwapChainPanel` → `saier_studio_attach_swapchain_panel`（cdylib `saier_studio_ffi.dll`）
- **保留现有 `crates/saier-studio`（SDL3 + egui）**：继续服务 Linux 桌面端与 Windows 过渡/对照版本，两者共享工程文件（`.saier`）与用户配置。

## 二、零拷贝 DX12 `SwapChainPanel` 渲染管线

- **`crates/saier-studio-ffi` 导出**：
  - `saier_studio_attach_swapchain_panel(handle, swapchain_panel, pixel_w, pixel_h, logical_w, logical_h) -> bool`
  - `saier_studio_detach_surface(handle)`（同时兼容既有 `saier_studio_detach_metal_layer`）
- **COM 接口契约**：
  - `wgpu 30.0.2` 原生提供 `wgpu::SurfaceTargetUnsafe::SwapChainPanel(*mut c_void)`，底层直接绑定 WinUI 3 `ISwapChainPanelNative`（IID `{63aad0b8-7c24-40ff-85a8-640d944cc325}`）。
  - C# 侧通过 `WinRT.MarshalInspectable<SwapChainPanel>.FromManaged(panel)` → `Marshal.QueryInterface` 获取 `ISwapChainPanelNative*` 传入；`wgpu-hal` 内部调用 `.to_owned()`（`AddRef`），C# 侧在 `finally` 中释放两个临时 COM 指针。
  - 销毁窗口或控件卸载前必须先调用 `saier_studio_detach_surface(handle)`，再调用 `saier_studio_destroy(handle)`。
- **物理像素与缩放**：
  - 监听 `SwapChainPanel.SizeChanged` 与 `CompositionScaleChanged`，用 `ActualWidth * CompositionScaleX` / `ActualHeight * CompositionScaleY` 计算物理像素尺寸传入 `resize_viewport`。
- **帧调度与 GPU 安全**：
  - 遵守 `AGENTS.md` 中的 `PresentRenderer::begin_frame()` 契约，完整处理 `wgpu::CurrentSurfaceTexture` 所有变体（`Occluded` / `Timeout` 不调用 `configure()`）。
  - 由 `CompositionTarget.Rendering` 驱动按需渲染；仅在 `state_revision` 变化时拉取并反序列化状态 JSON，落笔热路径零 UI 布局重建。

## 三、低延迟手写笔输入路线

1. **主通路（240Hz+ 独立输入线程）**：`IndependentCanvasInputService` 在专用 `DispatcherQueueController` 线程调用 `SwapChainPanel.CreateCoreIndependentInputSource`，按时间正序提取 `GetIntermediatePoints()`，并通过无锁队列合并回放至 Rust 引擎；创建失败时自动回退至 XAML 指针事件。
2. **反馈抑制与旧版 Wintab 兜底**：`WintabTabletService` 启动时通过 `SetPropW("MicrosoftTabletPenServiceProperty", ...)` 抑制 Windows Ink 长按圆环、水波纹与 flicks；用户显式切换至 `wintab` 后端时，动态从 `System32` 加载 `wintab32.dll` 轮询压感包。
3. **画布交互叠层（全覆盖）**：`CanvasOverlayView` 完整绘制对称轴、独立尺子层射线与手柄、Shift 直线预览、渐变预览线、矢量曲线/控制点/压感百分比、自由变换框/旋转柄/网格变形控制点、双色吸管放大镜圆环、画布内联 IME 文字选区/预编辑/光标以及 AI 线稿清理 ROI 高亮。

## 四、SAI2 极简原生工作台布局（85% 中性创作台 + 15% Fluent 2 壳层）

遵循 [UI 统一设计规范](./ui-guidelines)：严禁在画布、色轮或图层检查器区域大面积使用 Mica/Acrylic 透色，保持极低饱和中性灰底色：

- **一体顶栏与快捷工具条**：
  - 顶栏（40px）：`ExtendsContentIntoTitleBar = true`，左侧展示品牌 Logo + 可点击「云绘」应用菜单，内置 9 类完整 `MenuBar`（含 `帮助`）、文档标题与未保存圆点、撤销/重做、欢迎页、双侧栏开关与外观主题菜单（**跟随系统 / 浅色中性灰 / 深色石墨灰**，默认跟随 Windows 系统主题）。
  - 画布与防抖快捷条（32px）：选区快捷（全选/取消/反选/变换）、缩放（`-/百分比/+/1:1`）、旋转（`-15°/0°/+15°`）、镜像/网格开关与全局防抖下拉（`0–15` / `S-1~S-7`）。
- **可自由自定义布局（`WorkspacePreset::Sai2DualLeft` 等 5 套预设 + 悬浮镂空 / 经典分栏双模）**：
  - **默认悬浮镂空停靠（Windows 11 Fluent 2）**：底层 DX12 画布铺满工作区，左右停靠列去除通底实心背景与边框，面板卡片保持不透明中性灰并叠加原生 `ThemeShadow` 投影与 `8px` 圆角；面板下方与缝隙完全镂空透出画布并直接穿透鼠标/240Hz 压感输入（列宽分隔线仅覆盖实际卡片高度）。每张停靠卡片底边支持自由拖拽调高（内部自动滚动、双击恢复自动高度），拖拉标题栏即可脱离为自由浮窗或吸附停靠；`适应画布 (Ctrl+0)` 与顶部/底部上下文浮条自动扣除停靠安全区居中。
  - 可在 `窗口 → 面板显示`、顶栏快速布局菜单或 `设置 → 压感与布局` 中一键切换回「经典实体分栏」。
  - **SAI2 现代双左列（推荐）**：最左列（默认 192px）上导航器、下图层；内左列（默认 236px）上色彩（三模式 `Sai2ColorWheel` + 滑块/色板切换）、中笔刷（内嵌 14 项高频工具、6 标签笔刷架、34px 实时收尖笔迹预览 `BrushStrokePreview`、22px 紧凑填充进度滑块 `CompactValueSlider`、4×5 点阵尺寸矩阵与可折叠混色/动态参数）；右侧全留给画布。
  - 兼容经典三栏、CSP 左双栏、左手画师镜像与极简专注（`Tab`），支持拖动面板标题栏吸附至「最左列 / 内左列 / 右侧栏」或任意位置浮窗、拖动分隔线调列宽，并在 `窗口 → 自定义布局` 持久化保存。
- **中间主画布与 120Hz 实时反馈**：
  - 纯净 DX12 `SwapChainPanel` + `CanvasCursorHost`（动态切换十字/抓手/水平缩放光标）+ 零抖动 `CanvasOverlayView`（椭圆/旋转/橡皮配色笔刷圆圈与中心点、`Ctrl+Alt` 实时笔径 HUD、S-1~S-7 防抖牵引绳与选区蚁行线预览）。
  - 支持 `Shift+Click` 直线、数位笔橡皮端自动切换、单实例命名管道文件路由与底部状态栏实时进程内存指示。
- **引导与原生弹窗**：首次启动自动弹出 `WorkspaceOnboardingDialog`（2×2 线框布局卡片 + 跟随系统/浅色/深色卡片实时预览），退出未保存拦截 `AppWindow.Closing` 弹出 `ContentDialog`，内置 `WelcomeHubDialog`、`StudioSettingsDialog`、`PluginActionDialog`（`.saierext` 参数化原生表单）、`ShortcutsDialog` 与 `AboutDialog`；`滤镜 → 扩展与线稿动作` 菜单与设置页全面支持扩展启用/安装/导出模板/执行与组件下载进度条。
- **正式安装包**：`apps/windows/SaierWin.csproj` 嵌入 `AppIcon.ico` 与产品/版本元数据，`scripts/bundle-windows-native.ps1 -Release -Zip -Installer` 调用 `scripts/windows-winui-installer.nsi` 生成便携 `.zip` 与每用户 NSIS 安装包（注册 `.saier` / `.saierbrush` / `.saierext` / `.psd` / `.sai2` 关联，自动清理旧版 egui 二进制但保留用户 `.saier` 工程，支持 `-SelfContained`）。

## 五、里程碑与验收标准

| 阶段   | 内容                                                         | 核心验收标准                                                                                                                                                                                                                               |
| ------ | ------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| **M0** | 立项文档（本文件）                                           | 明确 FFI、DX12 `SwapChainPanel`、SAI2 极简布局与演进路线                                                                                                                                                                                   |
| **M1** | `saier_studio_ffi.dll` DX12 挂载 + `apps/windows` 最小原生壳 | `dotnet build` 通过；启动窗口实时渲染 DX12 画布；鼠标/数位笔流畅绘制、缩放、平移、明暗切换、图层增删与 `ContentDialog` 退出拦截                                                                                                            |
| **M2** | SAI2 完整画师工作台闭环（已完成）                            | 双左列与 5 套预设、顶部快捷条、紧凑进度条滑块、笔迹预览、4×5 尺寸矩阵、笔刷圆圈与选区/防抖叠加层、单实例路由、初始引导与跟随系统主题                                                                                                       |
| **M3** | 主力化切换与 CI/发行迁移（已完成）                           | `studio-release.yml` 已全面切换至 WinUI 3 **自包含（`-SelfContained`）** 正式包（`Saier-Studio-windows-x86_64-setup.exe` / `.zip`），支持 SignPath `-PrepareSigning` / `-UsePreparedBinaries`、ctypes FFI 校验与保留用户 `.saier` 卸载校验 |

## 六、包体瘦身现状与后续待办

已完成的高性价比自包含瘦身（同时覆盖安装版 `Saier-Studio-windows-x86_64-setup.exe` 与绿色便携版 `Saier-Studio-windows-x86_64.zip`）：

- **Rust `wgpu` 后端按平台裁剪**：Windows `saier_studio_ffi.dll` 仅启用 `dx12` + `wgsl`，移除未使用的 Vulkan / GLES 后端。
- **Windows App SDK 1.8 模块化**：仅显式引用 `Microsoft.WindowsAppSDK.WinUI`（传递引入 `Base` / `Foundation` / `InteractiveExperiences` / `WebView2`）；自包含模式下不引用 `Microsoft.WindowsAppSDK.Runtime`（避免解包完整 `Microsoft.WindowsAppRuntime.1.8.msix` 引入未使用的 `Widgets` / `AI` 组件），也不引用 `Microsoft.WindowsAppSDK.DWrite`（SaierWin 未使用且 `1.8.25090401` 缺少 `runtimes-framework/package.appxfragment`）。
- **`dotnet publish` + `PublishTrimmed=true`（`TrimMode=partial`）**：启用 `<IsTrimmable>true</IsTrimmable>` 与 `<EnableTrimAnalyzer>true</EnableTrimAnalyzer>` 裁剪 .NET BCL 与 `Microsoft.Windows.SDK.NET.dll`；同时限制 `<SatelliteResourceLanguages>en-US;zh-CN</SatelliteResourceLanguages>`、关闭 Release 调试符号、清理 `.pdb` / 诊断 DLL / 重复 `Assets/AppIcon.ico` 与多余语言目录，并将便携 ZIP 升级为 `7z -mx=9` / `SmallestSize`。
- **`SaierWin` 零反射化**：图层列表模板改用 `{x:Bind}`，`StudioSession` 全部 329 条命令改用 `Utf8JsonWriter`，`StudioSnapshot` / `SelectionOverlayDto` / `WinUiPreferences` 改用源生成 `SaierJsonContext`，`MainWindow` / `WintabTabletService` 全部 P/Invoke 迁移至 `[LibraryImport]` 与 `delegate* unmanaged[Stdcall]`。

### 后续待办

- [ ] **NativeAOT（`PublishAot=true`）**：在外部仓库 `YunLeFun/ylf` 的 `Yunle.Support` 中补充 `[JsonSerializable]` 源生成 `JsonSerializerContext` 后，在 Windows 实机 / CI 上验证并启用 unpackaged `PublishAot=true`（移除 `coreclr.dll` / `clrjit.dll`，预期再省约 3–6 MB 并加快冷启动、降低内存占用；同步更新 `studio-release.yml` 对 `coreclr.dll` 的存在性断言并补充启动冒烟测试）。
- [ ] **Microsoft Store（MSIX）分发（可选）**：若后续上架 Microsoft Store，Store 版本可关闭 `WindowsAppSDKSelfContained` 以共享系统 Windows App Runtime（包体可进一步降至 ~10–15 MB）；官网直链的 NSIS 安装版与绿色便携版继续保持全自包含零依赖。
