# Cross-Platform Release & Distribution Engineering Standard

> **Scope**: Applies to `Saier Studio` and reusable across YunLeFun desktop/CLI applications distributed alongside web editions.

This document standardizes how multi-platform desktop builds, release tags, static landing-page download manifests, media encoder dependencies, and unsigned MVP onboarding are structured so new apps or new versions require zero landing-page rebuilds or brittle URL hardcoding.

---

## 1. Release Tag Isolation

Separate npm library releases from desktop/native binary releases by tag namespace:

| Track                | Tag pattern                       | Triggered workflow                     | Purpose                                                       |
| -------------------- | --------------------------------- | -------------------------------------- | ------------------------------------------------------------- |
| Web / npm packages   | `v*` (e.g. `v0.1.6`)              | `.github/workflows/release.yml`        | Publishes `@saier/*` & `saier` to npm                         |
| Native desktop / CLI | `<app>-v*` (e.g. `studio-v0.1.0`) | `.github/workflows/studio-release.yml` | Builds macOS / Windows / CLI bundles & updates `release-meta` |

**Pre-release rule**: Always inspect the stripped SemVer version (`version = tag.removeprefix("studio-v")`), **not** the raw tag string, when deciding `prerelease`: `"-" in version` correctly treats `studio-v0.1.0` as stable (`false`) and `studio-v0.2.0-beta.1` as prerelease (`true`).

---

## 2. Manifest Contract (`app-release-manifest.v1`) & `release-meta` Branch

Never hardcode `/releases/latest/download/...` on repositories that also publish `v*` npm releases (GitHub switches `latest` to npm tags whenever an npm release occurs).

Instead, `publish-release` runs `scripts/generate-release-manifest.py` against the collected `release-assets/` directory and writes:

1. `SHA256SUMS.txt` (sorted SHA-256 digests)
2. `studio-latest.json` (conforming to `schemas/app-release-manifest.v1.json`)

Both files are attached to the GitHub Release **and** committed to the orphan `release-meta` branch:

- Stable tag (`studio-v0.1.0`): writes `studio-latest.json` and `SHA256SUMS.txt`
- Pre-release tag (`studio-v0.2.0-beta.1`): writes `studio-prerelease.json` (leaves `studio-latest.json` untouched)

### Reusing in Static Landing Pages (`www.yunle.fun/apps/<app>`)

Consume the manifest via jsDelivr first (CDN-cached, no GitHub API 60 req/hr limit) with `raw.githubusercontent.com` as automatic fallback, implemented in `site/app/utils/appReleaseManifest.ts` and `site/app/composables/useAppRelease.ts`:

```ts
import { useAppRelease } from '~/composables/useAppRelease'

const { load, manifest, recommendedAsset, versionLabel } = useAppRelease({
  repo: 'YunYouJun/saier',
  branch: 'release-meta',
  file: 'studio-latest.json',
})
```

- Primary CDN URL: `https://cdn.jsdelivr.net/gh/YunYouJun/saier@release-meta/studio-latest.json`
- Fallback Raw URL: `https://raw.githubusercontent.com/YunYouJun/saier/release-meta/studio-latest.json`
- Fallback UI CTA URL when offline: `https://github.com/YunYouJun/saier/releases`

When migrating binaries to COS / R2 / self-hosted CDN later, only update `--base-url` / `url` inside the manifest generator; landing pages and desktop auto-updaters need zero code changes.

### Desktop Auto-Updater & Manual Off Switch (`crates/saier-studio/src/updater.rs`)

Saier Studio desktop builds consume `studio-latest.json` natively on startup using zero extra Cargo dependencies:

- **Version propagation**: `scripts/bundle-windows-studio.ps1` and `scripts/bundle-macos-studio.sh` pass `SAIER_STUDIO_VERSION` at compile time (`saier_studio::app_version()`), while `build.rs` embeds it into Windows `VERSIONINFO`.
- **Silent fetch & SHA-256 verification**: Manifest lookup tries jsDelivr first with `raw.githubusercontent.com` fallback; downloads stream to `<app_data_dir>/updates/<version>/<asset>.part`, verify the manifest's 64-char SHA-256 hex digest with pure-Rust FIPS 180-4 hashing before renaming, and launch the verified `.exe` installer / `.dmg` image on user action.
- **Manual off switch**: Users can disable automatic startup update checks in **Settings -> Software Updates** (`auto_check_updates: false` persisted in `<app_data_dir>/preferences.json`) or directly from the update banner (**Disable Auto-Check**), or override via `SAIER_DISABLE_AUTO_UPDATE=1`. Manual **Check for Updates** always remains available on demand.

---

## 3. Zero-Compromise Desktop Release Profile

Desktop runtime latency and numerical correctness take priority over shaving the last megabyte:

1. **Cargo `[profile.release]`**:
   - Keep `opt-level = 3` (full loop unrolling & SIMD vectorization for raster/brush pipelines).
   - Use `lto = "fat"` and `codegen-units = 1` for cross-crate inlining and smaller dead-stripped binaries.
   - Use `strip = "symbols"` to trim symbol tables cleanly.
   - Keep default unwinding (`panic = "unwind"`, do **not** use `panic = "abort"`) so future parser/plugin recovery boundaries remain possible.
2. **macOS Bundling (`scripts/bundle-macos-studio.sh`)**:
   - Bundle `SDL3` inside `Contents/Frameworks/` via `@executable_path/../Frameworks/libSDL3.0.dylib` and verify `otool -L` reports zero `/opt/homebrew/` or `/usr/local/` references.
   - Package DMG with `-format ULFO` (LZFSE, supported macOS 10.11+) for faster mount decompression and smaller `.dmg` size without touching app bits.
   - Wrap `xcrun actool` `.icon` compilation with a clean fallback to `AppIcon.icns` so older Xcode runners do not abort.
3. **Windows Bundling**:
   - Link official MSVC `SDL3-devel-*-VC.zip` (`lib\x64\SDL3.lib`) and ship `SDL3.dll` directly alongside `saier-studio.exe` inside a single `.zip`.

---

## 4. External Media Tool Policy (FFmpeg On-Demand)

Never bundle static `ffmpeg` (`libx264` GPL, 30–80 MB per OS) inside default installers. Follow the 3-tier cascade implemented in `crates/saier-timelapse/src/video_io.rs`:

1. **Tier 1 (FFmpeg if present)**: Discover user-installed or app-managed `ffmpeg(.exe)` in `<app_data_dir>/bin` or `PATH`.
2. **Tier 2 (OS native hardware encoder)**: On macOS, invoke built-in `/usr/bin/avconvert` (`PresetHighestQuality`) over a temporary Photo-JPEG `.mov`.
3. **Tier 3 (Zero-dependency built-in muxer)**: Emit pure-Rust QuickTime Photo-JPEG `.mov` directly so exports never fail offline.
4. **On-Demand Installer**: Provide an explicit UI action that downloads a standalone `ffmpeg` binary into `<app_data_dir>/bin` on request.

---

## 5. Unsigned MVP Launch Guidance & Pre-Tag Checklist

Every release body should state first-launch steps clearly until Developer ID / Authenticode signing is enabled:

- **macOS Gatekeeper**: Right-click `Saier.app` -> **Open** (or **System Settings -> Privacy & Security -> Open Anyway**), or run `xattr -cr /Applications/Saier.app`.
- **Windows SmartScreen**: Extract the full `.zip` (keep `saier-studio.exe` and `SDL3.dll` in the same folder) and choose **More info -> Run anyway**.

**Before pushing an `<app>-vX.Y.Z` tag**:

1. Verify `CI` and `Rust` workflows pass green on `main`.
2. Run a `workflow_dispatch` dry-run on `main` to confirm cross-OS builds (especially `windows-studio` and `macos-studio`).
3. Push the annotated `<app>-vX.Y.Z` tag and confirm both the GitHub Release assets and `release-meta/<manifest>` updated cleanly.
