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

1. **M1（POC）**：在 `SwapChainPanel` 上接入 WinUI 3 `PointerPressed` / `PointerMoved` / `PointerReleased` / `PointerWheelChanged`：
   - `GetIntermediatePoints(CanvasPanel)` 返回**逆时间序**采样点，必须从 `Count - 1` 倒序遍历到 `0`，逐点调用 `saier_studio_map_pen_pressure`、`saier_studio_set_pen_tilt` 与 `saier_studio_pointer_begin / move / end`。
   - 支持 Space / 中键拖拽平移、滚轮缩放、`Ctrl+0` 居中适配。
2. **M2 / M3（极致跟手与双驱动兜底）**：
   - 评估接入 `CoreIndependentInputSource`（独立输入线程）采集 240Hz+ Windows Ink 轨迹，彻底脱离 XAML UI 线程抖动。
   - 针对旧版 Wintab 驱动数位板，复用 Win32 `HWND` 接入现有 `crates/saier-studio/src/windows_tablet.rs`。

## 四、SAI2 极简原生工作台布局（85% 中性创作台 + 15% Fluent 2 壳层）

遵循 [UI 统一设计规范](./ui-guidelines)：严禁在画布、色轮或图层检查器区域大面积使用 Mica/Acrylic 透色，保持极低饱和中性灰底色：

- **一体化顶栏（40px）**：`ExtendsContentIntoTitleBar = true`，内置精简 `MenuBar`（文件 / 编辑 / 视图）、文档标题与未保存圆点、撤销/重做按钮、明暗主题切换。
- **左窄工具条（44px）**：画笔、橡皮、吸管、填充、选区、抓手、专注模式（`Tab`）。
- **左停靠栏（252px · 可拖拽浮窗与停靠）**：
  - 色彩面板：自绘三模式 `Sai2ColorWheel`（方形 / 圆盘 / 三角）+ 重叠前/背景色块 + 透明色开关 + `#RRGGBB` 浮窗输入 + HSV/RGB 滑块与经典/收藏色板页签。
  - 笔刷面板：6 标签笔刷架（经典 / 线稿 / 水彩 / 厚涂 / 特效 / 自定义分组管理与 `.saierbrush`/`.abr`/SAI2 目录导入导出）+ 8 档常用尺寸圆点条 + 直径/不透明度/硬度/抖动修正（含牵引绳模式）+ 折叠 `Expander`（混色与湿画法 / 动态与材质及自定义纸纹）。
- **中间主画布**：纯净无遮挡 DX12 `SwapChainPanel` + 可拖动参考图/明度预览卡片 + 底部居中半透明悬浮胶囊（缩放比例、适应窗口、水平翻转、录制）。
- **右停靠栏（264px · 可拖拽浮窗与停靠）**：导航器 + 图层面板（新建/组/复制/上下移/合并/删除、混合模式、锁透明/剪贴/锁定/蒙版、实时缩略图 `ListView`）。
- **原生弹窗**：退出存在未保存更改时拦截 `AppWindow.Closing`，弹出 WinUI 3 原生 `ContentDialog`（保存并退出 / 不保存 / 取消），并内置快捷键速查 `ShortcutsDialog`。

## 五、里程碑与验收标准

| 阶段   | 内容                                                         | 核心验收标准                                                                                                                                                   |
| ------ | ------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **M0** | 立项文档（本文件）                                           | 明确 FFI、DX12 `SwapChainPanel`、SAI2 极简布局与演进路线                                                                                                       |
| **M1** | `saier_studio_ffi.dll` DX12 挂载 + `apps/windows` 最小原生壳 | `dotnet build` 通过；启动窗口实时渲染 DX12 画布；鼠标/数位笔流畅绘制、缩放、平移、明暗切换、图层增删与 `ContentDialog` 退出拦截                                |
| **M2** | SAI2 完整画师工作台闭环（已完成）                            | 多标签页、6 标签笔刷架与 8 档常用尺寸、SAI2 三模式色轮、浮窗拖拽/停靠与自定义布局、导航器、欢迎页、快捷键速查与命令行文件打开                                  |
| **M3** | 主力化切换与 CI/发行迁移（进行中）                           | `pnpm studio:win:desktop` 默认启动 WinUI 3；新增 `bundle-windows-native.ps1` 与 `windows-native-winui-check` CI 任务；待签名与 NSIS 迁完后归档旧 egui 发行链路 |
