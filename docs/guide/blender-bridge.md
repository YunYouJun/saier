---
title: Blender 5.2 实时桥接指南
---

# Blender 5.2 实时桥接指南

**Saier Studio Bridge** 是云绘官方提供的纯 Python 标准库 Blender 扩展，通过本地 `http://127.0.0.1:47392` 端口实现 Blender 与 Saier Studio 的双向实时联动，用于白模参考、建筑/角色透视校准以及双向贴图回拉。

## 一、获取与安装扩展

1. **下载预打包扩展**：前往 [客户端下载页](/guide/download) 下载 `saier-studio-blender-bridge.zip`（或从源码根目录运行 `pnpm blender:package` 生成 `dist/saier-studio-blender-bridge.zip`）。
2. **在 Blender（`4.5 LTS` / `5.2 LTS` / `5.3+`）中安装**：
   - 打开 **Edit → Preferences → Get Extensions**；
   - 点击右上角下拉菜单 → **Install from Disk...**；
   - 选择 `saier-studio-blender-bridge.zip`。
3. 在 **3D Viewport** 中按 `N` 键展开侧边栏，切换到 **Saier** 标签页。

---

## 二、核心联动能力

- **实时视口与渲染通道同步（Blender → Saier）**：
  - 一键或防抖自动截取 OpenGL Viewport / Scene Render（`shaded` 素模阴影 + 可选 Freestyle 线稿通道，自动将白底转为透明）。
  - 在 Saier Studio 中原地更新专用的 `SemanticRole::Reference` 参考图层，不打乱原有绘画图层栈与撤销历史。
- **1 / 2 / 3 点透视尺自动对齐**：
  - 自动读取 Blender 当前相机或视口的焦距、传感器尺寸与世界空间旋转矩阵，将 Saier 透视尺的地平线与灭点 1:1 对齐至 3D 场景。
- **双向图层回拉（Saier → Blender）**：
  - 将 Saier 中的合成画布或当前激活图层反向拉回 Blender，作为 **Camera Background（相机背景图）**、**Camera-aligned Reference Plane（相机对齐参考面）** 或 **Camera-Projected Material（相机投影材质）**。

更多协议与设计细节见 [3D Reference & Blender Bridge](/design/3d-reference-and-blender)。
