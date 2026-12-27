# 制品工坊 · Saier

[制品工坊](https://saier.yunle.fun/merch/) 是独立的 Vue + Vite 单页应用，适合在电脑、平板和手机上把已有插画排成印刷稿。浏览器本地处理图片，使用时无需账号、Nuxt 服务或 PixiJS。页面刷新后不会保留设计，离开前请导出文件。

## 开发与构建

在仓库根目录执行以下命令。开发和构建直接读取两个工作区包的源码，无需预先构建画板。

```bash
pnpm install
pnpm dev:merch        # http://localhost:5176/
pnpm typecheck:merch
pnpm test:merch       # 首次使用先执行 pnpm exec playwright install chromium
pnpm build:merch
pnpm preview:merch
```

将 `apps/merch/dist/` 的内容放入独立静态站点或子目录，通过 HTTP(S) 访问。产物使用相对路径，保留 `assets/` 目录。要对部署后的工坊运行相同的端到端测试，可设置 `SAIER_MERCH_E2E_URL` 为以斜杠结尾的站点地址。

Saier 主站通过 Nuxt 的静态资源构建钩子发布工坊。从根目录运行 `pnpm generate` 或直接执行 `pnpm -C site run generate` 都会将工坊放到当前发布目录下的 `merch/`，资源路径以 `/merch/` 开头。EdgeOne 的发布目录为 `site/.output/public`，Cloudflare Pages 模式下为 `site/dist`。主站的 Service Worker 不预缓存工坊文件，也不会将该路径回退到画板。Capacitor 客户端打包时跳过该目录。

## 界面外观

点按导入按钮旁的「外观」（手机上为半明半暗的圆形图标），可选择跟随系统、浅色或深色，并单独开关「亚克力毛玻璃」。浏览器只在本机记住这两项偏好。选择主题会同步改变 3D 样机背景，样机图保存当前视图。切换界面材质不会改变设计、撤销记录或导出文件。

毛玻璃默认用于浮动工具栏、菜单和提示窗。画布与属性面板保留实色底。浏览器不支持背景模糊，或系统要求减少透明度、提高对比度或强制使用系统颜色时，工坊自动改用纯色。系统限制解除后恢复原有选择。

## 尺寸对比

在「平面设计」或「3D 样机」旁选择「尺寸对比」，将制品与一元硬币或银行卡按相同比例并排显示。可继续换模板、改尺寸或调整图片，按 Esc 返回之前的视图。参照物只在预览中显示，切换时不会写入撤销记录，也不会改变导出文件。

对比采用去掉出血后的毫米尺寸，独立于画布缩放与导出 DPI。展开书封计算两页和书脊的总宽，异形亚克力以虚线标明规格框。屏幕会自动缩放以容纳两个物体，不能直接在屏幕上用尺量取实物尺寸。

一元硬币按[中国人民银行公告〔2019〕第 4 号](https://www.pbc.gov.cn/rmyh/2019rmb/RMB2019.pdf#page=2)区分 2019 版（直径 22.25 mm）和 1999 版（直径 25 mm）。银行卡采用 [ISO/IEC 7810 ID-1](https://www.iso.org/obp/ui?_escaped_fragment_=iso%3Astd%3Aiso-iec%3A7810%3Aed-3%3Av1%3Aen) 标称尺寸 85.60 × 53.98 mm。两类参照物都使用简化示意图。

## 工作流程

1. 从徽章、亚克力、纸品票根和本子印刷中选择模板。切换模板会保留已导入的图片，按新尺寸重新构图。
2. 选择、拖入或粘贴 PNG、JPEG 或 WebP。导入成功后开启新的撤销记录，最多保留 40 步。快捷键支持 Ctrl / Cmd + O、Ctrl / Cmd + Z 和 Ctrl / Cmd + Shift + Z。
3. 在画布上拖动图片，双指捏合缩放图片。方向键移动一个印刷像素，按住 Shift 移动十个。滚轮或画布下方的倍率控件只改变视图。按住 Shift 拖动可平移视图。
4. 按制作方要求调整成品尺寸、出血、安全边距和 DPI。展开书封按两倍单页宽度加书脊计算。亚克力模板可从透明图片生成刀模参考，轮廓会合并孤立区域，完全不透明或空白的画面会回退到模板轮廓。
5. 切换到 3D 样机可旋转视角、查看材质和模拟校色。此功能按需加载 WebGL2，在不支持的设备上仍可使用平面编辑和导出。

| 导出项       | 用途                                                   |
| ------------ | ------------------------------------------------------ |
| 印刷稿 PNG   | 完整矩形，包含出血，排除参考线和遮罩                   |
| 成品图 PNG   | 去除出血，按成品轮廓裁切，保留轮廓外透明区域和挂孔     |
| 校对图 PNG   | 包含当前打开的参考线和遮罩                             |
| 模板线稿 SVG | 毫米画幅，包含全部模板线和已启用的自动刀模，不嵌入图片 |
| 样机图 PNG   | 当前 3D 视角和材质效果                                 |

三种平面 PNG 写入所选 DPI 的 `pHYs` 信息。为避免浏览器内存耗尽，单边最多 8192 px，总计不超过 33,554,432 像素。超限时会提示调整，实际可用上限还取决于设备。选择保留透明背景可避免填充白底。文件使用 RGB 色彩，刀模线、工艺效果和模拟校色仅供参考，送印前请与制作方核对尺寸、色彩和加工要求。

## 示例插画

小云由云游君委托 [Ai_Floverse](https://twitter.com/Ai_Floverse) 绘制。工坊随站点打包 [YunYouJun/yun](https://github.com/YunYouJun/yun) 中的三张原图，遵循原仓库的 [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/deed.zh) 许可。商用制品请换用已获授权的图片。

- 徽章、明信片、相卡和本子单页等使用[云游君头像](./src/assets/yun-good-with-bg.jpg)。
- 亚克力挂件使用透明的[小云点赞](./src/assets/yun-good-alpha-compressed.png)。
- 立牌、长条票根和展开书封使用透明的[小云全身立绘](./src/assets/yun-alpha-compressed.webp)。展开书封将人物放在书脊右侧。

## 代码边界

- [@saier/print](../../packages/print/README.md) 提供模板、毫米与像素换算、排版、刀模和 PNG 分辨率信息。小程序可直接复用这里的纯计算与绘图接口。
- [@saier/print-web](../../packages/print-web/README.md) 提供 WebGL2 样机。工坊复用仓库的界面密度变量，独立维护自己的编辑状态和交互。
- [workshop.ts](./src/workshop.ts) 管理文件、历史和模板切换。[render.ts](./src/render.ts) 连接浏览器画布和模板几何。[output.ts](./src/output.ts) 负责 Web 下载。
- Saier 主站保留原有制品新建、画布叠加、项目读写和样机入口，共用模板数据。
