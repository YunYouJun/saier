---
title: iPadOS Native Studio (SwiftUI + UIKit + Metal)
---

# iPadOS 原生工作室设计文档（SwiftUI + UIKit + Metal）

> 本文档定义 `apps/ipad`（**iPadOS 18.0+**）原生平板客户端的架构、目录与 SwiftPM 分层、Rust FFI 链接策略、Apple Pencil 240Hz 热路径、内置画廊存储模型、Jetsam 内存与延时导出方案以及 M0–M4 里程碑。
> 决策背景见 [Decisions · D22](./decisions#d22)；与 `apps/macos`（SwiftUI + AppKit + Metal）共享 Rust 内核与 Apple 业务层；与 `apps/windows`（WinUI 3 + DX12）对称；通用视觉准则见 [UI 统一设计规范](./ui-guidelines)。

## 一、定位与已拍板决策

- **目标基线**：**iPadOS 18.0+**，直接走 **Rust + `wgpu`/Metal + SwiftUI/UIKit** 原生路线，吃满 120Hz ProMotion 与 Apple Pencil 压感 / 倾斜 / 悬停 / 桶滚体验（区别于 `apps/mobile` 的 Web + Capacitor 实验壳）。
- **画廊形态**：采用 **Procreate 式内置画廊**（独立本地文档索引 + Files 导入/导出副本 + 云同步），不采用系统 `DocumentGroup` 直接托管工作目录。
- **跨端共享范围**：
  - Rust 内核（`crates/saier-{scene,brush,command,gpu,storage,timelapse,studio}` + `saier-studio-ffi`）直接跨平台复用；
  - Swift 核心状态、FFI 封装与云同步层抽入共享 Swift Package `apps/apple-core/`，同时服务 `apps/macos/` 与 `apps/ipad/`；
  - 画布输入桥接（`NSView` vs `UIView`）与触控/桌面交互外壳各自独立原生实现。

---

## 二、目录结构与 Swift Package 分层

采用 **「平级目录 + 独立应用层链接 + 可选 Xcode Workspace 联调」**，而不是把所有 Apple 端塞进一个巨型 `apps/apple/Package.swift`：

```text
apps/
├── apple-core/                    # 纯共享 Swift Package (macOS 15+ / iOS 18+)
│   ├── Package.swift              # 仅声明源码与头文件，不携带 unsafeFlags 链接参数
│   └── Sources/
│       ├── CSaierStudioFFI/       # C ABI 声明 + modulemap（与 Rust 单一权威头文件同步）
│       ├── SaierEngine/           # 独占裸指针、字符串释放、像素缓冲与 ABI 封装
│       ├── SaierAppleCore/        # @Observable 会话、命令、DTO、文档生命周期
│       └── SaierCloud/            # 账号、存储、同步（依赖 YunleApple / ylf）
├── macos/                         # 路径不动：SwiftPM executable，显式链接 libsaier_studio_ffi.a
│   ├── Package.swift
│   └── Sources/SaierMac/          # AppKit、窗口、菜单、桌面多面板 UI
├── ipad/                          # 独立 XcodeGen 工程，链接静态 XCFramework（关闭 Embed）
│   ├── project.yml
│   ├── Sources/                   # UIKit、MetalCanvasUIView、Apple Pencil、画廊、SwiftUI
│   └── Resources/
├── windows/                       # WinUI 3 + DX12 SwapChainPanel（保持不变）
└── mobile/                        # Capacitor 实验壳（保持不变）

crates/
├── saier-studio/
└── saier-studio-ffi/
    └── include/saier_studio_ffi.h # C ABI 唯一权威头文件

scripts/
├── build-apple-ffi.sh             # 构建 macOS .a / iOS XCFramework（M1 落地）
├── bundle-macos-native.sh
└── build-ipad.sh                  # XcodeGen + iPadOS 构建脚本（M1 落地）
```

### 为什么长期优于单一 `apps/apple/Package.swift`

1. **SwiftPM 链接隔离**：macOS 走 SwiftPM 静态库（显式 `libsaier_studio_ffi.a` 完整路径），iPadOS 走双 slice 静态 `XCFramework`（`aarch64-apple-ios` 与 `aarch64-apple-ios-sim`）。合并进一个 `Package.swift` 会让 `.unsafeFlags` 污染共享依赖并增加 `AppKit`/`IOKit` 误带到 iOS 的风险。
2. **独立发布周期**：macOS 走 `studio-v*` DMG/ZIP + 自动更新；iPadOS 走 Archive / TestFlight / App Store（独立签名、Provisioning Profile 与 Build Number）。
3. **CI 精确分流与零破坏**：`apps/apple-core/**` 触发双端，`apps/macos/**` 与 `apps/ipad/**` 各自触发，无需重写现有 macOS 脚本与 git 历史。
4. **同等开发体验**：通过可选根级 `.xcworkspace` 同时挂载 `apple-core`、`macos` 与 `ipad`，单窗口联调双端。未来扩展 iPhone 可直接将 `apps/ipad` 演进为通用 iOS App；visionOS 另起薄壳即可。

---

## 三、Rust 引擎与 FFI 策略

### 1. Apple 目标 `cfg` 统一与头文件单一真相源

- **`crates/saier-gpu/Cargo.toml`**：已将 `metal` 后端从 `target_os = "macos"` 扩展至 `target_vendor = "apple"`，并把 Unix fallback 排除 `target_vendor = "apple"`，避免 iOS 误选 `vulkan + gles`。
- **`crates/saier-studio-ffi/src/lib.rs`**：`attach_metal_layer` 与 `attach_surface_with_instance` 已扩展至 `target_vendor = "apple"`（直接复用 `wgpu::SurfaceTargetUnsafe::CoreAnimationLayer`）；`new_internal()` 在 `target_os = "ios"` 下跳过 `init_desktop_session_with_options(true)`，避免启动期探测桌面配置与 Blender。
- **沙盒目录与禁子进程**：
  - `crates/saier-studio/src/prefs.rs`：`target_vendor = "apple"` 统一指向 `$HOME/Library/Application Support/Saier`（后续支持启动期注入沙盒容器路径）；
  - `crates/saier-storage/src/project.rs`：`renamex_excl_apple` 与 `local_cache_app_root`（`$HOME/Library/Caches/Saier`）对 Apple 全系开放；
  - `crates/saier-timelapse/src/video_io.rs`：`ios` 下 `find_ffmpeg` 直接返回 `None`，`install_ffmpeg_on_demand` 返回明确不支持错误（禁止拉起外部子进程）。
- **C 头文件一致性门禁**：`crates/saier-studio-ffi/include/saier_studio_ffi.h` 与 `apps/macos/Sources/CSaierStudioFFI/include/saier_studio_ffi.h` 已同步一致，并由 `ffi_headers_are_in_sync_and_cover_all_exports` 自动化测试校验逐字节一致及与全部 `extern "C" fn saier_studio_*` 导出 1:1 对应。

### 2. macOS 静态库链接与 `otool -L` 审计

- `crates/saier-studio-ffi` 同时构建 `staticlib` 与 `cdylib`。早期 `apps/macos/Package.swift` 使用 `-L<dir> -lsaier_studio_ffi`，链接器会优先选中 `.dylib`，导致本机 Debug `.app` 残留临时构建目录路径。
- 现已改为显式链接 `\(ffiLibDir)/libsaier_studio_ffi.a`，并在 `scripts/bundle-macos-native.sh` 与 `.github/workflows/studio-release.yml` 中增加严格 `otool -L` 白名单校验（仅允许 `/System/Library/`、`/usr/lib/`、`@executable_path/`、`@loader_path/`、`@rpath/`，且禁止引用 `libsaier_studio_ffi.dylib`）。

### 3. iPadOS 静态 `XCFramework` 与桌面 `feature` 隔离

- **XCFramework**：分别编译 `aarch64-apple-ios`（真机）与 `aarch64-apple-ios-sim`（Apple Silicon 模拟器），合并为仅包含静态库的 `SaierStudioFFI.xcframework`（XcodeGen application target 关闭 Embed）。暂不在共享 `Package.swift` 中直接声明 `.binaryTarget`，避免未预构建时阻塞 SwiftPM 解析及与源码 C target 产生重复模块。
- **桌面能力隔离（M1 推进）**：为 `saier-studio` / `saier-studio-ffi` 引入 `desktop` feature 与移动端初始化配置，将 updater、single_instance、Blender 探测、本地 CLI AI 清理与本地服务完全隔离出 iOS 产物。

### 4. 计划新增的 iPadOS FFI 接口

| 接口                                                 | 用途                                                   |
| ---------------------------------------------------- | ------------------------------------------------------ |
| `saier_studio_set_pen_roll(handle, roll_rad)`        | Apple Pencil Pro 桶滚旋转笔尖                          |
| `saier_studio_pointer_cancel(handle)`                | 系统手势、控制中心、分屏切走或进入后台时取消未提交笔触 |
| `saier_studio_pointer_move_batch(...)`               | 批量投递 240Hz `coalescedTouches`，降低跨 ABI 往返开销 |
| `saier_studio_set_gpu_suspended(handle, suspended)`  | 后台显式暂停所有 GPU 命令提交并等待已提交任务完成调度  |
| `saier_studio_handle_memory_pressure(handle, level)` | 响应 `didReceiveMemoryWarning`，触发瓦片压缩与缓存换出 |

---

## 四、Metal 生命周期与 Apple Pencil 240Hz 热路径

- **画布视图**：`UIViewRepresentable` + `MetalCanvasUIView`（`layerClass = CAMetalLayer.self`，`presentsWithTransaction = false`，`contentsScale = window.screen.nativeScale`），由 `CADisplayLink`（`preferredFrameRateRange` 适配 ProMotion 60–120Hz）按需驱动 `saier_studio_render_frame`。
- **渲染顺序红线**：延续 `AGENTS.md` 契约——先 acquire `wgpu::SurfaceTexture` 并绑定 `PresentRenderer::begin_frame()`，再执行 `queue.write_*` 上传与 submit/present；`Occluded` / `Timeout` 绝不调用 `surface.configure()`。
- **线程归属**：每个 `SaierStudioHandle` 严格单线程串行持有（首版 `@MainActor`），重型保存与压缩基于不可变 `DocumentSnapshot` 移出主线程。
- **Apple Pencil 输入**：
  - 区分 `touch.type == .pencil` 与 `.direct`，默认开启防掌触（仅 Pencil 绘画、手指负责手势）；
  - 真实采样遍历 `event.coalescedTouches(for: touch)` 进入笔刷引擎：压感走 `saier_studio_map_pen_pressure`，`altitudeAngle` + `azimuthUnitVector(in:)` 换算为 `tilt_x_deg` / `tilt_y_deg`，Pencil Pro `rollAngle`（iOS 18+ 原生可用）走 `set_pen_roll`；
  - `event.predictedTouches(for: touch)` 仅送入临时覆盖层，不进入真实笔刷历史；
  - 接入 `UIPencilInteraction`（双击切换橡皮/上一工具、Pencil Pro 轻捏唤出快捷工具环）与 `UIHoverGestureRecognizer`（悬停笔刷圆圈预览）。
- **多指手势与防误触**：
  - 双指 Pinch + Rotation + Pan 直接调用 `zoom_at` / `rotate_by` / `pan_by`（只推进 `viewport_revision`，零 JSON 快照重建）；
  - 双指短点撤销、三指短点重做、单指长按吸管放大镜；
  - Pencil 落笔期间抑制手指手势；系统中断或双指手势接管时调用 `pointer_cancel`。
- **后台 GPU 暂停**：监听 `willResignActive` / `didEnterBackground`，立刻结束或取消当前笔触、暂停 `CADisplayLink`、触发恢复快照保存并调用 `set_gpu_suspended(true)` 确保无后台 Metal 提交（防止 iPadOS 强杀）。

---

## 五、内置画廊（3A）、Files 与云同步

**内置画廊必须拥有独立、持久的文档身份。** 当前 Rust 的 `recent_artworks` 默认容量仅 16 且会自动裁剪，`open_cloud_project_snapshot()` 会打开脱离云端路径的副本，两者均不适合作为画廊数据源。

```text
Application Support/Saier/
├── Gallery.sqlite          # UUID、标题、分组、排序、缩略图版本、远端 ID、同步版本、tombstone
├── Artworks/<UUID>.saier   # 主工程 SQLite WAL 容器
├── Recovery/               # 失活/崩溃前恢复快照
└── SyncQueue/              # 离线待同步操作队列
Caches/Saier/Thumbnails/    # 可随时重建的缩略图缓存
```

- **自动保存策略**：放弃仅靠桌面 30s Timer 的策略，改为**笔触提交后防抖保存 + `willResignActive` 强制落盘恢复快照**；画廊列表不常驻多个完整引擎实例。
- **Files 互通**：首版采用**导入副本 / 导出副本**，外部 URL 由 Swift 管理 `startAccessingSecurityScopedResource()` 与 `NSFileCoordinator`；另需针对第三方 File Provider 补齐 `CloudDocumentCoordinator.swift`（当前会把非 ubiquitous 文件归类为 local）。
- **云端账号与同步**：本地 `YunLeFun/ylf`（`YunleApple 0.7.0`）已声明 `platforms: [.iOS(.v16), .macOS(.v13)]`。待办集中在 Saier 自身的 `AuthAnchorProvider`（替换 `NSApp.keyWindow`）、`SecTask` 剥离、独立 iOS OAuth client ID / 回调地址、Associated Domains 与 Keychain namespace；CI 固定远端 `ylf` 修订，避免本地 sibling checkout 漂移。

---

## 六、Jetsam 内存防护与延时录像

- **内存预算**：`TilePool` 当前默认预算为每池 512 MiB 驻留 + 256 MiB 压缩（4096² 全覆盖 RGBA16 单层即 128 MiB）。iPadOS 必须：
  1. 启用 `com.apple.developer.kernel.increased-memory-limit` entitlement；
  2. 增加全进程内存预算与基于物理内存的画布尺寸/图层上限提示；
  3. 监听 `UIApplication.didReceiveMemoryWarningNotification` 调用 `handle_memory_pressure` 压缩/淘汰非活跃瓦片与缩减 GPU atlas。
- **延时录像（Timelapse）**：当前 `crates/saier-timelapse/src/recorder.rs` 虽有有界队列，但已完成 PNG 帧仍持续累积在内存。iPadOS 须改为**分段落盘**，导出时使用 Swift **`AVAssetWriter`**（VideoToolbox 硬件 H.264/HEVC）流式编码，禁用一切 FFmpeg 下载/子进程路径。

---

## 七、触控工作台 UI 规范

遵循 [UI 统一设计规范](./ui-guidelines)（85% 中性灰画布、低饱和克制壳层，避免在画布和色轮周围大面积使用高透毛玻璃）：

- **全屏画布优先**：紧凑单行顶栏 + 侧边悬浮滑条（笔径 / 不透明度 / 吸管 / 撤销重做，支持左右手镜像）+ 按需 Popover（笔刷库 / 色轮 / 图层栈 / 变换选区）。
- **落笔自动让位**：非固定 Popover 在 Pencil 落笔瞬间自动收起；支持专注模式全隐 UI。
- **外设与多任务**：连接妙控键盘时复用 `keymap.rs` 快捷键；适配 Stage Manager 与 Split View 动态尺寸重排。

---

## 八、CI 路由与发布隔离

- **现阶段 CI 保护**：`scripts/ci-detect-changes.py` 已将 `apps/apple-core/` 与 `scripts/build-apple-ffi.sh` 路由至 `macos_native`，将 `apps/ipad/` 与 `scripts/build-ipad.sh` 暂归入 `web_lint`（防止误跑 Web 测试）。
- **M1 新增 `ipad_native` 任务**：在 `ci-detect-changes.py`、`ci.yml`、`rust.yml` 中引入 `ipad_native`：
  - `apps/apple-core/**`、`scripts/build-apple-ffi.sh` → `macos_native` + `ipad_native`
  - `apps/ipad/**`、`scripts/build-ipad.sh` → `ipad_native`
  - `crates/**`（除 `saier-wasm`）、`Cargo.{toml,lock}` → `rust_core` + `macos_native` + `ipad_native` + `windows_native`
- **测试边界清理**：`crates/saier-studio-ffi/src/protocol.rs` 中硬编码读取 macOS `PluginAndComponentViews.swift` 的源码断言应迁回对应平台测试，Rust 侧保留纯 JSON / ABI 契约测试。
- **发布流分离**：桌面继续保留 `studio-v*`（DMG / ZIP / 自动更新）；iPadOS 建立独立的 Archive / TestFlight / App Store 工作流，共享主版本号，独立管理 build number 与签名。

---

## 九、里程碑（M0–M4）

| 阶段   | 目标                               | 核心验收标准                                                                                                                                                                                      |
| ------ | ---------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **M0** | 架构定稿与基础隐患修复             | 落盘本文件与 ADR D22；完成 Apple `cfg`、头文件同步与校验测试、macOS 静态链接与 `otool -L` 白名单、CI 路径保护                                                                                     |
| **M1** | 真机垂直验证闭环                   | `SaierStudioFFI.xcframework` + `apps/ipad` XcodeGen；**iPad 真机 Metal 首帧 → Pencil 压感绘画 → 本地 `Gallery.sqlite` + `<UUID>.saier` 保存 → 杀进程恢复 → Files 导出 → macOS 打开同一 `.saier`** |
| **M2** | `apps/apple-core` 抽离与热路径打磨 | 抽离 `SaierEngine` / `SaierAppleCore` / `SaierCloud` 且 `SaierMacTests` 全绿零回归；补齐防掌触、多指手势、悬停与桶滚                                                                              |
| **M3** | iPad 触控工作台 MVP                | 完整笔刷/颜色/图层 Popover、后台 GPU 暂停/恢复、Jetsam 内存预算与告警回收、Magic Keyboard 与 Stage Manager                                                                                        |
| **M4** | 云同步、延时导出与内测分发         | 接入 `YunleAuth` + iOS OAuth / Associated Domains、离线 `SyncQueue` 双向同步、`recorder.rs` 分段落盘 + `AVAssetWriter` 导出、TestFlight 工作流                                                    |
