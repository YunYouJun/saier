import { defineConfig } from 'bumpp'

export default defineConfig({
  all: true,

  files: [
    'package.json',
    'packages/*/package.json',
    'examples/*/package.json',
    'apps/merch/package.json',
    'apps/mobile/package.json',
    'site/package.json',
  ],
})
