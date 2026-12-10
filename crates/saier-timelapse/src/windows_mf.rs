//! Zero-dependency Windows MediaFoundation (`IMFSinkWriter`) H.264 MP4 encoder.
//!
//! Dynamically loads `ole32.dll`, `mfplat.dll`, and `mfreadwrite.dll` from
//! `%SystemRoot%\System32` at runtime with direct COM vtable calls, matching
//! `saier-studio`'s zero-extra-crate Windows FFI convention.

use core::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use crate::video_io::{
    compute_mf_h264_bitrate, normalize_even_video_dims, relocate_mp4_moov_before_mdat_file,
    resize_rgba_bilinear, rgba8_to_nv12_bt709, VideoEncoderBackend, VideoExportOutcome,
};

const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
const COINIT_MULTITHREADED: u32 = 0x0;
const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32 as i32;
const MF_VERSION: u32 = (0x0002 << 16) | 0x0070;
const MFSTARTUP_LITE: u32 = 1;

const MF_VIDEO_INTERLACE_PROGRESSIVE: u32 = 2;
const MF_VIDEO_TRANSFER_MATRIX_BT709: u32 = 1;
const MF_VIDEO_PRIMARIES_BT709: u32 = 2;
const MF_VIDEO_TRANS_FUNC_709: u32 = 5;
const MF_NOMINAL_RANGE_16_235: u32 = 2;
const AVENC_H264_PROFILE_MAIN: u32 = 77;

const MF_ACCESSMODE_READWRITE: u32 = 3;
const MF_OPENMODE_DELETE_IF_EXIST: u32 = 4;
const MF_FILEFLAGS_NONE: u32 = 0;

const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
const MOVEFILE_WRITE_THROUGH: u32 = 0x8;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

#[repr(C)]
#[derive(Copy, Clone)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const MF_MEDIA_TYPE_VIDEO: Guid = Guid {
    data1: 0x7364_6976,
    data2: 0x0000,
    data3: 0x0010,
    data4: [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
};

const MF_VIDEO_FORMAT_H264: Guid = Guid {
    data1: u32::from_le_bytes(*b"H264"),
    data2: 0x0000,
    data3: 0x0010,
    data4: [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
};

const MF_VIDEO_FORMAT_NV12: Guid = Guid {
    data1: u32::from_le_bytes(*b"NV12"),
    data2: 0x0000,
    data3: 0x0010,
    data4: [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
};

const MF_MT_MAJOR_TYPE: Guid = Guid {
    data1: 0x48eb_a18e,
    data2: 0xf8c9,
    data3: 0x4687,
    data4: [0xbf, 0x11, 0x0a, 0x74, 0xc9, 0xf9, 0x6a, 0x8f],
};

const MF_MT_SUBTYPE: Guid = Guid {
    data1: 0xf7e3_4c9a,
    data2: 0x42e8,
    data3: 0x4714,
    data4: [0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5],
};

const MF_MT_AVG_BITRATE: Guid = Guid {
    data1: 0x2033_2624,
    data2: 0xfb0d,
    data3: 0x4d9e,
    data4: [0xbd, 0x0d, 0xcb, 0xf6, 0x78, 0x6c, 0x10, 0x2e],
};

const MF_MT_INTERLACE_MODE: Guid = Guid {
    data1: 0xe272_4bb8,
    data2: 0xe676,
    data3: 0x4806,
    data4: [0xb4, 0xb2, 0xa8, 0xd6, 0xef, 0xb4, 0x4c, 0xcd],
};

const MF_MT_FRAME_SIZE: Guid = Guid {
    data1: 0x1652_c33d,
    data2: 0xd6b2,
    data3: 0x4012,
    data4: [0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d],
};

const MF_MT_FRAME_RATE: Guid = Guid {
    data1: 0xc459_a2e8,
    data2: 0x3d2c,
    data3: 0x4e44,
    data4: [0xb1, 0x32, 0xfe, 0xe5, 0x15, 0x6c, 0x7b, 0xb0],
};

const MF_MT_PIXEL_ASPECT_RATIO: Guid = Guid {
    data1: 0xc637_6a1e,
    data2: 0x8d0a,
    data3: 0x4027,
    data4: [0xbe, 0x45, 0x6d, 0x9a, 0x0a, 0xd3, 0x9b, 0xb6],
};

const MF_MT_MPEG2_PROFILE: Guid = Guid {
    data1: 0xad76_a80b,
    data2: 0x2d5c,
    data3: 0x4e0b,
    data4: [0xb3, 0x75, 0x64, 0xe5, 0x20, 0x13, 0x70, 0x36],
};

const MF_MT_DEFAULT_STRIDE: Guid = Guid {
    data1: 0x644b_4e48,
    data2: 0x1e02,
    data3: 0x4516,
    data4: [0xb0, 0xeb, 0xc0, 0x1c, 0xa9, 0xd4, 0x9a, 0xc6],
};

const MF_MT_YUV_MATRIX: Guid = Guid {
    data1: 0x3e23_d450,
    data2: 0x2c75,
    data3: 0x4d25,
    data4: [0xa0, 0x0e, 0xb9, 0x16, 0x70, 0xd1, 0x23, 0x27],
};

const MF_MT_VIDEO_PRIMARIES: Guid = Guid {
    data1: 0xdbfb_e4d7,
    data2: 0x0740,
    data3: 0x4ee0,
    data4: [0x81, 0x92, 0x85, 0x0a, 0xb0, 0xe2, 0x19, 0x35],
};

const MF_MT_TRANSFER_FUNCTION: Guid = Guid {
    data1: 0x5fb0_fce9,
    data2: 0xbe5c,
    data3: 0x4935,
    data4: [0xa8, 0x11, 0xec, 0x83, 0x8f, 0x8e, 0xed, 0x93],
};

const MF_MT_VIDEO_NOMINAL_RANGE: Guid = Guid {
    data1: 0xc21b_8ee5,
    data2: 0xb956,
    data3: 0x4071,
    data4: [0x8d, 0xaf, 0x32, 0x5e, 0xdf, 0x5c, 0xab, 0x11],
};

const MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS: Guid = Guid {
    data1: 0xa634_a91c,
    data2: 0x822b,
    data3: 0x41b9,
    data4: [0xa4, 0x94, 0x4d, 0xe4, 0x64, 0x36, 0x12, 0xb0],
};

const MF_TRANSCODE_CONTAINERTYPE: Guid = Guid {
    data1: 0x150f_f23f,
    data2: 0x4abc,
    data3: 0x478b,
    data4: [0xac, 0x4f, 0xe1, 0x91, 0x6f, 0xba, 0x1c, 0xca],
};

const MF_TRANSCODE_CONTAINERTYPE_MPEG4: Guid = Guid {
    data1: 0xdc6c_d05d,
    data2: 0xb9d0,
    data3: 0x40ef,
    data4: [0xbd, 0x35, 0xfa, 0x62, 0x2c, 0x1a, 0xb2, 0x8a],
};

type Hmodule = *mut c_void;
type CoInitializeExFn = unsafe extern "system" fn(*mut c_void, u32) -> i32;
type CoUninitializeFn = unsafe extern "system" fn();
type MfStartupFn = unsafe extern "system" fn(u32, u32) -> i32;
type MfShutdownFn = unsafe extern "system" fn() -> i32;
type MfCreateAttributesFn = unsafe extern "system" fn(*mut *mut c_void, u32) -> i32;
type MfCreateMediaTypeFn = unsafe extern "system" fn(*mut *mut c_void) -> i32;
type MfCreateSampleFn = unsafe extern "system" fn(*mut *mut c_void) -> i32;
type MfCreateMemoryBufferFn = unsafe extern "system" fn(u32, *mut *mut c_void) -> i32;
type MfCreateFileFn = unsafe extern "system" fn(u32, u32, u32, *const u16, *mut *mut c_void) -> i32;
type MfCreateSinkWriterFromUrlFn =
    unsafe extern "system" fn(*const u16, *mut c_void, *mut c_void, *mut *mut c_void) -> i32;

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryExW(lp_lib_file_name: *const u16, h_file: *mut c_void, dw_flags: u32) -> Hmodule;
    fn FreeLibrary(h_lib_module: Hmodule) -> i32;
    fn GetProcAddress(h_module: Hmodule, lp_proc_name: *const u8) -> *const c_void;
    fn MoveFileExW(
        lp_existing_file_name: *const u16,
        lp_new_file_name: *const u16,
        dw_flags: u32,
    ) -> i32;
}

fn wide_null_str(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

fn path_to_wide_null(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str()
        .encode_wide()
        .chain(core::iter::once(0))
        .collect()
}

unsafe fn load_sym<T: Copy>(module: Hmodule, name_nul: &'static [u8]) -> Option<T> {
    if module.is_null() {
        return None;
    }
    let ptr = GetProcAddress(module, name_nul.as_ptr());
    if ptr.is_null() {
        None
    } else {
        Some(core::mem::transmute_copy(&ptr))
    }
}

struct MfApi {
    _ole32: Hmodule,
    _mfplat: Hmodule,
    _mfreadwrite: Hmodule,
    co_initialize_ex: CoInitializeExFn,
    co_uninitialize: CoUninitializeFn,
    mf_startup: MfStartupFn,
    mf_shutdown: MfShutdownFn,
    mf_create_attributes: MfCreateAttributesFn,
    mf_create_media_type: MfCreateMediaTypeFn,
    mf_create_sample: MfCreateSampleFn,
    mf_create_memory_buffer: MfCreateMemoryBufferFn,
    mf_create_file: MfCreateFileFn,
    mf_create_sink_writer_from_url: MfCreateSinkWriterFromUrlFn,
}

// SAFETY: Resolved MediaFoundation and OLE32 entry points reside in system DLLs pinned for the
// process lifetime once loaded into `MF_API`.
unsafe impl Send for MfApi {}
// SAFETY: All members are immutable function pointers and module handles intentionally kept resident.
unsafe impl Sync for MfApi {}

impl MfApi {
    fn get() -> Option<&'static Self> {
        static MF_API: OnceLock<Option<MfApi>> = OnceLock::new();
        MF_API.get_or_init(Self::try_load).as_ref()
    }

    fn try_load() -> Option<Self> {
        unsafe {
            let load_sys = |name: &str| {
                let w = wide_null_str(name);
                LoadLibraryExW(
                    w.as_ptr(),
                    core::ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_SYSTEM32,
                )
            };
            let ole32 = load_sys("ole32.dll");
            let mfplat = load_sys("mfplat.dll");
            let mfreadwrite = load_sys("mfreadwrite.dll");
            if ole32.is_null() || mfplat.is_null() || mfreadwrite.is_null() {
                for m in [mfreadwrite, mfplat, ole32] {
                    if !m.is_null() {
                        let _ = FreeLibrary(m);
                    }
                }
                return None;
            }
            let api = (|| {
                Some(Self {
                    _ole32: ole32,
                    _mfplat: mfplat,
                    _mfreadwrite: mfreadwrite,
                    co_initialize_ex: load_sym(ole32, b"CoInitializeEx\0")?,
                    co_uninitialize: load_sym(ole32, b"CoUninitialize\0")?,
                    mf_startup: load_sym(mfplat, b"MFStartup\0")?,
                    mf_shutdown: load_sym(mfplat, b"MFShutdown\0")?,
                    mf_create_attributes: load_sym(mfplat, b"MFCreateAttributes\0")?,
                    mf_create_media_type: load_sym(mfplat, b"MFCreateMediaType\0")?,
                    mf_create_sample: load_sym(mfplat, b"MFCreateSample\0")?,
                    mf_create_memory_buffer: load_sym(mfplat, b"MFCreateMemoryBuffer\0")?,
                    mf_create_file: load_sym(mfplat, b"MFCreateFile\0")?,
                    mf_create_sink_writer_from_url: load_sym(
                        mfreadwrite,
                        b"MFCreateSinkWriterFromURL\0",
                    )?,
                })
            })();
            if api.is_none() {
                let _ = FreeLibrary(mfreadwrite);
                let _ = FreeLibrary(mfplat);
                let _ = FreeLibrary(ole32);
            }
            api
        }
    }
}

#[inline]
unsafe fn com_vtbl(obj: *mut c_void) -> *const *const c_void {
    *(obj as *const *const *const c_void)
}

struct ComPtr(*mut c_void);

impl ComPtr {
    unsafe fn from_raw(ptr: *mut c_void) -> Result<Self, String> {
        if ptr.is_null() {
            Err("unexpected null COM interface pointer".to_owned())
        } else {
            Ok(Self(ptr))
        }
    }

    fn as_ptr(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for ComPtr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let vtbl = com_vtbl(self.0);
                let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                    core::mem::transmute_copy(&*vtbl.add(2));
                let _ = release(self.0);
            }
            self.0 = core::ptr::null_mut();
        }
    }
}

fn check_hr(hr: i32, ctx: &str) -> Result<(), String> {
    if hr >= 0 {
        Ok(())
    } else {
        Err(format!("{ctx} failed (HRESULT 0x{:08X})", hr as u32))
    }
}

unsafe fn attr_set_uint32(attr: &ComPtr, key: &Guid, val: u32) -> Result<(), String> {
    let vtbl = com_vtbl(attr.as_ptr());
    let f: unsafe extern "system" fn(*mut c_void, *const Guid, u32) -> i32 =
        core::mem::transmute_copy(&*vtbl.add(21));
    check_hr(f(attr.as_ptr(), key, val), "IMFAttributes::SetUINT32")
}

unsafe fn attr_set_uint64(attr: &ComPtr, key: &Guid, val: u64) -> Result<(), String> {
    let vtbl = com_vtbl(attr.as_ptr());
    let f: unsafe extern "system" fn(*mut c_void, *const Guid, u64) -> i32 =
        core::mem::transmute_copy(&*vtbl.add(22));
    check_hr(f(attr.as_ptr(), key, val), "IMFAttributes::SetUINT64")
}

unsafe fn attr_set_guid(attr: &ComPtr, key: &Guid, val: &Guid) -> Result<(), String> {
    let vtbl = com_vtbl(attr.as_ptr());
    let f: unsafe extern "system" fn(*mut c_void, *const Guid, *const Guid) -> i32 =
        core::mem::transmute_copy(&*vtbl.add(24));
    check_hr(f(attr.as_ptr(), key, val), "IMFAttributes::SetGUID")
}

unsafe fn buf_lock(buf: &ComPtr) -> Result<*mut u8, String> {
    let vtbl = com_vtbl(buf.as_ptr());
    let f: unsafe extern "system" fn(*mut c_void, *mut *mut u8, *mut u32, *mut u32) -> i32 =
        core::mem::transmute_copy(&*vtbl.add(3));
    let mut ptr: *mut u8 = core::ptr::null_mut();
    check_hr(
        f(
            buf.as_ptr(),
            &raw mut ptr,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        ),
        "IMFMediaBuffer::Lock",
    )?;
    if ptr.is_null() {
        return Err("IMFMediaBuffer::Lock returned null buffer".to_owned());
    }
    Ok(ptr)
}

unsafe fn buf_unlock(buf: &ComPtr) -> Result<(), String> {
    let vtbl = com_vtbl(buf.as_ptr());
    let f: unsafe extern "system" fn(*mut c_void) -> i32 = core::mem::transmute_copy(&*vtbl.add(4));
    check_hr(f(buf.as_ptr()), "IMFMediaBuffer::Unlock")
}

unsafe fn buf_set_current_length(buf: &ComPtr, len: u32) -> Result<(), String> {
    let vtbl = com_vtbl(buf.as_ptr());
    let f: unsafe extern "system" fn(*mut c_void, u32) -> i32 =
        core::mem::transmute_copy(&*vtbl.add(6));
    check_hr(f(buf.as_ptr(), len), "IMFMediaBuffer::SetCurrentLength")
}

unsafe fn sample_set_time(sample: &ComPtr, hns: i64) -> Result<(), String> {
    let vtbl = com_vtbl(sample.as_ptr());
    let f: unsafe extern "system" fn(*mut c_void, i64) -> i32 =
        core::mem::transmute_copy(&*vtbl.add(36));
    check_hr(f(sample.as_ptr(), hns), "IMFSample::SetSampleTime")
}

unsafe fn sample_set_duration(sample: &ComPtr, hns: i64) -> Result<(), String> {
    let vtbl = com_vtbl(sample.as_ptr());
    let f: unsafe extern "system" fn(*mut c_void, i64) -> i32 =
        core::mem::transmute_copy(&*vtbl.add(38));
    check_hr(f(sample.as_ptr(), hns), "IMFSample::SetSampleDuration")
}

unsafe fn sample_add_buffer(sample: &ComPtr, buf: &ComPtr) -> Result<(), String> {
    let vtbl = com_vtbl(sample.as_ptr());
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 =
        core::mem::transmute_copy(&*vtbl.add(42));
    check_hr(f(sample.as_ptr(), buf.as_ptr()), "IMFSample::AddBuffer")
}

unsafe fn sink_add_stream(writer: &ComPtr, target_type: &ComPtr) -> Result<u32, String> {
    let vtbl = com_vtbl(writer.as_ptr());
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut u32) -> i32 =
        core::mem::transmute_copy(&*vtbl.add(3));
    let mut stream_idx = 0u32;
    check_hr(
        f(writer.as_ptr(), target_type.as_ptr(), &raw mut stream_idx),
        "IMFSinkWriter::AddStream",
    )?;
    Ok(stream_idx)
}

unsafe fn sink_set_input_media_type(
    writer: &ComPtr,
    stream_idx: u32,
    input_type: &ComPtr,
) -> Result<(), String> {
    let vtbl = com_vtbl(writer.as_ptr());
    let f: unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *mut c_void) -> i32 =
        core::mem::transmute_copy(&*vtbl.add(4));
    check_hr(
        f(
            writer.as_ptr(),
            stream_idx,
            input_type.as_ptr(),
            core::ptr::null_mut(),
        ),
        "IMFSinkWriter::SetInputMediaType",
    )
}

unsafe fn sink_begin_writing(writer: &ComPtr) -> Result<(), String> {
    let vtbl = com_vtbl(writer.as_ptr());
    let f: unsafe extern "system" fn(*mut c_void) -> i32 = core::mem::transmute_copy(&*vtbl.add(5));
    check_hr(f(writer.as_ptr()), "IMFSinkWriter::BeginWriting")
}

unsafe fn sink_write_sample(
    writer: &ComPtr,
    stream_idx: u32,
    sample: &ComPtr,
) -> Result<(), String> {
    let vtbl = com_vtbl(writer.as_ptr());
    let f: unsafe extern "system" fn(*mut c_void, u32, *mut c_void) -> i32 =
        core::mem::transmute_copy(&*vtbl.add(6));
    check_hr(
        f(writer.as_ptr(), stream_idx, sample.as_ptr()),
        "IMFSinkWriter::WriteSample",
    )
}

unsafe fn sink_finalize(writer: &ComPtr) -> Result<(), String> {
    let vtbl = com_vtbl(writer.as_ptr());
    let f: unsafe extern "system" fn(*mut c_void) -> i32 =
        core::mem::transmute_copy(&*vtbl.add(11));
    check_hr(f(writer.as_ptr()), "IMFSinkWriter::Finalize")
}

const fn mf_pack_u64(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | (lo as u64)
}

struct MfSessionGuard {
    api: &'static MfApi,
    com_owned: bool,
    mf_started: bool,
}

impl MfSessionGuard {
    fn init(api: &'static MfApi) -> Result<Self, String> {
        let co_hr = unsafe { (api.co_initialize_ex)(core::ptr::null_mut(), COINIT_MULTITHREADED) };
        let com_owned = if co_hr == S_OK || co_hr == S_FALSE {
            true
        } else if co_hr == RPC_E_CHANGED_MODE {
            false
        } else {
            check_hr(co_hr, "CoInitializeEx")?;
            false
        };
        let mut guard = Self {
            api,
            com_owned,
            mf_started: false,
        };
        let mf_hr = unsafe { (api.mf_startup)(MF_VERSION, MFSTARTUP_LITE) };
        check_hr(mf_hr, "MFStartup")?;
        guard.mf_started = true;
        Ok(guard)
    }
}

impl Drop for MfSessionGuard {
    fn drop(&mut self) {
        if self.mf_started {
            unsafe {
                let _ = (self.api.mf_shutdown)();
            }
        }
        if self.com_owned {
            unsafe {
                (self.api.co_uninitialize)();
            }
        }
    }
}

/// Returns `true` when Windows MediaFoundation COM & SinkWriter DLLs are available.
#[must_use]
pub fn is_available() -> bool {
    MfApi::get().is_some()
}

/// Streaming zero-dependency Windows MediaFoundation (`IMFSinkWriter`) H.264 MP4 writer.
pub struct WindowsMfMp4Writer {
    api: &'static MfApi,
    // Keep `writer` before `_session` so COM interfaces release prior to `MFShutdown`.
    writer: Option<ComPtr>,
    _session: MfSessionGuard,
    stream_index: u32,
    output_path: PathBuf,
    temp_path: PathBuf,
    temp_cleanup_armed: bool,
    enc_w: u32,
    enc_h: u32,
    fps: u32,
    frame_count: usize,
    nv12_scratch: Vec<u8>,
}

impl WindowsMfMp4Writer {
    /// Opens an `IMFSinkWriter` H.264/MP4 encoder for `(src_width, src_height)` at `fps`.
    pub fn create(
        output_path: &Path,
        src_width: u32,
        src_height: u32,
        fps: u32,
    ) -> Result<Self, String> {
        let api = MfApi::get()
            .ok_or_else(|| "Windows MediaFoundation DLLs are unavailable".to_owned())?;
        if let Some(parent) = output_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("create output dir failed: {e}"))?;
            }
        }
        let session = MfSessionGuard::init(api)?;
        let (enc_w, enc_h) = normalize_even_video_dims(src_width, src_height);
        let safe_fps = fps.clamp(1, 60);
        let temp_path = make_unique_temp_mp4_path(output_path);

        let init_result = open_sink_writer_with_fallback(api, &temp_path, enc_w, enc_h, safe_fps);
        let (writer, stream_index) = match init_result {
            Ok(pair) => pair,
            Err(err) => {
                let _ = std::fs::remove_file(&temp_path);
                return Err(err);
            }
        };

        let nv12_len = (enc_w as usize) * (enc_h as usize) * 3 / 2;
        Ok(Self {
            api,
            writer: Some(writer),
            _session: session,
            stream_index,
            output_path: output_path.to_path_buf(),
            temp_path,
            temp_cleanup_armed: true,
            enc_w,
            enc_h,
            fps: safe_fps,
            frame_count: 0,
            nv12_scratch: Vec::with_capacity(nv12_len),
        })
    }

    /// Returns the normalized even video dimensions `(width, height)` configured on the writer.
    #[must_use]
    pub const fn encoded_dims(&self) -> (u32, u32) {
        (self.enc_w, self.enc_h)
    }

    /// Converts one RGBA8 frame to BT.709 `NV12` and writes `repeat_count` frame intervals.
    pub fn push_rgba_frame_repeated(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        repeat_count: usize,
    ) -> Result<(), String> {
        if repeat_count == 0 {
            return Ok(());
        }
        let expected_src_len = (width as usize) * (height as usize) * 4;
        if width == 0 || height == 0 || rgba.len() < expected_src_len {
            return Err(format!(
                "invalid RGBA frame {}x{} ({} bytes)",
                width,
                height,
                rgba.len()
            ));
        }
        let scaled_storage;
        let aligned_rgba: &[u8] = if width == self.enc_w && height == self.enc_h {
            &rgba[..expected_src_len]
        } else {
            scaled_storage = resize_rgba_bilinear(
                &rgba[..expected_src_len],
                width,
                height,
                self.enc_w,
                self.enc_h,
            );
            &scaled_storage
        };
        rgba8_to_nv12_bt709(aligned_rgba, self.enc_w, self.enc_h, &mut self.nv12_scratch);

        let writer = self
            .writer
            .as_ref()
            .ok_or_else(|| "MediaFoundation sink writer already finalized".to_owned())?;
        for _ in 0..repeat_count {
            let (start_hns, dur_hns) = frame_timestamp_and_duration_hns(self.frame_count, self.fps);
            write_nv12_sample(
                self.api,
                writer,
                self.stream_index,
                &self.nv12_scratch,
                start_hns,
                dur_hns,
            )?;
            self.frame_count += 1;
        }
        Ok(())
    }

    /// Appends a single `RGBA8` frame at the next timestamp slot.
    pub fn push_rgba_frame(&mut self, rgba: &[u8], width: u32, height: u32) -> Result<(), String> {
        self.push_rgba_frame_repeated(rgba, width, height, 1)
    }

    /// Finalizes the H.264 MP4 stream, closes file handles, and atomically replaces `output_path`.
    pub fn finish(mut self) -> Result<VideoExportOutcome, String> {
        if self.frame_count == 0 {
            return Err("no frames written to MediaFoundation encoder".to_owned());
        }
        if let Some(writer) = self.writer.as_ref() {
            unsafe {
                sink_finalize(writer)?;
            }
        }
        // Release the IMFSinkWriter before renaming so the underlying Win32 handle is closed.
        drop(self.writer.take());

        let meta = std::fs::metadata(&self.temp_path)
            .map_err(|e| format!("MediaFoundation temp MP4 missing: {e}"))?;
        if meta.len() == 0 {
            return Err("MediaFoundation produced empty MP4 file".to_owned());
        }

        let faststart_path = self.temp_path.with_extension("faststart.mp4");
        let _ = std::fs::remove_file(&faststart_path);
        match relocate_mp4_moov_before_mdat_file(&self.temp_path, &faststart_path) {
            Ok(true) => {
                let _ = std::fs::remove_file(&self.temp_path);
                self.temp_path = faststart_path;
            }
            Ok(false) | Err(_) => {
                let _ = std::fs::remove_file(&faststart_path);
            }
        }

        atomic_replace_file(&self.temp_path, &self.output_path)?;
        self.temp_cleanup_armed = false;

        let file_bytes = std::fs::metadata(&self.output_path)
            .map(|m| m.len())
            .unwrap_or_else(|_| meta.len());
        Ok(VideoExportOutcome {
            output_path: self.output_path.clone(),
            backend: VideoEncoderBackend::WindowsMediaFoundation,
            frame_count: self.frame_count,
            duration_secs: (self.frame_count as f32) / (self.fps.max(1) as f32),
            file_bytes,
            fps: self.fps,
        })
    }
}

impl Drop for WindowsMfMp4Writer {
    fn drop(&mut self) {
        drop(self.writer.take());
        if self.temp_cleanup_armed {
            let _ = std::fs::remove_file(&self.temp_path);
        }
    }
}

/// Batch-encodes pre-rendered `RGBA8` frames into a fast-start H.264 MP4 via MediaFoundation.
pub fn encode_rgba_frames_to_mp4(
    rgba_frames: &[&[u8]],
    width: u32,
    height: u32,
    fps: u32,
    output_path: &Path,
) -> Result<VideoExportOutcome, String> {
    if rgba_frames.is_empty() || width == 0 || height == 0 {
        return Err("no RGBA frames to encode".to_owned());
    }
    let mut writer = WindowsMfMp4Writer::create(output_path, width, height, fps)?;
    for frame in rgba_frames {
        writer.push_rgba_frame(frame, width, height)?;
    }
    writer.finish()
}

fn open_sink_writer_with_fallback(
    api: &'static MfApi,
    temp_path: &Path,
    enc_w: u32,
    enc_h: u32,
    fps: u32,
) -> Result<(ComPtr, u32), String> {
    match open_sink_writer(api, temp_path, enc_w, enc_h, fps, true) {
        Ok(pair) => Ok(pair),
        Err(hw_err) => {
            let _ = std::fs::remove_file(temp_path);
            open_sink_writer(api, temp_path, enc_w, enc_h, fps, false).map_err(|sw_err| {
                format!("HW init failed ({hw_err}); SW fallback failed ({sw_err})")
            })
        }
    }
}

fn open_sink_writer(
    api: &'static MfApi,
    temp_path: &Path,
    enc_w: u32,
    enc_h: u32,
    fps: u32,
    enable_hw: bool,
) -> Result<(ComPtr, u32), String> {
    unsafe {
        let mut attrs_raw: *mut c_void = core::ptr::null_mut();
        check_hr(
            (api.mf_create_attributes)(&raw mut attrs_raw, 2),
            "MFCreateAttributes",
        )?;
        let attrs = ComPtr::from_raw(attrs_raw)?;
        attr_set_uint32(
            &attrs,
            &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
            u32::from(enable_hw),
        )?;
        attr_set_guid(
            &attrs,
            &MF_TRANSCODE_CONTAINERTYPE,
            &MF_TRANSCODE_CONTAINERTYPE_MPEG4,
        )?;

        let url_w = path_to_wide_null(temp_path);
        // Open with MF_ACCESSMODE_READWRITE so the MPEG-4 sink can read back header/chunk state
        // during Finalize() without hitting E_ACCESSDENIED (0x80070005).
        let mut stream_raw: *mut c_void = core::ptr::null_mut();
        check_hr(
            (api.mf_create_file)(
                MF_ACCESSMODE_READWRITE,
                MF_OPENMODE_DELETE_IF_EXIST,
                MF_FILEFLAGS_NONE,
                url_w.as_ptr(),
                &raw mut stream_raw,
            ),
            "MFCreateFile",
        )?;
        let byte_stream = ComPtr::from_raw(stream_raw)?;

        let mut writer_raw: *mut c_void = core::ptr::null_mut();
        check_hr(
            (api.mf_create_sink_writer_from_url)(
                url_w.as_ptr(),
                byte_stream.as_ptr(),
                attrs.as_ptr(),
                &raw mut writer_raw,
            ),
            "MFCreateSinkWriterFromURL",
        )?;
        let writer = ComPtr::from_raw(writer_raw)?;
        drop(byte_stream);

        let mut out_mt_raw: *mut c_void = core::ptr::null_mut();
        check_hr(
            (api.mf_create_media_type)(&raw mut out_mt_raw),
            "MFCreateMediaType(out)",
        )?;
        let out_mt = ComPtr::from_raw(out_mt_raw)?;
        attr_set_guid(&out_mt, &MF_MT_MAJOR_TYPE, &MF_MEDIA_TYPE_VIDEO)?;
        attr_set_guid(&out_mt, &MF_MT_SUBTYPE, &MF_VIDEO_FORMAT_H264)?;
        attr_set_uint32(
            &out_mt,
            &MF_MT_AVG_BITRATE,
            compute_mf_h264_bitrate(enc_w, enc_h, fps),
        )?;
        attr_set_uint32(
            &out_mt,
            &MF_MT_INTERLACE_MODE,
            MF_VIDEO_INTERLACE_PROGRESSIVE,
        )?;
        attr_set_uint64(&out_mt, &MF_MT_FRAME_SIZE, mf_pack_u64(enc_w, enc_h))?;
        attr_set_uint64(&out_mt, &MF_MT_FRAME_RATE, mf_pack_u64(fps, 1))?;
        attr_set_uint64(&out_mt, &MF_MT_PIXEL_ASPECT_RATIO, mf_pack_u64(1, 1))?;
        attr_set_uint32(&out_mt, &MF_MT_MPEG2_PROFILE, AVENC_H264_PROFILE_MAIN)?;
        attr_set_uint32(&out_mt, &MF_MT_YUV_MATRIX, MF_VIDEO_TRANSFER_MATRIX_BT709)?;
        attr_set_uint32(&out_mt, &MF_MT_VIDEO_PRIMARIES, MF_VIDEO_PRIMARIES_BT709)?;
        attr_set_uint32(&out_mt, &MF_MT_TRANSFER_FUNCTION, MF_VIDEO_TRANS_FUNC_709)?;
        attr_set_uint32(&out_mt, &MF_MT_VIDEO_NOMINAL_RANGE, MF_NOMINAL_RANGE_16_235)?;
        let stream_index = sink_add_stream(&writer, &out_mt)?;

        let mut in_mt_raw: *mut c_void = core::ptr::null_mut();
        check_hr(
            (api.mf_create_media_type)(&raw mut in_mt_raw),
            "MFCreateMediaType(in)",
        )?;
        let in_mt = ComPtr::from_raw(in_mt_raw)?;
        attr_set_guid(&in_mt, &MF_MT_MAJOR_TYPE, &MF_MEDIA_TYPE_VIDEO)?;
        attr_set_guid(&in_mt, &MF_MT_SUBTYPE, &MF_VIDEO_FORMAT_NV12)?;
        attr_set_uint32(
            &in_mt,
            &MF_MT_INTERLACE_MODE,
            MF_VIDEO_INTERLACE_PROGRESSIVE,
        )?;
        attr_set_uint64(&in_mt, &MF_MT_FRAME_SIZE, mf_pack_u64(enc_w, enc_h))?;
        attr_set_uint64(&in_mt, &MF_MT_FRAME_RATE, mf_pack_u64(fps, 1))?;
        attr_set_uint64(&in_mt, &MF_MT_PIXEL_ASPECT_RATIO, mf_pack_u64(1, 1))?;
        attr_set_uint32(&in_mt, &MF_MT_DEFAULT_STRIDE, enc_w)?;
        attr_set_uint32(&in_mt, &MF_MT_YUV_MATRIX, MF_VIDEO_TRANSFER_MATRIX_BT709)?;
        attr_set_uint32(&in_mt, &MF_MT_VIDEO_PRIMARIES, MF_VIDEO_PRIMARIES_BT709)?;
        attr_set_uint32(&in_mt, &MF_MT_TRANSFER_FUNCTION, MF_VIDEO_TRANS_FUNC_709)?;
        attr_set_uint32(&in_mt, &MF_MT_VIDEO_NOMINAL_RANGE, MF_NOMINAL_RANGE_16_235)?;
        sink_set_input_media_type(&writer, stream_index, &in_mt)?;
        sink_begin_writing(&writer)?;
        Ok((writer, stream_index))
    }
}

fn frame_timestamp_and_duration_hns(frame_idx: usize, fps: u32) -> (i64, i64) {
    let f = u128::from(fps.max(1));
    let idx = frame_idx as u128;
    let start = ((idx * 10_000_000) / f) as i64;
    let end = ((((idx + 1) * 10_000_000) / f) as i64).max(start + 1);
    (start, end - start)
}

fn write_nv12_sample(
    api: &'static MfApi,
    writer: &ComPtr,
    stream_idx: u32,
    nv12: &[u8],
    start_hns: i64,
    dur_hns: i64,
) -> Result<(), String> {
    let buf_len = u32::try_from(nv12.len()).map_err(|_| "NV12 frame too large".to_owned())?;
    unsafe {
        let mut buf_raw: *mut c_void = core::ptr::null_mut();
        check_hr(
            (api.mf_create_memory_buffer)(buf_len, &raw mut buf_raw),
            "MFCreateMemoryBuffer",
        )?;
        let buf = ComPtr::from_raw(buf_raw)?;
        let dst = buf_lock(&buf)?;
        core::ptr::copy_nonoverlapping(nv12.as_ptr(), dst, nv12.len());
        let unlock_res = buf_unlock(&buf);
        unlock_res?;
        buf_set_current_length(&buf, buf_len)?;

        let mut sample_raw: *mut c_void = core::ptr::null_mut();
        check_hr(
            (api.mf_create_sample)(&raw mut sample_raw),
            "MFCreateSample",
        )?;
        let sample = ComPtr::from_raw(sample_raw)?;
        sample_add_buffer(&sample, &buf)?;
        sample_set_time(&sample, start_hns)?;
        sample_set_duration(&sample, dur_hns)?;
        sink_write_sample(writer, stream_idx, &sample)
    }
}

fn make_unique_temp_mp4_path(output_path: &Path) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let stem = output_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("saier-video");
    let file_name = format!("{stem}.saier-mf-{}-{seq}.tmp.mp4", std::process::id());
    match output_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(file_name),
        _ => PathBuf::from(file_name),
    }
}

fn atomic_replace_file(src: &Path, dst: &Path) -> Result<(), String> {
    let src_w = path_to_wide_null(src);
    let dst_w = path_to_wide_null(dst);
    let ok = unsafe {
        MoveFileExW(
            src_w.as_ptr(),
            dst_w.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok != 0 {
        Ok(())
    } else {
        std::fs::rename(src, dst)
            .map_err(|e| format!("atomic move MediaFoundation MP4 failed: {e}"))
    }
}
