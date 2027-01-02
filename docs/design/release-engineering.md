# Cross-Platform Release & Distribution Engineering Standard

> **Scope**: Applies to `Saier Studio` and reusable across YunLeFun desktop/CLI applications distributed alongside web editions.

This document standardizes how multi-platform desktop builds, release tags, object-storage CDN distribution (`https://dl.yunle.fun`), static landing-page download manifests, media encoder dependencies, and unsigned MVP onboarding are structured so new apps or new versions require zero landing-page rebuilds or brittle URL hardcoding.

---

## 1. Release Tag Isolation

Separate npm library releases from desktop/native binary releases by tag namespace:

| Track                | Tag pattern                                        | Triggered workflow                     | Purpose                                                                                        |
| -------------------- | -------------------------------------------------- | -------------------------------------- | ---------------------------------------------------------------------------------------------- |
| Web / npm packages   | `v*` (e.g. `v0.1.6`)                               | `.github/workflows/release.yml`        | Publishes `@saier/*` & `saier` to npm                                                          |
| Native desktop / CLI | `<app>-v*` (e.g. `studio-v0.1.0`)                  | `.github/workflows/studio-release.yml` | Builds macOS / Windows / CLI bundles, publishes to R2 + GitHub Releases                        |
| YunMerch native apps | `merch-v*` / `merch-windows-v*` / `merch-macos-v*` | `.github/workflows/merch-release.yml`  | Builds YunMerch macOS / Windows bundles, publishes `dl.yunle.fun/yunmerch/clients-latest.json` |

- **Workflow trigger isolation**: `.github/workflows/studio-release.yml` triggers only on `studio-v*` tags (never `v*`), and `publish-release` runs only on `push` to `refs/tags/studio-v*` in `YunYouJun/saier` (`workflow_dispatch` builds artifacts for verification without publishing production pointers).
- **Job-level serialization**: `publish-release` uses `concurrency: { group: studio-release-publish, cancel-in-progress: false }` to prevent concurrent tag runs from racing on channel pointer updates or canceling an in-flight upload (avoid pushing more than two release tags back-to-back because GitHub Actions retains at most one pending job per concurrency group).
- **Strict SemVer 2.0.0 pre-release rule**: `scripts/generate-release-manifest.ts` (`parseSemVer` / `isPrereleaseVersion`) strips `studio-v` / `v` first, then strips `+build` metadata, and finally splits `-prerelease`. That prevents build tags such as `studio-v1.2.3+build-1` from being misclassified as pre-releases.
- **Avoid double-booking hosted macOS runners**: Push `main` and confirm `CI` and `Rust` are green before pushing a `studio-v*` tag so `Rust / macos-native-build` and `Studio Release / macos-native` do not compete simultaneously for GitHub-hosted `macos-arm64` runner capacity. If a hosted macOS runner acquisition times out before `publish-release`, rerun only failed jobs with `gh run rerun <run_id> --failed`.

---

### Chinese release notes for 云绘 and 云打样

Both desktop workflows run `scripts/generate-release-notes.ts` on Node 24. The generator puts a `### 更新内容` section above downloads and first-launch instructions in the GitHub Release. The application pages on `www.yunle.fun` read these groups from the releases feed. The npm workflow and download manifests are independent.

Preview a tagged version or the next release locally with a full checkout and the GitHub CLI. The command reads Git and the published release list. It writes Markdown to stdout and the comparison range to stderr without creating a tag or publishing anything.

```bash
git fetch origin --tags
pnpm release:notes --tag merch-v0.2.1
pnpm release:notes --tag studio-v0.5.5
pnpm release:notes --tag studio-v0.5.6 --ref HEAD
```

For an offline preview, add `--published-tags path/to/tags.txt` with one published tag per line. Exclude drafts, failed builds and unpublished tags. Keep `fetch-depth: 0` in the publish jobs so the selected tag and its history are available.

- **Range** — Each platform starts at its highest earlier published version in the current history. A matching full Git tree can identify a release after a history rewrite. Stable builds include changes made during release candidates. Preview builds can compare against earlier previews. A combined 云打样 build checks both OS histories and merges shared changes once.
- **Selection** — Native paths and commit scopes separate Studio, YunMerch and their platforms. The generator skips merges, reverted changes within the range and test-only changes. It prefers explicit notes, then Chinese subjects and supported English feature, fix and performance descriptions in `scripts/release-notes-zh.ts`. It lists at most ten distinct changes. If there is no usable description, the release keeps the installation information alone.
- **Categories** — The non-empty sections appear in the order ✨ 新功能, ⚡ 体验优化, 🐛 问题修复. The wording and commit type (`feat` / `feature`, `perf` / `style`, `fix` / `bug`) determine the group. A long release reserves a line for each category. Prefix a note with `[feat]`, `[perf]` or `[fix]` to override the group for that line.
- **Editorial control** — Add one or more plain Chinese `Release-Note` lines to the commit body for precise wording, especially for a new English term. Use `Release-Note: none` to omit the commit. For example, a commit can include the following text.

```text
feat(studio): support selection nudging

Release-Note: 可以用方向键微调选区位置。
```

The workflow also writes the comparison ranges and proposed notes to the Actions summary. On a retry it replaces only the generated `saier-changelog` and `saier-downloads` blocks. Keep manual edits outside those markers. An existing hand-written `### 更新内容` section takes precedence.

## 2. Manifest Contract (`app-release-manifest.v1`) & `https://dl.yunle.fun/saier/` Architecture

Never hardcode `/releases/latest/download/...` on repositories that also publish `v*` npm releases (GitHub switches `latest` to npm tags whenever an npm release occurs).

### Object Storage Layout (`https://dl.yunle.fun/saier/`)

Primary binary and manifest distribution lives in Cloudflare R2 behind the custom domain `https://dl.yunle.fun`:

```text
saier/
  studio-latest.json                  # Floating stable pointer (Cache-Control: public, max-age=300, stale-while-revalidate=60)
  studio-prerelease.json              # Floating prerelease pointer (Cache-Control: public, max-age=300, stale-while-revalidate=60)
  studio-v0.1.0/                      # Immutable per-tag directory (Cache-Control: public, max-age=31536000, immutable, no-transform)
    Saier-Native-macos-arm64.dmg      # Flagship macOS SwiftUI + Metal shell (packaged as Saier.app; local stage: SaierNative.app)
    Saier-Native-macos-arm64.zip
    Saier-Studio-windows-x86_64-setup.exe
    Saier-Studio-windows-x86_64.zip
    saier-studio-cli-linux-x86_64.tar.gz
    saier-studio-cli-windows-x86_64.zip
    saier-studio-blender-bridge.zip
    SHA256SUMS.txt
    studio-latest.json                # Immutable snapshot for studio-v0.1.0
```

Key design invariants implemented by `scripts/generate-release-manifest.ts`, `scripts/publish-release-github.ts`, and `scripts/publish-release-r2.ts`:

1. **Single channel pointer (no floating `SHA256SUMS.txt`)**: Only `saier/studio-latest.json` (stable) or `saier/studio-prerelease.json` (prerelease) is updated as a floating pointer. `SHA256SUMS.txt` is stored strictly inside the immutable `saier/<tag>/SHA256SUMS.txt` directory and referenced via `manifest.checksumsUrl` so checksum files can never drift out of sync with binaries during concurrent or staggered fetches.
2. **Immutable overwrite protection**:
   - All objects under `saier/<tag>/*` are uploaded with `Cache-Control: public, max-age=31536000, immutable, no-transform` using conditional create (`--if-none-match "*"`); `no-transform` prevents Cloudflare CDN compression from stripping `Content-Length` on text files such as `SHA256SUMS.txt`.
   - On retries, existing objects are checked against local SHA-256 digests (`headObject` + `getObjectSha256` / size & ETag). Identical bytes are skipped idempotently; any mismatch throws `ImmutabilityError` and aborts instead of overwriting a published tag (requiring a new version tag).
   - For `saier/<tag>/studio-latest.json`, if an equivalent tag manifest already exists on R2 (same tag, version, prerelease flag, `checksumsUrl`, and asset digests), the publisher reuses the remote JSON verbatim—preserving the original `publishedAt` timestamp so retries stay byte-identical.
3. **Public availability gate before pointer promotion**: Before advancing `studio-latest.json` / `studio-prerelease.json`, `publish-release-r2.ts` sends `HEAD` requests (with short retry backoff) to every public asset URL and `checksumsUrl`, asserting HTTP `200` and matching `Content-Length`. Any failure aborts before touching the channel pointer.
4. **Monotonic SemVer channel promotion**: Channel pointers are read via `getObjectWithEtag` and compared with `compareSemVer`:
   - Older versions (`cmp < 0`) never downgrade the pointer (`reason: 'stale-version'`).
   - Same version + same tag (`cmp === 0`) is idempotently skipped after verifying asset digests.
   - Newer versions (`cmp > 0`) update the pointer conditionally via `--if-match <etag>` (or `--if-none-match "*"` when creating for the first time) with `Cache-Control: public, max-age=300, stale-while-revalidate=60`.
5. **Dual-manifest true fallback**: `publish-release` generates two independent manifests with `--require-all-rules`:
   - `release-assets/studio-latest.json` (GitHub Release download URLs) → attached to the GitHub Release and pushed to the transitional `release-meta` branch.
   - `r2-meta/studio-latest.json` (`--base-url "https://dl.yunle.fun/saier/${TAG}"`) → uploaded to R2.
     Because each manifest's `assets.*.url` and `checksumsUrl` point to that channel's own origin, a fallback consumer reading the GitHub manifest truly downloads binaries from GitHub rather than circularly pointing back to R2.

### Cloudflare R2, CORS, Cache Rules & AWS CLI v2 Compatibility

- **R2 Bucket CORS**: Configure the bucket CORS policy with `AllowedOrigins: ["*"]`, `AllowedMethods: ["GET", "HEAD"]`, `AllowedHeaders: ["*"]`, and `ExposeHeaders: ["Content-Length", "Content-Type", "ETag"]` so browser apps (`https://saier.yunle.fun`, `https://www.yunle.fun`, `https://saier.pages.dev`, and localhost previews) can fetch `studio-latest.json` and `SHA256SUMS.txt` without origin lock-in.
- **Cloudflare Cache Rules**:
  - Match `http.host eq "dl.yunle.fun"` and path matching `/saier/studio-v*/*`: honor origin `Cache-Control` (`immutable`, 1 year edge + browser TTL).
  - Match `/saier/studio-latest.json` and `/saier/studio-prerelease.json`: respect origin `Cache-Control` (`max-age=300, stale-while-revalidate=60`) and do **not** override with a multi-day "Cache Everything" edge TTL, ensuring desktop clients and `/download` pick up new releases within ~5 minutes.
- **AWS CLI v2 compatibility with R2 / S3**: `publish-release-r2.ts` and `.github/workflows/studio-release.yml` enforce:
  - `AWS_DEFAULT_REGION=auto` (unless explicitly overridden by the caller)
  - `AWS_REQUEST_CHECKSUM_CALCULATION=when_required`
  - `AWS_RESPONSE_CHECKSUM_VALIDATION=when_required`
    This avoids AWS CLI v2 (>= 2.23) sending unsupported flexible trailing checksum headers against Cloudflare R2 and S3-compatible stores.

### GitHub Secrets & Variables

Configure these repository secrets in GitHub (`Settings -> Secrets and variables -> Actions`):

| Name                           | Kind     | Purpose                                                                                       |
| ------------------------------ | -------- | --------------------------------------------------------------------------------------------- |
| `RELEASE_S3_ENDPOINT`          | Secret   | R2 S3 API endpoint, e.g. `https://<account_id>.r2.cloudflarestorage.com`                      |
| `RELEASE_S3_BUCKET`            | Secret   | Target R2 / S3 bucket name                                                                    |
| `RELEASE_S3_ACCESS_KEY_ID`     | Secret   | Scoped R2 API token Access Key ID (object read/write on the release bucket only)              |
| `RELEASE_S3_SECRET_ACCESS_KEY` | Secret   | Scoped R2 API token Secret Access Key                                                         |
| `RELEASE_REQUIRE_R2`           | Variable | Optional (`'true'`): fail if `RELEASE_S3_*` secrets are missing (partial secrets always fail) |
| `RELEASE_DISABLE_GIT_META`     | Variable | Optional (`'true'`): stop pushing manifests to the transitional `release-meta` branch         |

### Transitional `release-meta` Retirement Plan

During migration, `publish-release` dual-publishes to R2 and the `release-meta` branch (protected by SemVer monotonic checks in `scripts/publish-release-github.ts`). Once the first R2 release (`studio-v*`) succeeds and `dl.yunle.fun/saier/studio-latest.json` is verified end-to-end:

1. Confirm `site/` and `crates/saier-studio` updater builds default to `https://dl.yunle.fun/saier/studio-latest.json`.
2. Set GitHub repository variable `RELEASE_DISABLE_GIT_META=true` (and optionally `RELEASE_REQUIRE_R2=true`).
3. Delete the legacy `origin/release-meta` branch after old client versions have updated.

### Future Zero-Code Switch to Tencent Cloud COS / EdgeOne

Because `publish-release-r2.ts` uses standard S3 APIs (`aws s3api`) and consumers read `https://dl.yunle.fun/saier/studio-latest.json`, migrating storage/CDN from Cloudflare R2 to Tencent Cloud COS + EdgeOne requires **zero client or landing-page code changes**—swap `RELEASE_S3_ENDPOINT`, `RELEASE_S3_BUCKET`, credentials, and DNS/CDN origin.

> **Precondition for zero-code switching**: The target CDN/origin must preserve the exact public hostname (`dl.yunle.fun`), object path layout (`/saier/<tag>/<asset>` and `/saier/studio-latest.json`), identical artifact bytes/SHA-256 digests, and HTTP response contract (`200` with `Content-Length`, `Content-Type`, CORS headers, and `Cache-Control`).

### Reusing in Static Landing Pages (`www.yunle.fun/apps/<app>`)

Consume `https://dl.yunle.fun/saier/studio-latest.json` first, with transitional `release-meta` mirrors (jsDelivr / `raw.githubusercontent.com`) as fallback, implemented in `site/app/utils/appReleaseManifest.ts` and `site/app/composables/useAppRelease.ts`:

- Primary CDN URL: `https://dl.yunle.fun/saier/studio-latest.json`
- Transitional mirror URLs: `https://cdn.jsdelivr.net/gh/YunYouJun/saier@release-meta/studio-latest.json` and `https://raw.githubusercontent.com/YunYouJun/saier/release-meta/studio-latest.json`
- Fallback UI CTA URL when offline: `https://github.com/YunYouJun/saier/releases`

### Desktop Auto-Updater & Manual Off Switch (`crates/saier-studio/src/updater.rs`)

Saier Studio desktop builds consume `studio-latest.json` natively on startup using zero extra Cargo dependencies:

- **Version propagation**: `scripts/bundle-windows-native.ps1`, `scripts/bundle-macos-native.sh`, and `.github/workflows/studio-release.yml` pass `SAIER_STUDIO_VERSION` at compile time (`saier_studio::app_version()`), while `SaierWin.csproj` embeds `<Version>` into Windows `VERSIONINFO`.
- **Silent fetch & SHA-256 verification**: Manifest lookup tries `https://dl.yunle.fun/saier/studio-latest.json` first (with transitional `release-meta` mirror fallback); downloads stream to `<app_data_dir>/updates/<version>/<asset>.part`, verify the manifest's 64-char SHA-256 hex digest with pure-Rust FIPS 180-4 hashing before renaming, and launch the verified `.exe` installer / `.dmg` image on user action.
- **Manual off switch**: Users can disable automatic startup update checks in **Settings -> Software Updates** (`auto_check_updates: false` persisted in `<app_data_dir>/preferences.json`) or directly from the update banner (**Disable Auto-Check**), or override via `SAIER_DISABLE_AUTO_UPDATE=1`. Manual **Check for Updates** always remains available on demand.

---

## 3. Zero-Compromise Desktop Release Profile

Desktop runtime latency and numerical correctness take priority over shaving the last megabyte:

1. **Cargo `[profile.release]`**:
   - Keep `opt-level = 3` (full loop unrolling & SIMD vectorization for raster/brush pipelines).
   - Use `lto = "fat"` and `codegen-units = 1` for cross-crate inlining and smaller dead-stripped binaries.
   - Use `strip = "symbols"` to trim symbol tables cleanly.
   - Keep default unwinding (`panic = "unwind"`, do **not** use `panic = "abort"`) so future parser/plugin recovery boundaries remain possible.
2. **macOS Bundling (`scripts/bundle-macos-native.sh`)**:
   - **Flagship SwiftUI + Metal (`SaierNative.app`)**: Built via `scripts/bundle-macos-native.sh --release --zip --dmg --canonical-name` (`macos-native` CI job), linking `saier-studio-ffi` statically into `SaierMac` with zero Homebrew/local dylib dependencies (`otool -L` gated in CI) and packaged into `Saier-Native-macos-arm64.dmg` / `.zip` (`macosNativeArm64Dmg` / `macosNativeArm64Zip` in `studio-latest.json`). Native SwiftUI auto-updater prefers `macosNativeArm64*` assets.
   - Package DMG with `-format ULFO` (LZFSE, supported macOS 10.11+) for faster mount decompression and smaller `.dmg` size without touching app bits.
   - Wrap `xcrun actool` `.icon` compilation with a clean fallback to `AppIcon.icns` so older Xcode runners do not abort.
   - CI records exact executable and final package sizes separately for `macos-native` (SwiftUI) and `windows-studio` in `$GITHUB_STEP_SUMMARY`.
3. **Windows Bundling (Self-Contained WinUI 3 + DX12)**:
   - Ship the self-contained native WinUI 3 shell (`SaierWin.exe`, `SaierWin.dll`, `saier_studio_ffi.dll`, `.NET` runtime & Windows App SDK — zero prerequisites) via `scripts/bundle-windows-native.ps1 -Release -SelfContained -CanonicalName -Zip -Installer`, emitting both `Saier-Studio-windows-x86_64.zip` and the per-user NSIS installer `Saier-Studio-windows-x86_64-setup.exe` (with `.saier`, `.saierbrush`, `.psd`, and `.sai2` associations). Supports `-PrepareSigning` / `-UsePreparedBinaries` for SignPath signing of Saier-owned PE files.

---

## 4. External Media Tool Policy (FFmpeg On-Demand)

Never bundle static `ffmpeg` (`libx264` GPL, 30–80 MB per OS) inside default installers. Follow the 3-tier cascade implemented in `crates/saier-timelapse/src/video_io.rs`:

1. **Tier 1 (FFmpeg if present)**: Discover user-installed or app-managed `ffmpeg(.exe)` in `<app_data_dir>/components/` (with legacy `<app_data_dir>/bin` fallback) or `PATH`.
2. **Tier 2 (OS native hardware/system encoder)**: On macOS, invoke built-in `/usr/bin/avconvert` (`PresetHighestQuality`) over a temporary Photo-JPEG `.mov`; on Windows, encode BT.709 NV12 frames directly via dynamic MediaFoundation `IMFSinkWriter` H.264 MP4 with streaming `+faststart` (`moov`-before-`mdat`) relocation.
3. **Tier 3 (Zero-dependency built-in muxer)**: Emit pure-Rust QuickTime Photo-JPEG `.mov` directly so exports never fail offline.
4. **On-Demand Installer**: Provide an explicit UI action that installs a standalone `ffmpeg` binary into `<app_data_dir>/components/` on request with SHA-256 tracking and rollback.

---

## 5. Apple Developer ID Signing & Notarization

`scripts/bundle-macos-native.sh` (`SaierNative.app`) uses `scripts/lib-macos-codesign.sh` and `scripts/macos-entitlements.plist` (minimal Hardened Runtime with Library Validation enabled; no JIT or unsigned dylib loading).

### Signing & Notarization Pipeline Order

1. **Inside-out signing**: Every nested `.dylib` / `.framework` under `Contents/Frameworks/` is signed first with `--options runtime --timestamp`, followed by the outer `.app` bundle using `--entitlements scripts/macos-entitlements.plist`, then verified with `codesign --verify --deep --strict`.
2. **App notarization & stapling**: The signed `.app` is zipped temporarily and submitted via `xcrun notarytool submit --wait`, then stapled (`xcrun stapler staple`) and Gatekeeper-verified (`spctl --assess --type exec`).
3. **Final `.zip` & `.dmg` packaging**:
   - The `.zip` archive is created **after** stapling the `.app` so offline unzip preserves the notarization ticket.
   - The `.dmg` disk image is created from the stapled `.app`, signed with Developer ID, notarized via `notarytool`, stapled, and verified (`spctl --assess --type open --context context:primary-signature`).

### GitHub Actions Secrets & Variables (`studio-release.yml`)

The `macos-native` job invokes `scripts/ci-macos-keychain.sh setup` (creating an ephemeral keychain in `$RUNNER_TEMP` and deleting it unconditionally in an `if: always()` cleanup step).

| Kind     | Name                                                         | Required for Signing | Description                                                                                                              |
| :------- | :----------------------------------------------------------- | :------------------- | :----------------------------------------------------------------------------------------------------------------------- |
| Secret   | `MACOS_CERT_P12_BASE64`                                      | Yes                  | Base64-encoded `Developer ID Application` `.p12` certificate (`base64 -i cert.p12 \| tr -d '\n'`)                        |
| Secret   | `MACOS_CERT_PASSWORD`                                        | Yes                  | Password protecting the exported `.p12`                                                                                  |
| Secret   | `SAIER_MACOS_PROFILE_BASE64`                                 | Native sign-in only  | Base64-encoded Developer ID profile for the native app with Associated Domains enabled                                   |
| Variable | `SAIER_GOOGLE_DRIVE_CLIENT_ID`                               | Optional (Drive)     | Google OAuth client ID (`*.apps.googleusercontent.com`) injected as `SaierGoogleDriveClientID` in `SaierNative.app`      |
| Variable | `SAIER_GOOGLE_DRIVE_REDIRECT_URI`                            | Optional (Drive)     | Custom-scheme OAuth redirect URI injected as `SaierGoogleDriveRedirectURI` and `CFBundleURLTypes` in `SaierNative.app`   |
| Secret   | `MACOS_SIGN_IDENTITY`                                        | Optional             | Explicit identity string (e.g. `Developer ID Application: Name (TEAMID)`); auto-detected from imported `.p12` if omitted |
| Secret   | `APPLE_API_KEY_P8_BASE64`                                    | Recommended          | Base64-encoded App Store Connect API Key `.p8` (preferred for CI)                                                        |
| Secret   | `APPLE_API_KEY_ID`                                           | Recommended          | App Store Connect API Key ID                                                                                             |
| Secret   | `APPLE_API_ISSUER_ID`                                        | Recommended          | App Store Connect Issuer UUID                                                                                            |
| Secret   | `APPLE_ID` / `APPLE_TEAM_ID` / `APPLE_APP_SPECIFIC_PASSWORD` | Fallback             | Alternative notarytool auth when App Store Connect API Key is not used                                                   |
| Variable | `RELEASE_REQUIRE_MACOS_SIGNING`                              | Optional (`true`)    | Set to `true` to fail release builds if Developer ID signing or notarization secrets are missing                         |

### Native YunLeFun sign-in {#native-login}

macOS releases ship exclusively the flagship SwiftUI app (`fun.yunle.saier`) with optional [account integration](./yunlefun-account#rollout). Enable Associated Domains for the explicit App ID `fun.yunle.saier` and create a [Developer ID distribution profile](https://developer.apple.com/documentation/technotes/tn3125-inside-code-signing-provisioning-profiles) for the signing certificate. Check that the signed application identifier matches the `webcredentials.apps` entry in `site/public/.well-known/apple-app-site-association`. The configured team is `QT792GAY4C`. Verify the [domain association](https://developer.apple.com/documentation/xcode/supporting-associated-domains) before enabling sign-in.

For a local Developer ID build, set `SAIER_MACOS_PROFILE` to the absolute path of the `.provisionprofile` outside the checkout. CI passes `SAIER_MACOS_PROFILE_BASE64` only to the native packaging step. The script checks the profile, adds `webcredentials:saier.yunle.fun` and the app and team identifiers to a temporary copy of the base entitlements, embeds the profile, then verifies the signing team. Invalid profiles fail packaging. Omitting the profile keeps the standard guest build.

To enable member-gated Google Drive cloud artwork sync, provide both `SAIER_GOOGLE_DRIVE_CLIENT_ID` (`*.apps.googleusercontent.com`) and `SAIER_GOOGLE_DRIVE_REDIRECT_URI` (a custom URL scheme such as `com.googleusercontent.apps.<id>:/oauth2redirect`) during packaging. `scripts/macos-google-drive-plist.py` validates both values and writes `SaierGoogleDriveClientID`, `SaierGoogleDriveRedirectURI`, and the matching `CFBundleURLTypes` entry into `Info.plist` (CI reads them from repository variables of the same names). Leaving both unset keeps Google Drive unconfigured in local builds; setting only one or using an invalid scheme fails packaging.

Before release, check the embedded profile and signed entitlements, then complete the [signed app checklist](./yunlefun-account#rollout).

```bash
APP=target/bundle/SaierNative.app
test -s "$APP/Contents/embedded.provisionprofile"
codesign --verify --deep --strict "$APP"
codesign -d --entitlements - "$APP"
```

### Local Signed & Notarized Build

Store a local notary profile once:

```bash
xcrun notarytool store-credentials "saier-notary" \
  --key /path/to/AuthKey_XXXXXXXXXX.p8 \
  --key-id XXXXXXXXXX \
  --issuer xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx
```

Then build, sign, notarize, and staple locally:

```bash
CODESIGN_IDENTITY="Developer ID Application: Your Name (TEAMID)" \
NOTARY_KEYCHAIN_PROFILE="saier-notary" \
bash scripts/bundle-macos-native.sh --release --zip --dmg --canonical-name --notarize
```

---

## 6. Windows signatures and release checks

See the [Code signing policy](https://github.com/YunYouJun/saier/blob/main/CODE_SIGNING.md) for end-user verification. A GitHub attestation covers the named files and their digests. Authenticode covers executable content and identifies the publisher to Windows.

### Configure SignPath after approval

1. Apply through the [SignPath Foundation](https://signpath.org/apply). Confirm the [eligibility and approval requirements](https://signpath.org/terms.html), signing roles, multi-factor authentication, system changes during installation, and privacy disclosures with the maintainer.
2. Connect the [GitHub build integration](https://docs.signpath.io/trusted-build-systems/github) to `YunYouJun/saier`. Restrict production signing to the approved Studio Release workflow, refs and reviewers. Use manual approval. Confirm the permitted rehearsal ref with the provider before enabling the integration.
3. Configure the SignPath artifact rules for ZIP archives containing only Saier-owned binaries at the root. Allow the desktop executables (`SaierWin.exe`, `SaierWin.dll`, `saier_studio_ffi.dll`, `Uninstall.exe`), the single CLI (`saier-studio.exe`), and the single installer (`Saier-Studio-windows-x86_64-setup.exe`). Enforce the version resource product name `云绘 (Saier Studio)` and a common four-part product version per release. Exclude Microsoft-signed `.NET` and Windows App SDK runtime DLLs from the signing inputs. Require a trusted timestamp.
4. In [Actions secrets](https://github.com/YunYouJun/saier/settings/secrets/actions), set `SIGNPATH_API_TOKEN` to the submitter credential. Keep the signing key with the provider. Set the following [Actions variables](https://github.com/YunYouJun/saier/settings/variables/actions).

| Variable                               | Value                                                            |
| -------------------------------------- | ---------------------------------------------------------------- |
| `SIGNPATH_ORGANIZATION_ID`             | SignPath organization ID                                         |
| `SIGNPATH_PROJECT_SLUG`                | Approved project slug                                            |
| `SIGNPATH_SIGNING_POLICY_SLUG`         | Approved signing policy slug                                     |
| `SIGNPATH_ARTIFACT_CONFIGURATION_SLUG` | Optional configuration slug if the project default is unsuitable |
| `SIGNPATH_PUBLISHER`                   | Exact certificate simple name confirmed by the provider          |
| `RELEASE_REQUIRE_WINDOWS_SIGNING`      | `true` to enable signing and require verification                |

Without configuration, CI records the unsigned status. Incomplete configuration or a rejected signing request must stop a signed release. A manual run on `main` also submits requests when signing is enabled. Approve each expected batch within its 30-minute wait period. Check the repo, commit, ref and requested files before approval.

The [two-pass NSIS build](https://nsis.sourceforge.io/Signing_an_Uninstaller_externally) exports the uninstaller before packaging. CI verifies the returned signatures and timestamps, packages the prepared binaries, then signs the installer. It compares the installed application and uninstaller with their prepared files byte for byte. Only final bundles reach the release job. Generate checksums and [build provenance](https://github.com/actions/attest) after all signing. Publish changed bytes under a new tag.

### Verify an existing release

While original GitHub Actions artifacts remain available, maintainers can run `studio-verify.yml` on `main` with the numeric ID of a successful, stable Studio Release tag run. This signs a separate verification record after matching the three Windows artifacts against the build archive digests, GitHub Release metadata and CDN bytes. It preserves the original binaries and makes no retroactive build provenance claim.

### Pre-tag checklist

**Before pushing an `<app>-vX.Y.Z` tag**:

1. Verify `CI` and `Rust` workflows pass green on `main`.
2. Run a `workflow_dispatch` dry-run on `main` to confirm cross-OS builds (`macos-native`, `windows-studio`, `headless-cli`) and verify Developer ID signing + notarization status in the job summary.
3. Push the annotated `<app>-vX.Y.Z` tag and confirm R2 (`https://dl.yunle.fun/saier/<tag>/*` + `studio-latest.json`) and GitHub Release assets updated cleanly.
