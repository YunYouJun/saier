# Code signing policy

Saier Studio is an open-source drawing application distributed under the [MPL 2.0](https://github.com/YunYouJun/saier). Download it from the [official portal](https://saier.yunle.fun/download) or the matching [GitHub release](https://github.com/YunYouJun/saier/releases).

## Windows

**Studio 0.4.0 has no embedded Windows publisher signature.** The [signed verification record](https://github.com/YunYouJun/saier/attestations/80811321) covers the installer, portable archive and Windows CLI archive. The verification workflow compared the original [build artifacts](https://github.com/YunYouJun/saier/actions/runs/49215667675) against the GitHub release digests and the public CDN downloads. It did not change these files.

Use [GitHub CLI](https://cli.github.com/manual/gh_attestation_verify) to verify a downloaded 0.4.0 file. Replace the file name with either Windows ZIP name to verify that archive.

```powershell
gh attestation verify .\Saier-Studio-windows-x86_64-setup.exe -R YunYouJun/saier --signer-workflow YunYouJun/saier/.github/workflows/studio-verify.yml --predicate-type https://github.com/YunYouJun/saier/attestations/release-verification/v1 --deny-self-hosted-runners
```

For subsequent releases with build provenance, verify the release workflow and the exact tag. Set `$tag` to the tag displayed on the release page.

```powershell
gh attestation verify .\Saier-Studio-windows-x86_64-setup.exe -R YunYouJun/saier --signer-workflow YunYouJun/saier/.github/workflows/studio-release.yml --source-ref "refs/tags/$tag" --deny-self-hosted-runners
```

A GitHub attestation verifies the workflow's signed statement about the file. Windows checks the executable's Authenticode signature separately. To inspect it, run the following in PowerShell.

```powershell
Get-AuthenticodeSignature .\Saier-Studio-windows-x86_64-setup.exe |
  Format-List Status, SignerCertificate, TimeStamperCertificate
```

For a release advertised as signed, expect a valid signature, the announced publisher and a timestamp. Stop if these checks fail. For portable downloads, verify the ZIP before extraction and inspect `SaierWin.exe` and `saier_studio_ffi.dll` after extraction. (Historical 0.4.0 and earlier legacy egui packages shipped `saier-studio.exe`.)

## Planned Windows signing service

Saier has prepared a SignPath integration. The maintainer has yet to submit the Foundation application. If approved, the credit for releases using this service will be “Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/)”.

The planned signing scope includes the Saier-owned Windows binaries built from this repository: `SaierWin.exe`, `SaierWin.dll`, `saier_studio_ffi.dll`, the headless CLI (`saier-studio.exe`), the NSIS installer (`Saier-Studio-windows-x86_64-setup.exe`), and `Uninstall.exe`. The portable ZIP contains the same self-contained desktop binaries as the installer. Microsoft-signed `.NET` and Windows App SDK runtime DLLs are excluded from our signing requests.

The repository owner [YunYouJun](https://github.com/YunYouJun) maintains the project and is the proposed reviewer and signing approver. The [Foundation requirements](https://signpath.org/terms.html) include multi-factor authentication, review of outside contributions and manual approval of each signing request.

## Privacy and installation

The Windows installer creates per-user shortcuts, registers Saier project and brush file types, and adds Open With entries for PSD and SAI2 files. Windows Settings can remove the installation. The portable ZIP avoids installer registration.

Studio checks the official release manifest at startup by default. The update service receives normal HTTPS request metadata, including the connecting IP address. Fallback hosts include jsDelivr and GitHub. To disable automatic checks before launch, set `SAIER_DISABLE_AUTO_UPDATE=1`. You can also turn them off under **Settings → Software Updates**.

See the [YunLeFun privacy policy](https://www.yunle.fun/docs/privacy-policy), [GitHub privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement), [Cloudflare privacy policy](https://www.cloudflare.com/privacypolicy/) and [jsDelivr privacy policy](https://www.jsdelivr.com/terms/privacy-policy-jsdelivr-net).
