# 云绘 Saier Web App (`site/`)

Nuxt 4 SPA frontend for **云绘 Saier**, combining the Web painting workspace (`@saier/core` + `@saier/pixi` + `@saier/vue`), stroke recording/replay, quick watermark workbench, OAuth 2.1 + `storage.yunle.fun` cloud sync, and the native client download portal.

## Key Routes

| Route                                      | Purpose                                                                                                          |
| ------------------------------------------ | ---------------------------------------------------------------------------------------------------------------- |
| `/`                                        | Main Web painting workspace & cloud rooms                                                                        |
| `/download`                                | Native desktop client (`Saier Studio`) download portal with `studio-latest.json` metadata & SHA-256 verification |
| `/merch/`                                  | [Standalone merch workshop](../apps/merch/README.md) built as a separate static entry for web deployments        |
| `/shodo`                                   | Experimental calligraphy stroke playground                                                                       |
| `/watermark-lab`                           | Quick watermark workbench                                                                                        |
| `/auth/callback`, `/auth/storage/callback` | OAuth 2.1 + PKCE callbacks                                                                                       |

## Commands (from repository root)

```bash
pnpm dev            # start the Nuxt site (Web workspace + /download)
pnpm dev:site:sso   # start behind local HTTPS gateway (https://saier.yunle.localhost:3452)
pnpm build:site     # build production site
```
