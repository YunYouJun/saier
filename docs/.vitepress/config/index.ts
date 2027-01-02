import type { DefaultTheme } from 'vitepress'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { transformerTwoslash } from '@shikijs/vitepress-twoslash'
import { getVitepressConfig } from '@yunyoujun/docs'
import { defineConfig } from 'vitepress'
import { groupIconMdPlugin } from 'vitepress-plugin-group-icons'
import packageJson from '../../../package.json' with { type: 'json' }
import { appIcon } from '../../../site/app/constants/brand.ts'

const { version } = packageJson
const here = dirname(fileURLToPath(import.meta.url))

const GUIDES_ZH: DefaultTheme.NavItemWithLink[] = [
  { text: '什么是云绘 / Saier？', link: '/guide/what-is' },
  { text: '主流绘画软件对比', link: '/guide/comparisons' },
  { text: '客户端下载 (Saier Studio)', link: '/guide/download' },
  { text: 'Saier Studio 桌面端指南', link: '/guide/studio-guide' },
  { text: 'MCP AI 协绘接入指南', link: '/guide/mcp-agent' },
  { text: 'Blender 联动与 3D 样机', link: '/guide/blender-bridge' },
  { text: '制品工坊', link: 'https://saier.yunle.fun/merch/' },
  { text: '特色功能与亮点', link: '/guide/features' },
  { text: '自定义笔刷', link: '/guide/custom-brushes' },
  { text: '笔迹录制与回放', link: '/guide/stroke-recording' },
]

const DEVELOPERS_ZH: DefaultTheme.NavItemWithLink[] = [
  { text: '快速上手（SDK & 源码）', link: '/guide/getting-started' },
  { text: '本地 OAuth 2.1 联调', link: '/guide/local-sso-development' },
  { text: 'Core 接口契约', link: '/design/interfaces' },
  { text: '跨平台发布规范', link: '/design/release-engineering' },
]

const GUIDES_EN: DefaultTheme.NavItemWithLink[] = [
  { text: 'What is Saier?', link: '/en/guide/what-is' },
  { text: 'Software Comparisons', link: '/en/guide/comparisons' },
  { text: 'Download Saier Studio', link: '/en/guide/download' },
  { text: 'Saier Studio Desktop Guide', link: '/en/guide/studio-guide' },
  { text: 'MCP AI Collaboration Guide', link: '/en/guide/mcp-agent' },
  { text: 'Blender Bridge & 3D Mockups', link: '/en/guide/blender-bridge' },
  { text: 'Merch Workshop', link: 'https://saier.yunle.fun/merch/' },
  { text: 'Features & Highlights', link: '/en/guide/features' },
  { text: 'Custom Brushes', link: '/en/guide/custom-brushes' },
  { text: 'Stroke Recording & Replay', link: '/en/guide/stroke-recording' },
]

const DEVELOPERS_EN: DefaultTheme.NavItemWithLink[] = [
  { text: 'Getting Started (SDK & Repo)', link: '/en/guide/getting-started' },
  { text: 'Local OAuth 2.1 Development', link: '/en/guide/local-sso-development' },
  { text: 'Core Interfaces', link: '/design/interfaces' },
  { text: 'Release Engineering', link: '/design/release-engineering' },
]

// Engineering / planning docs — the source of truth executing agents follow.
const DESIGN_EN: DefaultTheme.NavItemWithLink[] = [
  { text: 'Overview', link: '/design/' },
  { text: 'Roadmap (P0–P16)', link: '/design/roadmap' },
  { text: 'Core Interfaces', link: '/design/interfaces' },
  { text: 'Decisions (ADR D1–D22)', link: '/design/decisions' },
  { text: 'UI Design Guidelines', link: '/design/ui-guidelines' },
  { text: 'Brand & Color', link: '/design/brand' },
  { text: 'Testing & Determinism', link: '/design/testing' },
  { text: 'Stroke Recording', link: '/design/stroke-recording' },
  { text: 'Image Transform Workflow', link: '/design/image-transform-workflow' },
  { text: 'Watermark Workbench & PSD', link: '/design/watermark-workbench' },
  { text: 'Cloud Rooms', link: '/design/cloud-rooms' },
  { text: 'Native Engine (Rust + MCP)', link: '/design/native-engine' },
  { text: 'Windows Native Studio (WinUI 3)', link: '/design/windows-native' },
  { text: 'iPadOS Native Studio (Metal)', link: '/design/ipad-native' },
  { text: 'Merch Native Studio (Apple & Windows)', link: '/design/merch-native' },
  { text: 'Remote Headless Node (Linux)', link: '/design/remote-headless' },
  { text: 'Studio Pro Roadmap (M5–M13)', link: '/design/studio-pro-roadmap' },
  { text: '3D Reference & Blender Bridge', link: '/design/3d-reference-and-blender' },
  { text: 'Brush Studio & Marketplace', link: '/design/brush-ecosystem' },
  { text: 'Release Engineering', link: '/design/release-engineering' },
  { text: 'Browser Compatibility Matrix', link: '/design/browser-compatibility-matrix' },
  { text: 'Public Beta Checklist', link: '/design/public-beta-checklist' },
  { text: 'YunLeFun Accounts & Client Login', link: '/design/yunlefun-account' },
  { text: 'YunLeFun Test Accounts', link: '/design/test-accounts' },
]

const DESIGN_ZH: DefaultTheme.NavItemWithLink[] = DESIGN_EN.map((item) => {
  if (item.link === '/design/brand')
    return { ...item, text: '品牌与色彩' }
  if (item.link === '/design/studio-pro-roadmap')
    return { ...item, text: 'Studio 专业路线图 (M5–M13)' }
  if (item.link === '/design/yunlefun-account')
    return { ...item, text: '云乐坊统一账号与客户端登录' }
  if (item.link === '/design/merch-native')
    return { ...item, text: '云打样（YunMerch）原生客户端 (Apple & Windows)' }
  if (item.link === '/design/ipad-native')
    return { ...item, text: 'iPadOS 原生工作室 (Metal)' }
  return item
})

// Per-phase task cards executing agents pick up one at a time.
const TASKS_P0: DefaultTheme.NavItemWithLink[] = [
  { text: 'Index', link: '/design/tasks/' },
  { text: 'P0-01 · Audit & pin Pixi', link: '/design/tasks/P0-01-audit-and-pin-pixi' },
  { text: 'P0-02 · Application bootstrap', link: '/design/tasks/P0-02-application-bootstrap-v8' },
  { text: 'P0-03 · Graphics: brush + eraser', link: '/design/tasks/P0-03-graphics-brush-eraser-v8' },
  { text: 'P0-04 · canvas + board + layers', link: '/design/tasks/P0-04-graphics-canvas-board-layers-v8' },
  { text: 'P0-05 · extract / export', link: '/design/tasks/P0-05-extract-export-v8' },
  { text: 'P0-06 · Test foundation', link: '/design/tasks/P0-06-test-foundation' },
  { text: 'P0-07 · Verify examples', link: '/design/tasks/P0-07-verify-examples-and-demos' },
]

const TASKS_P1: DefaultTheme.NavItemWithLink[] = [
  { text: 'P1-01 · Scaffold core + adapter', link: '/design/tasks/P1-01-scaffold-packages' },
  { text: 'P1-02 · Core contracts + geometry', link: '/design/tasks/P1-02-core-contracts-and-geometry' },
  { text: 'P1-03 · SimpleBrushEngine', link: '/design/tasks/P1-03-simple-brush-engine' },
  { text: 'P1-04 · Document / Undo', link: '/design/tasks/P1-04-document-rasterlayer-undo' },
  { text: 'P1-05 · RenderTextureBackend', link: '/design/tasks/P1-05-rendertexture-backend' },
  { text: 'P1-06 · Real eraser', link: '/design/tasks/P1-06-real-eraser' },
  { text: 'P1-07 · Headless controller', link: '/design/tasks/P1-07-headless-controller' },
  { text: 'P1-08 · Integrate pixi-painter', link: '/design/tasks/P1-08-integrate-pixi-painter' },
  { text: 'P1-09 · Verify (watershed)', link: '/design/tasks/P1-09-verify-watershed' },
]

const TASKS_P2: DefaultTheme.NavItemWithLink[] = [
  { text: 'P2-01 · TiledSurface', link: '/design/tasks/P2-01-tiled-surface' },
  { text: 'P2-02 · CPU dab rasterizer', link: '/design/tasks/P2-02-cpu-dab-rasterizer' },
  { text: 'P2-03 · Tile undo', link: '/design/tasks/P2-03-tile-undo' },
  { text: 'P2-04 · PixiTileTextureBackend', link: '/design/tasks/P2-04-pixi-tile-backend' },
  { text: 'P2-05 · Batched tile upload', link: '/design/tasks/P2-05-batched-tile-upload' },
  { text: 'P2-06 · Switch & verify', link: '/design/tasks/P2-06-switch-and-verify' },
]

const TASKS_P3: DefaultTheme.NavItemWithLink[] = [
  { text: 'P3-01 · PointerSampler', link: '/design/tasks/P3-01-pointer-sampler' },
  { text: 'P3-02 · Stabilizer', link: '/design/tasks/P3-02-stabilizer' },
  { text: 'P3-03 · Pressure dynamics', link: '/design/tasks/P3-03-pressure-dynamics' },
  { text: 'P3-04 · Harvest shodo', link: '/design/tasks/P3-04-harvest-shodo-calligraphy' },
  { text: 'P3-05 · Touch & gestures', link: '/design/tasks/P3-05-touch-gestures' },
  { text: 'P3-06 · Feel verification', link: '/design/tasks/P3-06-feel-verification' },
]

const TASKS_P4: DefaultTheme.NavItemWithLink[] = [
  { text: 'P4-01 · BrushPreset model', link: '/design/tasks/P4-01-brush-preset-model' },
  { text: 'P4-02 · Tip / stamp system', link: '/design/tasks/P4-02-tip-stamp-system' },
  { text: 'P4-03 · Pen / pencil / marker', link: '/design/tasks/P4-03-pen-pencil-marker' },
  { text: 'P4-04 · Airbrush', link: '/design/tasks/P4-04-airbrush' },
  { text: 'P4-05 · Brush UI', link: '/design/tasks/P4-05-brush-ui' },
  { text: 'P4-06 · Verify brush family', link: '/design/tasks/P4-06-verify-brush-family' },
]

const TASKS_P5: DefaultTheme.NavItemWithLink[] = [
  { text: 'P5-01 · Layer stack controller', link: '/design/tasks/P5-01-layer-stack-controller' },
  { text: 'P5-02 · Pixi layer display sync', link: '/design/tasks/P5-02-pixi-layer-display-sync' },
  { text: 'P5-03 · Layer panel UI', link: '/design/tasks/P5-03-layer-panel-ui' },
  { text: 'P5-04 · Shared usePainter()', link: '/design/tasks/P5-04-use-painter-composable' },
  { text: 'P5-05 · Verify layer stack', link: '/design/tasks/P5-05-verify-layer-stack' },
]

const TASKS_P6: DefaultTheme.NavItemWithLink[] = [
  { text: 'P6-01 · Layer attributes model', link: '/design/tasks/P6-01-layer-attributes-model' },
  { text: 'P6-02 · Lock alpha', link: '/design/tasks/P6-02-lock-alpha' },
  { text: 'P6-03 · Clipping layers', link: '/design/tasks/P6-03-clipping-layers' },
  { text: 'P6-04 · Layer mask', link: '/design/tasks/P6-04-layer-mask' },
  { text: 'P6-05 · Transformed-layer painting', link: '/design/tasks/P6-05-transformed-layer-painting' },
  { text: 'P6-06 · Layer panel UI', link: '/design/tasks/P6-06-layer-panel-ui' },
  { text: 'P6-07 · Verify layer features', link: '/design/tasks/P6-07-verify-layer-features' },
]

const DESIGN_SIDEBAR: DefaultTheme.SidebarItem[] = [
  { text: 'Design', items: DESIGN_EN },
  { text: 'Tasks · P0', collapsed: true, items: TASKS_P0 },
  { text: 'Tasks · P1', collapsed: true, items: TASKS_P1 },
  { text: 'Tasks · P2', collapsed: true, items: TASKS_P2 },
  { text: 'Tasks · P3', collapsed: true, items: TASKS_P3 },
  { text: 'Tasks · P4', collapsed: true, items: TASKS_P4 },
  { text: 'Tasks · P5', collapsed: true, items: TASKS_P5 },
  { text: 'Tasks · P6', collapsed: false, items: TASKS_P6 },
]

const vpConfig = getVitepressConfig({
  repo: 'https://github.com/YunYouJun/saier',
})

export default defineConfig({
  ...vpConfig,
  vite: {
    ...vpConfig.vite,
    resolve: {
      ...vpConfig.vite?.resolve,
      alias: {
        ...(typeof vpConfig.vite?.resolve?.alias === 'object' && !Array.isArray(vpConfig.vite.resolve.alias)
          ? vpConfig.vite.resolve.alias
          : {}),
        '@saier/core/input': resolve(here, '../../../packages/core/src/input/index.ts'),
        '@saier/print': resolve(here, '../../../packages/print/src/index.ts'),
        '@saier/print-web': resolve(here, '../../../packages/print-web/src/index.ts'),
        '@saier/core/brush': resolve(here, '../../../packages/core/src/brush/index.ts'),
      },
    },
  },

  title: '云绘 Saier',
  description: '云绘（Saier）—— 云乐坊旗下 Web 与原生桌面（Rust + wgpu）绘画工作台',
  markdown: {
    codeTransformers: [
      transformerTwoslash(),
    ],
    languages: ['js', 'jsx', 'ts', 'tsx', 'rust', 'toml', 'json'],
    config: (md) => {
      md.use(groupIconMdPlugin)
    },
  },
  cleanUrls: true,

  locales: {
    root: {
      label: '简体中文',
      lang: 'zh-CN',
      title: '云绘 Saier',
      description: '云绘（Saier）—— 约 9 MB 纯 Rust + wgpu 原生桌面绘画旗舰（内置 23 工具 MCP 与 0.25px 轨迹录制），及独立 PixiJS v8 Web 工作台与开源 SDK',
      themeConfig: {
        nav: [
          {
            text: '使用指南',
            items: [{ items: GUIDES_ZH }],
          },
          {
            text: '开发者',
            items: [{ items: DEVELOPERS_ZH }],
          },
          {
            text: '架构设计',
            items: [
              { items: DESIGN_ZH },
              { items: [{ text: '任务卡索引', link: '/design/tasks/' }] },
            ],
          },
          { text: '下载客户端', link: '/guide/download' },
          { text: 'Web 工作台', link: 'https://saier.yunle.fun' },
          {
            text: `v${version}`,
            items: [
              { text: 'Release Notes', link: 'https://github.com/YunYouJun/saier/releases' },
            ],
          },
        ],
        sidebar: {
          '/guide/': [
            { text: '使用指南', items: GUIDES_ZH },
            { text: '开发者与 SDK', items: DEVELOPERS_ZH },
          ],
          '/design/': DESIGN_SIDEBAR,
        },
        outline: {
          label: '本页目录',
        },
        docFooter: {
          prev: '上一页',
          next: '下一页',
        },
        lastUpdated: {
          text: '最后更新于',
        },
      },
    },
    en: {
      label: 'English',
      lang: 'en-US',
      link: '/en/',
      title: 'Saier',
      description: 'Saier Studio — ~9 MB pure-Rust + wgpu native painting flagship with 23-tool MCP & 0.25px trajectory recording, plus an independent PixiJS v8 Web engine & npm SDK',
      themeConfig: {
        nav: [
          {
            text: 'Guide',
            items: [{ items: GUIDES_EN }],
          },
          {
            text: 'Developers',
            items: [{ items: DEVELOPERS_EN }],
          },
          {
            text: 'Design',
            items: [
              { items: DESIGN_EN },
              { items: [{ text: 'Tasks', link: '/design/tasks/' }] },
            ],
          },
          { text: 'Download', link: '/en/guide/download' },
          { text: 'Web Studio', link: 'https://saier.yunle.fun' },
          {
            text: `v${version}`,
            items: [
              { text: 'Release Notes', link: 'https://github.com/YunYouJun/saier/releases' },
            ],
          },
        ],
        sidebar: {
          '/en/guide/': [
            { text: 'Guide', items: GUIDES_EN },
            { text: 'Developers & SDK', items: DEVELOPERS_EN },
          ],
          '/design/': DESIGN_SIDEBAR,
        },
      },
    },
  },

  themeConfig: {
    ...vpConfig.themeConfig,
    logo: { src: appIcon.src, alt: 'Saier' },

    search: {
      provider: 'local',
      options: {
        locales: {
          root: {
            translations: {
              button: {
                buttonText: '搜索文档',
                buttonAriaLabel: '搜索文档',
              },
              modal: {
                noResultsText: '未找到相关结果',
                resetButtonTitle: '清除查询条件',
                footer: {
                  selectText: '选择',
                  navigateText: '切换',
                  closeText: '关闭',
                },
              },
            },
          },
        },
      },
    },

    socialLinks: [
      { icon: 'github', link: 'https://github.com/YunYouJun/saier' },
    ],

    footer: {
      message: 'Released under the MPL-2.0 License.',
      copyright: 'Copyright © 2023-PRESENT YunYouJun.',
    },
  },

  head: [
    ['link', { rel: 'icon', href: appIcon.faviconSrc, type: 'image/png', sizes: '32x32' }],
    ['link', { rel: 'icon', href: appIcon.faviconSvgSrc, type: 'image/svg+xml', sizes: 'any' }],
    ['meta', { name: 'author', content: 'YunYouJun' }],
    ['meta', { property: 'og:title', content: '云绘 Saier' }],
    ['meta', { property: 'og:description', content: '云绘（Saier）—— 云乐坊旗下 Web 与原生桌面绘画工作台' }],
    ['meta', { name: 'viewport', content: 'width=device-width, initial-scale=1.0, viewport-fit=cover' }],
  ],
})
