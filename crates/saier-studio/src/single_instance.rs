//! Single-instance desktop host & Named Pipe command forwarding (Windows),
//! ensuring Explorer file launches route into an already-open Saier window as new tabs.

use std::path::{Component, Path, PathBuf};
#[cfg(not(target_os = "windows"))]
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

const MAX_SINGLE_INSTANCE_MSG_BYTES: usize = 64 * 1024;

/// Payload forwarded from a secondary launch into the primary desktop instance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SingleInstanceMessage {
    pub paths: Vec<PathBuf>,
    pub activate: bool,
}

/// Serializes a [`SingleInstanceMessage`] as a newline-delimited JSON frame (`<= 64 KiB`).
pub fn encode_single_instance_message(msg: &SingleInstanceMessage) -> Result<Vec<u8>, String> {
    let mut bytes =
        serde_json::to_vec(msg).map_err(|e| format!("encode single-instance message: {e}"))?;
    bytes.push(b'\n');
    if bytes.len() > MAX_SINGLE_INSTANCE_MSG_BYTES {
        return Err(format!(
            "single-instance message exceeds {} bytes",
            MAX_SINGLE_INSTANCE_MSG_BYTES
        ));
    }
    Ok(bytes)
}

/// Parses a newline-delimited JSON [`SingleInstanceMessage`] frame.
pub fn decode_single_instance_message(raw: &[u8]) -> Result<SingleInstanceMessage, String> {
    if raw.is_empty() || raw.len() > MAX_SINGLE_INSTANCE_MSG_BYTES {
        return Err("single-instance message empty or exceeds size limit".to_owned());
    }
    let text = std::str::from_utf8(raw)
        .map_err(|e| format!("invalid UTF-8 single-instance payload: {e}"))?
        .trim();
    if text.is_empty() {
        return Err("empty single-instance payload".to_owned());
    }
    serde_json::from_str::<SingleInstanceMessage>(text)
        .map_err(|e| format!("decode single-instance message: {e}"))
}

fn normalize_path_lexically(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !path.is_absolute() {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    let s = out.to_string_lossy();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(stripped) = s.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else if s.is_empty() {
        path.to_path_buf()
    } else {
        out
    }
}

/// Resolves relative launch arguments before forwarding them across processes with differing CWDs,
/// without introducing Windows `\\?\` verbatim prefixes that mismatch direct Explorer opens.
#[must_use]
pub fn resolve_open_path_for_forwarding(path: &Path) -> PathBuf {
    let joined = if path.is_relative() {
        if let Ok(cwd) = std::env::current_dir() {
            cwd.join(path)
        } else {
            path.to_path_buf()
        }
    } else {
        path.to_path_buf()
    };
    normalize_path_lexically(&joined)
}

/// Result of attempting to become (or forward to) the primary desktop studio instance.
pub enum SingleInstanceAcquire {
    Primary(SingleInstanceHost),
    ForwardedToPrimary,
}

type WakeCallback = Arc<Mutex<Option<Box<dyn Fn() + Send + Sync>>>>;

/// Active primary-instance IPC host receiving file-open notifications from secondary launches.
pub struct SingleInstanceHost {
    #[cfg(target_os = "windows")]
    inner: windows_impl::WindowsSingleInstance,
    #[cfg(not(target_os = "windows"))]
    rx: std::sync::mpsc::Receiver<SingleInstanceMessage>,
    wake_cb: WakeCallback,
}

impl SingleInstanceHost {
    /// Acquires the default per-session desktop instance lock, or forwards `initial_file` to the primary.
    #[must_use]
    pub fn try_acquire_or_forward_default(initial_file: Option<&Path>) -> SingleInstanceAcquire {
        #[cfg(target_os = "windows")]
        {
            let (mutex_name, pipe_name) = windows_impl::default_mutex_and_pipe_names();
            Self::try_acquire_or_forward(&mutex_name, &pipe_name, initial_file)
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = initial_file;
            let (_tx, rx) = mpsc::channel();
            SingleInstanceAcquire::Primary(Self {
                rx,
                wake_cb: Arc::new(Mutex::new(None)),
            })
        }
    }

    /// Acquires an explicit mutex/pipe pair or forwards `initial_file` to the existing owner.
    #[must_use]
    pub fn try_acquire_or_forward(
        mutex_name: &str,
        pipe_name: &str,
        initial_file: Option<&Path>,
    ) -> SingleInstanceAcquire {
        #[cfg(target_os = "windows")]
        {
            let wake_cb: WakeCallback = Arc::new(Mutex::new(None));
            match windows_impl::try_acquire_or_forward(
                mutex_name,
                pipe_name,
                initial_file,
                wake_cb.clone(),
            ) {
                Ok(Some(inner)) => SingleInstanceAcquire::Primary(Self { inner, wake_cb }),
                Ok(None) => SingleInstanceAcquire::ForwardedToPrimary,
                Err(_) => {
                    let inner = windows_impl::WindowsSingleInstance::noop();
                    SingleInstanceAcquire::Primary(Self { inner, wake_cb })
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (mutex_name, pipe_name, initial_file);
            let (_tx, rx) = mpsc::channel();
            SingleInstanceAcquire::Primary(Self {
                rx,
                wake_cb: Arc::new(Mutex::new(None)),
            })
        }
    }

    /// Registers a wake hook invoked from the IPC listener thread when a message arrives.
    pub fn set_wake_callback(&self, cb: impl Fn() + Send + Sync + 'static) {
        if let Ok(mut guard) = self.wake_cb.lock() {
            *guard = Some(Box::new(cb));
        }
    }

    /// Pops the next queued [`SingleInstanceMessage`] without blocking.
    #[must_use]
    pub fn try_recv(&self) -> Option<SingleInstanceMessage> {
        #[cfg(target_os = "windows")]
        {
            self.inner.rx.try_recv().ok()
        }
        #[cfg(not(target_os = "windows"))]
        {
            self.rx.try_recv().ok()
        }
    }
}

/// Restores a minimized window and attempts to bring `hwnd` to the foreground on Windows.
pub fn bring_hwnd_to_foreground(hwnd: usize) {
    #[cfg(target_os = "windows")]
    windows_impl::bring_hwnd_to_foreground(hwnd);
    #[cfg(not(target_os = "windows"))]
    let _ = hwnd;
}

#[cfg(target_os = "windows")]
mod windows_impl {
    use core::ffi::c_void;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    use super::{
        decode_single_instance_message, encode_single_instance_message,
        resolve_open_path_for_forwarding, SingleInstanceMessage, WakeCallback,
        MAX_SINGLE_INSTANCE_MSG_BYTES,
    };

    const ERROR_FILE_NOT_FOUND: u32 = 2;
    const ERROR_ALREADY_EXISTS: u32 = 183;
    const ERROR_PIPE_BUSY: u32 = 231;
    const ERROR_PIPE_CONNECTED: u32 = 535;
    const ERROR_IO_PENDING: u32 = 997;
    const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;
    const PIPE_ACCESS_DUPLEX: u32 = 0x0000_0003;
    const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
    const PIPE_TYPE_BYTE: u32 = 0x0000_0000;
    const PIPE_READMODE_BYTE: u32 = 0x0000_0000;
    const PIPE_WAIT: u32 = 0x0000_0000;
    const PIPE_REJECT_REMOTE_CLIENTS: u32 = 0x0000_0008;
    const PIPE_UNLIMITED_INSTANCES: u32 = 255;
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const OPEN_EXISTING: u32 = 3;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;
    const WAIT_OBJECT_0: u32 = 0;
    const INFINITE: u32 = 0xFFFF_FFFF;
    const SW_RESTORE: i32 = 9;
    const ASFW_ANY: u32 = u32::MAX;

    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        h_event: *mut c_void,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(
            lp_mutex_attributes: *mut c_void,
            b_initial_owner: i32,
            lp_name: *const u16,
        ) -> *mut c_void;
        fn CloseHandle(object: *mut core::ffi::c_void) -> i32;
        fn GetLastError() -> u32;
        fn GetCurrentProcessId() -> u32;
        fn ProcessIdToSessionId(dw_process_id: u32, p_session_id: *mut u32) -> i32;
        fn CreateNamedPipeW(
            lp_name: *const u16,
            dw_open_mode: u32,
            dw_pipe_mode: u32,
            n_max_instances: u32,
            n_out_buffer_size: u32,
            n_in_buffer_size: u32,
            n_default_time_out: u32,
            lp_security_attributes: *mut c_void,
        ) -> *mut c_void;
        fn ConnectNamedPipe(h_named_pipe: *mut c_void, lp_overlapped: *mut c_void) -> i32;
        fn DisconnectNamedPipe(h_named_pipe: *mut c_void) -> i32;
        fn CreateFileW(
            lp_file_name: *const u16,
            dw_desired_access: u32,
            dw_share_mode: u32,
            lp_security_attributes: *mut c_void,
            dw_creation_disposition: u32,
            dw_flags_and_attributes: u32,
            h_template_file: *mut c_void,
        ) -> *mut c_void;
        fn WaitNamedPipeW(lp_named_pipe_name: *const u16, n_time_out: u32) -> i32;
        fn ReadFile(
            h_file: *mut c_void,
            lp_buffer: *mut c_void,
            n_number_of_bytes_to_read: u32,
            lp_number_of_bytes_read: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
        fn WriteFile(
            h_file: *mut c_void,
            lp_buffer: *const c_void,
            n_number_of_bytes_to_write: u32,
            lp_number_of_bytes_written: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
        fn FlushFileBuffers(h_file: *mut c_void) -> i32;
        fn CreateEventW(
            lp_event_attributes: *mut c_void,
            b_manual_reset: i32,
            b_initial_state: i32,
            lp_name: *const u16,
        ) -> *mut c_void;
        fn SetEvent(h_event: *mut c_void) -> i32;
        fn ResetEvent(h_event: *mut c_void) -> i32;
        fn WaitForMultipleObjects(
            n_count: u32,
            lp_handles: *const *mut c_void,
            b_wait_all: i32,
            dw_milliseconds: u32,
        ) -> u32;
        fn CancelIoEx(h_file: *mut c_void, lp_overlapped: *mut c_void) -> i32;
        fn GetOverlappedResult(
            h_file: *mut c_void,
            lp_overlapped: *mut c_void,
            lp_number_of_bytes_transferred: *mut u32,
            b_wait: i32,
        ) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn AllowSetForegroundWindow(dw_process_id: u32) -> i32;
        fn IsIconic(hwnd: *mut c_void) -> i32;
        fn ShowWindow(hwnd: *mut c_void, n_cmd_show: i32) -> i32;
        fn SetForegroundWindow(hwnd: *mut c_void) -> i32;
    }

    #[derive(Clone)]
    struct SharedEvent(Arc<RawHandle>);
    // Win32 manual-reset Event handles are thread-safe to signal via SetEvent across threads.
    unsafe impl Sync for SharedEvent {}
    unsafe impl Send for SharedEvent {}

    struct RawHandle(*mut c_void);
    // Win32 Kernel Mutex / Event / NamedPipe handles are safe to own and close across threads.
    unsafe impl Send for RawHandle {}
    unsafe impl Sync for RawHandle {}

    impl Drop for RawHandle {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(core::iter::once(0)).collect()
    }

    pub fn default_mutex_and_pipe_names() -> (String, String) {
        let mut session_id = 0u32;
        unsafe {
            let pid = GetCurrentProcessId();
            let _ = ProcessIdToSessionId(pid, &raw mut session_id);
        }
        (
            "Local\\SaierStudio.SingleInstance.v1".to_owned(),
            format!("\\\\.\\pipe\\SaierStudio.SingleInstance.v1.s{session_id}"),
        )
    }

    pub struct WindowsSingleInstance {
        pub rx: mpsc::Receiver<SingleInstanceMessage>,
        stop: Arc<AtomicBool>,
        stop_event: Option<SharedEvent>,
        listener: Option<JoinHandle<()>>,
        _mutex: Option<RawHandle>,
    }

    impl WindowsSingleInstance {
        pub fn noop() -> Self {
            let (_tx, rx) = mpsc::channel();
            Self {
                rx,
                stop: Arc::new(AtomicBool::new(true)),
                stop_event: None,
                listener: None,
                _mutex: None,
            }
        }
    }

    impl Drop for WindowsSingleInstance {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(ref ev) = self.stop_event {
                unsafe {
                    let _ = SetEvent(ev.0 .0);
                }
            }
            if let Some(handle) = self.listener.take() {
                let _ = handle.join();
            }
        }
    }

    fn create_pipe_instance(pipe_w: &[u16]) -> Option<RawHandle> {
        let handle = unsafe {
            CreateNamedPipeW(
                pipe_w.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                1024,
                MAX_SINGLE_INSTANCE_MSG_BYTES as u32,
                500,
                core::ptr::null_mut(),
            )
        };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            None
        } else {
            Some(RawHandle(handle))
        }
    }

    unsafe fn make_overlapped(io_event: *mut c_void) -> Overlapped {
        let _ = ResetEvent(io_event);
        Overlapped {
            internal: 0,
            internal_high: 0,
            offset: 0,
            offset_high: 0,
            h_event: io_event,
        }
    }

    unsafe fn wait_overlapped(
        pipe: *mut c_void,
        ov: &mut Overlapped,
        io_event: *mut c_void,
        stop_event: *mut c_void,
        timeout_ms: u32,
    ) -> Result<u32, ()> {
        let handles = [io_event, stop_event];
        let wait = WaitForMultipleObjects(2, handles.as_ptr(), 0, timeout_ms);
        if wait == WAIT_OBJECT_0 {
            let mut transferred = 0u32;
            if GetOverlappedResult(pipe, (&raw mut *ov).cast(), &raw mut transferred, 1) != 0 {
                return Ok(transferred);
            }
            return Err(());
        }
        let _ = CancelIoEx(pipe, (&raw mut *ov).cast());
        let mut drained = 0u32;
        let _ = GetOverlappedResult(pipe, (&raw mut *ov).cast(), &raw mut drained, 1);
        Err(())
    }

    unsafe fn overlapped_connect(
        pipe: *mut c_void,
        io_event: *mut c_void,
        stop_event: *mut c_void,
    ) -> bool {
        let mut ov = make_overlapped(io_event);
        let ok = ConnectNamedPipe(pipe, (&raw mut ov).cast());
        if ok != 0 {
            return true;
        }
        let err = GetLastError();
        if err == ERROR_PIPE_CONNECTED {
            return true;
        }
        if err == ERROR_IO_PENDING {
            return wait_overlapped(pipe, &mut ov, io_event, stop_event, INFINITE).is_ok();
        }
        false
    }

    unsafe fn overlapped_read(
        pipe: *mut c_void,
        buf: &mut [u8],
        io_event: *mut c_void,
        stop_event: *mut c_void,
        timeout_ms: u32,
    ) -> Result<usize, ()> {
        let mut ov = make_overlapped(io_event);
        let mut sync_read = 0u32;
        let ok = ReadFile(
            pipe,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &raw mut sync_read,
            (&raw mut ov).cast(),
        );
        if ok != 0 {
            if sync_read > 0 {
                return Ok(sync_read as usize);
            }
            let mut transferred = 0u32;
            if GetOverlappedResult(pipe, (&raw mut ov).cast(), &raw mut transferred, 0) != 0 {
                return Ok(transferred as usize);
            }
            return Ok(0);
        }
        if GetLastError() == ERROR_IO_PENDING {
            return wait_overlapped(pipe, &mut ov, io_event, stop_event, timeout_ms)
                .map(|n| n as usize);
        }
        Err(())
    }

    unsafe fn overlapped_write_all(
        pipe: *mut c_void,
        data: &[u8],
        io_event: *mut c_void,
        stop_event: *mut c_void,
        timeout_ms: u32,
    ) -> bool {
        let mut pos = 0usize;
        while pos < data.len() {
            let mut ov = make_overlapped(io_event);
            let mut written = 0u32;
            let ok = WriteFile(
                pipe,
                data[pos..].as_ptr().cast(),
                (data.len() - pos) as u32,
                &raw mut written,
                (&raw mut ov).cast(),
            );
            let step = if ok != 0 {
                if written > 0 {
                    written as usize
                } else {
                    let mut transferred = 0u32;
                    if GetOverlappedResult(pipe, (&raw mut ov).cast(), &raw mut transferred, 0) != 0
                    {
                        transferred as usize
                    } else {
                        return false;
                    }
                }
            } else if GetLastError() == ERROR_IO_PENDING {
                match wait_overlapped(pipe, &mut ov, io_event, stop_event, timeout_ms) {
                    Ok(n) if n > 0 => n as usize,
                    _ => return false,
                }
            } else {
                return false;
            };
            pos += step;
        }
        true
    }

    fn forward_to_existing_primary(
        pipe_name: &str,
        initial_file: Option<&Path>,
    ) -> Result<(), String> {
        let msg = SingleInstanceMessage {
            paths: initial_file
                .map(resolve_open_path_for_forwarding)
                .into_iter()
                .collect(),
            activate: true,
        };
        let payload = encode_single_instance_message(&msg)?;
        let pipe_w = to_wide_null(pipe_name);
        let deadline = Instant::now() + Duration::from_millis(1600);

        let pipe_handle = loop {
            let h = unsafe {
                CreateFileW(
                    pipe_w.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    core::ptr::null_mut(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    core::ptr::null_mut(),
                )
            };
            if !h.is_null() && h != INVALID_HANDLE_VALUE {
                break RawHandle(h);
            }
            let err = unsafe { GetLastError() };
            if Instant::now() >= deadline {
                return Err(format!(
                    "connect single-instance pipe timed out (err={err})"
                ));
            }
            if err == ERROR_PIPE_BUSY {
                unsafe {
                    let _ = WaitNamedPipeW(pipe_w.as_ptr(), 250);
                }
            } else if err == ERROR_FILE_NOT_FOUND {
                std::thread::sleep(Duration::from_millis(20));
            } else {
                return Err(format!("open single-instance pipe failed (err={err})"));
            }
        };

        // Grant foreground activation permission before sending so the primary wins the first SetForegroundWindow.
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
        }

        let mut written = 0u32;
        let ok_write = unsafe {
            WriteFile(
                pipe_handle.0,
                payload.as_ptr().cast(),
                payload.len() as u32,
                &raw mut written,
                core::ptr::null_mut(),
            )
        };
        if ok_write == 0 || written as usize != payload.len() {
            return Err("write to primary single-instance pipe failed".to_owned());
        }
        unsafe {
            let _ = FlushFileBuffers(pipe_handle.0);
        }
        let mut ack_buf = Vec::with_capacity(8);
        let mut chunk = [0u8; 8];
        while ack_buf.len() < 8 {
            let mut read = 0u32;
            let ok_read = unsafe {
                ReadFile(
                    pipe_handle.0,
                    chunk.as_mut_ptr().cast(),
                    chunk.len() as u32,
                    &raw mut read,
                    core::ptr::null_mut(),
                )
            };
            if ok_read == 0 || read == 0 {
                break;
            }
            ack_buf.extend_from_slice(&chunk[..read as usize]);
            if ack_buf.contains(&b'\n') {
                break;
            }
        }
        if ack_buf.trim_ascii() != b"OK" {
            return Err(format!(
                "primary single-instance pipe rejected or closed without OK ack ({:?})",
                String::from_utf8_lossy(&ack_buf)
            ));
        }
        Ok(())
    }

    pub fn try_acquire_or_forward(
        mutex_name: &str,
        pipe_name: &str,
        initial_file: Option<&Path>,
        wake_cb: WakeCallback,
    ) -> Result<Option<WindowsSingleInstance>, String> {
        let mutex_w = to_wide_null(mutex_name);
        let mutex_ptr = unsafe { CreateMutexW(core::ptr::null_mut(), 0, mutex_w.as_ptr()) };
        if mutex_ptr.is_null() {
            return Err(format!("CreateMutexW failed (err={})", unsafe {
                GetLastError()
            }));
        }
        let last_err = unsafe { GetLastError() };
        let mutex_guard = RawHandle(mutex_ptr);

        if last_err == ERROR_ALREADY_EXISTS {
            drop(mutex_guard);
            forward_to_existing_primary(pipe_name, initial_file)?;
            return Ok(None);
        }

        let stop_raw = unsafe { CreateEventW(core::ptr::null_mut(), 1, 0, core::ptr::null()) };
        if stop_raw.is_null() {
            return Err("CreateEventW(stop) failed for single-instance pipe".to_owned());
        }
        let stop_event = SharedEvent(Arc::new(RawHandle(stop_raw)));

        let pipe_w = to_wide_null(pipe_name);
        let mut initial_pipe = create_pipe_instance(&pipe_w);
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let stop_event_bg = stop_event.clone();
        let pipe_name_owned = pipe_name.to_owned();

        let listener = std::thread::Builder::new()
            .name("saier-single-instance".to_owned())
            .spawn(move || {
                let io_raw =
                    unsafe { CreateEventW(core::ptr::null_mut(), 1, 0, core::ptr::null()) };
                if io_raw.is_null() {
                    return;
                }
                let _io_guard = RawHandle(io_raw);
                let bg_pipe_w = to_wide_null(&pipe_name_owned);

                while !stop_bg.load(Ordering::SeqCst) {
                    let Some(pipe) = initial_pipe
                        .take()
                        .or_else(|| create_pipe_instance(&bg_pipe_w))
                    else {
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    };

                    if !unsafe { overlapped_connect(pipe.0, io_raw, stop_event_bg.0 .0) } {
                        break;
                    }
                    if stop_bg.load(Ordering::SeqCst) {
                        unsafe {
                            let _ = DisconnectNamedPipe(pipe.0);
                        }
                        break;
                    }

                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    while buf.len() < MAX_SINGLE_INSTANCE_MSG_BYTES
                        && !stop_bg.load(Ordering::SeqCst)
                    {
                        match unsafe {
                            overlapped_read(pipe.0, &mut chunk, io_raw, stop_event_bg.0 .0, 500)
                        } {
                            Ok(0) | Err(()) => break,
                            Ok(n) => {
                                buf.extend_from_slice(&chunk[..n]);
                                if buf.contains(&b'\n') {
                                    break;
                                }
                            }
                        }
                    }

                    let accepted = if stop_bg.load(Ordering::SeqCst) || buf.is_empty() {
                        false
                    } else if let Ok(msg) = decode_single_instance_message(&buf) {
                        if tx.send(msg).is_ok() {
                            if let Ok(cb_guard) = wake_cb.lock() {
                                if let Some(ref cb) = *cb_guard {
                                    cb();
                                }
                            }
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    };

                    let reply: &[u8] = if accepted { b"OK\n" } else { b"ERR\n" };
                    if unsafe {
                        overlapped_write_all(pipe.0, reply, io_raw, stop_event_bg.0 .0, 300)
                    } {
                        // Let the client finish reading the ACK and close before DisconnectNamedPipe,
                        // bounded by a short cancellable wait so dead clients never stall exit.
                        let mut eof_buf = [0u8; 8];
                        let _ = unsafe {
                            overlapped_read(pipe.0, &mut eof_buf, io_raw, stop_event_bg.0 .0, 150)
                        };
                    }
                    unsafe {
                        let _ = DisconnectNamedPipe(pipe.0);
                    }
                }
            })
            .map_err(|e| format!("spawn single-instance thread: {e}"))?;

        Ok(Some(WindowsSingleInstance {
            rx,
            stop,
            stop_event: Some(stop_event),
            listener: Some(listener),
            _mutex: Some(mutex_guard),
        }))
    }

    pub fn bring_hwnd_to_foreground(hwnd: usize) {
        if hwnd == 0 {
            return;
        }
        let ptr = hwnd as *mut c_void;
        unsafe {
            if IsIconic(ptr) != 0 {
                let _ = ShowWindow(ptr, SW_RESTORE);
            }
            let _ = SetForegroundWindow(ptr);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_instance_message_framing_roundtrips_and_rejects_oversized() {
        let msg = SingleInstanceMessage {
            paths: vec![PathBuf::from(r"C:\Art\scene.saier")],
            activate: true,
        };
        let encoded = encode_single_instance_message(&msg).unwrap();
        assert!(encoded.ends_with(b"\n"));
        assert_eq!(decode_single_instance_message(&encoded).unwrap(), msg);

        assert!(decode_single_instance_message(b"").is_err());
        assert!(decode_single_instance_message(b"   \n").is_err());
        let huge = SingleInstanceMessage {
            paths: vec![PathBuf::from(
                "a".repeat(MAX_SINGLE_INSTANCE_MSG_BYTES + 128),
            )],
            activate: true,
        };
        assert!(encode_single_instance_message(&huge).is_err());
    }

    #[test]
    fn forwarded_path_normalization_strips_verbatim_prefix_and_dot_segments() {
        let rel_resolved = resolve_open_path_for_forwarding(Path::new("Cargo.toml"));
        assert!(rel_resolved.is_absolute());
        assert!(rel_resolved.ends_with("Cargo.toml"));
        assert!(!rel_resolved.to_string_lossy().starts_with(r"\\?\"));

        #[cfg(target_os = "windows")]
        {
            let verbatim = Path::new(r"\\?\C:\Art\..\Paint\demo.saier");
            let resolved = resolve_open_path_for_forwarding(verbatim);
            assert_eq!(resolved, PathBuf::from(r"C:\Paint\demo.saier"));
        }
        #[cfg(not(target_os = "windows"))]
        {
            let nested = Path::new("/Art/../Paint/demo.saier");
            let resolved = resolve_open_path_for_forwarding(nested);
            assert_eq!(resolved, PathBuf::from("/Paint/demo.saier"));
            assert_eq!(
                normalize_path_lexically(Path::new(r"\\?\C:\Paint\demo.saier")),
                PathBuf::from(r"C:\Paint\demo.saier")
            );
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_named_pipe_single_instance_forwards_open_paths_to_primary() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::{Duration, Instant};

        let pid = std::process::id();
        let mutex = format!("Local\\SaierStudio.TestMutex.{pid}");
        let pipe = format!("\\\\.\\pipe\\SaierStudio.TestPipe.{pid}");
        let woke = Arc::new(AtomicBool::new(false));
        let woke_bg = woke.clone();

        let primary = match SingleInstanceHost::try_acquire_or_forward(&mutex, &pipe, None) {
            SingleInstanceAcquire::Primary(host) => host,
            SingleInstanceAcquire::ForwardedToPrimary => {
                panic!("primary lock should succeed cleanly")
            }
        };
        primary.set_wake_callback(move || {
            woke_bg.store(true, Ordering::SeqCst);
        });

        let target_path = PathBuf::from(r"C:\Temp\sample-artwork.saier");
        match SingleInstanceHost::try_acquire_or_forward(&mutex, &pipe, Some(&target_path)) {
            SingleInstanceAcquire::ForwardedToPrimary => {}
            SingleInstanceAcquire::Primary(_) => {
                panic!("secondary launch must detect mutex and forward to primary")
            }
        }

        let deadline = Instant::now() + Duration::from_secs(2);
        let received = loop {
            if let Some(msg) = primary.try_recv() {
                break msg;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for forwarded single-instance message"
            );
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(received.activate);
        assert_eq!(received.paths.len(), 1);
        assert_eq!(received.paths[0], target_path);
        assert!(woke.load(Ordering::SeqCst));

        // Dropping primary while idle must cancel overlapped ConnectNamedPipe and join quickly.
        let t0 = Instant::now();
        drop(primary);
        assert!(
            t0.elapsed() < Duration::from_secs(1),
            "single-instance shutdown stalled on drop"
        );
    }
}
