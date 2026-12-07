# Shared Schemas (`schemas/`)

本目录存放 TypeScript（`packages/*`）与 Rust（`crates/*`）共享的协议、预设与文件格式 Schema，确保 Web 端与原生引擎在数据结构演进时保持单一事实来源。

## 文件清单

- [`mcp-tools.v1.json`](./mcp-tools.v1.json)：Saier Native MCP Server v1 工具原语的输入参数契约。
- [`brush-preset.v2.json`](./brush-preset.v2.json)：跨端共享的笔刷预设 v2 契约（动力学、自定义位图笔尖/纸纹、混色参数与开源署名元数据）。
- [`brush-package.v1.json`](./brush-package.v1.json)：自包含的 `.saierbrush` / `.saierbrushes` 便携笔刷资源包格式契约（含灰度资产、确定性预览与完整性摘要）。
- [`blender-bridge.v1.json`](./blender-bridge.v1.json)：Blender 5.2 LTS 实时桥接插件与 Saier Studio 之间通信的数据契约。
- [`app-release-manifest.v1.json`](./app-release-manifest.v1.json)：跨端桌面客户端分发清单 v1 契约（由 `release-meta` 分支承载，供落地页下载指引与桌面客户端检查更新统一消费）。
