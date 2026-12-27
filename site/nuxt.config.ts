import path from 'node:path'
import process from 'node:process'
import { pwa } from './app/config/pwa'
import { appIcon } from './app/constants/brand'

// https://nuxt.com/docs/api/configuration/nuxt-config
export default defineNuxtConfig({
  compatibilityDate: '2026-06-28',
  srcDir: 'app',
  ssr: false,
  devtools: { enabled: false },

  modules: [
    // nuxt-security removed: v2.6.0 (latest) targets Nuxt 3 / h3 v1 and 500s on
    // every request under Nuxt 4 (h3 v2). Re-add when it ships Nuxt 4 support,
    // or apply security headers at the host (Cloudflare Pages).
    '@vueuse/nuxt',
    '@unocss/nuxt',
    '@pinia/nuxt',
    '@nuxtjs/color-mode',
    '@vite-pwa/nuxt',
  ],

  css: [
    '@unocss/reset/tailwind.css',
    '~/assets/theme.css',
  ],

  colorMode: {
    classSuffix: '',
    fallback: 'dark',
    preference: 'system',
    storageKey: 'saier:color-mode',
  },

  app: {
    head: {
      link: [
        { rel: 'icon', type: 'image/png', sizes: '32x32', href: appIcon.faviconSrc },
        { rel: 'icon', type: 'image/svg+xml', sizes: 'any', href: appIcon.faviconSvgSrc },
        { rel: 'apple-touch-icon', sizes: '180x180', href: appIcon.appleTouchIconSrc },
      ],
    },
  },

  runtimeConfig: {
    public: {
      saierFeatures: {
        aiPictionary: process.env.NUXT_PUBLIC_SAIER_FEATURE_AI_PICTIONARY === 'true',
        pictionary: process.env.NUXT_PUBLIC_SAIER_FEATURE_PICTIONARY !== 'false',
        pictionaryPlayNative: process.env.NUXT_PUBLIC_SAIER_FEATURE_PICTIONARY_PLAY_NATIVE === 'true',
        realtimeCommittedEvents: process.env.NUXT_PUBLIC_SAIER_FEATURE_REALTIME_COMMITTED_EVENTS === 'true',
        realtimePreview: process.env.NUXT_PUBLIC_SAIER_FEATURE_REALTIME_PREVIEW === 'true',
        redisDeadlineAcceleration: process.env.NUXT_PUBLIC_SAIER_FEATURE_REDIS_DEADLINE_ACCELERATION === 'true',
      },
      saierPrivateAssetsEnabled: process.env.NUXT_PUBLIC_SAIER_PRIVATE_ASSETS_ENABLED === 'true',
      saierWatermarkRuntimeUrl: process.env.NUXT_PUBLIC_SAIER_WATERMARK_RUNTIME_URL || 'https://api.yunle.fun/ai/v2/apps/saier/watermark',
      saierRealtimeUrl: process.env.NUXT_PUBLIC_SAIER_REALTIME_URL || '',
      saierCloudFileMaxBytes: Number(process.env.NUXT_PUBLIC_SAIER_CLOUD_FILE_MAX_BYTES || 200 * 1024 * 1024),
      saierRoomsApi: process.env.NUXT_PUBLIC_SAIER_ROOMS_API || '',
      saierStorageApi: process.env.NUXT_PUBLIC_SAIER_STORAGE_API || process.env.NUXT_PUBLIC_SAIER_FILES_API || 'https://api.yunle.fun/v1/storage',
      saierStorageIssuer: process.env.NUXT_PUBLIC_SAIER_STORAGE_ISSUER || process.env.NUXT_PUBLIC_SAIER_FILES_ISSUER || 'https://auth.yunle.fun/api/auth',
      yunlefunAuthClientId: process.env.NUXT_PUBLIC_YUNLEFUN_AUTH_CLIENT_ID || process.env.NUXT_PUBLIC_YUNLEFUN_SSO_CLIENT_ID || 'saier-web',
      yunlefunAuthIssuer: process.env.NUXT_PUBLIC_YUNLEFUN_AUTH_ISSUER || 'https://auth.yunle.fun/api/auth',
      yunlefunAuthResource: process.env.NUXT_PUBLIC_YUNLEFUN_AUTH_RESOURCE || 'https://api.yunle.fun',
      yunlefunSsoClientId: process.env.NUXT_PUBLIC_YUNLEFUN_SSO_CLIENT_ID || 'saier-web',
    },
  },

  pwa,

  hooks: {
    // Both root and site-only deployments must include the separate Vite entry.
    'nitro:build:public-assets': async function (nitro) {
      const { buildHostedWorkshop } = await import('../apps/merch/build')
      await buildHostedWorkshop(nitro.options.output.publicDir)
    },
  },

  alias: {
    '@saier/core': '../packages/core/src/index.ts',
    '@saier/print': '../packages/print/src/index.ts',
    '@saier/print-web': '../packages/print-web/src/index.ts',
    '@saier/pixi': '../packages/pixi/src/index.ts',
    '@saier/vue': path.resolve(import.meta.dirname, '../packages/vue'),
    'saier': '../packages/saier/src/index.ts',
  },

  vite: {
    build: {
      rollupOptions: {
        output: {
          chunkFileNames(chunkInfo) {
            if (chunkInfo.name === 'PictionaryActivityPlugin')
              return '_nuxt/activity-pictionary.[hash].js'
            return '_nuxt/[hash].js'
          },
        },
      },
    },
    optimizeDeps: {
      include: [
        '@yunlefun/auth/client',
        '@yunlefun/auth/protocol',
        '@yunlefun/auth/session',
        'consola',
        'reka-ui',
      ],
    },
  },

  components: {
    dirs: [
      '~/components',
      {
        path: path.resolve(import.meta.dirname, '../packages/vue/components'),
        prefix: '',
      },
    ],
  },
})
