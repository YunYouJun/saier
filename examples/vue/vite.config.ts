import path from 'node:path'
import { componentsDir } from '@advjs/gui/node'
import vue from '@vitejs/plugin-vue'

import Unocss from 'unocss/vite'
import AutoImport from 'unplugin-auto-import/vite'
import Components from 'unplugin-vue-components/vite'

import { defineConfig } from 'vite'

const exampleSrcDir = path.resolve(import.meta.dirname, 'src').replaceAll(path.sep, '/')
const exampleSrcPattern = new RegExp(`^${escapeRegExp(exampleSrcDir)}/.*\\.(?:[cm]?[jt]sx?|vue)$`)

function escapeRegExp(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

// https://vitejs.dev/config/
export default defineConfig({
  server: {
    proxy: {
      '/api': {
        target: 'https://modal-labs--stable-diffusion-xl-turbo-model-inference.modal.run/',
        changeOrigin: true,
        rewrite: path => path.replace(/^\/api/, ''),
      },
    },
  },

  resolve: {
    alias: {
      '@saier/core': path.resolve(import.meta.dirname, '../../packages/core/src'),
      '@saier/print': path.resolve(import.meta.dirname, '../../packages/print/src'),
      '@saier/print-web': path.resolve(import.meta.dirname, '../../packages/print-web/src'),
      '@saier/pixi': path.resolve(import.meta.dirname, '../../packages/pixi/src'),
      '@saier/vue': path.resolve(import.meta.dirname, '../../packages/vue'),
      'saier': path.resolve(import.meta.dirname, '../../packages/saier/src'),
    },
  },

  build: {
    cssMinify: 'esbuild',
    rolldownOptions: {
      output: {
        manualChunks(id) {
          if (id.includes('/pixi.js/'))
            return 'pixi'
        },
      },
    },
  },

  plugins: [
    vue(),

    Unocss(),

    // https://github.com/antfu/unplugin-auto-import
    AutoImport({
      include: [exampleSrcPattern],
      imports: [
        'vue',
        'vue-i18n',
        '@vueuse/head',
        '@vueuse/core',
        // VueRouterAutoImports,
        {
          // add any other imports you were relying on
          'vue-router/auto': ['useLink'],
        },
      ],
      dts: 'src/auto-imports.d.ts',
      dirs: [
        'src/composables',
        'src/stores',
      ],
      vueTemplate: true,
    }),

    // https://github.com/antfu/unplugin-vue-components
    Components({
      // allow auto load markdown components under `./src/components/`
      dirs: ['src/components', '../../packages/vue/components', componentsDir],
      extensions: ['vue', 'md'],
      // allow auto import and register components used in markdown
      include: [/\.vue$/, /\.vue\?vue/, /\.md$/],
      dts: false,
    }),
  ],
})
