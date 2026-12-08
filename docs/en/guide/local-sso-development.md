# Local SSO Development

Saier uses one canonical local Web origin:

```text
https://saier.yunle.localhost:3452
```

Install Caddy, then start the site and HTTPS gateway from the repository root:

```bash
pnpm dev:site:sso
```

On first use, keep that process running and trust Caddy's local development CA from another terminal:

```bash
pnpm dev:site:sso:trust
```

Open <https://saier.yunle.localhost:3452>. The launcher proxies to an available loopback Nuxt port and configures OAuth 2.1 + PKCE against the isolated local development issuer `https://www.yunle.localhost:3000/api/auth` (`NUXT_PUBLIC_YUNLEFUN_AUTH_ISSUER` and `NUXT_PUBLIC_SAIER_STORAGE_ISSUER`). Explicit environment variables take precedence.

The OAuth client registry binds `saier-web` to this origin and the `https://saier.yunle.localhost:3452/auth/callback` redirect URI. Start the development auth provider in the `www` repository before signing in locally. Production never accepts this callback.

The ordinary `pnpm dev` command remains available at `http://localhost:8080` for painting work that does not require unified login.
