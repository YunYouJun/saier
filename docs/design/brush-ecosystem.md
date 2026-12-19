---
title: Brush Studio & Open-Source Marketplace
---

# 笔刷工作室、便携资源包与开源共享生态

> 设计目标：补齐 Web 引擎（`@saier/core`）与原生引擎（`crates/saier-brush`）之间的笔刷能力断层，对标 Procreate Brush Studio / Clip Studio ASSETS / ibisPaint 二维码分享卡的行业上限，并构建**免下载直试、自包含可移植、开源溯源**的笔刷共享与市场体系。

## 1. 跨端单一契约（Brush Preset v2）

TS（`@saier/core`）与 Rust（`crates/saier-brush`）共享 [`schemas/brush-preset.v2.json`](../../schemas/brush-preset.v2.json)：

- **几何与动力学**：`roundness`（圆度 `0.05..1`）、`rotation`（固定旋转）、`angleFollow`（沿笔迹切线旋转）、`scatter` / `scatterAlong`（垂直/切向散布）、`sizeJitter`、`opacityJitter`、`angleJitter`、`hueJitter` / `saturationJitter` / `lightnessJitter`、`seed`（确定性 PRNG 种子）。
- **自定义位图资产**：`tipId` 既可指向内置程序化笔尖（`round-hard` / `flat-bristle` / `charcoal-rough` / `speckle-scatter` 等），也可指向用户上传或导入的 `512×512` 以内灰度位图笔尖（`shape: 'bitmap'`）；`paperTextureId` 同样支持内置或自定义平铺灰度纸纹 + `paperTextureScale`。
- **能力协商（Capability Negotiation）**：每个 preset 可携带 `capabilities`（如 `bitmap-tip`、`dynamics-jitter`、`smudge`、`wet-edge`），Web 端与原生端可据此展示特性徽章并在缺失能力时优雅降级。

## 2. 确定性动力学管线

所有动力学都在 **document space**（ADR D2）运行，严禁 `Math.random()` / `Date.now()`：

- 使用可注入种子的 Mulberry32（TS）与 SplitMix64（Rust）PRNG，在 `beginStroke` 时重置，确保同点位同种子 100% 可复现。
- `SimpleBrushEngine` 与 `SmudgeEngine` 共享同一套切线计算、散布偏移、HSL 色彩抖动与圆度/旋转输出。
- `TiledSurface` 光栅化器对自定义位图笔尖与纸纹统一采用**双线性插值**，放大不糊齿、缩放不闪烁。

## 3. 自包含便携笔刷包（`.saierbrush` / `.saierbrushes`）

对应 [`schemas/brush-package.v1.json`](../../schemas/brush-package.v1.json)，格式标识为 `saier.brush-package.v1`：

- 内联预设列表、引用的灰度位图笔尖与纸纹资产（`raw-gray8-base64` / `png-base64`，尺寸限制 `<= 512×512`，单包资产 `<= 32` 个，总大小 `<= 4 MiB`）、内容摘要（`sha256` / 确定性校验指纹）与作者/开源协议/Remix 来源。
- 支持从第三方开源格式导入：
  - **MyPaint `.myb`**（`parseMyPaintBrushPreset`）
  - **Photoshop `.abr`**（纯 TS 解析 v6/v10 `8BIMsamp` 8-bit 灰度样本，支持 PackBits RLE 解压并自动规范化为 Saier `BrushTip` + `BrushPreset`）
  - **Saier 分享卡片 `.png`**（把完整 `saier.brush-package.v1` JSON 嵌入 PNG `tEXt` chunk `saier-brush-package`，拖入画布或导入对话框即可离线还原含位图笔尖的完整笔刷）

## 4. 防“照骗”的诚实预览（Canonical Preview）

`renderBrushPreview(preset)` 在离屏 `TiledSurface` 上使用**同一条标准 S 形压感轨迹**（起笔轻压 → 饱满中段 → 轻提收腰 → 二次重压 → 柔和出锋）实际光栅化渲染预览图；对 `smudge` 混色笔刷，预先铺设双色渐变底带并走逐 dab 采样混合，确保笔刷选择器与市场卡片所见即所得。

## 5. Brush Studio 与三层分享体系

1. **Brush Studio（定制工作台）**：左侧分「笔尖与形状 / 笔触与动态 / 纸纹与混色 / 信息与分享」四栏，支持图片自动转灰度笔尖与反相；右侧内置基于 `@saier/core` 引擎的实时交互试画板（支持压感、深浅/网格底色切换与顶部 S 形预览条实时联动）。
2. **轻量裂变分享**：
   - **分享卡片 PNG**：生成带 S 形真实笔触、笔尖缩略图、作者、开源协议、核心参数与二维码的卡片图，同时内置 PNG `tEXt` 离线数据包；
   - **Web 即时试画链接（`?tryBrush=...` / `?brush=...`）**：打开网页即可在交互沙盒里直接试画并一键安装，无需先下载客户端。
3. **开源笔刷市场（Open-Source Marketplace）**：
   - Web 的 `BrushMarketplaceProvider` 合并 Git 目录（`site/public/brushes/catalog.json`）和云乐坊统一社区服务。离线时仅显示内置目录。旧浏览器的本地投稿保留在原存储中，不会自动公开或绑定到当前账号。
   - **Remix 溯源**：基于任意市场笔刷二改时自动记录 `remixedFrom`（原笔刷 ID、名称、作者与包摘要），显式遵循 `CC0-1.0` / `CC-BY-4.0` / `CC-BY-SA-4.0` / `MPL-2.0` 等开源协议。

## Web 社区市场部署和验收

[云绘主站](https://saier.yunle.fun/) 由腾讯云 EdgeOne Makers 项目 `yunlefun-saier` 发布。项目绑定 [GitHub 上的 YunYouJun/saier](https://github.com/YunYouJun/saier) 的 `main` 分支，在仓库根目录运行 `pnpm install` 和 `pnpm run generate`，发布目录为 `site/.output/public`。上线时核对 EdgeOne 的 Production 部署记录、提交哈希与自定义域名。Cloudflare Pages 镜像有独立的构建记录。

云绘静态站点直接请求 `POST https://api.yunle.fun/v1/storage/brush-market`。市场代码位于 YunLeFun/api 的 `services/storage/src/brush-market.ts`。生产发布和回退见该仓库的 `services/storage/README.md`。个人云存储权限与公共市场权限分离，公开投稿不会暴露个人笔刷库。

- 浏览可匿名。写入使用云乐坊平台令牌，由服务端校验用户和应用，发布时通过 UserInfo 确认署名。作者作品按随机公开 ID 聚合。
- 每个账号最多保有 100 个投稿，单个包不超过 4 MiB。更新覆盖当前版本，版本冲突返回 409。撤下会删除投稿和互动记录并排队回收对象。安装按已登录账号与投稿去重。
- 审核员通过「举报与下架」隐藏或恢复，恢复时清除举报。服务不可用时仅显示内置目录，不会将本地数据自动公开。

### 受管账号验收

通过 YunLeFun/admin 的 `scripts/test-accounts.mjs run --login-mode=oidc` 向 `tsx e2e/market-release.ts <action> <YYYYMMDD-runid> --live` 传入单个已获授权的生产测试身份。每轮使用唯一标记。脚本通过真实登录表单操作，关闭浏览器后不保存会话。仅在上线前验证本地静态产物时使用 `--candidate`，它在登录完成后为隔离浏览器提供本地构建的首页和 Nuxt 资源，认证、回调、市场和云存储仍使用线上服务。

1. A 执行 `publish`，然后 `update`。
2. B 执行 `reader`，验证无撤下权限、收藏、点赞、安装和重新打开后的状态。仅有一个账号时 `owner-install` 可检查作者自己的安装流程，不覆盖跨账号隔离。
3. A 执行 `remove`，B 执行 `absent`。即使中途失败也要撤下本轮测试投稿。
