# 云打样 · YunMerch (Windows Native WinUI 3 + DX12)

独立的 **云打样 (YunMerch)** Windows 11 原生客户端（WinUI 3 / Fluent 2 / DirectX 12 `SwapChainPanel`），与 Apple 端共享同一套 `saier-merch-{core,render,ffi}` Rust 引擎（零反射 `LibraryImport` + NativeAOT `System.Text.Json` 源生成）。

## 架构与功能对齐

- **旗舰三栏 Fluent 2 工作台**：
  - **左侧模板库侧栏**（`Ctrl+B`）：同义词标签搜索 + 4 分类切换 + 28 套内置模板（12 个制品家族行 + 行内规格胶囊 + 组合几何轮廓），底部固定「当前图稿」行与「印前体检健康卡片」。
  - **精简自定义标题栏**：居中 6 模式胶囊切换（`平面 / 实物 / 3D / 摊位 / 对比 / 试玩`），右侧收敛为 `导入`、`✦ AI 操作 (Ctrl+K)`、`导出`、`外观`、`检查器 (Ctrl+I)`。
  - **中央 DX12 `SwapChainPanel` 舞台**：内置 `SwapChainPanelDpiProxy` 补偿高分屏缩放；支持拖拽/滚轮/方向键微调/对比模式垂直拖动调俯角；底部按模式切换上下文悬浮胶囊，顶部 Toast 含 AI 一键撤销。
  - **右侧上下文聚焦检查器**：随模式只展示当前专属参数（毫米规格/6 条参考线开关/材质工艺/光线与高光/DirectWrite 摊位文案/连续俯角/随形轮廓与音效视频开关）。
- **内置小云示例图**：`Assets/DemoArt/` 自动拷贝到输出与发布目录，缺省状态下与 Web / Apple 端一致。
- **AI 操作助手（`Ctrl+K`）**：零反射 NativeAOT 安全的离线中英文意图规划器（覆盖 28 套模板与摇摇乐在内的互动动作指令），可选 DeepSeek / OpenAI 兼容云端模型（配置存于 `%LOCALAPPDATA%\SaierMerch\ai-config.json`）。
- **全量导出**：印刷/成品/校对 PNG（含印前门控弹窗）、模板线稿 SVG、3D 样机图 PNG、同人摊位展示图 PNG、6 秒 H.264 MP4（可选 48 kHz AAC 音效）、`.saiermerch` 工程打开与保存。

## 在 Windows 上运行与打包

```powershell
# 开发启动（先构建 saier_merch_ffi.dll，再编译并运行 WinUI 3 客户端）
pnpm merch:win:run

# 发布便携包（Release + Self-Contained + ZIP）
pnpm merch:win:bundle

# 完整发布（Release + Self-Contained + ZIP + NSIS 安装包，含 .saiermerch 文件关联）
pnpm merch:win:release
```

产物位于 `dist/YunMerch-windows-x86_64.zip` 与 `dist/YunMerch-windows-x86_64-setup.exe`，可通过 `python scripts/verify-windows-bundle.py --app merch dist/YunMerch-windows-x86_64.zip` 执行静态依赖与完整性校验。
