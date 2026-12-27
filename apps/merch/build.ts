import { resolve } from 'node:path'
import { build } from 'vite'

/** Build the hosted copy without changing the relocatable standalone distribution. */
export async function buildHostedWorkshop(publicDir: string): Promise<void> {
  await build({
    root: import.meta.dirname,
    base: '/merch/',
    build: { outDir: resolve(publicDir, 'merch'), emptyOutDir: true },
  })
}
