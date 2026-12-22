import path from 'node:path'
import { defineConfig } from 'vite'

export default defineConfig({
  root: path.resolve(import.meta.dirname, '../../e2e/fixtures'),
  optimizeDeps: {
    entries: ['perf-baseline.html'],
  },
  server: {
    fs: {
      allow: [
        path.resolve(import.meta.dirname, '../..'),
      ],
    },
  },
  resolve: {
    alias: {
      '@saier/core': path.resolve(import.meta.dirname, '../../packages/core/src'),
      '@saier/pixi': path.resolve(import.meta.dirname, '../../packages/pixi/src'),
      'saier': path.resolve(import.meta.dirname, '../../packages/saier/src'),
    },
  },
})
