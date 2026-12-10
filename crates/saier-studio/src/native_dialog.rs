use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::updater::is_safe_http_url;

static DIALOG_OWNER_HWND: AtomicUsize = AtomicUsize::new(0);

/// Sets (or clears with `0`) the native owner `HWND` used as the modal parent for OS file dialogs.
pub fn set_native_dialog_owner_hwnd(hwnd: usize) {
    DIALOG_OWNER_HWND.store(hwnd, Ordering::Relaxed);
}

#[cfg(any(target_os = "windows", test))]
fn build_windows_filter_specs_inner(extensions: &[&str]) -> Vec<(String, String)> {
    let mut cleaned: Vec<String> = Vec::new();
    for raw in extensions {
        let ext = raw.trim().trim_start_matches('.');
        if ext.is_empty() {
            continue;
        }
        if !cleaned
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(ext))
        {
            cleaned.push(ext.to_owned());
        }
    }
    if cleaned.is_empty() {
        return vec![("All Files (*.*)".to_owned(), "*.*".to_owned())];
    }
    let mut specs = Vec::new();
    if cleaned.len() > 1 {
        let joined = cleaned
            .iter()
            .map(|ext| format!("*.{ext}"))
            .collect::<Vec<_>>()
            .join(";");
        specs.push((format!("Supported Files ({joined})"), joined));
    }
    for ext in &cleaned {
        let pat = format!("*.{ext}");
        specs.push((format!("{pat} ({pat})"), pat));
    }
    specs.push(("All Files (*.*)".to_owned(), "*.*".to_owned()));
    specs
}

/// Builds Windows COM `COMDLG_FILTERSPEC` `(label, pattern)` pairs from raw extension filters.
#[must_use]
pub fn build_windows_filter_specs(extensions: &[&str]) -> Vec<(String, String)> {
    build_windows_filter_specs_inner(extensions)
}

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
        windows_com::pick_open_file(title, extensions)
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
    let picked: Option<PathBuf> = {
        #[cfg(target_os = "macos")]
        {
            let mut res = None;
            let escaped_title = title.replace('"', "\\\"");
            let escaped_name = default_name.replace('"', "\\\"");
            let script = format!(
                "POSIX path of (choose file name with prompt \"{escaped_title}\" default name \"{escaped_name}\")"
            );
            if let Ok(out) = Command::new("osascript").args(["-e", &script]).output() {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                    if !s.is_empty() {
                        res = Some(PathBuf::from(s));
                    }
                }
            }
            res
        }

        #[cfg(target_os = "linux")]
        {
            let mut res = None;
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
                        res = Some(PathBuf::from(s));
                    }
                }
            } else if let Ok(out) = Command::new("kdialog")
                .args(["--getsavefilename", default_name, "--title", title])
                .output()
            {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                    if !s.is_empty() {
                        res = Some(PathBuf::from(s));
                    }
                }
            }
            res
        }

        #[cfg(target_os = "windows")]
        {
            windows_com::pick_save_file(title, default_name, extensions)
        }

        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            let _ = (title, default_name, extensions);
            None
        }
    };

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
        windows_com::pick_folder(title)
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

/// Probes that Windows COM `IFileOpenDialog` and `IFileSaveDialog` instantiate and configure cleanly.
#[cfg(target_os = "windows")]
pub fn probe_com_file_dialogs_ready() -> Result<(), String> {
    windows_com::probe_ready()
}

#[cfg(target_os = "windows")]
mod windows_com {
    use core::ffi::c_void;
    use std::path::PathBuf;
    use std::sync::atomic::Ordering;

    use super::{build_windows_filter_specs_inner, DIALOG_OWNER_HWND};

    const S_OK: i32 = 0;
    const S_FALSE: i32 = 1;
    const RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32 as i32;
    const CLSCTX_INPROC_SERVER: u32 = 0x1;
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const COINIT_DISABLE_OLE1DDE: u32 = 0x4;

    const FOS_OVERWRITEPROMPT: u32 = 0x0000_0002;
    const FOS_NOCHANGEDIR: u32 = 0x0000_0008;
    const FOS_PICKFOLDERS: u32 = 0x0000_0020;
    const FOS_FORCEFILESYSTEM: u32 = 0x0000_0040;
    const FOS_PATHMUSTEXIST: u32 = 0x0000_0800;
    const FOS_FILEMUSTEXIST: u32 = 0x0000_1000;
    const SIGDN_FILESYSPATH: u32 = 0x8005_8000;

    #[repr(C)]
    #[derive(Copy, Clone)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    struct ComDlgFilterSpec {
        psz_name: *const u16,
        psz_spec: *const u16,
    }

    const CLSID_FILE_OPEN_DIALOG: Guid = Guid {
        data1: 0xDC1C_5A9C,
        data2: 0xE88A,
        data3: 0x4DDE,
        data4: [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7],
    };

    const CLSID_FILE_SAVE_DIALOG: Guid = Guid {
        data1: 0xC0B4_E2F3,
        data2: 0xBA21,
        data3: 0x4773,
        data4: [0x8D, 0xBA, 0x33, 0x5E, 0xC9, 0x46, 0xEB, 0x8B],
    };

    const IID_IFILE_OPEN_DIALOG: Guid = Guid {
        data1: 0xD57C_7288,
        data2: 0xD4AD,
        data3: 0x4768,
        data4: [0xBE, 0x02, 0x9D, 0x96, 0x95, 0x32, 0xD9, 0x60],
    };

    const IID_IFILE_SAVE_DIALOG: Guid = Guid {
        data1: 0x84BC_CD23,
        data2: 0x5FDE,
        data3: 0x4CDB,
        data4: [0xAE, 0xA4, 0xAF, 0x64, 0xB8, 0x3D, 0x78, 0xAB],
    };

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_coinit: u32) -> i32;
        fn CoUninitialize();
        fn CoCreateInstance(
            rclsid: *const Guid,
            p_unk_outer: *mut c_void,
            dw_cls_context: u32,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> i32;
        fn CoTaskMemFree(pv: *mut c_void);
    }

    struct ComPtr(*mut c_void);

    impl ComPtr {
        fn from_raw(ptr: *mut c_void) -> Result<Self, String> {
            if ptr.is_null() {
                Err("COM returned null interface pointer".to_owned())
            } else {
                Ok(Self(ptr))
            }
        }

        fn as_ptr(&self) -> *mut c_void {
            self.0
        }

        unsafe fn vtable(&self) -> *const *const c_void {
            *(self.0.cast::<*const *const c_void>())
        }
    }

    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                        core::mem::transmute(*self.vtable().add(2));
                    let _ = release(self.0);
                }
            }
        }
    }

    struct StaGuard {
        uninit: bool,
    }

    impl Drop for StaGuard {
        fn drop(&mut self) {
            if self.uninit {
                unsafe { CoUninitialize() };
            }
        }
    }

    fn run_in_sta<F, R>(f: F) -> Result<R, String>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        let hr = unsafe {
            CoInitializeEx(
                core::ptr::null_mut(),
                COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
            )
        };
        if hr == S_OK || hr == S_FALSE {
            let _guard = StaGuard { uninit: true };
            return Ok(f());
        }
        if hr == RPC_E_CHANGED_MODE {
            let handle = std::thread::Builder::new()
                .name("saier-com-dialog".to_owned())
                .spawn(move || {
                    let th_hr = unsafe {
                        CoInitializeEx(
                            core::ptr::null_mut(),
                            COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
                        )
                    };
                    let _guard = StaGuard {
                        uninit: th_hr == S_OK || th_hr == S_FALSE,
                    };
                    f()
                })
                .map_err(|e| format!("spawn COM STA dialog thread: {e}"))?;
            return handle
                .join()
                .map_err(|_| "COM STA dialog thread panicked".to_owned());
        }
        Err(format!(
            "CoInitializeEx failed with HRESULT 0x{:08X}",
            hr as u32
        ))
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(core::iter::once(0)).collect()
    }

    fn check_hr(hr: i32, ctx: &str) -> Result<(), String> {
        if hr >= 0 {
            Ok(())
        } else {
            Err(format!("{ctx} failed with HRESULT 0x{:08X}", hr as u32))
        }
    }

    unsafe fn dialog_show(dialog: &ComPtr, owner: *mut c_void) -> i32 {
        let show: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 =
            core::mem::transmute(*dialog.vtable().add(3));
        show(dialog.as_ptr(), owner)
    }

    unsafe fn dialog_set_file_types(dialog: &ComPtr, extensions: &[&str]) -> Result<(), String> {
        let specs = build_windows_filter_specs_inner(extensions);
        let wide_pairs: Vec<(Vec<u16>, Vec<u16>)> = specs
            .iter()
            .map(|(name, pat)| (to_wide_null(name), to_wide_null(pat)))
            .collect();
        let com_specs: Vec<ComDlgFilterSpec> = wide_pairs
            .iter()
            .map(|(name, pat)| ComDlgFilterSpec {
                psz_name: name.as_ptr(),
                psz_spec: pat.as_ptr(),
            })
            .collect();
        let set_types: unsafe extern "system" fn(*mut c_void, u32, *const ComDlgFilterSpec) -> i32 =
            core::mem::transmute(*dialog.vtable().add(4));
        check_hr(
            set_types(dialog.as_ptr(), com_specs.len() as u32, com_specs.as_ptr()),
            "IFileDialog::SetFileTypes",
        )?;
        let set_idx: unsafe extern "system" fn(*mut c_void, u32) -> i32 =
            core::mem::transmute(*dialog.vtable().add(5));
        check_hr(set_idx(dialog.as_ptr(), 1), "IFileDialog::SetFileTypeIndex")
    }

    unsafe fn dialog_get_options(dialog: &ComPtr) -> Result<u32, String> {
        let mut opts = 0u32;
        let get_opts: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 =
            core::mem::transmute(*dialog.vtable().add(10));
        check_hr(
            get_opts(dialog.as_ptr(), &raw mut opts),
            "IFileDialog::GetOptions",
        )?;
        Ok(opts)
    }

    unsafe fn dialog_set_options(dialog: &ComPtr, opts: u32) -> Result<(), String> {
        let set_opts: unsafe extern "system" fn(*mut c_void, u32) -> i32 =
            core::mem::transmute(*dialog.vtable().add(9));
        check_hr(set_opts(dialog.as_ptr(), opts), "IFileDialog::SetOptions")
    }

    unsafe fn dialog_set_title(dialog: &ComPtr, title: &str) -> Result<(), String> {
        let wide = to_wide_null(title);
        let set_title: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 =
            core::mem::transmute(*dialog.vtable().add(17));
        check_hr(
            set_title(dialog.as_ptr(), wide.as_ptr()),
            "IFileDialog::SetTitle",
        )
    }

    unsafe fn dialog_set_file_name(dialog: &ComPtr, name: &str) -> Result<(), String> {
        let wide = to_wide_null(name);
        let set_name: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 =
            core::mem::transmute(*dialog.vtable().add(15));
        check_hr(
            set_name(dialog.as_ptr(), wide.as_ptr()),
            "IFileDialog::SetFileName",
        )
    }

    unsafe fn dialog_set_default_extension(dialog: &ComPtr, ext: &str) -> Result<(), String> {
        let clean = ext.trim().trim_start_matches('.');
        if clean.is_empty() {
            return Ok(());
        }
        let wide = to_wide_null(clean);
        let set_ext: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 =
            core::mem::transmute(*dialog.vtable().add(22));
        check_hr(
            set_ext(dialog.as_ptr(), wide.as_ptr()),
            "IFileDialog::SetDefaultExtension",
        )
    }

    unsafe fn dialog_result_path(dialog: &ComPtr) -> Option<PathBuf> {
        let mut item_raw: *mut c_void = core::ptr::null_mut();
        let get_result: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
            core::mem::transmute(*dialog.vtable().add(20));
        if get_result(dialog.as_ptr(), &raw mut item_raw) < 0 {
            return None;
        }
        let Ok(item) = ComPtr::from_raw(item_raw) else {
            return None;
        };
        let mut path_ptr: *mut u16 = core::ptr::null_mut();
        let get_display_name: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u16) -> i32 =
            core::mem::transmute(*item.vtable().add(5));
        if get_display_name(item.as_ptr(), SIGDN_FILESYSPATH, &raw mut path_ptr) < 0
            || path_ptr.is_null()
        {
            return None;
        }
        let mut len = 0usize;
        while *path_ptr.add(len) != 0 {
            len += 1;
        }
        let slice = core::slice::from_raw_parts(path_ptr, len);
        let s = String::from_utf16_lossy(slice);
        CoTaskMemFree(path_ptr.cast());
        (!s.is_empty()).then(|| PathBuf::from(s))
    }

    unsafe fn create_dialog(clsid: &Guid, iid: &Guid) -> Result<ComPtr, String> {
        let mut raw: *mut c_void = core::ptr::null_mut();
        let hr = CoCreateInstance(
            clsid,
            core::ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            iid,
            &raw mut raw,
        );
        check_hr(hr, "CoCreateInstance(IFileDialog)")?;
        ComPtr::from_raw(raw)
    }

    pub fn pick_open_file(title: &str, extensions: &[&str]) -> Option<PathBuf> {
        let title_owned = title.to_owned();
        let exts_owned: Vec<String> = extensions.iter().map(|s| (*s).to_owned()).collect();
        let owner = DIALOG_OWNER_HWND.load(Ordering::Relaxed);
        run_in_sta(move || unsafe {
            let dialog = create_dialog(&CLSID_FILE_OPEN_DIALOG, &IID_IFILE_OPEN_DIALOG).ok()?;
            let cur_opts = dialog_get_options(&dialog).unwrap_or(0);
            dialog_set_options(
                &dialog,
                cur_opts
                    | FOS_FORCEFILESYSTEM
                    | FOS_NOCHANGEDIR
                    | FOS_PATHMUSTEXIST
                    | FOS_FILEMUSTEXIST,
            )
            .ok()?;
            let _ = dialog_set_title(&dialog, &title_owned);
            let ext_refs: Vec<&str> = exts_owned.iter().map(String::as_str).collect();
            let _ = dialog_set_file_types(&dialog, &ext_refs);
            if dialog_show(&dialog, owner as *mut c_void) != S_OK {
                return None;
            }
            dialog_result_path(&dialog)
        })
        .ok()
        .flatten()
    }

    pub fn pick_save_file(title: &str, default_name: &str, extensions: &[&str]) -> Option<PathBuf> {
        let title_owned = title.to_owned();
        let name_owned = default_name.to_owned();
        let exts_owned: Vec<String> = extensions.iter().map(|s| (*s).to_owned()).collect();
        let owner = DIALOG_OWNER_HWND.load(Ordering::Relaxed);
        run_in_sta(move || unsafe {
            let dialog = create_dialog(&CLSID_FILE_SAVE_DIALOG, &IID_IFILE_SAVE_DIALOG).ok()?;
            let cur_opts = dialog_get_options(&dialog).unwrap_or(0);
            dialog_set_options(
                &dialog,
                cur_opts
                    | FOS_OVERWRITEPROMPT
                    | FOS_FORCEFILESYSTEM
                    | FOS_NOCHANGEDIR
                    | FOS_PATHMUSTEXIST,
            )
            .ok()?;
            let _ = dialog_set_title(&dialog, &title_owned);
            let _ = dialog_set_file_name(&dialog, &name_owned);
            let ext_refs: Vec<&str> = exts_owned.iter().map(String::as_str).collect();
            let _ = dialog_set_file_types(&dialog, &ext_refs);
            if let Some(first_ext) = ext_refs.first() {
                let _ = dialog_set_default_extension(&dialog, first_ext);
            }
            if dialog_show(&dialog, owner as *mut c_void) != S_OK {
                return None;
            }
            dialog_result_path(&dialog)
        })
        .ok()
        .flatten()
    }

    pub fn pick_folder(title: &str) -> Option<PathBuf> {
        let title_owned = title.to_owned();
        let owner = DIALOG_OWNER_HWND.load(Ordering::Relaxed);
        run_in_sta(move || unsafe {
            let dialog = create_dialog(&CLSID_FILE_OPEN_DIALOG, &IID_IFILE_OPEN_DIALOG).ok()?;
            let cur_opts = dialog_get_options(&dialog).unwrap_or(0);
            dialog_set_options(
                &dialog,
                cur_opts
                    | FOS_PICKFOLDERS
                    | FOS_FORCEFILESYSTEM
                    | FOS_NOCHANGEDIR
                    | FOS_PATHMUSTEXIST,
            )
            .ok()?;
            let _ = dialog_set_title(&dialog, &title_owned);
            if dialog_show(&dialog, owner as *mut c_void) != S_OK {
                return None;
            }
            dialog_result_path(&dialog)
        })
        .ok()
        .flatten()
    }

    pub fn probe_ready() -> Result<(), String> {
        run_in_sta(|| unsafe {
            let open_dlg = create_dialog(&CLSID_FILE_OPEN_DIALOG, &IID_IFILE_OPEN_DIALOG)?;
            let open_opts = dialog_get_options(&open_dlg)?;
            dialog_set_options(
                &open_dlg,
                open_opts | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | FOS_PATHMUSTEXIST,
            )?;
            dialog_set_title(&open_dlg, "Open")?;
            dialog_set_file_types(&open_dlg, &["saier", "psd", "png"])?;

            let save_dlg = create_dialog(&CLSID_FILE_SAVE_DIALOG, &IID_IFILE_SAVE_DIALOG)?;
            let save_opts = dialog_get_options(&save_dlg)?;
            dialog_set_options(
                &save_dlg,
                save_opts | FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR,
            )?;
            dialog_set_title(&save_dlg, "Save")?;
            dialog_set_file_name(&save_dlg, "untitled.saier")?;
            dialog_set_file_types(&save_dlg, &["saier"])?;
            dialog_set_default_extension(&save_dlg, "saier")?;
            Ok(())
        })?
    }
}

#[cfg(test)]
mod tests {
    use super::build_windows_filter_specs;

    #[test]
    fn windows_filter_specs_normalize_extensions_and_emit_combined_group() {
        assert_eq!(
            build_windows_filter_specs(&[]),
            vec![("All Files (*.*)".to_owned(), "*.*".to_owned())]
        );
        assert_eq!(
            build_windows_filter_specs(&[".saier", "", "  "]),
            vec![
                ("*.saier (*.saier)".to_owned(), "*.saier".to_owned()),
                ("All Files (*.*)".to_owned(), "*.*".to_owned()),
            ]
        );
        assert_eq!(
            build_windows_filter_specs(&[".png", "jpg", "PNG", ".psd"]),
            vec![
                (
                    "Supported Files (*.png;*.jpg;*.psd)".to_owned(),
                    "*.png;*.jpg;*.psd".to_owned()
                ),
                ("*.png (*.png)".to_owned(), "*.png".to_owned()),
                ("*.jpg (*.jpg)".to_owned(), "*.jpg".to_owned()),
                ("*.psd (*.psd)".to_owned(), "*.psd".to_owned()),
                ("All Files (*.*)".to_owned(), "*.*".to_owned()),
            ]
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_com_file_dialogs_instantiate_and_configure_without_powershell() {
        super::probe_com_file_dialogs_ready().unwrap();
    }
}
