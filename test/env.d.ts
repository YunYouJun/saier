declare module '*.vue' {
  const component: any
  export default component
}

declare module '*scripts/ai-remix/codex.mjs'
declare module '*scripts/ai-remix/server.mjs'
declare module '*scripts/watermark/codex.mjs'
declare module '*scripts/watermark/server.mjs'

interface ImportMeta {
  readonly client?: boolean
  readonly server?: boolean
}
