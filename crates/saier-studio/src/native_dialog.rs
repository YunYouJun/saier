use std::path::{Path, PathBuf};
use std::process::Command;

use crate::updater::is_safe_http_url;

/// Opens a native OS file-open dialog and returns the selected path, or `None` if cancelled/unavailable.
#[must_use]
pub fn pick_open_file(title: &str, extensions: &[&str]) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let type_clause = if extensions.is_empty() {
            String::new()
        } else {
            let quoted: Vec<String> = extensions
                .iter()
                .map(|ext| format!("\"{}\"", ext.trim_start_matches('.')))
                .collect();
            format!(" of type {{{}}}", quoted.join(", "))
        };
        let escaped_title = title.replace('"', "\\\"");
        let script =
            format!("POSIX path of (choose file with prompt \"{escaped_title}\"{type_clause})");
        let out = Command::new("osascript")
            .args(["-e", &script])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (!s.is_empty()).then(|| PathBuf::from(s))
    }

    #[cfg(target_os = "linux")]
    {
        let mut args = vec!["--file-selection".to_owned(), format!("--title={title}")];
        if !extensions.is_empty() {
            let pat: Vec<String> = extensions
                .iter()
                .map(|e| format!("*.{}", e.trim_start_matches('.')))
                .collect();
            args.push(format!("--file-filter={}", pat.join(" ")));
        }
        if let Ok(out) = Command::new("zenity").args(&args).output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                if !s.is_empty() {
                    return Some(PathBuf::from(s));
                }
            }
            return None;
        }
        let kfilter = if extensions.is_empty() {
            "*".to_owned()
        } else {
            extensions
                .iter()
                .map(|e| format!("*.{}", e.trim_start_matches('.')))
                .collect::<Vec<_>>()
                .join(" ")
        };
        let out = Command::new("kdialog")
            .args(["--getopenfilename", ".", &kfilter, "--title", title])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (!s.is_empty()).then(|| PathBuf::from(s))
    }

    #[cfg(target_os = "windows")]
    {
        let filter = if extensions.is_empty() {
            "All Files (*.*)|*.*".to_owned()
        } else {
            let pat: Vec<String> = extensions
                .iter()
                .map(|e| format!("*.{}", e.trim_start_matches('.')))
                .collect();
            let joined = pat.join(";");
            format!("Files ({joined})|{joined}|All Files (*.*)|*.*")
        };
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms; \
             $d = New-Object System.Windows.Forms.OpenFileDialog; \
             $d.Title = '{}'; $d.Filter = '{}'; \
             if ($d.ShowDialog() -eq 'OK') {{ $d.FileName }}",
            title.replace('\'', "''"),
            filter.replace('\'', "''"),
        );
        let out = Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (!s.is_empty()).then(|| PathBuf::from(s))
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = (title, extensions);
        None
    }
}

/// Opens a native OS file-save dialog and returns the chosen path (with default extension ensured if missing).
#[must_use]
pub fn pick_save_file(title: &str, default_name: &str, extensions: &[&str]) -> Option<PathBuf> {
    let mut picked: Option<PathBuf> = None;

    #[cfg(target_os = "macos")]
    {
        let escaped_title = title.replace('"', "\\\"");
        let escaped_name = default_name.replace('"', "\\\"");
        let script = format!(
            "POSIX path of (choose file name with prompt \"{escaped_title}\" default name \"{escaped_name}\")"
        );
        if let Ok(out) = Command::new("osascript").args(["-e", &script]).output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                if !s.is_empty() {
                    picked = Some(PathBuf::from(s));
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        let mut args = vec![
            "--file-selection".to_owned(),
            "--save".to_owned(),
            "--confirm-overwrite".to_owned(),
            format!("--title={title}"),
            format!("--filename={default_name}"),
        ];
        if !extensions.is_empty() {
            let pat: Vec<String> = extensions
                .iter()
                .map(|e| format!("*.{}", e.trim_start_matches('.')))
                .collect();
            args.push(format!("--file-filter={}", pat.join(" ")));
        }
        if let Ok(out) = Command::new("zenity").args(&args).output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                if !s.is_empty() {
                    picked = Some(PathBuf::from(s));
                }
            }
        } else if let Ok(out) = Command::new("kdialog")
            .args(["--getsavefilename", default_name, "--title", title])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                if !s.is_empty() {
                    picked = Some(PathBuf::from(s));
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        let filter = if extensions.is_empty() {
            "All Files (*.*)|*.*".to_owned()
        } else {
            let pat: Vec<String> = extensions
                .iter()
                .map(|e| format!("*.{}", e.trim_start_matches('.')))
                .collect();
            let joined = pat.join(";");
            format!("Files ({joined})|{joined}|All Files (*.*)|*.*")
        };
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms; \
             $d = New-Object System.Windows.Forms.SaveFileDialog; \
             $d.Title = '{}'; $d.FileName = '{}'; $d.Filter = '{}'; \
             if ($d.ShowDialog() -eq 'OK') {{ $d.FileName }}",
            title.replace('\'', "''"),
            default_name.replace('\'', "''"),
            filter.replace('\'', "''"),
        );
        if let Ok(out) = Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                if !s.is_empty() {
                    picked = Some(PathBuf::from(s));
                }
            }
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = (title, default_name, extensions);
    }

    if let Some(mut path) = picked {
        if path.extension().is_none() {
            if let Some(ext) = extensions.first() {
                path.set_extension(ext.trim_start_matches('.'));
            }
        }
        Some(path)
    } else {
        None
    }
}

/// Opens a native OS folder selection dialog and returns the selected directory path.
#[must_use]
pub fn pick_folder(title: &str) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let escaped_title = title.replace('"', "\\\"");
        let script = format!("POSIX path of (choose folder with prompt \"{escaped_title}\")");
        let out = Command::new("osascript")
            .args(["-e", &script])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (!s.is_empty()).then(|| PathBuf::from(s))
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = Command::new("zenity")
            .args([
                "--file-selection",
                "--directory",
                &format!("--title={title}"),
            ])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                if !s.is_empty() {
                    return Some(PathBuf::from(s));
                }
            }
            return None;
        }
        let out = Command::new("kdialog")
            .args(["--getexistingdirectory", ".", "--title", title])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (!s.is_empty()).then(|| PathBuf::from(s))
    }

    #[cfg(target_os = "windows")]
    {
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms; \
             $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
             $d.Description = '{}'; \
             if ($d.ShowDialog() -eq 'OK') {{ $d.SelectedPath }}",
            title.replace('\'', "''"),
        );
        let out = Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        (!s.is_empty()).then(|| PathBuf::from(s))
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = title;
        None
    }
}

/// Opens a validated `http://` or `https://` URL in the default OS browser.
pub fn open_external_url(url: &str) -> Result<(), String> {
    if !is_safe_http_url(url) {
        return Err(format!("refused unsafe URL '{url}'"));
    }

    #[cfg(target_os = "windows")]
    {
        Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn()
            .map_err(|e| format!("failed to open URL in browser: {e}"))?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("/usr/bin/open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("failed to open URL in browser: {e}"))?;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|e| format!("failed to open URL in browser: {e}"))?;
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        Err("opening external URLs is not supported on this platform".to_owned())
    }
}

/// Reveals a file or opens a directory in the OS file manager.
pub fn reveal_path_in_file_manager(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        if path.is_file() {
            Command::new("explorer.exe")
                .arg(format!("/select,{}", path.display()))
                .spawn()
                .map_err(|e| format!("failed to open Explorer for {}: {e}", path.display()))?;
        } else {
            Command::new("explorer.exe")
                .arg(path)
                .spawn()
                .map_err(|e| format!("failed to open Explorer for {}: {e}", path.display()))?;
        }
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        if path.is_file() {
            Command::new("/usr/bin/open")
                .arg("-R")
                .arg(path)
                .spawn()
                .map_err(|e| format!("failed to reveal {} in Finder: {e}", path.display()))?;
        } else {
            Command::new("/usr/bin/open")
                .arg(path)
                .spawn()
                .map_err(|e| format!("failed to open {} in Finder: {e}", path.display()))?;
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        let target = if path.is_file() {
            path.parent().unwrap_or(path)
        } else {
            path
        };
        Command::new("xdg-open")
            .arg(target)
            .spawn()
            .map_err(|e| format!("failed to open {}: {e}", target.display()))?;
        Ok(())
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = path;
        Err("opening file manager is not supported on this platform".to_owned())
    }
}
