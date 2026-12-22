---
title: Blender 联动与 3D 烫金样机指南
---

# Blender 联动与 3D 烫金样机指南

为保持 **Saier Studio** 主安装包轻量（约 9 MB，无内置重型 3D 引擎），所有 3D 白模参考、透视对齐与实体周边烫金样机预览均交由本地 **Blender** 驱动。

---

## 一、一键准备 Blender（自动复用本机已有安装）

- **自动检测复用**：若电脑已安装 Blender（系统目录、`PATH`、托管目录或手动指定路径），Saier Studio 会直接调用，**不会重复下载**。
- **一键下载安装最新 LTS（免管理员权限）**：
  - 入口：内置插件卡片 **「一键下载安装 Blender LTS」**，或 **设置 → 按需组件 / Blender 3D 桥接**。
  - 分平台追踪最新官方 LTS 补丁（Apple Silicon macOS / Windows x64 & ARM64 / Linux x64 自动追踪 **`Blender 5.2 LTS`**；Intel macOS 自动追踪 **`Blender 4.5 LTS`**）。
  - 支持官方多镜像回退（`ftp.nluug.nl` / `mirrors.ocf.berkeley.edu` / `mirrors.aliyun.com`）与 `.sha256` 完整性校验，安装完成后自动挂载 `saier_studio_bridge` 扩展。
- **手动安装桥接扩展（可选）**：从[下载页](/guide/download)获取 `saier-studio-blender-bridge.zip`（或运行 `pnpm blender:package`），在 Blender 打开 **Edit → Preferences → Get Extensions → Install from Disk...** 即可。

---

## 二、3D 印刷样机与烫金预览（`studio-v0.5.5+`）

内置插件 **`3D 印刷样机与烫金预览 (Blender)`** 可将 2D 画稿一键渲染为带物理金属反光与折痕光影的实体周边展示图、视频或 3D 模型。

- **入口**：菜单栏 **滤镜 → 扩展与线稿动作** 或 **设置 → 扩展插件** 卡片。

### 3 步快速出片

1. **一键建层**：点击 **「一键建立正反面+烫金层组」**（单步可撤销），创建以下标准图层：

| 图层名称                    | 默认状态 | 用途说明                                                                   |
| :-------------------------- | :------- | :------------------------------------------------------------------------- |
| `正面画面 (Mockup Front)`   | 显示     | 绘制正面主画面（其他可见 2D 层也会一并合成到正面）                         |
| `背面画面 (Mockup Back)`    | 隐藏     | 绘制背面画面，背面 UV 自动水平镜像，确保翻面后文字正向可读                 |
| `烫金工艺 (Foil Mask)`      | 显示     | 按 Alpha 区域渲染金属反光与微压凹；亦可用 `正面烫金` / `背面烫金` 显式区分 |
| `局部UV亮膜 (Spot UV Mask)` | 显示     | 按 Alpha 区域渲染高光清漆亮膜（`Coat Weight`）                             |

2. **选择样机与工艺**：点击 **「Blender 渲染 3D 样机」**，按需调整：
   - **样机模板**：`双面对折折页` / `双面明信片/小卡` / `亚克力立牌`
   - **金属工艺**：`烫金` / `烫银` / `玫瑰金` / `镭射幻彩`（可指定通用烫金层归属面）
   - **纸张材质**：`哑粉艺术纸` / `棉纹特种纸` / `光面铜版纸`
   - **其他参数**：折页角度、长边分辨率、视频时长及「缺少 Blender 时自动下载安装 LTS」开关。
3. **选择输出形式并查看成品**：
   - **翻面旋转展示视频 (`.mp4`)**：Blender 内置 FFmpeg 输出 H.264 展示视频（正反翻面 + 高光扫过）。
   - **高清静帧预览 (`.png`)**：快速单帧棚拍预览。
   - **交互 3D 模型 (`.usdz`)**：打包贴图导出，在 macOS 上按空格即可通过 Quick Look 60fps 拖拽旋转查看。
   - **生成并在 Blender 中打开 (`.blend`)**：保留完整灯光与材质节点，方便进一步摆拍多件周边合集。

渲染完成后会自动在 Finder / 资源管理器中定位输出文件（或直接打开 Blender）。

---

## 三、双向实时桥接（`127.0.0.1:47392`）

在 Blender 3D 视口按 `N` 打开 **Saier** 侧栏，配合 **启动 Blender 实时联动** 使用：

- **Blender → Saier 实时通道同步**：一键或防抖推送 `Shaded` / `LineArt`（自动白底转透明）/ `Depth` / `Shadow & AO` / `Emission` / Holdout 分集合通道，原地更新参考层不破坏 Undo 历史。
- **1 / 2 / 3 点透视尺对齐**：自动读取相机焦距、传感器尺寸与旋转矩阵，1:1 对齐 Saier 地平线与灭点。
- **Saier → Blender 双向回拉**：将 2D 作品拉回 Blender 作为透明参考卡片（支持调景深锁视觉尺度与剪影投影）、相机背景或投影材质。

协议契约与架构细节见 [3D Reference & Blender Bridge](/design/3d-reference-and-blender)。
