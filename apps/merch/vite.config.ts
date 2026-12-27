import { resolve } from 'node:path'
import vue from '@vitejs/plugin-vue'
import { presetIcons } from 'unocss'
import UnoCSS from 'unocss/vite'
import { defineConfig } from 'vite'

export default defineConfig({
  base: './',
  plugins: [
    vue(),
    UnoCSS({
      configFile: false,
      presets: [presetIcons({ warn: true })],
      content: { pipeline: { include: [/\.(vue|ts)$/] } },
    }),
  ],
  resolve: {
    alias: {
      '@saier/print': resolve(import.meta.dirname, '../../packages/print/src/index.ts'),
      '@saier/print-web': resolve(import.meta.dirname, '../../packages/print-web/src/index.ts'),
    },
  },
})
