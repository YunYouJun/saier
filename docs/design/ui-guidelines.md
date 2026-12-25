---
title: UI Design Guidelines
---

# UI 统一设计规范

本页统一云绘工作台的 DOM 界面与交互约定，适用于桌面端、移动端及复用这些界面的平台壳。新增或修改工具栏、面板、菜单等界面时，遵循本页；跨组件的通用规则也维护在这里。

UI 与绘画引擎的职责边界见 [D7 · UI 分层](./decisions#d7)。本页中的尺寸使用 CSS 像素，不随画布缩放或 DPR 换算。

## YunLeFun Editor 分类

云绘采用云乐坊 Design 的 **Editor · 复杂操作界面** 分类。它与消费端共享品牌色和语义状态，但使用独立的中性面板、系统字体与紧凑密度。浅色银灰、深色石墨灰；macOS 风格体现在清晰的工具层次、细分隔线、紧凑属性行和柔和中性阴影。

上游源文件是 `YunLeFun/design` 的 `packages/ui/styles/editor.css`，规范见其 `packages/guide/editor.md`。发布前由本仓库 `packages/vue/styles/ylf-editor.css` 暂存相同 CSS，`tokens.css` 与 `theme.css` 映射到现有 `--saier-*` 接口。更新时同步两个文件；不能通过改变消费端全局圆角来调整 Editor。正式包入口为 `@yunlefun/ui/editor.css`，当前尚未发布。

- 属性值采用等宽数字，标签 / 值 / 单位对齐；坐标与尺寸成组。
- 图层行保持紧凑，长名称截断并提供完整 title，选中以浅蓝色底表达。
- 文件选择使用 `PainterFileInput` 保留原生 input 行为，外观统一；`editor-form.css` 仅对 `.saier-editor-form` 生效。
- 常用导出操作并排排列；高级素材与 AI 配置按需展开，错误与计费结果持续可见。
- 字体使用系统 UI 字体；画布和导出图像不受主题影响。

## 跨端专业界面准则（Apple Pro Apps 基座 + Visual Studio 工程红线 + 平台壳层适配） {#cross-platform-charter}

云绘面向 macOS、Windows、Linux 与 Web 多端运行，采用「**核心工作台约 85% 统一规范 + 平台壳层约 15% 原生习惯适配**」的混合架构：

### 1. 视觉与布局基座（对齐 Apple HIG & Pro Apps 范式）

- **材质克制与内容退让（Deference）**：严禁在主画布、色轮或图层检查器区域大面积使用透色 Mica / Acrylic / Liquid Glass 材质。半透明/浮层材质仅限悬浮工具条与弹出浮窗，工作台底座坚持极低饱和度的中性银灰（亮色）与石墨灰（暗色），避免背景偏色干扰色感判断。
- **亮色物理层级**：亮色模式严格遵守 `抬起控件 (#ffffff + 1px 细描边与微投影) > 面板底板 (#f2f3f5) > 窗口导航条 (#e8e9ec) > 画布外围托底 (#d4d5d9)` 与凹陷输入/滑块轨道 (`well_bg`) 的明暗秩序，保证亮色与暗色同样具备清晰的触感边界。
- **经典三栏与停靠/浮动双模工作台**：遵循「左侧工具条 + 左停靠栏（色轮在上、笔刷在下）+ 中间主画布 + 右停靠栏（导航器在上、图层在下）」的 SAI2 经典三栏结构，**严禁将色轮、笔刷、图层折叠为单一互斥 Tab 检查器**；四大核心面板由 Rust `WorkspaceLayout` 统一驱动，双桌面端（macOS 原生壳与 Windows/Linux `egui` 壳）共享同一份布局预设（`SAI2 Classic` / `CSP Dual Left` / `Left-Handed` / `Minimal Focus`）、自定义工作区、分栏宽度/上下比例与单面板「停靠 ↔ 浮动（macOS 原生非激活 `NSPanel` / 跨平台 `egui::Window`）」状态。笔刷、图层与变换属性优先在常驻面板内实时生效，减少打断创作流的模态弹窗。
- **全局命令暴露**：所有核心命令完整暴露在菜单栏与快捷键体系中，确保键盘与菜单树双向可达。

### 2. 工程治理红线（吸收 Visual Studio UX Guidelines）

- **颜色与字体服务化（零硬编码）**：控件背景、文本、边框、分割线与状态色（`danger` / `success` / `warning` / `recording`）必须从 `ThemeSpec` / `ThemePalette`（原生端）或 `--saier-color-*`（Web 端）语义变量获取，禁止在业务渲染代码里写死状态或面板 RGB。桌面端边框收敛为 4 级不透明语义层级：`divider`（面板缝隙、工具栏分隔线、Win32 DWM 窗口边框）、`border_subtle`（非交互卡片/凹槽/色板框/预览框）、`border_control` / `border_control_hover`（按钮/标签页/输入框/浮层静态与悬停描边）与 `border_focus`（`accent` 激活态）；原生 GPU Swapchain 清屏底色必须跟随当前主题 `panel_bg`，防止 `egui` `Panel` 1 px `outer_margin` 缝隙透出深色底色。
- **高密度与多倍 DPI 缩放纪律**：在 96 DPI 基准下，模态弹窗与浮层总高度不得超过 `700px`（默认上限 `680px`），主体内容必须包裹在纵向 `ScrollArea` 内，保证在 Windows 125% / 150% / 200% / 250% DPI 与 macOS Retina 2x 下内容不裁切、不溢出。
- **图标视觉语言词典**：`ui_icons.rs` 与 Web 图标遵守「单图标最多组合 1–2 个图形隐喻、禁止在图标内嵌文字、统一 16px 视觉重心与线宽」原则。
- **明确交互反模式**：
  - 禁止对非超链接的普通文本或标题加下划线；
  - 禁止使用「点击这里 / 了解更多」等无信息量的泛化文案，链接与按钮须直述动作或目标；
  - 禁止将影响全局持久模式的开关隐藏在单次执行命令按钮下方。

### 3. 平台壳层适配矩阵（约 15% 平台原生层）

| 维度               | macOS (Apple HIG)                                                                                    | Windows / Linux                                                   | Web / 触控端                           |
| ------------------ | ---------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------- | -------------------------------------- |
| **菜单栏形态**     | 接入系统原生 `NSApp.mainMenu`（含应用菜单 `⌘,` / `⌘Q`、原生 Window/Help 搜索），隐藏窗口内自绘菜单条 | 保留窗口顶部菜单栏，支持 `Alt` 显示助记键提示并按字母直达一级菜单 | 工具栏与菜单触发器自适应视口与触控密度 |
| **窗口外观**       | 同步 `NSAppearance`（Aqua / DarkAqua）与透明标题栏背景着色                                           | Win32 DWM 同步暗色模式、圆角、标题栏与边框着色                    | 跟随浏览器 `color-scheme` 与主题变量   |
| **快捷键字标**     | `⌘ / ⌥ / ⇧`（如 `⌘Z`、`⌘,`）                                                                         | `Ctrl / Alt / Shift`（如 `Ctrl+Z`）                               | 与宿主系统一致                         |
| **字体栈**         | SF Pro / SF Mono / 苹方                                                                              | Segoe UI Variable / Cascadia Mono / 微软雅黑                      | 系统 UI 字体栈                         |
| **对话框按钮顺序** | **确认/主按钮居右**（取消在其左侧，破坏性操作隔离居左）                                              | **确认/主按钮居左**（取消在其右侧，破坏性操作在主/取消之间）      | 遵循宿主桌面习惯                       |

## 基础约定

- **主题**：颜色、边框与阴影复用 `site/app/assets/theme.css` 中的 `--saier-color-*` / `--saier-shadow-*` 语义变量；共享 Vue 控件沿用这些变量，并保留独立使用时的回退值。
- **控件**：优先复用 `packages/vue/components/` 中的滑块、工具切换器等基础控件；同一行为在桌面与移动端采用一致的状态语义。
- **交互**：装饰效果不阻挡点击、触摸或滚动；保留键盘操作、可访问名称与可见焦点。

## 密度 token 与共享组件

尺寸、间距和字阶的唯一来源是 `packages/vue/styles/tokens.css`，宿主通过 `@saier/vue/styles/tokens.css` 引入；共享控件也直接引入该文件，保持在示例与独立应用中可用。主题颜色仍由宿主 `theme.css` 提供，品牌六色沿用 `brand.css`，不在控件内另造调色板。

| 类别   | Token                                                                          | 默认桌面值        |
| ------ | ------------------------------------------------------------------------------ | ----------------- |
| 间距   | `--saier-space-1` 至 `--saier-space-4`                                         | 4 / 8 / 12 / 16px |
| 图标   | `--saier-icon-size`                                                            | 16px              |
| 按钮   | `--saier-control-size-sm` / `--saier-control-size` / `--saier-control-size-lg` | 24 / 28 / 40px    |
| 圆角   | `--saier-radius-control` / `--saier-radius-panel`                              | 5 / 10px          |
| 面板   | `--saier-panel-width` / `--saier-panel-header-height`                          | 272 / 32px        |
| 顶部行 | `--saier-chrome-row-height`                                                    | 32px              |
| 文字   | `--saier-font-size-caption` / `--saier-font-size-control`                      | 11 / 12px         |

`pointer: coarse` 下按钮、标题栏和滑块命中区域自动增大。修改整体密度时调整 token，业务组件只保留必要的布局规则，不再重复按钮的 hover / selected / disabled / focus 样式。

- **`PainterIconButton`**：原生按钮，提供可访问名称、三种尺寸和状态样式。默认保持原有 40px，工具栏显式用 `md`，面板操作用 `sm`。
- **`PainterButton`**：统一文本按钮原语，支持 `default` / `primary` / `danger` / `ghost` 语义变体、`sm` / `md` 尺寸、`icon` 与 `loading` 状态，全部基于 `--saier-*` 语义 token。
- **`PainterDialog`**：统一模态对话框原语，内置 `role="dialog"` / `aria-modal`、`Escape` 关闭、遮罩点击、焦点进入与关闭恢复、固定头部与底部、可滚动主体（上限 `--saier-dialog-max-height`）及 `sm` / `md` / `lg` / `xl` 宽度档位；默认 `teleport=false` 兼容独立挂载与单元测试。
- **`PainterToolbar` + `PainterToolbarButton`**：组合 Reka Toolbar 的方向键导航及禁用项跳过；通过 `as-child` 复用图标按钮，不嵌套原生按钮。分隔线统一使用 `painter-toolbar__separator`。
- **`PainterPanelHeader`**：标题与 `actions` 插槽。桌面壳的 `panel-actions` 插槽承载图层 / 导航操作，内部面板用 `showHeader=false` 避免重复标题；独立组件与移动布局保留自身标题。
- **`PainterSlider`**：`panel` 为上下两行，`compact` 用于工具栏，`row` 用于面板内的「标签 / 滑块 / 数值」对齐布局。
- **`PainterDisclosure`**：原生 `details/summary`，折叠时保留内容与参数状态。画笔动态默认折叠；混色笔刷的颜色混合设置按需展示。

统一层级（z-index）同样维护在 `packages/vue/styles/tokens.css`：`--saier-z-canvas-overlay (10)` → `--saier-z-panels (20)` → `--saier-z-replay (30)` → `--saier-z-sheet (50)` → `--saier-z-dialog (70)` → `--saier-z-popover (80)` → `--saier-z-notice (90)`。

工作台默认显示画笔、颜色、图层、导航；诊断和 RGB 数值滑块通过窗口菜单按需开启。选中项使用少量强调色，常规面板标题、动作按钮不添加常驻彩色底或多层边框。

## 横向滚动的边缘渐变 {#scroll-edge-fade}

### 目的与适用场景

单行工具栏、标签栏或紧凑选项列表存在横向溢出时，用边缘渐变提示该方向还有内容。渐变跟随实际可滚动范围，不作为常驻装饰。

当前工作台采用从左到右的排列，以**右侧渐变**作为默认规则；不额外添加左侧渐变。该规则用于 DOM 控件区域，不用于画布、图片预览或导出内容。

### 状态规则

| 状态                                   | 右侧渐变                   |
| -------------------------------------- | -------------------------- |
| 内容完全可见，无横向溢出               | 隐藏                       |
| 位于起点或中间，右侧仍有隐藏内容       | 显示                       |
| 已滚到最右侧                           | 隐藏                       |
| 从最右侧向左滚动，右侧重新出现隐藏内容 | 恢复显示                   |
| 容器宽度、控件宽度或布局发生变化       | 根据新的可滚动范围重新计算 |

对当前从左到右的滚动容器，显示条件统一为：

```ts
const canScrollRight = element.scrollWidth - element.clientWidth - element.scrollLeft > 1
```

`1px` 是滚动边界的舍入容差，避免到达末端后残留渐变。

### 视觉规则

- 渐变区域从容器右边缘向内延伸 **32px**，由完全可见平滑过渡至透明；其余区域保持不透明。
- 使用 CSS `mask-image`，让内容自然融入容器后方的界面背景；浅色与深色主题使用同一份规则。
- 默认不添加切换动画，不改变工具排列、内容宽度或点击区域，也不修改原有滚动条策略。

```css
.scroll-region.can-scroll-right {
  mask-image: linear-gradient(to right, #000 calc(100% - 32px), transparent);
}
```

这里的 `#000` 表示遮罩的不透明端，不是界面的背景色。无隐藏内容时移除状态类，恢复完整显示。

### 实现与复用

1. 将状态监听和遮罩绑定到**实际发生滚动的元素**，而不是外围布局容器；嵌套容器尤其需要确认 `scrollLeft` 的变化位置。
2. 初次挂载时计算状态；滚动监听使用 passive 模式；通过 `ResizeObserver` 观察滚动容器及其内容的尺寸变化。语言切换、控件展开和窗口缩放后也应保持状态准确。
3. 桌面 / 移动布局切换或区域重新挂载时，绑定新元素；卸载时清理事件与观察器。如果动态替换内容根元素，也需要更新观察对象。
4. 渐变只提供视觉提示，不承担交互语义。保持原有焦点顺序、键盘滚动和触摸滑动，确保滚动至末端后最后一个控件完整可见、可操作。

当前参考实现：

- `packages/vue/composables/useScrollEdgeFade.ts`：共享的只读右侧可滚动状态 composable，监听容器及直接子元素的尺寸变化与 passive 滚动事件，并自动清理监听。
- `site/app/composables/useToolbarScrollFade.ts`：直接复用并重导出 `useScrollEdgeFade` 保持向后兼容。
- `site/app/components/SitePainterApplication.vue`：共享工具栏容器 `.site-painter-toolbar-stack` 绑定状态并应用遮罩，供桌面端与移动端复用。
- `site/app/components/SiteWorkspaceTabs.vue` 与 `packages/vue/components/BrushPresetPicker.vue`：均已迁移至 `useScrollEdgeFade`，统一使用右侧动态 32px 边缘渐变。

### 验收标准

- 窄容器下，起点和中间有右侧渐变；到达末端后渐变消失，向左回滚后恢复。
- 内容完全可见时不显示渐变；缩窄 / 扩宽容器、切换语言或展开控件后，状态随尺寸正确更新。
- 桌面端与移动端切换后，渐变绑定到当前可见的滚动容器。
- 浅色与深色主题下边缘自然淡出；点击、触摸滑动、键盘导航与末端控件访问保持可用。
- 在运行当前源码的浏览器页面验证实际布局与滚动行为，避免使用旧构建判断效果。
