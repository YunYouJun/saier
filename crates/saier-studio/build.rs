#[cfg(target_os = "windows")]
#[path = "src/app_icon.rs"]
mod app_icon;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=assets/AppIcon.icon/Assets/brush-stroke.png");
    println!("cargo::rerun-if-env-changed=SAIER_STUDIO_VERSION");

    #[cfg(target_os = "windows")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        if let Err(err) = embed_windows_resources() {
            panic!("failed to embed Windows resources: {err}");
        }
    }
}

#[cfg(target_os = "windows")]
fn embed_windows_resources() -> Result<(), Box<dyn std::error::Error>> {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").ok_or("OUT_DIR not set")?);
    let ico_path = out_dir.join("AppIcon.ico");
    let manifest_path = out_dir.join("saier-studio.manifest");
    let rc_path = out_dir.join("saier-studio.rc");
    let res_path = out_dir.join("saier-studio.res");

    let ico_bytes = app_icon::build_yunhui_ico_bytes()?;
    std::fs::write(&ico_path, ico_bytes)?;

    let studio_version = std::env::var("SAIER_STUDIO_VERSION")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());
    let (ver_major, ver_minor, ver_patch) = parse_pkg_version(&studio_version);
    let manifest_version = format!("{ver_major}.{ver_minor}.{ver_patch}.0");
    let rc_version_commas = format!("{ver_major},{ver_minor},{ver_patch},0");
    let rc_version_dots = format!("{ver_major}.{ver_minor}.{ver_patch}.0");

    let manifest_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity
    version="{manifest_version}"
    processorArchitecture="*"
    name="YunLeFun.SaierStudio"
    type="win32"
  />
  <description>云绘 · Saier Studio</description>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity
        type="win32"
        name="Microsoft.Windows.Common-Controls"
        version="6.0.0.0"
        processorArchitecture="*"
        publicKeyToken="6595b64144ccf1df"
        language="*"
      />
    </dependentAssembly>
  </dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
    </windowsSettings>
  </application>
</assembly>
"#
    );
    std::fs::write(&manifest_path, manifest_xml)?;

    let rc_content = format!(
        r#"#pragma code_page(65001)

1 ICON "AppIcon.ico"
1 24 "saier-studio.manifest"

1 VERSIONINFO
FILEVERSION {rc_version_commas}
PRODUCTVERSION {rc_version_commas}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "YunLeFun"
      VALUE "FileDescription", "云绘 · Saier Studio"
      VALUE "FileVersion", "{rc_version_dots}"
      VALUE "InternalName", "saier-studio"
      VALUE "LegalCopyright", "Copyright (C) YunLeFun (MPL-2.0)"
      VALUE "OriginalFilename", "saier-studio.exe"
      VALUE "ProductName", "云绘 (Saier Studio)"
      VALUE "ProductVersion", "{rc_version_dots}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0409, 1200
  END
END
"#
    );
    std::fs::write(&rc_path, rc_content)?;

    let (compiler, kind) = find_windows_rc().ok_or(
        "could not locate Windows resource compiler (rc.exe, llvm-rc, or windres). Install Windows SDK or set RC env var.",
    )?;

    let status = match kind {
        RcKind::Msvc => Command::new(&compiler)
            .current_dir(&out_dir)
            .args(["/nologo", "/c65001", "/fo"])
            .arg(&res_path)
            .arg(&rc_path)
            .status()?,
        RcKind::LlvmRc => Command::new(&compiler)
            .current_dir(&out_dir)
            .args(["/c65001", "/fo"])
            .arg(&res_path)
            .arg(&rc_path)
            .status()?,
        RcKind::Windres => Command::new(&compiler)
            .current_dir(&out_dir)
            .args(["-c", "65001", "-O", "coff", "-i"])
            .arg(&rc_path)
            .arg("-o")
            .arg(&res_path)
            .status()?,
    };
    if !status.success() {
        return Err(format!(
            "resource compiler {} exited with {status}",
            compiler.display()
        )
        .into());
    }

    // Link only into the saier-studio executable, not test binaries.
    if Path::new(&res_path).is_file() {
        println!(
            "cargo::rustc-link-arg-bin=saier-studio={}",
            res_path.display()
        );
    }
    Ok(())
}

#[cfg(target_os = "windows")]
enum RcKind {
    Msvc,
    LlvmRc,
    Windres,
}

#[cfg(target_os = "windows")]
fn parse_pkg_version(raw: &str) -> (u16, u16, u16) {
    let core = raw.split(['-', '+']).next().unwrap_or("0.1.0");
    let mut parts = core.split('.').map(|p| p.parse::<u16>().unwrap_or(0));
    let maj = parts.next().unwrap_or(0);
    let min = parts.next().unwrap_or(1);
    let pat = parts.next().unwrap_or(0);
    (maj, min, pat)
}

#[cfg(target_os = "windows")]
fn find_windows_rc() -> Option<(std::path::PathBuf, RcKind)> {
    use std::path::{Path, PathBuf};

    if let Some(rc_env) = std::env::var_os("RC") {
        let p = PathBuf::from(rc_env);
        if p.is_file() {
            return Some((p, RcKind::Msvc));
        }
    }

    let arch_dir = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => "x64",
    };

    if let Some(found) = find_on_path("rc.exe") {
        return Some((found, RcKind::Msvc));
    }

    if let (Some(sdk_dir), Some(sdk_ver)) = (
        std::env::var_os("WindowsSdkDir"),
        std::env::var_os("WindowsSdkVersion"),
    ) {
        let sdk_ver_str = sdk_ver.to_string_lossy();
        let ver_trimmed = sdk_ver_str.trim_end_matches(['\\', '/']);
        let cand = PathBuf::from(sdk_dir)
            .join("bin")
            .join(ver_trimmed)
            .join(arch_dir)
            .join("rc.exe");
        if cand.is_file() {
            return Some((cand, RcKind::Msvc));
        }
    }

    let mut kit_roots = vec![
        PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin"),
        PathBuf::from(r"C:\Program Files\Windows Kits\10\bin"),
    ];
    if let Some(pf86) = std::env::var_os("ProgramFiles(x86)") {
        kit_roots.push(Path::new(&pf86).join("Windows Kits").join("10").join("bin"));
    }
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        kit_roots.push(Path::new(&pf).join("Windows Kits").join("10").join("bin"));
    }

    let mut candidates: Vec<(Vec<u32>, PathBuf)> = Vec::new();
    for root in kit_roots {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let ver_name = entry.file_name();
            let ver_str = ver_name.to_string_lossy();
            let parsed_ver: Vec<u32> = ver_str
                .split('.')
                .filter_map(|part| part.parse::<u32>().ok())
                .collect();
            let rc_cand = entry.path().join(arch_dir).join("rc.exe");
            if rc_cand.is_file() {
                candidates.push((parsed_ver, rc_cand));
            }
        }
    }
    candidates.sort_by(|a, b| a.0.cmp(&b.0));
    if let Some((_, best)) = candidates.pop() {
        return Some((best, RcKind::Msvc));
    }

    for (exe, kind) in [
        ("llvm-rc.exe", RcKind::LlvmRc),
        ("llvm-rc", RcKind::LlvmRc),
        ("x86_64-w64-mingw32-windres.exe", RcKind::Windres),
        ("windres.exe", RcKind::Windres),
    ] {
        if let Some(found) = find_on_path(exe) {
            return Some((found, kind));
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn find_on_path(exe: &str) -> Option<std::path::PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let cand = dir.join(exe);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}
