//! First-party on-demand component manager (ADR D20 / M11-03).
//!
//! Manages heavy, out-of-process tools (`ffmpeg`, `blender`) under `<app_data_dir>/components/`
//! with SHA-256 verification, atomic `current/` ↔ `previous/` activation, rollback, clean
//! uninstall, and graceful fallback to system binaries / OS hardware encoders.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use saier_storage::sha256_hex;

use crate::blender_runtime::{detect_blender_fast, BlenderInstallSource};
use crate::plugin::validate_extension_id;
use crate::prefs::components_dir;
use crate::updater::download_url_to_path_with_timeout;

pub const COMPONENT_ID_FFMPEG: &str = "ffmpeg";
pub const COMPONENT_ID_BLENDER: &str = "blender";

static COMPONENT_NONCE: AtomicU64 = AtomicU64::new(1);

/// Lifecycle state of an on-demand first-party component.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentState {
    #[default]
    NotInstalled,
    SystemAvailable,
    Installed,
    Installing,
    Failed,
}

impl ComponentState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotInstalled => "not_installed",
            Self::SystemAvailable => "system_available",
            Self::Installed => "installed",
            Self::Installing => "installing",
            Self::Failed => "failed",
        }
    }
}

/// UI-facing snapshot view of one managed component.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentStatusView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub state: ComponentState,
    pub version: Option<String>,
    pub previous_version: Option<String>,
    pub can_rollback: bool,
    pub resolved_path: Option<String>,
    pub managed: bool,
    pub sha256: Option<String>,
    pub progress_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ComponentSlotMeta {
    version: String,
    sha256: String,
    entry_name: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ComponentRegistryEntry {
    active: Option<ComponentSlotMeta>,
    previous: Option<ComponentSlotMeta>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ComponentRegistryFile {
    #[serde(default)]
    entries: BTreeMap<String, ComponentRegistryEntry>,
}

struct ComponentProgress {
    component_id: String,
    downloaded: u64,
    total: Option<u64>,
    done: bool,
    result: Option<Result<String, String>>,
}

struct ComponentWorkerHandle {
    cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<ComponentProgress>>,
}

/// Registry and installer for first-party on-demand components.
pub struct ComponentManager {
    root_dir: PathBuf,
    registry: ComponentRegistryFile,
    last_errors: BTreeMap<String, String>,
    cached_statuses: Vec<ComponentStatusView>,
    worker: Option<ComponentWorkerHandle>,
    blender_custom_path: Option<String>,
}

impl Default for ComponentManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ComponentManager {
    #[must_use]
    pub fn new() -> Self {
        Self::new_at(components_dir())
    }

    #[must_use]
    pub fn new_at(root_dir: PathBuf) -> Self {
        let registry = load_registry(&root_dir);
        let mut mgr = Self {
            root_dir,
            registry,
            last_errors: BTreeMap::new(),
            cached_statuses: Vec::new(),
            worker: None,
            blender_custom_path: None,
        };
        mgr.refresh();
        mgr
    }

    #[must_use]
    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    pub fn set_blender_custom_path(&mut self, custom_path: Option<String>) {
        self.blender_custom_path = custom_path;
        self.refresh();
    }

    #[must_use]
    pub fn statuses(&self) -> &[ComponentStatusView] {
        &self.cached_statuses
    }

    #[must_use]
    pub const fn is_busy(&self) -> bool {
        self.worker.is_some()
    }

    /// Re-scans managed slots and OS/PATH fallbacks, updating cached component statuses.
    pub fn refresh(&mut self) {
        self.registry = load_registry(&self.root_dir);
        let active_job = self.worker.as_ref().and_then(|w| {
            w.progress
                .lock()
                .ok()
                .map(|p| (p.component_id.clone(), p.downloaded, p.total))
        });

        let mut list = vec![
            self.build_ffmpeg_status(&active_job),
            self.build_blender_status(&active_job),
        ];
        // Include any extra managed entries registered in tests or future catalogs.
        for id in self.registry.entries.keys() {
            if id != COMPONENT_ID_FFMPEG && id != COMPONENT_ID_BLENDER {
                list.push(self.build_generic_status(id, id, "按需扩展组件", &active_job));
            }
        }
        self.cached_statuses = list;
    }

    /// Updates `saier_timelapse`'s global managed FFmpeg search directory to point at this
    /// manager's active `ffmpeg/current` slot (or clears it when uninstalled).
    pub fn sync_global_ffmpeg_dir(&self) {
        let managed_bin = self
            .managed_entry_path(COMPONENT_ID_FFMPEG)
            .and_then(|p| p.parent().map(Path::to_path_buf));
        saier_timelapse::set_managed_ffmpeg_bin_dir(managed_bin);
    }

    /// Resolves the managed active executable/entry path for `component_id`, if installed.
    #[must_use]
    pub fn managed_entry_path(&self, component_id: &str) -> Option<PathBuf> {
        let slot = self.registry.entries.get(component_id)?.active.as_ref()?;
        let p = self
            .root_dir
            .join(component_id)
            .join("current")
            .join(&slot.entry_name);
        p.is_file().then_some(p)
    }

    fn build_ffmpeg_status(
        &self,
        active_job: &Option<(String, u64, Option<u64>)>,
    ) -> ComponentStatusView {
        let entry = self.registry.entries.get(COMPONENT_ID_FFMPEG);
        let active_meta = entry.and_then(|e| e.active.as_ref());
        let prev_meta = entry.and_then(|e| e.previous.as_ref());
        let managed_path = self.managed_entry_path(COMPONENT_ID_FFMPEG);
        let can_rollback = prev_meta.is_some()
            && self
                .root_dir
                .join(COMPONENT_ID_FFMPEG)
                .join("previous")
                .is_dir();

        if let Some((job_id, done_bytes, total_bytes)) = active_job {
            if job_id == COMPONENT_ID_FFMPEG {
                return ComponentStatusView {
                    id: COMPONENT_ID_FFMPEG.to_owned(),
                    name: "FFmpeg".to_owned(),
                    description:
                        "可选高质量 H.264/HEVC 延时视频编码组件（卸载后自动回退系统编码器）"
                            .to_owned(),
                    state: ComponentState::Installing,
                    version: active_meta.map(|m| m.version.clone()),
                    previous_version: prev_meta.map(|m| m.version.clone()),
                    can_rollback,
                    resolved_path: managed_path.map(|p| p.to_string_lossy().into_owned()),
                    managed: true,
                    sha256: active_meta.map(|m| m.sha256.clone()),
                    progress_bytes: Some(*done_bytes),
                    total_bytes: *total_bytes,
                    error: None,
                };
            }
        }

        if let Some(err) = self.last_errors.get(COMPONENT_ID_FFMPEG) {
            return ComponentStatusView {
                id: COMPONENT_ID_FFMPEG.to_owned(),
                name: "FFmpeg".to_owned(),
                description: "可选高质量 H.264/HEVC 延时视频编码组件（卸载后自动回退系统编码器）"
                    .to_owned(),
                state: ComponentState::Failed,
                version: active_meta.map(|m| m.version.clone()),
                previous_version: prev_meta.map(|m| m.version.clone()),
                can_rollback,
                resolved_path: managed_path.map(|p| p.to_string_lossy().into_owned()),
                managed: active_meta.is_some(),
                sha256: active_meta.map(|m| m.sha256.clone()),
                progress_bytes: None,
                total_bytes: None,
                error: Some(err.clone()),
            };
        }

        if let Some(path) = managed_path {
            return ComponentStatusView {
                id: COMPONENT_ID_FFMPEG.to_owned(),
                name: "FFmpeg".to_owned(),
                description: "可选高质量 H.264/HEVC 延时视频编码组件（卸载后自动回退系统编码器）"
                    .to_owned(),
                state: ComponentState::Installed,
                version: active_meta.map(|m| m.version.clone()),
                previous_version: prev_meta.map(|m| m.version.clone()),
                can_rollback,
                resolved_path: Some(path.to_string_lossy().into_owned()),
                managed: true,
                sha256: active_meta.map(|m| m.sha256.clone()),
                progress_bytes: None,
                total_bytes: None,
                error: None,
            };
        }

        let sys_ffmpeg = saier_timelapse::find_ffmpeg(None);
        ComponentStatusView {
            id: COMPONENT_ID_FFMPEG.to_owned(),
            name: "FFmpeg".to_owned(),
            description: "可选高质量 H.264/HEVC 延时视频编码组件（卸载后自动回退系统编码器）"
                .to_owned(),
            state: if sys_ffmpeg.is_some() {
                ComponentState::SystemAvailable
            } else {
                ComponentState::NotInstalled
            },
            version: None,
            previous_version: prev_meta.map(|m| m.version.clone()),
            can_rollback,
            resolved_path: sys_ffmpeg.map(|p| p.to_string_lossy().into_owned()),
            managed: false,
            sha256: None,
            progress_bytes: None,
            total_bytes: None,
            error: None,
        }
    }

    fn build_blender_status(
        &self,
        active_job: &Option<(String, u64, Option<u64>)>,
    ) -> ComponentStatusView {
        let entry = self.registry.entries.get(COMPONENT_ID_BLENDER);
        let active_meta = entry.and_then(|e| e.active.as_ref());
        let prev_meta = entry.and_then(|e| e.previous.as_ref());
        let can_rollback = prev_meta.is_some()
            && self
                .root_dir
                .join(COMPONENT_ID_BLENDER)
                .join("previous")
                .is_dir();

        if let Some((job_id, done_bytes, total_bytes)) = active_job {
            if job_id == COMPONENT_ID_BLENDER {
                return ComponentStatusView {
                    id: COMPONENT_ID_BLENDER.to_owned(),
                    name: "Blender 3D".to_owned(),
                    description: "可选外部 3D 白模与视角联动引擎（按需挂载，不占用主安装包体积）"
                        .to_owned(),
                    state: ComponentState::Installing,
                    version: active_meta.map(|m| m.version.clone()),
                    previous_version: prev_meta.map(|m| m.version.clone()),
                    can_rollback,
                    resolved_path: None,
                    managed: true,
                    sha256: active_meta.map(|m| m.sha256.clone()),
                    progress_bytes: Some(*done_bytes),
                    total_bytes: *total_bytes,
                    error: None,
                };
            }
        }

        if let Some(err) = self.last_errors.get(COMPONENT_ID_BLENDER) {
            return ComponentStatusView {
                id: COMPONENT_ID_BLENDER.to_owned(),
                name: "Blender 3D".to_owned(),
                description: "可选外部 3D 白模与视角联动引擎（按需挂载，不占用主安装包体积）"
                    .to_owned(),
                state: ComponentState::Failed,
                version: active_meta.map(|m| m.version.clone()),
                previous_version: prev_meta.map(|m| m.version.clone()),
                can_rollback,
                resolved_path: None,
                managed: active_meta.is_some(),
                sha256: active_meta.map(|m| m.sha256.clone()),
                progress_bytes: None,
                total_bytes: None,
                error: Some(err.clone()),
            };
        }

        if let Some(path) = self.managed_entry_path(COMPONENT_ID_BLENDER) {
            return ComponentStatusView {
                id: COMPONENT_ID_BLENDER.to_owned(),
                name: "Blender 3D".to_owned(),
                description: "可选外部 3D 白模与视角联动引擎（按需挂载，不占用主安装包体积）"
                    .to_owned(),
                state: ComponentState::Installed,
                version: active_meta.map(|m| m.version.clone()),
                previous_version: prev_meta.map(|m| m.version.clone()),
                can_rollback,
                resolved_path: Some(path.to_string_lossy().into_owned()),
                managed: true,
                sha256: active_meta.map(|m| m.sha256.clone()),
                progress_bytes: None,
                total_bytes: None,
                error: None,
            };
        }

        let detected = detect_blender_fast(self.blender_custom_path.as_deref());
        let (state, managed, version, resolved_path) = match detected {
            Some(inst) => {
                let is_managed = inst.source == BlenderInstallSource::Managed;
                (
                    if is_managed {
                        ComponentState::Installed
                    } else {
                        ComponentState::SystemAvailable
                    },
                    is_managed,
                    inst.version,
                    Some(inst.executable.to_string_lossy().into_owned()),
                )
            }
            None => (ComponentState::NotInstalled, false, None, None),
        };
        ComponentStatusView {
            id: COMPONENT_ID_BLENDER.to_owned(),
            name: "Blender 3D".to_owned(),
            description: "可选外部 3D 白模与视角联动引擎（按需挂载，不占用主安装包体积）"
                .to_owned(),
            state,
            version,
            previous_version: prev_meta.map(|m| m.version.clone()),
            can_rollback,
            resolved_path,
            managed,
            sha256: None,
            progress_bytes: None,
            total_bytes: None,
            error: None,
        }
    }

    fn build_generic_status(
        &self,
        id: &str,
        name: &str,
        description: &str,
        active_job: &Option<(String, u64, Option<u64>)>,
    ) -> ComponentStatusView {
        let entry = self.registry.entries.get(id);
        let active_meta = entry.and_then(|e| e.active.as_ref());
        let prev_meta = entry.and_then(|e| e.previous.as_ref());
        let managed_path = self.managed_entry_path(id);
        let can_rollback = prev_meta.is_some() && self.root_dir.join(id).join("previous").is_dir();
        let state = if active_job.as_ref().is_some_and(|(jid, _, _)| jid == id) {
            ComponentState::Installing
        } else if self.last_errors.contains_key(id) {
            ComponentState::Failed
        } else if managed_path.is_some() {
            ComponentState::Installed
        } else {
            ComponentState::NotInstalled
        };
        ComponentStatusView {
            id: id.to_owned(),
            name: name.to_owned(),
            description: description.to_owned(),
            state,
            version: active_meta.map(|m| m.version.clone()),
            previous_version: prev_meta.map(|m| m.version.clone()),
            can_rollback,
            resolved_path: managed_path.map(|p| p.to_string_lossy().into_owned()),
            managed: active_meta.is_some(),
            sha256: active_meta.map(|m| m.sha256.clone()),
            progress_bytes: None,
            total_bytes: None,
            error: self.last_errors.get(id).cloned(),
        }
    }

    /// Synchronously installs a component from a local binary file with optional SHA-256 verification
    /// and atomic `current/` ↔ `previous/` activation.
    pub fn install_from_local_path(
        &mut self,
        component_id: &str,
        source_path: &Path,
        version: &str,
        expected_sha256: Option<&str>,
    ) -> Result<String, String> {
        let msg = install_component_file_atomic(
            &self.root_dir,
            component_id,
            source_path,
            version,
            expected_sha256,
        );
        match &msg {
            Ok(_) => {
                self.last_errors.remove(component_id);
            }
            Err(err) => {
                self.last_errors
                    .insert(component_id.to_owned(), err.clone());
            }
        }
        self.refresh();
        msg
    }

    /// Starts an asynchronous HTTP(S) component download + SHA-256 verification + atomic activation.
    pub fn start_url_install(
        &mut self,
        component_id: String,
        url: String,
        version: String,
        expected_sha256: String,
        total_bytes: Option<u64>,
    ) -> Result<(), String> {
        if self.worker.is_some() {
            return Err("已有组件安装任务正在进行".to_owned());
        }
        validate_extension_id(&component_id)?;
        let expected = expected_sha256.trim().to_ascii_lowercase();
        if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("组件 SHA-256 校验值格式无效（必须为 64 位十六进制）".to_owned());
        }
        self.last_errors.remove(&component_id);

        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new(ComponentProgress {
            component_id: component_id.clone(),
            downloaded: 0,
            total: total_bytes,
            done: false,
            result: None,
        }));
        let root_dir = self.root_dir.clone();
        let cancel_bg = cancel.clone();
        let progress_bg = progress.clone();

        thread::spawn(move || {
            let nonce = format!(
                "{}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos()),
                COMPONENT_NONCE.fetch_add(1, Ordering::Relaxed)
            );
            let comp_dir = root_dir.join(&component_id);
            let part_path = comp_dir.join(format!(".download-{nonce}.part"));
            let outcome = (|| -> Result<String, String> {
                fs::create_dir_all(&comp_dir).map_err(|e| format!("创建组件目录失败: {e}"))?;
                download_url_to_path_with_timeout(&url, &part_path, 300)?;
                if cancel_bg.load(Ordering::Relaxed) {
                    return Err("已取消组件下载".to_owned());
                }
                if let Ok(meta) = fs::metadata(&part_path) {
                    if let Ok(mut p) = progress_bg.lock() {
                        p.downloaded = meta.len();
                    }
                }
                install_component_file_atomic(
                    &root_dir,
                    &component_id,
                    &part_path,
                    &version,
                    Some(&expected),
                )
            })();
            let _ = fs::remove_file(&part_path);
            if let Ok(mut p) = progress_bg.lock() {
                p.done = true;
                p.result = Some(outcome);
            }
        });

        self.worker = Some(ComponentWorkerHandle { cancel, progress });
        self.refresh();
        Ok(())
    }

    /// Requests cancellation of any in-flight component download job.
    pub fn cancel_active_job(&mut self) {
        if let Some(worker) = &self.worker {
            worker.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Polls background download progress. Returns `Some(result)` when a job completes.
    pub fn poll(&mut self) -> Option<Result<String, String>> {
        let Some(worker) = &self.worker else {
            return None;
        };
        let (done, cid, result) = {
            let Ok(mut p) = worker.progress.lock() else {
                return None;
            };
            (p.done, p.component_id.clone(), p.result.take())
        };
        if !done {
            return None;
        }
        self.worker = None;
        if let Some(ref res) = result {
            match res {
                Ok(_) => {
                    self.last_errors.remove(&cid);
                }
                Err(err) => {
                    self.last_errors.insert(cid, err.clone());
                }
            }
        }
        self.refresh();
        result
    }

    /// Atomically swaps `current/` ↔ `previous/` for `component_id`.
    pub fn rollback(&mut self, component_id: &str) -> Result<String, String> {
        validate_extension_id(component_id)?;
        let mut reg = load_registry(&self.root_dir);
        let entry = reg
            .entries
            .get_mut(component_id)
            .ok_or_else(|| format!("未找到组件记录: {component_id}"))?;
        let prev_meta = entry
            .previous
            .clone()
            .ok_or_else(|| format!("组件「{component_id}」没有可回滚的上一版本"))?;
        let comp_dir = self.root_dir.join(component_id);
        let cur_dir = comp_dir.join("current");
        let prev_dir = comp_dir.join("previous");
        if !prev_dir.is_dir() {
            return Err("上一版本目录不存在，无法回滚".to_owned());
        }
        let swap_dir = comp_dir.join(format!(
            ".rollback-swap-{}",
            COMPONENT_NONCE.fetch_add(1, Ordering::Relaxed)
        ));
        let had_cur = cur_dir.is_dir();
        if had_cur {
            fs::rename(&cur_dir, &swap_dir).map_err(|e| format!("暂存当前版本失败: {e}"))?;
        }
        if let Err(err) = fs::rename(&prev_dir, &cur_dir) {
            if had_cur {
                let _ = fs::rename(&swap_dir, &cur_dir);
            }
            return Err(format!("恢复上一版本失败: {err}"));
        }
        if had_cur {
            let _ = fs::rename(&swap_dir, &prev_dir);
        }
        let old_active = entry.active.replace(prev_meta.clone());
        entry.previous = old_active;
        save_registry(&self.root_dir, &reg)?;
        self.last_errors.remove(component_id);
        self.refresh();
        Ok(format!(
            "已将组件「{component_id}」回滚至 v{}",
            prev_meta.version
        ))
    }

    /// Removes managed `current/` and `previous/` slots for `component_id` while leaving
    /// OS/system fallbacks intact.
    pub fn uninstall(&mut self, component_id: &str) -> Result<String, String> {
        validate_extension_id(component_id)?;
        let comp_dir = self.root_dir.join(component_id);
        if comp_dir.is_dir() {
            fs::remove_dir_all(&comp_dir).map_err(|e| format!("删除组件目录失败: {e}"))?;
        }
        let mut reg = load_registry(&self.root_dir);
        reg.entries.remove(component_id);
        save_registry(&self.root_dir, &reg)?;
        self.last_errors.remove(component_id);
        self.refresh();
        Ok(format!("已卸载托管组件「{component_id}」"))
    }
}

/// Resolves the managed active entry path for `component_id` under `<components_dir()>`
/// without spawning subprocesses or constructing a full [`ComponentManager`].
#[must_use]
pub fn managed_component_entry_path(component_id: &str) -> Option<PathBuf> {
    managed_component_entry_path_at(&components_dir(), component_id)
}

#[must_use]
pub(crate) fn managed_component_entry_path_at(
    root_dir: &Path,
    component_id: &str,
) -> Option<PathBuf> {
    let reg = load_registry(root_dir);
    let slot = reg.entries.get(component_id)?.active.as_ref()?;
    let p = root_dir
        .join(component_id)
        .join("current")
        .join(&slot.entry_name);
    p.is_file().then_some(p)
}

fn default_entry_name(component_id: &str, source_path: &Path) -> String {
    match component_id {
        COMPONENT_ID_FFMPEG => {
            if cfg!(windows) {
                "ffmpeg.exe".to_owned()
            } else {
                "ffmpeg".to_owned()
            }
        }
        COMPONENT_ID_BLENDER => {
            if cfg!(windows) {
                "blender.exe".to_owned()
            } else {
                "blender".to_owned()
            }
        }
        _ => source_path
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(component_id)
            .to_owned(),
    }
}

fn install_component_file_atomic(
    root_dir: &Path,
    component_id: &str,
    source_path: &Path,
    version: &str,
    expected_sha256: Option<&str>,
) -> Result<String, String> {
    validate_extension_id(component_id)?;
    if version.trim().is_empty() {
        return Err("组件版本号不能为空".to_owned());
    }
    if !source_path.is_file() {
        return Err(format!("组件源文件不存在: {}", source_path.display()));
    }
    let bytes = fs::read(source_path).map_err(|e| format!("读取组件文件失败: {e}"))?;
    let actual_sha = sha256_hex(&bytes);
    if let Some(expected) = expected_sha256.map(|s| s.trim().to_ascii_lowercase()) {
        if !expected.is_empty() && actual_sha != expected {
            return Err(format!(
                "组件 SHA-256 校验失败: 实际 {actual_sha}, 期望 {expected}"
            ));
        }
    }

    let comp_dir = root_dir.join(component_id);
    fs::create_dir_all(&comp_dir).map_err(|e| format!("创建组件目录失败: {e}"))?;
    let entry_name = default_entry_name(component_id, source_path);
    let staging = comp_dir.join(format!(
        ".staging-{}-{}",
        std::process::id(),
        COMPONENT_NONCE.fetch_add(1, Ordering::Relaxed)
    ));
    let cur_dir = comp_dir.join("current");
    let prev_dir = comp_dir.join("previous");
    let old_prev = comp_dir.join(format!(
        ".old-prev-{}",
        COMPONENT_NONCE.fetch_add(1, Ordering::Relaxed)
    ));

    fs::create_dir_all(&staging).map_err(|e| format!("创建组件暂存目录失败: {e}"))?;
    let staged_entry = staging.join(&entry_name);
    if let Err(err) = fs::write(&staged_entry, &bytes) {
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("写入组件文件失败: {err}"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = fs::set_permissions(&staged_entry, fs::Permissions::from_mode(0o755));
    }

    let had_prev = prev_dir.is_dir();
    if had_prev {
        let _ = fs::rename(&prev_dir, &old_prev);
    }
    let had_cur = cur_dir.is_dir();
    if had_cur {
        if let Err(err) = fs::rename(&cur_dir, &prev_dir) {
            if had_prev {
                let _ = fs::rename(&old_prev, &prev_dir);
            }
            let _ = fs::remove_dir_all(&staging);
            return Err(format!("归档旧版本组件失败: {err}"));
        }
    }
    if let Err(err) = fs::rename(&staging, &cur_dir) {
        if had_cur {
            let _ = fs::rename(&prev_dir, &cur_dir);
        }
        if had_prev {
            let _ = fs::rename(&old_prev, &prev_dir);
        }
        let _ = fs::remove_dir_all(&staging);
        return Err(format!("激活新版本组件失败: {err}"));
    }
    if had_prev {
        let _ = fs::remove_dir_all(&old_prev);
    }

    let mut reg = load_registry(root_dir);
    let slot_entry = reg.entries.entry(component_id.to_owned()).or_default();
    let previous = slot_entry.active.take();
    slot_entry.active = Some(ComponentSlotMeta {
        version: version.trim().to_owned(),
        sha256: actual_sha.clone(),
        entry_name,
    });
    slot_entry.previous = previous;
    save_registry(root_dir, &reg)?;
    Ok(format!(
        "已安装组件「{component_id}」v{} ({})",
        version.trim(),
        &actual_sha[..12]
    ))
}

fn registry_path(root_dir: &Path) -> PathBuf {
    root_dir.join("registry.json")
}

fn load_registry(root_dir: &Path) -> ComponentRegistryFile {
    let Ok(text) = fs::read_to_string(registry_path(root_dir)) else {
        return ComponentRegistryFile::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

fn save_registry(root_dir: &Path, reg: &ComponentRegistryFile) -> Result<(), String> {
    fs::create_dir_all(root_dir).map_err(|e| format!("创建组件根目录失败: {e}"))?;
    let json =
        serde_json::to_string_pretty(reg).map_err(|e| format!("序列化组件注册表失败: {e}"))?;
    crate::prefs::atomic_write_bytes(&registry_path(root_dir), json.as_bytes())
        .map_err(|e| format!("保存组件注册表失败: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    fn temp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "saier-comp-test-{tag}-{}-{}",
            std::process::id(),
            COMPONENT_NONCE.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn component_local_install_sha_guard_upgrade_rollback_and_uninstall() {
        let root = temp_dir("lifecycle");
        let comp_root = root.join("components");
        let v1_file = root.join("ffmpeg-v1");
        let v2_file = root.join("ffmpeg-v2");
        fs::write(&v1_file, b"binary-v1").unwrap();
        fs::write(&v2_file, b"binary-v2").unwrap();
        let v1_sha = sha256_hex(b"binary-v1");
        let v2_sha = sha256_hex(b"binary-v2");

        let mut mgr = ComponentManager::new_at(comp_root.clone());

        // Bad SHA-256 is rejected before touching active slot.
        let bad = mgr.install_from_local_path(
            COMPONENT_ID_FFMPEG,
            &v1_file,
            "7.0.0",
            Some(&"0".repeat(64)),
        );
        assert!(bad.is_err());
        assert!(mgr.managed_entry_path(COMPONENT_ID_FFMPEG).is_none());

        // Valid v1 install -> v2 upgrade -> rollback to v1 -> uninstall.
        mgr.install_from_local_path(COMPONENT_ID_FFMPEG, &v1_file, "7.0.0", Some(&v1_sha))
            .unwrap();
        let st1 = mgr
            .statuses()
            .iter()
            .find(|s| s.id == COMPONENT_ID_FFMPEG)
            .unwrap();
        assert_eq!(st1.state, ComponentState::Installed);
        assert_eq!(st1.version.as_deref(), Some("7.0.0"));
        assert!(!st1.can_rollback);

        mgr.install_from_local_path(COMPONENT_ID_FFMPEG, &v2_file, "7.1.0", Some(&v2_sha))
            .unwrap();
        let st2 = mgr
            .statuses()
            .iter()
            .find(|s| s.id == COMPONENT_ID_FFMPEG)
            .unwrap();
        assert_eq!(st2.version.as_deref(), Some("7.1.0"));
        assert_eq!(st2.previous_version.as_deref(), Some("7.0.0"));
        assert!(st2.can_rollback);
        assert_eq!(
            fs::read(mgr.managed_entry_path(COMPONENT_ID_FFMPEG).unwrap()).unwrap(),
            b"binary-v2"
        );

        mgr.rollback(COMPONENT_ID_FFMPEG).unwrap();
        assert_eq!(
            fs::read(mgr.managed_entry_path(COMPONENT_ID_FFMPEG).unwrap()).unwrap(),
            b"binary-v1"
        );
        let st_rb = mgr
            .statuses()
            .iter()
            .find(|s| s.id == COMPONENT_ID_FFMPEG)
            .unwrap();
        assert_eq!(st_rb.version.as_deref(), Some("7.0.0"));

        mgr.uninstall(COMPONENT_ID_FFMPEG).unwrap();
        assert!(mgr.managed_entry_path(COMPONENT_ID_FFMPEG).is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn component_url_install_downloads_and_verifies_via_loopback() {
        let root = temp_dir("http");
        let payload = b"saier-loopback-ffmpeg-stub".to_vec();
        let expected_sha = sha256_hex(&payload);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let payload_bg = payload.clone();
        let server = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut req_buf = [0u8; 1024];
                let _ = stream.read(&mut req_buf);
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload_bg.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&payload_bg);
            }
        });

        let mut mgr = ComponentManager::new_at(root.join("components"));
        mgr.start_url_install(
            COMPONENT_ID_FFMPEG.to_owned(),
            format!("http://127.0.0.1:{port}/ffmpeg"),
            "7.1.1".to_owned(),
            expected_sha,
            Some(payload.len() as u64),
        )
        .unwrap();

        let deadline = Instant::now() + Duration::from_secs(10);
        let mut completed = None;
        while Instant::now() < deadline {
            if let Some(res) = mgr.poll() {
                completed = Some(res);
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = server.join();
        assert!(completed.expect("worker finished").is_ok());
        assert_eq!(
            fs::read(mgr.managed_entry_path(COMPONENT_ID_FFMPEG).unwrap()).unwrap(),
            payload
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn managed_component_entry_path_tracks_install_rollback_and_uninstall() {
        let root = temp_dir("entry-lookup");
        let comp_root = root.join("components");
        let v1_file = root.join("blender-v1");
        let v2_file = root.join("blender-v2");
        fs::write(&v1_file, b"blender-v1").unwrap();
        fs::write(&v2_file, b"blender-v2").unwrap();
        let v1_sha = sha256_hex(b"blender-v1");
        let v2_sha = sha256_hex(b"blender-v2");

        assert!(managed_component_entry_path_at(&comp_root, COMPONENT_ID_BLENDER).is_none());

        let mut mgr = ComponentManager::new_at(comp_root.clone());
        mgr.install_from_local_path(COMPONENT_ID_BLENDER, &v1_file, "4.5.0", Some(&v1_sha))
            .unwrap();
        let p1 = managed_component_entry_path_at(&comp_root, COMPONENT_ID_BLENDER)
            .expect("v1 blender entry should resolve");
        assert_eq!(fs::read(&p1).unwrap(), b"blender-v1");

        mgr.install_from_local_path(COMPONENT_ID_BLENDER, &v2_file, "4.5.1", Some(&v2_sha))
            .unwrap();
        let p2 = managed_component_entry_path_at(&comp_root, COMPONENT_ID_BLENDER)
            .expect("v2 blender entry should resolve");
        assert_eq!(fs::read(&p2).unwrap(), b"blender-v2");

        mgr.rollback(COMPONENT_ID_BLENDER).unwrap();
        let p_rb = managed_component_entry_path_at(&comp_root, COMPONENT_ID_BLENDER)
            .expect("rolled-back v1 blender entry should resolve");
        assert_eq!(fs::read(&p_rb).unwrap(), b"blender-v1");

        mgr.uninstall(COMPONENT_ID_BLENDER).unwrap();
        assert!(managed_component_entry_path_at(&comp_root, COMPONENT_ID_BLENDER).is_none());
        let _ = fs::remove_dir_all(&root);
    }
}
