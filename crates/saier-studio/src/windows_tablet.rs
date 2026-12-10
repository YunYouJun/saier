//! Native Windows tablet driver host supporting both `wintab32.dll` (Wintab 1.4 packet queue)
//! and `WM_POINTER` + `GetPointerPenInfoHistory` (Windows Ink 200–500Hz history packets), plus
//! Windows Ink press-and-hold / barrel / flicks visual feedback suppression.

use core::ffi::c_void;
use core::mem::size_of;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{
    AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering,
};
use std::sync::{mpsc, Arc, Mutex, OnceLock};

use saier_brush::{RingConsumer, RingProducer, SpscRingBuffer};
use wgpu::rwh::{HasWindowHandle, RawWindowHandle};

use saier_studio::prefs::StylusBackendPref;
use saier_studio::stylus_backend::{
    encode_wintab_transition_ts, is_merged_wintab_contact_stale, is_win32_tablet_extra_info,
    map_himetric_to_screen_px, map_win_ink_buttons_and_eraser, normalize_win_ink_pressure,
    normalize_wintab_pressure, remap_wintab_buttons, resolve_windows_driver,
    resolve_wintab_caps_for_cursor, resolve_wintab_cursor_button_bits, resolve_wintab_sys_refresh,
    select_win_ink_raw_coords, select_wintab_device_caps,
    should_ignore_merged_wintab_proximity_exit, should_upgrade_merged_wintab_to_per_device,
    win_ink_leave_preserves_contact, win_ink_pointer_canceled, win_ink_tip_in_contact,
    wintab_mouse_matches_transition, wintab_orientation_to_tilt_deg_with_res,
    wintab_serial_reached, wintab_tip_in_contact, wintab_twist_to_deg, ActiveStylusDriver,
    SampleRateEstimator, StylusRuntimeInfo, WindowsTabletEvent, WintabCoordMapping,
    WintabCursorButtonBits, WintabDeviceCaps, WintabSysRefreshAction,
};

const SUBCLASS_ID: usize = 0x5341_4952; // 'SAIR'
const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

const WM_MOVE: u32 = 0x0003;
const WM_SIZE: u32 = 0x0005;
const WM_ACTIVATE: u32 = 0x0006;
const WM_WINDOWPOSCHANGED: u32 = 0x0047;
const WM_DISPLAYCHANGE: u32 = 0x007E;
const WM_NCCREATE: u32 = 0x0081;
const WM_NCDESTROY: u32 = 0x0082;
const WM_DEVICECHANGE: u32 = 0x0219;
const WM_POINTERDEVICECHANGE: u32 = 0x0238;
const WM_DPICHANGED: u32 = 0x02E0;
const WM_POINTERUPDATE: u32 = 0x0245;
const WM_POINTERDOWN: u32 = 0x0246;
const WM_POINTERUP: u32 = 0x0247;
const WM_POINTERLEAVE: u32 = 0x024A;
const WM_POINTERCAPTURECHANGED: u32 = 0x024C;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_RBUTTONDBLCLK: u32 = 0x0206;
const WM_MBUTTONDOWN: u32 = 0x0207;
const WM_MBUTTONUP: u32 = 0x0208;
const WM_MBUTTONDBLCLK: u32 = 0x0209;
const WM_APP_COLLECTOR_CMD: u32 = 0x8001;

const GWLP_USERDATA: i32 = -21;
const WS_POPUP: u32 = 0x8000_0000;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
const THREAD_PRIORITY_HIGHEST: i32 = 2;
const WM_QUIT: u32 = 0x0012;
const PM_REMOVE: u32 = 0x0001;
const QS_ALLINPUT: u32 = 0x04FF;
const WAIT_INFINITE: u32 = 0xFFFF_FFFF;

const SM_XVIRTUALSCREEN: i32 = 76;
const SM_YVIRTUALSCREEN: i32 = 77;
const SM_CXVIRTUALSCREEN: i32 = 78;
const SM_CYVIRTUALSCREEN: i32 = 79;

// MicrosoftTabletPenServiceProperty flags (`tpcshrd.h`): suppress press-and-hold right-click ring,
// tap ripples, barrel feedback, flicks, and smooth scrolling on the painting window.
const TABLET_DISABLE_PRESSANDHOLD: usize = 0x0000_0001;
const TABLET_DISABLE_PENTAPFEEDBACK: usize = 0x0000_0008;
const TABLET_DISABLE_PENBARRELFEEDBACK: usize = 0x0000_0010;
const TABLET_DISABLE_TOUCHUIFORCEOFF: usize = 0x0000_0200;
const TABLET_DISABLE_TOUCHSWITCH: usize = 0x0000_8000;
const TABLET_DISABLE_FLICKS: usize = 0x0001_0000;
const TABLET_DISABLE_SMOOTHSCROLLING: usize = 0x0008_0000;
const TABLET_FEEDBACK_MASK: usize = TABLET_DISABLE_PRESSANDHOLD
    | TABLET_DISABLE_PENTAPFEEDBACK
    | TABLET_DISABLE_PENBARRELFEEDBACK
    | TABLET_DISABLE_TOUCHUIFORCEOFF
    | TABLET_DISABLE_TOUCHSWITCH
    | TABLET_DISABLE_FLICKS
    | TABLET_DISABLE_SMOOTHSCROLLING;

const INK_CAP_PRESSURE: u32 = 1 << 0;
const INK_CAP_TILT: u32 = 1 << 1;
const INK_CAP_ROTATION: u32 = 1 << 2;

const PT_PEN: u32 = 3;
const POINTER_FLAG_INRANGE: u32 = 0x0000_0002;
const PEN_MASK_PRESSURE: u32 = 0x0000_0001;
const PEN_MASK_ROTATION: u32 = 0x0000_0002;
const PEN_MASK_TILT_X: u32 = 0x0000_0004;
const PEN_MASK_TILT_Y: u32 = 0x0000_0008;

const WTI_INTERFACE: u32 = 1;
const IFC_NDEVICES: u32 = 4;
const IFC_NCURSORS: u32 = 5;
const WTI_DEFSYSCTX: u32 = 4;
const WTI_DEVICES: u32 = 100;
const WTI_CURSORS: u32 = 200;
const WTI_DSCTXS: u32 = 500;
const DVC_NAME: u32 = 1;
const DVC_NCSRTYPES: u32 = 3;
const DVC_FIRSTCSR: u32 = 4;
const DVC_PKTRATE: u32 = 5;
const DVC_PKTDATA: u32 = 6;
const DVC_CSRDATA: u32 = 8;
const DVC_X: u32 = 12;
const DVC_Y: u32 = 13;
const DVC_NPRESSURE: u32 = 15;
const DVC_ORIENTATION: u32 = 17;
const CSR_ACTIVE: u32 = 2;
const CSR_PKTDATA: u32 = 3;
const CSR_BUTTONS: u32 = 4;
const CSR_BUTTONMAP: u32 = 7;
const CSR_NPBUTTON: u32 = 9;

const CXO_SYSTEM: u32 = 0x0001;
const CXO_MESSAGES: u32 = 0x0004;
const CXS_DISABLED: u32 = 0x0001;
const CXS_OBSCURED: u32 = 0x0002;

const PK_STATUS: u32 = 0x0002;
const PK_TIME: u32 = 0x0004;
const PK_CHANGED: u32 = 0x0008;
const PK_SERIAL_NUMBER: u32 = 0x0010;
const PK_CURSOR: u32 = 0x0020;
const PK_BUTTONS: u32 = 0x0040;
const PK_X: u32 = 0x0080;
const PK_Y: u32 = 0x0100;
const PK_NORMAL_PRESSURE: u32 = 0x0400;
const PK_ORIENTATION: u32 = 0x1000;
const SAIER_WINTAB_PKTDATA_BASIC: u32 = PK_STATUS
    | PK_TIME
    | PK_CHANGED
    | PK_SERIAL_NUMBER
    | PK_CURSOR
    | PK_BUTTONS
    | PK_X
    | PK_Y
    | PK_NORMAL_PRESSURE;
const SAIER_WINTAB_PKTDATA_WITH_ORIENT: u32 = SAIER_WINTAB_PKTDATA_BASIC | PK_ORIENTATION;

const TPS_QUEUE_ERR: u32 = 0x0002;
const TPS_INVERT: u32 = 0x0010;
const WT_DEFBASE: u32 = 0x7FF0;

#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct WtAxis {
    pub ax_min: i32,
    pub ax_max: i32,
    pub ax_units: u32,
    pub ax_resolution: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct WtOrientation {
    pub or_azimuth: i32,
    pub or_altitude: i32,
    pub or_twist: i32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub(crate) struct LogContextW {
    pub lc_name: [u16; 40],
    pub lc_options: u32,
    pub lc_status: u32,
    pub lc_locks: u32,
    pub lc_msg_base: u32,
    pub lc_device: u32,
    pub lc_pkt_rate: u32,
    pub lc_pkt_data: u32,
    pub lc_pkt_mode: u32,
    pub lc_move_mask: u32,
    pub lc_btn_dn_mask: u32,
    pub lc_btn_up_mask: u32,
    pub lc_in_org_x: i32,
    pub lc_in_org_y: i32,
    pub lc_in_org_z: i32,
    pub lc_in_ext_x: i32,
    pub lc_in_ext_y: i32,
    pub lc_in_ext_z: i32,
    pub lc_out_org_x: i32,
    pub lc_out_org_y: i32,
    pub lc_out_org_z: i32,
    pub lc_out_ext_x: i32,
    pub lc_out_ext_y: i32,
    pub lc_out_ext_z: i32,
    pub lc_sens_x: u32,
    pub lc_sens_y: u32,
    pub lc_sens_z: u32,
    pub lc_sys_mode: i32,
    pub lc_sys_org_x: i32,
    pub lc_sys_org_y: i32,
    pub lc_sys_ext_x: i32,
    pub lc_sys_ext_y: i32,
    pub lc_sys_sens_x: u32,
    pub lc_sys_sens_y: u32,
}

impl Default for LogContextW {
    fn default() -> Self {
        // SAFETY: All fields are plain integers / integer arrays.
        unsafe { core::mem::zeroed() }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct WintabPacketBasic {
    pub pk_status: u32,
    pub pk_time: u32,
    pub pk_changed: u32,
    pub pk_serial_number: u32,
    pub pk_cursor: u32,
    pub pk_buttons: u32,
    pub pk_x: i32,
    pub pk_y: i32,
    pub pk_normal_pressure: u32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct WintabPacketWithOrientation {
    pub pk_status: u32,
    pub pk_time: u32,
    pub pk_changed: u32,
    pub pk_serial_number: u32,
    pub pk_cursor: u32,
    pub pk_buttons: u32,
    pub pk_x: i32,
    pub pk_y: i32,
    pub pk_normal_pressure: u32,
    pub pk_orientation: WtOrientation,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum WintabPacketLayout {
    Basic,
    WithOrientation,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct WinPoint {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct WinRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl WinRect {
    const fn as_tuple(self) -> (i32, i32, i32, i32) {
        (self.left, self.top, self.right, self.bottom)
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub(crate) struct PointerInfo {
    pub pointer_type: u32,
    pub pointer_id: u32,
    pub frame_id: u32,
    pub pointer_flags: u32,
    pub source_device: *mut c_void,
    pub hwnd_target: *mut c_void,
    pub pt_pixel_location: WinPoint,
    pub pt_himetric_location: WinPoint,
    pub pt_pixel_location_raw: WinPoint,
    pub pt_himetric_location_raw: WinPoint,
    pub dw_time: u32,
    pub history_count: u32,
    pub input_data: i32,
    pub dw_key_states: u32,
    pub performance_count: u64,
    pub button_change_type: i32,
}

impl Default for PointerInfo {
    fn default() -> Self {
        unsafe { core::mem::zeroed() }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub(crate) struct PointerPenInfo {
    pub pointer_info: PointerInfo,
    pub pen_flags: u32,
    pub pen_mask: u32,
    pub pressure: u32,
    pub rotation: u32,
    pub tilt_x: i32,
    pub tilt_y: i32,
}

type Hwnd = *mut c_void;
type Hmodule = *mut c_void;
type Hctx = *mut c_void;
type SubclassProc = unsafe extern "system" fn(
    hwnd: Hwnd,
    msg: u32,
    wparam: usize,
    lparam: isize,
    u_id_subclass: usize,
    dw_ref_data: usize,
) -> isize;
type WndProcFn =
    unsafe extern "system" fn(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;

#[repr(C)]
struct WndClassExW {
    cb_size: u32,
    style: u32,
    lpfn_wnd_proc: WndProcFn,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: Hmodule,
    h_icon: *mut c_void,
    h_cursor: *mut c_void,
    hbr_background: *mut c_void,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    h_icon_sm: *mut c_void,
}

#[repr(C)]
struct WinMsg {
    hwnd: Hwnd,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    pt: WinPoint,
}

#[repr(C)]
struct CreateStructW {
    lp_create_params: *mut c_void,
}

#[derive(Copy, Clone)]
struct SendHwnd(Hwnd);

// SAFETY: Main HWND is only passed as an identifier (`GetForegroundWindow` equality, `WTOpenW` check)
// or written to during shutdown from the owning thread.
unsafe impl Send for SendHwnd {}
unsafe impl Sync for SendHwnd {}

type WtInfoWFn = unsafe extern "system" fn(u32, u32, *mut c_void) -> u32;
type WtOpenWFn = unsafe extern "system" fn(Hwnd, *mut LogContextW, i32) -> Hctx;
type WtCloseFn = unsafe extern "system" fn(Hctx) -> i32;
type WtPacketsGetFn = unsafe extern "system" fn(Hctx, i32, *mut c_void) -> i32;
type WtEnableFn = unsafe extern "system" fn(Hctx, i32) -> i32;
type WtOverlapFn = unsafe extern "system" fn(Hctx, i32) -> i32;
type WtQueueSizeGetFn = unsafe extern "system" fn(Hctx) -> i32;
type WtQueueSizeSetFn = unsafe extern "system" fn(Hctx, i32) -> i32;
type WtGetWFn = unsafe extern "system" fn(Hctx, *mut LogContextW) -> i32;

#[repr(C)]
#[derive(Copy, Clone)]
pub(crate) struct PointerDeviceInfo {
    pub display_orientation: u32,
    pub device: *mut c_void,
    pub pointer_device_type: u32,
    pub monitor: *mut c_void,
    pub starting_cursor_id: u32,
    pub max_active_contacts: u16,
    pub product_string: [u16; 520],
}

impl Default for PointerDeviceInfo {
    fn default() -> Self {
        unsafe { core::mem::zeroed() }
    }
}

type GetPointerTypeFn = unsafe extern "system" fn(u32, *mut u32) -> i32;
type GetPointerPenInfoFn = unsafe extern "system" fn(u32, *mut PointerPenInfo) -> i32;
type GetPointerPenInfoHistoryFn =
    unsafe extern "system" fn(u32, *mut u32, *mut PointerPenInfo) -> i32;
type GetPointerDeviceRectsFn =
    unsafe extern "system" fn(*mut c_void, *mut WinRect, *mut WinRect) -> i32;
type GetPointerDeviceFn = unsafe extern "system" fn(*mut c_void, *mut PointerDeviceInfo) -> i32;
type GetPointerDevicesFn = unsafe extern "system" fn(*mut u32, *mut PointerDeviceInfo) -> i32;
type RegisterPointerDeviceNotificationsFn = unsafe extern "system" fn(Hwnd, i32) -> i32;
type GetDpiForWindowFn = unsafe extern "system" fn(Hwnd) -> u32;

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryExW(lp_lib_file_name: *const u16, h_file: *mut c_void, dw_flags: u32) -> Hmodule;
    fn GetModuleHandleW(lp_module_name: *const u16) -> Hmodule;
    fn FreeLibrary(h_lib_module: Hmodule) -> i32;
    fn GetProcAddress(h_module: Hmodule, lp_proc_name: *const u8) -> *const c_void;
    fn QueryPerformanceFrequency(lp_frequency: *mut i64) -> i32;
    fn QueryPerformanceCounter(lp_performance_count: *mut i64) -> i32;
    fn GetCurrentThread() -> *mut c_void;
    fn SetThreadPriority(h_thread: *mut c_void, n_priority: i32) -> i32;
    fn CreateEventW(
        lp_event_attributes: *mut c_void,
        b_manual_reset: i32,
        b_initial_state: i32,
        lp_name: *const u16,
    ) -> *mut c_void;
    fn SetEvent(h_event: *mut c_void) -> i32;
    fn CloseHandle(h_object: *mut c_void) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn ClientToScreen(hwnd: Hwnd, lp_point: *mut WinPoint) -> i32;
    fn GetForegroundWindow() -> Hwnd;
    fn GetMessageExtraInfo() -> isize;
    fn GetMessageTime() -> i32;
    fn GetSystemMetrics(n_index: i32) -> i32;
    fn SetPropW(hwnd: Hwnd, lp_string: *const u16, h_data: *mut c_void) -> i32;
    fn RemovePropW(hwnd: Hwnd, lp_string: *const u16) -> *mut c_void;
    fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
    fn CreateWindowExW(
        dw_ex_style: u32,
        lp_class_name: *const u16,
        lp_window_name: *const u16,
        dw_style: u32,
        x: i32,
        y: i32,
        n_width: i32,
        n_height: i32,
        h_wnd_parent: Hwnd,
        h_menu: *mut c_void,
        h_instance: Hmodule,
        lp_param: *mut c_void,
    ) -> Hwnd;
    fn DestroyWindow(hwnd: Hwnd) -> i32;
    fn DefWindowProcW(hwnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> isize;
    fn PeekMessageW(
        lp_msg: *mut WinMsg,
        hwnd: Hwnd,
        w_msg_filter_min: u32,
        w_msg_filter_max: u32,
        w_remove_msg: u32,
    ) -> i32;
    fn MsgWaitForMultipleObjects(
        n_count: u32,
        p_handles: *const *mut c_void,
        f_wait_all: i32,
        dw_milliseconds: u32,
        dw_wake_mask: u32,
    ) -> u32;
    fn TranslateMessage(lp_msg: *const WinMsg) -> i32;
    fn DispatchMessageW(lp_msg: *const WinMsg) -> isize;
    fn PostMessageW(hwnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> i32;
    fn PostQuitMessage(n_exit_code: i32);
}

#[cfg(target_pointer_width = "64")]
#[link(name = "user32")]
extern "system" {
    fn SetWindowLongPtrW(hwnd: Hwnd, n_index: i32, dw_new_long: isize) -> isize;
    fn GetWindowLongPtrW(hwnd: Hwnd, n_index: i32) -> isize;
}

#[cfg(target_pointer_width = "32")]
#[link(name = "user32")]
extern "system" {
    #[link_name = "SetWindowLongW"]
    fn SetWindowLongPtrW(hwnd: Hwnd, n_index: i32, dw_new_long: isize) -> isize;
    #[link_name = "GetWindowLongW"]
    fn GetWindowLongPtrW(hwnd: Hwnd, n_index: i32) -> isize;
}

fn is_hwnd_foreground(hwnd: Hwnd) -> bool {
    !hwnd.is_null() && unsafe { GetForegroundWindow() == hwnd }
}

#[link(name = "comctl32")]
extern "system" {
    fn SetWindowSubclass(
        hwnd: Hwnd,
        pfn_subclass: SubclassProc,
        u_id_subclass: usize,
        dw_ref_data: usize,
    ) -> i32;
    fn RemoveWindowSubclass(hwnd: Hwnd, pfn_subclass: SubclassProc, u_id_subclass: usize) -> i32;
    fn DefSubclassProc(hwnd: Hwnd, u_msg: u32, wparam: usize, lparam: isize) -> isize;
}

fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

fn qpc_freq_hz() -> f64 {
    let mut freq = 0i64;
    if unsafe { QueryPerformanceFrequency(&raw mut freq) } != 0 && freq > 0 {
        freq as f64
    } else {
        1_000.0
    }
}

fn qpc_now_ms(freq_hz: f64) -> f64 {
    let mut cnt = 0i64;
    if unsafe { QueryPerformanceCounter(&raw mut cnt) } != 0 && freq_hz > 0.0 {
        (cnt as f64) * 1000.0 / freq_hz
    } else {
        0.0
    }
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

#[derive(Copy, Clone)]
struct WintabApi {
    module: Hmodule,
    wt_info_w: WtInfoWFn,
    wt_open_w: WtOpenWFn,
    wt_close: WtCloseFn,
    wt_packets_get: WtPacketsGetFn,
    wt_enable: Option<WtEnableFn>,
    wt_overlap: Option<WtOverlapFn>,
    wt_queue_size_get: Option<WtQueueSizeGetFn>,
    wt_queue_size_set: Option<WtQueueSizeSetFn>,
    wt_get_w: Option<WtGetWFn>,
}

// SAFETY: Resolved function pointers inside wintab32.dll live for the lifetime of `module`,
// and `module` is only freed in `WindowsTabletHost::drop` after closing any `HCTX` and removing the subclass.
unsafe impl Send for WintabApi {}
unsafe impl Sync for WintabApi {}

impl WintabApi {
    fn try_load() -> Option<Self> {
        // Restrict lookup strictly to `%SystemRoot%\System32` (`LOAD_LIBRARY_SEARCH_SYSTEM32`)
        // so an untrusted DLL in CWD or `PATH` can never be side-loaded.
        let dll = wide_null("wintab32.dll");
        let module = unsafe {
            LoadLibraryExW(
                dll.as_ptr(),
                core::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if module.is_null() {
            return None;
        }
        unsafe {
            let wt_info_w = load_sym(module, b"WTInfoW\0");
            let wt_open_w = load_sym(module, b"WTOpenW\0");
            let wt_close = load_sym(module, b"WTClose\0");
            let wt_packets_get = load_sym(module, b"WTPacketsGet\0");
            if let (Some(wt_info_w), Some(wt_open_w), Some(wt_close), Some(wt_packets_get)) =
                (wt_info_w, wt_open_w, wt_close, wt_packets_get)
            {
                Some(Self {
                    module,
                    wt_info_w,
                    wt_open_w,
                    wt_close,
                    wt_packets_get,
                    wt_enable: load_sym(module, b"WTEnable\0"),
                    wt_overlap: load_sym(module, b"WTOverlap\0"),
                    wt_queue_size_get: load_sym(module, b"WTQueueSizeGet\0"),
                    wt_queue_size_set: load_sym(module, b"WTQueueSizeSet\0"),
                    wt_get_w: load_sym(module, b"WTGetW\0"),
                })
            } else {
                let _ = FreeLibrary(module);
                None
            }
        }
    }
}

#[derive(Copy, Clone)]
struct WinPointerApi {
    get_pointer_type: GetPointerTypeFn,
    get_pointer_pen_info: GetPointerPenInfoFn,
    get_pointer_pen_info_history: GetPointerPenInfoHistoryFn,
    get_pointer_device_rects: Option<GetPointerDeviceRectsFn>,
    get_pointer_device: Option<GetPointerDeviceFn>,
    get_pointer_devices: Option<GetPointerDevicesFn>,
    register_pointer_device_notifications: Option<RegisterPointerDeviceNotificationsFn>,
}

unsafe impl Send for WinPointerApi {}
unsafe impl Sync for WinPointerApi {}

impl WinPointerApi {
    fn try_load() -> Option<Self> {
        let dll = wide_null("user32.dll");
        let module = unsafe { GetModuleHandleW(dll.as_ptr()) };
        if module.is_null() {
            return None;
        }
        unsafe {
            Some(Self {
                get_pointer_type: load_sym(module, b"GetPointerType\0")?,
                get_pointer_pen_info: load_sym(module, b"GetPointerPenInfo\0")?,
                get_pointer_pen_info_history: load_sym(module, b"GetPointerPenInfoHistory\0")?,
                get_pointer_device_rects: load_sym(module, b"GetPointerDeviceRects\0"),
                get_pointer_device: load_sym(module, b"GetPointerDevice\0"),
                get_pointer_devices: load_sym(module, b"GetPointerDevices\0"),
                register_pointer_device_notifications: load_sym(
                    module,
                    b"RegisterPointerDeviceNotifications\0",
                ),
            })
        }
    }
}

unsafe fn try_load_get_dpi_for_window() -> Option<GetDpiForWindowFn> {
    let dll = wide_null("user32.dll");
    let module = GetModuleHandleW(dll.as_ptr());
    if module.is_null() {
        return None;
    }
    load_sym(module, b"GetDpiForWindow\0")
}

fn capture_window_geometry(
    hwnd: Hwnd,
    get_dpi_for_window: Option<GetDpiForWindowFn>,
) -> (Option<(i32, i32)>, Option<f32>) {
    if hwnd.is_null() {
        return (None, None);
    }
    let mut pt = WinPoint::default();
    let origin = if unsafe { ClientToScreen(hwnd, &raw mut pt) } != 0 {
        Some((pt.x, pt.y))
    } else {
        None
    };
    let scale = get_dpi_for_window.and_then(|get_dpi| {
        let dpi = unsafe { get_dpi(hwnd) };
        (24..=768).contains(&dpi).then_some((dpi as f32) / 96.0)
    });
    (origin, scale)
}

#[derive(Default)]
struct AtomicWindowGeometry {
    seq: AtomicU32,
    has_origin: AtomicBool,
    origin_x: AtomicI32,
    origin_y: AtomicI32,
    scale_bits: AtomicU32, // 0 = unset, otherwise positive f32::to_bits()
}

fn update_cached_window_geometry(hwnd: Hwnd, state: &SubclassSharedState) {
    let (origin, scale) = capture_window_geometry(hwnd, state.get_dpi_for_window);
    if origin.is_none() && scale.is_none() {
        return;
    }
    let geom = &state.main_window_geometry;
    let prev = geom.seq.load(Ordering::Relaxed);
    geom.seq.store(prev.wrapping_add(1), Ordering::Relaxed);
    core::sync::atomic::fence(Ordering::Release);
    if let Some((ox, oy)) = origin {
        geom.origin_x.store(ox, Ordering::Relaxed);
        geom.origin_y.store(oy, Ordering::Relaxed);
        geom.has_origin.store(true, Ordering::Relaxed);
    }
    if let Some(s) = scale {
        geom.scale_bits.store(s.to_bits(), Ordering::Relaxed);
    }
    geom.seq.store(prev.wrapping_add(2), Ordering::Release);
}

fn read_cached_window_geometry(state: &SubclassSharedState) -> (Option<(i32, i32)>, Option<f32>) {
    let geom = &state.main_window_geometry;
    for _ in 0..2 {
        let s1 = geom.seq.load(Ordering::Acquire);
        if (s1 & 1) != 0 {
            continue;
        }
        let has_origin = geom.has_origin.load(Ordering::Relaxed);
        let ox = geom.origin_x.load(Ordering::Relaxed);
        let oy = geom.origin_y.load(Ordering::Relaxed);
        let scale_bits = geom.scale_bits.load(Ordering::Relaxed);
        core::sync::atomic::fence(Ordering::Acquire);
        if geom.seq.load(Ordering::Relaxed) == s1 {
            let origin = has_origin.then_some((ox, oy));
            let scale = (scale_bits != 0).then(|| f32::from_bits(scale_bits));
            return (origin, scale);
        }
    }
    (None, None)
}

#[derive(Clone, Debug)]
struct WintabDeviceMeta {
    device_index: u32,
    default_caps: WintabDeviceCaps,
    device_caps: Vec<WintabDeviceCaps>,
    msg_base: u32,
    mapping: WintabCoordMapping,
    cursor_buttons: Vec<WintabCursorButtonBits>,
    cursor_supports_orient: Vec<bool>,
}

fn validate_wintab_packet_layout(lc_pkt_data: u32) -> Option<WintabPacketLayout> {
    if lc_pkt_data == SAIER_WINTAB_PKTDATA_WITH_ORIENT {
        Some(WintabPacketLayout::WithOrientation)
    } else if lc_pkt_data == SAIER_WINTAB_PKTDATA_BASIC {
        Some(WintabPacketLayout::Basic)
    } else {
        None
    }
}

fn clear_ink_pointer_ownership(state: &SubclassSharedState) {
    state.ink_pointer_in_contact.store(false, Ordering::Release);
    state.active_ink_pointer_id.store(0, Ordering::Release);
}

fn clear_wintab_cursor_ownership(state: &SubclassSharedState) {
    state
        .wintab_cursor_in_contact
        .store(false, Ordering::Release);
    state
        .has_active_wintab_cursor
        .store(false, Ordering::Release);
    state
        .wintab_fresh_entry_seen
        .store(false, Ordering::Release);
    state.active_wintab_hctx.store(0, Ordering::Release);
    state
        .wintab_last_owner_sample_qpc_ms
        .store(0, Ordering::Release);
    state
        .wintab_merged_exit_pending_qpc_ms
        .store(0, Ordering::Release);
    state.wintab_prev_buttons.store(0, Ordering::Release);
    state.wintab_pending_tip_down_ms.store(0, Ordering::Release);
    state.wintab_pending_tip_down_x.store(0, Ordering::Release);
    state.wintab_pending_tip_down_y.store(0, Ordering::Release);
    state
        .wintab_pending_barrel_down_ms
        .store(0, Ordering::Release);
    state
        .wintab_pending_barrel_down_x
        .store(0, Ordering::Release);
    state
        .wintab_pending_barrel_down_y
        .store(0, Ordering::Release);
}

fn clear_wintab_emulated_mouse_holds(state: &SubclassSharedState) {
    state
        .wintab_emulated_left_held
        .store(false, Ordering::Release);
    state
        .wintab_emulated_right_held
        .store(false, Ordering::Release);
    state
        .wintab_emulated_middle_held
        .store(false, Ordering::Release);
}

#[derive(Clone)]
struct SubclassWintabCtx {
    api: WintabApi,
    hctx: Hctx,
    meta: Arc<WintabDeviceMeta>,
    packet_layout: WintabPacketLayout,
    has_serial: Arc<AtomicBool>,
    last_serial: Arc<AtomicU32>,
}

// SAFETY: `hctx` is only invoked from the Win32 UI thread and never concurrently across threads.
unsafe impl Send for SubclassWintabCtx {}

#[derive(Copy, Clone)]
struct InkDeviceRectCache {
    device: usize,
    dev_rect: WinRect,
    display_rect: WinRect,
}

struct SequencedTabletEvent {
    seq: u64,
    event: WindowsTabletEvent,
}

#[derive(Clone, Default)]
struct WintabCollectorSnapshot {
    active_driver: ActiveStylusDriver,
    wintab_dll_loaded: bool,
    fallback_reason: Option<String>,
    device_name: String,
    max_pressure: u32,
    supports_tilt: bool,
    supports_rotation: bool,
    reported_rate_hz: u32,
}

enum CollectorCmd {
    SetPreference {
        pref: StylusBackendPref,
        enable_now: bool,
    },
    SetActive {
        active: bool,
    },
    RefreshMapping,
    PollRecovery,
    Shutdown,
}

struct SubclassSharedState {
    ui_producer: RingProducer<SequencedTabletEvent>,
    collector_hwnd: AtomicUsize,
    collector_shutdown_requested: AtomicBool,
    collector_shutdown_event: AtomicUsize,
    collector_cmd_tx: Mutex<Option<mpsc::Sender<CollectorCmd>>>,
    collector_snapshot: Mutex<WintabCollectorSnapshot>,
    active_driver_code: AtomicU8,
    ink_packets_seen: AtomicBool,
    active_ink_pointer_id: AtomicU32,
    ink_pointer_in_contact: AtomicBool,
    ink_caps_mask: AtomicU32,
    last_ink_source_device: AtomicUsize,
    qpc_freq_hz: f64,
    wake_event_type: u32,
    next_seq: AtomicU64,
    main_window_geometry: AtomicWindowGeometry,
    has_active_wintab_cursor: AtomicBool,
    active_wintab_cursor: AtomicU32,
    active_wintab_hctx: AtomicUsize,
    wintab_cursor_in_contact: AtomicBool,
    wintab_last_owner_sample_qpc_ms: AtomicU64,
    wintab_merged_exit_pending_qpc_ms: AtomicU64,
    wintab_fresh_entry_seen: AtomicBool,
    wintab_recovery_in_flight: AtomicBool,
    wintab_refresh_in_flight: AtomicBool,
    wintab_refresh_pending: AtomicBool,
    wintab_prev_buttons: AtomicU32,
    wintab_pending_tip_down_ms: AtomicU64,
    wintab_pending_tip_down_x: AtomicI32,
    wintab_pending_tip_down_y: AtomicI32,
    wintab_pending_barrel_down_ms: AtomicU64,
    wintab_pending_barrel_down_x: AtomicI32,
    wintab_pending_barrel_down_y: AtomicI32,
    wintab_emulated_left_held: AtomicBool,
    wintab_emulated_right_held: AtomicBool,
    wintab_emulated_middle_held: AtomicBool,
    wintab_suppress_barrel_mouse: AtomicBool,
    wintab_canvas_rect_valid: AtomicBool,
    wintab_canvas_min_x: AtomicI32,
    wintab_canvas_min_y: AtomicI32,
    wintab_canvas_max_x: AtomicI32,
    wintab_canvas_max_y: AtomicI32,
    wintab_reactivate_failed: AtomicBool,
    wintab_needs_revalidation: AtomicBool,
    pending_device_change: AtomicBool,
    ink_device_change_pending: AtomicBool,
    overflowed: AtomicBool,
    pointer_api: Option<WinPointerApi>,
    get_dpi_for_window: Option<GetDpiForWindowFn>,
    ink_rect_cache: Mutex<Option<InkDeviceRectCache>>,
}

const fn encode_driver(driver: ActiveStylusDriver) -> u8 {
    match driver {
        ActiveStylusDriver::SdlNative => 0,
        ActiveStylusDriver::WindowsInk => 1,
        ActiveStylusDriver::Wintab => 2,
    }
}

const fn decode_driver(code: u8) -> ActiveStylusDriver {
    match code {
        1 => ActiveStylusDriver::WindowsInk,
        2 => ActiveStylusDriver::Wintab,
        _ => ActiveStylusDriver::SdlNative,
    }
}

fn post_collector_cmd(state: &SubclassSharedState, cmd: CollectorCmd) -> bool {
    let ch = state.collector_hwnd.load(Ordering::Acquire);
    if ch == 0 {
        return false;
    }
    let tx_opt = state
        .collector_cmd_tx
        .lock()
        .ok()
        .and_then(|g| g.as_ref().cloned());
    let Some(tx) = tx_opt else {
        return false;
    };
    if tx.send(cmd).is_err() {
        return false;
    }
    unsafe { PostMessageW(ch as Hwnd, WM_APP_COLLECTOR_CMD, 0, 0) != 0 }
}

fn push_event_to_ring(
    state: &SubclassSharedState,
    producer: &RingProducer<SequencedTabletEvent>,
    event: WindowsTabletEvent,
) -> u64 {
    if matches!(event, WindowsTabletEvent::DeviceChanged) {
        state.pending_device_change.store(true, Ordering::Release);
    }
    let seq = state.next_seq.fetch_add(1, Ordering::Relaxed);
    if producer
        .try_push(SequencedTabletEvent { seq, event })
        .is_err()
    {
        state.overflowed.store(true, Ordering::Release);
    }
    seq
}

fn push_ui_event_raw(state: &SubclassSharedState, event: WindowsTabletEvent) -> u64 {
    push_event_to_ring(state, &state.ui_producer, event)
}

fn push_wake_marker(state: &SubclassSharedState, seq: u64) {
    if state.wake_event_type != 0 {
        unsafe {
            let mut sdl_ev: sdl3::sys::events::SDL_Event = core::mem::zeroed();
            sdl_ev.r#type = state.wake_event_type;
            sdl_ev.user.r#type = state.wake_event_type;
            sdl_ev.user.code = ((seq >> 32) & 0xFFFF_FFFF) as u32 as i32;
            sdl_ev.user.data1 = ((seq & 0xFFFF_FFFF) as usize) as *mut c_void;
            let _ = sdl3::sys::events::SDL_PushEvent(&raw mut sdl_ev);
        }
    }
}

fn push_ui_event_and_wake(state: &SubclassSharedState, event: WindowsTabletEvent) {
    let seq = push_ui_event_raw(state, event);
    push_wake_marker(state, seq);
}

fn push_wintab_event_raw(
    state: &SubclassSharedState,
    producer: &RingProducer<SequencedTabletEvent>,
    event: WindowsTabletEvent,
) -> u64 {
    push_event_to_ring(state, producer, event)
}

fn push_wintab_event_and_wake(
    state: &SubclassSharedState,
    producer: &RingProducer<SequencedTabletEvent>,
    event: WindowsTabletEvent,
) {
    let seq = push_wintab_event_raw(state, producer, event);
    push_wake_marker(state, seq);
}

fn virtual_screen_rect() -> (i32, i32, i32, i32) {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);
        (x, y, w, h)
    }
}

unsafe fn query_wintab_string(api: WintabApi, category: u32, index: u32) -> String {
    const MAX_NAME_WORDS: usize = 32_768; // Fixed 64 KiB cap so hot-plug cannot overrun buffer.
    let name_bytes = (api.wt_info_w)(category, index, core::ptr::null_mut()) as usize;
    if !(2..=65_536).contains(&name_bytes) {
        return String::new();
    }
    let mut buf = vec![0u16; MAX_NAME_WORDS];
    let read_bytes = (api.wt_info_w)(category, index, buf.as_mut_ptr().cast()) as usize;
    if read_bytes == 0 {
        return String::new();
    }
    let valid_words = (read_bytes / 2).min(buf.len());
    let end = buf[..valid_words]
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(valid_words);
    String::from_utf16_lossy(&buf[..end]).trim().to_owned()
}

unsafe fn query_wintab_device_name(api: WintabApi, dev_idx: u32) -> String {
    query_wintab_string(api, dev_idx, DVC_NAME)
}

fn query_wintab_device_count(api: WintabApi) -> Option<u32> {
    let mut device_count: u32 = 0;
    let ret =
        unsafe { (api.wt_info_w)(WTI_INTERFACE, IFC_NDEVICES, (&raw mut device_count).cast()) };
    if ret == 0 {
        None
    } else {
        Some(device_count)
    }
}

fn has_connected_wintab_cursor(api: WintabApi) -> bool {
    unsafe {
        let mut n_cursors: u32 = 0;
        let ret = (api.wt_info_w)(WTI_INTERFACE, IFC_NCURSORS, (&raw mut n_cursors).cast());
        if ret == 0 {
            return true;
        }
        if n_cursors == 0 {
            return false;
        }
        let mut saw_csr_active_query = false;
        for csr in 0..n_cursors.min(64) {
            let mut active: u32 = 0;
            let ok = (api.wt_info_w)(
                WTI_CURSORS.saturating_add(csr),
                CSR_ACTIVE,
                (&raw mut active).cast(),
            );
            if ok != 0 {
                saw_csr_active_query = true;
                if active != 0 {
                    return true;
                }
            }
        }
        !saw_csr_active_query
    }
}

fn is_pointer_device_present(api: WinPointerApi, source_dev: usize) -> bool {
    if source_dev != 0 {
        if let Some(get_dev) = api.get_pointer_device {
            let mut info = PointerDeviceInfo::default();
            return unsafe { get_dev(source_dev as *mut c_void, &raw mut info) != 0 };
        }
    }
    if let Some(get_devs) = api.get_pointer_devices {
        let mut count: u32 = 0;
        if unsafe { get_devs(&raw mut count, core::ptr::null_mut()) } == 0 || count == 0 {
            return false;
        }
        if source_dev == 0 {
            return true;
        }
        let mut infos = vec![PointerDeviceInfo::default(); count as usize];
        let mut actual = count;
        if unsafe { get_devs(&raw mut actual, infos.as_mut_ptr()) } == 0 {
            return true;
        }
        return infos[..(actual as usize).min(infos.len())]
            .iter()
            .any(|info| (info.device as usize) == source_dev);
    }
    if source_dev != 0 {
        if let Some(get_rects) = api.get_pointer_device_rects {
            let mut d = WinRect::default();
            let mut m = WinRect::default();
            return unsafe { get_rects(source_dev as *mut c_void, &raw mut d, &raw mut m) != 0 };
        }
    }
    true
}

fn query_wintab_cursor_metadata(api: WintabApi) -> (Vec<WintabCursorButtonBits>, Vec<bool>) {
    unsafe {
        let mut n_cursors: u32 = 0;
        let ok = (api.wt_info_w)(WTI_INTERFACE, IFC_NCURSORS, (&raw mut n_cursors).cast()) != 0;
        let count = if ok && n_cursors > 0 {
            (n_cursors as usize).min(64)
        } else {
            16
        };
        let mut buttons = Vec::with_capacity(count);
        let mut orient_support = Vec::with_capacity(count);
        for idx in 0..count {
            let cat = WTI_CURSORS.saturating_add(idx as u32);
            let mut csr_pktdata: u32 = 0;
            let has_csr_pktdata = (api.wt_info_w)(cat, CSR_PKTDATA, (&raw mut csr_pktdata).cast())
                != 0
                && csr_pktdata != 0;
            orient_support.push(!has_csr_pktdata || (csr_pktdata & PK_ORIENTATION) != 0);

            let mut n_btn_buf = [0u8; 4];
            let has_btns = (api.wt_info_w)(cat, CSR_BUTTONS, n_btn_buf.as_mut_ptr().cast()) != 0;
            if !has_btns {
                buttons.push(WintabCursorButtonBits::default());
                continue;
            }
            let n_buttons = n_btn_buf[0];
            let mut np_btn_buf = [0u8; 4];
            let np_btn = if (api.wt_info_w)(cat, CSR_NPBUTTON, np_btn_buf.as_mut_ptr().cast()) != 0
            {
                Some(np_btn_buf[0])
            } else {
                None
            };
            let mut btn_map = [0u8; 32];
            let map_opt = if (api.wt_info_w)(cat, CSR_BUTTONMAP, btn_map.as_mut_ptr().cast()) != 0 {
                Some(&btn_map[..])
            } else {
                None
            };
            buttons.push(resolve_wintab_cursor_button_bits(
                n_buttons, np_btn, map_opt,
            ));
        }
        (buttons, orient_support)
    }
}

fn query_wintab_device_caps(api: WintabApi, dev_idx: u32) -> WintabDeviceCaps {
    unsafe {
        let device_name = query_wintab_device_name(api, dev_idx);

        let mut pkt_rate: u32 = 0;
        let _ = (api.wt_info_w)(dev_idx, DVC_PKTRATE, (&raw mut pkt_rate).cast());

        let mut supported_pktdata: u32 = 0;
        let has_pktdata_caps =
            (api.wt_info_w)(dev_idx, DVC_PKTDATA, (&raw mut supported_pktdata).cast()) != 0;
        let mut supported_csrdata: u32 = 0;
        let has_csrdata_caps =
            (api.wt_info_w)(dev_idx, DVC_CSRDATA, (&raw mut supported_csrdata).cast()) != 0;

        let mut pressure_axis = WtAxis::default();
        let _ = (api.wt_info_w)(dev_idx, DVC_NPRESSURE, (&raw mut pressure_axis).cast());
        let min_pressure = pressure_axis.ax_min;
        let max_pressure = if pressure_axis.ax_max > min_pressure {
            pressure_axis.ax_max
        } else {
            1024
        };

        let mut orient_axes = [WtAxis::default(); 3];
        let orient_bytes =
            (api.wt_info_w)(dev_idx, DVC_ORIENTATION, orient_axes.as_mut_ptr().cast()) as usize;
        let has_orient_axes = orient_bytes >= size_of::<[WtAxis; 2]>();
        let (azimuth_max, azimuth_units, azimuth_resolution) =
            if has_orient_axes && orient_axes[0].ax_max > 0 {
                (
                    orient_axes[0].ax_max,
                    orient_axes[0].ax_units,
                    orient_axes[0].ax_resolution,
                )
            } else {
                (0, 0, 0)
            };
        let (altitude_max, altitude_units, altitude_resolution) =
            if has_orient_axes && orient_axes[1].ax_max > 0 {
                (
                    orient_axes[1].ax_max,
                    orient_axes[1].ax_units,
                    orient_axes[1].ax_resolution,
                )
            } else {
                (0, 0, 0)
            };
        let (twist_max, twist_units, twist_resolution) =
            if orient_bytes >= size_of::<[WtAxis; 3]>() && orient_axes[2].ax_max > 0 {
                (
                    orient_axes[2].ax_max,
                    orient_axes[2].ax_units,
                    orient_axes[2].ax_resolution,
                )
            } else {
                (0, 0, 0)
            };
        let has_any_pkt_caps = has_pktdata_caps || has_csrdata_caps;
        let combined_pktdata = (if has_pktdata_caps {
            supported_pktdata
        } else {
            0
        }) | (if has_csrdata_caps {
            supported_csrdata
        } else {
            0
        });
        let supports_orient = (!has_any_pkt_caps || (combined_pktdata & PK_ORIENTATION) != 0)
            && azimuth_max > 0
            && altitude_max > 0;

        let mut num_cursors: u32 = 0;
        let has_num_cursors =
            (api.wt_info_w)(dev_idx, DVC_NCSRTYPES, (&raw mut num_cursors).cast()) != 0;
        let mut first_cursor: u32 = 0;
        let _ = (api.wt_info_w)(dev_idx, DVC_FIRSTCSR, (&raw mut first_cursor).cast());

        WintabDeviceCaps {
            device_name,
            min_pressure,
            max_pressure,
            azimuth_max,
            azimuth_units,
            azimuth_resolution,
            altitude_max,
            altitude_units,
            altitude_resolution,
            twist_max,
            twist_units,
            twist_resolution,
            pkt_rate_hz: pkt_rate,
            supports_orient,
            first_cursor,
            num_cursors: if has_num_cursors { num_cursors } else { 0 },
        }
    }
}

fn query_wintab_context_caps(
    api: WintabApi,
    lc_device: u32,
    dev_count: u32,
) -> Option<(WintabDeviceCaps, Vec<WintabDeviceCaps>)> {
    if lc_device != u32::MAX && lc_device < dev_count {
        let single = query_wintab_device_caps(api, WTI_DEVICES.saturating_add(lc_device));
        Some((single.clone(), vec![single]))
    } else {
        let physical_caps: Vec<WintabDeviceCaps> = (0..dev_count.min(32))
            .map(|idx| query_wintab_device_caps(api, WTI_DEVICES.saturating_add(idx)))
            .collect();
        let default_caps = select_wintab_device_caps(lc_device, &physical_caps)?;
        Some((default_caps, physical_caps))
    }
}

unsafe fn verify_wintab_ctx_activated(api: WintabApi, hctx: Hctx, enable_now: bool) -> bool {
    if let Some(enable) = api.wt_enable {
        if enable(hctx, i32::from(enable_now)) == 0 {
            return false;
        }
    }
    if enable_now {
        if let Some(overlap) = api.wt_overlap {
            if overlap(hctx, 1) == 0 {
                return false;
            }
        }
        if let Some(wt_get) = api.wt_get_w {
            let mut post_lc = LogContextW::default();
            if wt_get(hctx, &raw mut post_lc) == 0
                || (post_lc.lc_status & (CXS_DISABLED | CXS_OBSCURED)) != 0
            {
                return false;
            }
        }
    }
    true
}

unsafe fn open_single_wintab_ctx(
    api: WintabApi,
    hwnd: Hwnd,
    enable_immediately: bool,
    mut base_lc: LogContextW,
    dev_count: u32,
) -> Option<SubclassWintabCtx> {
    let name = wide_null("Saier Studio");
    let copy_len = name.len().min(base_lc.lc_name.len());
    base_lc.lc_name[..copy_len].copy_from_slice(&name[..copy_len]);
    base_lc.lc_options |= CXO_SYSTEM | CXO_MESSAGES;
    base_lc.lc_pkt_mode = 0;
    base_lc.lc_btn_dn_mask = !0;
    base_lc.lc_btn_up_mask = !0;
    base_lc.lc_sys_mode = 0;

    // Preserve full physical digitizer resolution in output space and request top-down screen Y
    // (`lcOutExtY < 0`) per Wacom SDK `PressureTest.cpp` / Qt `qwindowstabletsupport.cpp`.
    if base_lc.lc_in_ext_x != 0 && base_lc.lc_in_ext_y != 0 {
        let sign_x = if base_lc.lc_out_ext_x < 0 { -1 } else { 1 };
        base_lc.lc_out_org_x = 0;
        base_lc.lc_out_org_y = 0;
        base_lc.lc_out_ext_x = base_lc.lc_in_ext_x.abs().max(1) * sign_x;
        base_lc.lc_out_ext_y = -base_lc.lc_in_ext_y.abs().max(1);
    } else if base_lc.lc_out_ext_y > 0 {
        base_lc.lc_out_ext_y = base_lc.lc_out_ext_y.saturating_neg();
    }

    let (default_caps, device_caps) = query_wintab_context_caps(api, base_lc.lc_device, dev_count)?;

    let validate_opened = |hctx: Hctx, lc: &mut LogContextW| -> Option<WintabPacketLayout> {
        let mut live_lc = *lc;
        let eff_pkt_data = match api.wt_get_w {
            Some(wt_get) if wt_get(hctx, &raw mut live_lc) != 0 => {
                *lc = live_lc;
                live_lc.lc_pkt_data
            }
            _ => lc.lc_pkt_data,
        };
        if let Some(layout) = validate_wintab_packet_layout(eff_pkt_data) {
            Some(layout)
        } else {
            let _ = (api.wt_close)(hctx);
            None
        }
    };

    let mut opened: Option<(Hctx, LogContextW, WintabPacketLayout)> = None;
    if default_caps.supports_orient {
        let mut lc = base_lc;
        lc.lc_pkt_data = SAIER_WINTAB_PKTDATA_WITH_ORIENT;
        lc.lc_move_mask = SAIER_WINTAB_PKTDATA_WITH_ORIENT;
        let hctx = (api.wt_open_w)(hwnd, &raw mut lc, i32::from(enable_immediately));
        if !hctx.is_null() {
            if let Some(layout) = validate_opened(hctx, &mut lc) {
                opened = Some((hctx, lc, layout));
            }
        }
    }
    if opened.is_none() {
        let mut lc = base_lc;
        lc.lc_pkt_data = SAIER_WINTAB_PKTDATA_BASIC;
        lc.lc_move_mask = SAIER_WINTAB_PKTDATA_BASIC;
        let hctx = (api.wt_open_w)(hwnd, &raw mut lc, i32::from(enable_immediately));
        if !hctx.is_null() {
            if let Some(layout) = validate_opened(hctx, &mut lc) {
                opened = Some((hctx, lc, layout));
            }
        }
    }

    let (hctx, lc, packet_layout) = opened?;

    let orig_q = api.wt_queue_size_get.map(|get_q| get_q(hctx)).unwrap_or(0);
    if orig_q < 256 {
        if let Some(set_q) = api.wt_queue_size_set {
            let mut set_ok = false;
            for target in [256, 128, 64, 32] {
                if set_q(hctx, target) != 0 {
                    set_ok = true;
                    break;
                }
            }
            if !set_ok && orig_q > 0 {
                set_ok = set_q(hctx, orig_q) != 0;
            }
            if !set_ok {
                // `WTQueueSizeSet` destroys any existing queue on failure; verify a usable queue
                // actually remains or reject this context so Wintab falls back cleanly.
                let remaining = api.wt_queue_size_get.map(|get_q| get_q(hctx)).unwrap_or(0);
                if remaining <= 0 {
                    let _ = (api.wt_close)(hctx);
                    return None;
                }
            }
        }
    }
    if !verify_wintab_ctx_activated(api, hctx, enable_immediately) {
        let _ = (api.wt_close)(hctx);
        return None;
    }

    let (vx, vy, vw, vh) = virtual_screen_rect();
    let mapping = WintabCoordMapping::from_context_and_virtual_screen(
        lc.lc_out_org_x,
        lc.lc_out_org_y,
        lc.lc_out_ext_x,
        lc.lc_out_ext_y,
        lc.lc_sys_org_x,
        lc.lc_sys_org_y,
        lc.lc_sys_ext_x,
        lc.lc_sys_ext_y,
        vx,
        vy,
        vw,
        vh,
    );

    let msg_base = if lc.lc_msg_base == 0 {
        WT_DEFBASE
    } else {
        lc.lc_msg_base
    };

    let (cursor_buttons, cursor_supports_orient) = query_wintab_cursor_metadata(api);
    Some(SubclassWintabCtx {
        api,
        hctx,
        meta: Arc::new(WintabDeviceMeta {
            device_index: lc.lc_device,
            default_caps,
            device_caps,
            msg_base,
            mapping,
            cursor_buttons,
            cursor_supports_orient,
        }),
        packet_layout,
        has_serial: Arc::new(AtomicBool::new(false)),
        last_serial: Arc::new(AtomicU32::new(0)),
    })
}

#[allow(clippy::too_many_arguments)]
unsafe fn open_device_wintab_ctx(
    api: WintabApi,
    hwnd: Hwnd,
    enable_immediately: bool,
    dev_idx: u32,
    dev_count: u32,
    got_base: bool,
    base_lc: LogContextW,
    virt_screen: (i32, i32, i32, i32),
) -> Option<SubclassWintabCtx> {
    let (vx, vy, vw, vh) = virt_screen;
    let mut dev_lc = LogContextW::default();
    let ok_dev = (api.wt_info_w)(
        WTI_DSCTXS.saturating_add(dev_idx),
        0,
        (&raw mut dev_lc).cast(),
    ) != 0;
    if !ok_dev || dev_lc.lc_in_ext_x == 0 || dev_lc.lc_in_ext_y == 0 {
        dev_lc = if got_base {
            base_lc
        } else {
            LogContextW {
                lc_sys_org_x: vx,
                lc_sys_org_y: vy,
                lc_sys_ext_x: vw,
                lc_sys_ext_y: -vh,
                lc_out_ext_y: -1,
                ..LogContextW::default()
            }
        };
        let mut axis_x = WtAxis::default();
        if (api.wt_info_w)(
            WTI_DEVICES.saturating_add(dev_idx),
            DVC_X,
            (&raw mut axis_x).cast(),
        ) != 0
            && axis_x.ax_max > axis_x.ax_min
        {
            dev_lc.lc_in_org_x = axis_x.ax_min;
            dev_lc.lc_in_ext_x = axis_x
                .ax_max
                .saturating_sub(axis_x.ax_min)
                .saturating_add(1);
        }
        let mut axis_y = WtAxis::default();
        if (api.wt_info_w)(
            WTI_DEVICES.saturating_add(dev_idx),
            DVC_Y,
            (&raw mut axis_y).cast(),
        ) != 0
            && axis_y.ax_max > axis_y.ax_min
        {
            dev_lc.lc_in_org_y = axis_y.ax_min;
            dev_lc.lc_in_ext_y = axis_y
                .ax_max
                .saturating_sub(axis_y.ax_min)
                .saturating_add(1);
        }
    }
    dev_lc.lc_device = dev_idx;
    open_single_wintab_ctx(api, hwnd, enable_immediately, dev_lc, dev_count)
}

fn probe_and_open_wintab(
    api: WintabApi,
    hwnd: Hwnd,
    enable_immediately: bool,
) -> (Vec<SubclassWintabCtx>, u32) {
    unsafe {
        let dev_count = query_wintab_device_count(api).unwrap_or(0);
        if dev_count == 0 || !has_connected_wintab_cursor(api) {
            return (Vec::new(), 0);
        }

        let mut base_lc = LogContextW::default();
        let got_base = (api.wt_info_w)(WTI_DEFSYSCTX, 0, (&raw mut base_lc).cast()) != 0;
        let mut contexts = Vec::new();
        let mut opened_primary_dev: Option<u32> = None;
        if got_base {
            let primary_dev = base_lc.lc_device;
            if let Some(first_ctx) =
                open_single_wintab_ctx(api, hwnd, enable_immediately, base_lc, dev_count)
            {
                opened_primary_dev = Some(primary_dev);
                contexts.push(first_ctx);
            }
        }

        let is_merged = opened_primary_dev == Some(u32::MAX);
        let merged_has_orient = contexts
            .first()
            .is_some_and(|c| c.packet_layout == WintabPacketLayout::WithOrientation);
        let merged_missing_tilt = is_merged
            && contexts.first().is_some_and(|c| {
                c.packet_layout == WintabPacketLayout::Basic
                    && c.meta.device_caps.iter().any(|d| d.supports_orient)
            });

        // Open per-device contexts for remaining tablets whenever:
        // - the default system context was missing/rejected, or
        // - multiple tablets share `u32::MAX` (per-device contexts isolate WT_PROXIMITY exits), or
        // - a merged `u32::MAX` context fell back to Basic while a physical tablet supports tilt/twist.
        if dev_count > 1
            || (is_merged && merged_missing_tilt)
            || (!is_merged && contexts.is_empty())
        {
            let virt_screen = virtual_screen_rect();
            let mut per_dev_contexts = Vec::new();
            for dev_idx in 0..dev_count.min(32) {
                if !is_merged && opened_primary_dev == Some(dev_idx) {
                    continue;
                }
                if let Some(extra) = open_device_wintab_ctx(
                    api,
                    hwnd,
                    enable_immediately,
                    dev_idx,
                    dev_count,
                    got_base,
                    base_lc,
                    virt_screen,
                ) {
                    per_dev_contexts.push(extra);
                }
            }
            if is_merged {
                let expected_dev_count = dev_count.min(32) as usize;
                let any_orient = per_dev_contexts
                    .iter()
                    .any(|c| c.packet_layout == WintabPacketLayout::WithOrientation);
                if should_upgrade_merged_wintab_to_per_device(
                    expected_dev_count,
                    per_dev_contexts.len(),
                    merged_has_orient,
                    any_orient,
                ) {
                    for stale in contexts.drain(..) {
                        let _ = (stale.api.wt_close)(stale.hctx);
                    }
                    contexts = per_dev_contexts;
                } else {
                    for extra in per_dev_contexts {
                        let _ = (extra.api.wt_close)(extra.hctx);
                    }
                }
            } else {
                contexts.extend(per_dev_contexts);
            }
        }
        (contexts, dev_count)
    }
}

fn resolve_ink_device_rects(
    state: &SubclassSharedState,
    api: WinPointerApi,
    source_device: *mut c_void,
) -> Option<(WinRect, WinRect)> {
    if source_device.is_null() {
        return None;
    }
    let dev_key = source_device as usize;
    if let Ok(guard) = state.ink_rect_cache.lock() {
        if let Some(cached) = *guard {
            if cached.device == dev_key {
                return Some((cached.dev_rect, cached.display_rect));
            }
        }
    }

    let get_rects = api.get_pointer_device_rects?;
    let mut dev_rect = WinRect::default();
    let mut display_rect = WinRect::default();
    if unsafe { get_rects(source_device, &raw mut dev_rect, &raw mut display_rect) } == 0 {
        return None;
    }

    let entry = InkDeviceRectCache {
        device: dev_key,
        dev_rect,
        display_rect,
    };
    if let Ok(mut guard) = state.ink_rect_cache.lock() {
        *guard = Some(entry);
    }
    Some((entry.dev_rect, entry.display_rect))
}

fn push_pointer_pen_history(
    hwnd: Hwnd,
    state: &SubclassSharedState,
    api: WinPointerApi,
    pointer_id: u32,
    msg: u32,
    msg_pointer_flags: u32,
) {
    let is_tracked_terminal = (msg == WM_POINTERLEAVE || msg == WM_POINTERUP)
        && state.active_ink_pointer_id.load(Ordering::Acquire) == pointer_id;
    let mut p_type: u32 = 0;
    let is_pen_type =
        unsafe { (api.get_pointer_type)(pointer_id, &raw mut p_type) } != 0 && p_type == PT_PEN;
    if !is_pen_type && !is_tracked_terminal {
        return;
    }

    let mut single = PointerPenInfo::default();
    if unsafe { (api.get_pointer_pen_info)(pointer_id, &raw mut single) } == 0 {
        if msg == WM_POINTERLEAVE && win_ink_leave_preserves_contact(msg_pointer_flags) {
            return;
        }
        if is_tracked_terminal
            && state
                .active_ink_pointer_id
                .compare_exchange(pointer_id, 0, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            state.ink_pointer_in_contact.store(false, Ordering::Release);
            push_ui_event_and_wake(
                state,
                WindowsTabletEvent::Proximity {
                    in_range: false,
                    eraser: false,
                    timestamp_ms: qpc_now_ms(state.qpc_freq_hz),
                    driver: ActiveStylusDriver::WindowsInk,
                },
            );
        }
        return;
    }

    if msg == WM_POINTERLEAVE && win_ink_leave_preserves_contact(single.pointer_info.pointer_flags)
    {
        // Windows sends WM_POINTERLEAVE when an in-contact pen crosses the window boundary;
        // preserve contact until WM_POINTERUP, cancellation, or WM_POINTERCAPTURECHANGED.
        return;
    }

    let is_up_or_leave = msg == WM_POINTERUP || msg == WM_POINTERLEAVE;
    let single_canceled = win_ink_pointer_canceled(single.pointer_info.pointer_flags);
    let single_in_contact = !single_canceled
        && (win_ink_tip_in_contact(single.pointer_info.pointer_flags, is_up_or_leave)
            || msg == WM_POINTERDOWN);
    let cur_active = state.active_ink_pointer_id.load(Ordering::Acquire);
    let mut last_seq = None;
    if cur_active != 0 && cur_active != pointer_id {
        // Never allow a second pen (hovering, touching, or canceled) to steal or terminate an
        // active pointer, and ignore secondary hover/leave traffic while another pointer is active.
        if single_canceled
            || state.ink_pointer_in_contact.load(Ordering::Acquire)
            || !single_in_contact
        {
            return;
        }
        last_seq = Some(push_ui_event_raw(
            state,
            WindowsTabletEvent::Proximity {
                in_range: false,
                eraser: false,
                timestamp_ms: qpc_now_ms(state.qpc_freq_hz),
                driver: ActiveStylusDriver::WindowsInk,
            },
        ));
    }

    if single_canceled {
        state.ink_pointer_in_contact.store(false, Ordering::Release);
        let _ = state.active_ink_pointer_id.compare_exchange(
            pointer_id,
            0,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        push_ui_event_and_wake(
            state,
            WindowsTabletEvent::Proximity {
                in_range: false,
                eraser: false,
                timestamp_ms: qpc_now_ms(state.qpc_freq_hz),
                driver: ActiveStylusDriver::WindowsInk,
            },
        );
        return;
    }

    state.ink_packets_seen.store(true, Ordering::Release);
    let source_dev = single.pointer_info.source_device as usize;
    if source_dev != 0 {
        let prev_dev = state
            .last_ink_source_device
            .swap(source_dev, Ordering::AcqRel);
        if prev_dev != 0 && prev_dev != source_dev {
            state.ink_caps_mask.store(0, Ordering::Release);
        }
    }
    const MAX_INK_HISTORY: u32 = 1024;
    let hist_count = single.pointer_info.history_count.clamp(1, MAX_INK_HISTORY);
    let mut history = vec![PointerPenInfo::default(); hist_count as usize];
    let mut actual_count = hist_count;
    let ok_hist = unsafe {
        (api.get_pointer_pen_info_history)(pointer_id, &raw mut actual_count, history.as_mut_ptr())
    };
    let samples: &[PointerPenInfo] = if ok_hist != 0 && actual_count > 0 {
        &history[..(actual_count as usize).min(history.len())]
    } else {
        core::slice::from_ref(&single)
    };

    let dev_rects = resolve_ink_device_rects(state, api, single.pointer_info.source_device);
    let (captured_origin, captured_scale) = capture_window_geometry(hwnd, state.get_dpi_for_window);
    let mut latest_eraser = false;
    let mut latest_in_contact = false;
    let mut latest_ts = qpc_now_ms(state.qpc_freq_hz);

    // GetPointerPenInfoHistory returns newest-first; iterate backwards for chronological order.
    for info in samples.iter().rev() {
        let pinfo = &info.pointer_info;
        let ts_ms = if pinfo.performance_count > 0 && state.qpc_freq_hz > 0.0 {
            (pinfo.performance_count as f64) * 1000.0 / state.qpc_freq_hz
        } else if pinfo.dw_time > 0 {
            f64::from(pinfo.dw_time)
        } else {
            qpc_now_ms(state.qpc_freq_hz)
        };
        if win_ink_pointer_canceled(pinfo.pointer_flags) {
            state.ink_pointer_in_contact.store(false, Ordering::Release);
            let _ = state.active_ink_pointer_id.compare_exchange(
                pointer_id,
                0,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
            push_ui_event_and_wake(
                state,
                WindowsTabletEvent::Proximity {
                    in_range: false,
                    eraser: false,
                    timestamp_ms: ts_ms,
                    driver: ActiveStylusDriver::WindowsInk,
                },
            );
            return;
        }

        let in_contact = win_ink_tip_in_contact(pinfo.pointer_flags, is_up_or_leave);
        let (buttons, eraser) =
            map_win_ink_buttons_and_eraser(pinfo.pointer_flags, info.pen_flags, is_up_or_leave);
        latest_eraser = eraser;
        latest_in_contact = in_contact;

        let mut observed_caps = 0u32;
        if (info.pen_mask & PEN_MASK_PRESSURE) != 0 {
            observed_caps |= INK_CAP_PRESSURE;
        }
        if (info.pen_mask & (PEN_MASK_TILT_X | PEN_MASK_TILT_Y)) != 0 {
            observed_caps |= INK_CAP_TILT;
        }
        if (info.pen_mask & PEN_MASK_ROTATION) != 0 {
            observed_caps |= INK_CAP_ROTATION;
        }
        if observed_caps != 0 {
            state
                .ink_caps_mask
                .fetch_or(observed_caps, Ordering::Relaxed);
        }

        let pressure = if (info.pen_mask & PEN_MASK_PRESSURE) != 0 {
            normalize_win_ink_pressure(info.pressure)
        } else if in_contact {
            0.5
        } else {
            0.0
        };
        let tilt_x_deg = if (info.pen_mask & PEN_MASK_TILT_X) != 0 {
            (info.tilt_x as f32).clamp(-90.0, 90.0)
        } else {
            0.0
        };
        let tilt_y_deg = if (info.pen_mask & PEN_MASK_TILT_Y) != 0 {
            (info.tilt_y as f32).clamp(-90.0, 90.0)
        } else {
            0.0
        };
        let twist_deg = if (info.pen_mask & PEN_MASK_ROTATION) != 0 {
            info.rotation as f32
        } else {
            0.0
        };

        latest_ts = ts_ms;

        let ((hx, hy), fallback_px) = select_win_ink_raw_coords(
            (
                pinfo.pt_himetric_location_raw.x,
                pinfo.pt_himetric_location_raw.y,
            ),
            (pinfo.pt_himetric_location.x, pinfo.pt_himetric_location.y),
            (pinfo.pt_pixel_location_raw.x, pinfo.pt_pixel_location_raw.y),
            (pinfo.pt_pixel_location.x, pinfo.pt_pixel_location.y),
        );
        let (screen_x, screen_y) = if let Some((dev_rect, display_rect)) = dev_rects {
            map_himetric_to_screen_px(
                hx,
                hy,
                dev_rect.as_tuple(),
                display_rect.as_tuple(),
                fallback_px,
            )
        } else {
            (f64::from(fallback_px.0), f64::from(fallback_px.1))
        };

        last_seq = Some(push_ui_event_raw(
            state,
            WindowsTabletEvent::Sample {
                screen_x,
                screen_y,
                client_origin_px: captured_origin,
                scale_factor: captured_scale,
                pressure,
                tilt_x_deg,
                tilt_y_deg,
                twist_deg,
                in_contact,
                fresh_contact_start: in_contact && msg == WM_POINTERDOWN,
                eraser,
                buttons,
                timestamp_ms: ts_ms,
                driver: ActiveStylusDriver::WindowsInk,
            },
        ));
    }

    let in_range =
        msg != WM_POINTERLEAVE && (single.pointer_info.pointer_flags & POINTER_FLAG_INRANGE) != 0;
    if msg == WM_POINTERLEAVE || !in_range {
        state.ink_pointer_in_contact.store(false, Ordering::Release);
        let _ = state.active_ink_pointer_id.compare_exchange(
            pointer_id,
            0,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
        last_seq = Some(push_ui_event_raw(
            state,
            WindowsTabletEvent::Proximity {
                in_range: false,
                eraser: latest_eraser,
                timestamp_ms: latest_ts,
                driver: ActiveStylusDriver::WindowsInk,
            },
        ));
    } else if msg == WM_POINTERUP {
        // Pen lifted off surface while remaining in hover range: keep tracking this pointer ID
        // until WM_POINTERLEAVE / !INRANGE so proximity-out is never lost if leave lookup fails.
        state
            .active_ink_pointer_id
            .store(pointer_id, Ordering::Release);
        state.ink_pointer_in_contact.store(false, Ordering::Release);
    } else {
        state
            .active_ink_pointer_id
            .store(pointer_id, Ordering::Release);
        state
            .ink_pointer_in_contact
            .store(latest_in_contact, Ordering::Release);
    }

    if let Some(seq) = last_seq {
        push_wake_marker(state, seq);
    }
}

#[allow(clippy::too_many_arguments)]
fn push_wintab_sample(
    state: &SubclassSharedState,
    producer: &RingProducer<SequencedTabletEvent>,
    ctx: &SubclassWintabCtx,
    captured_origin: Option<(i32, i32)>,
    captured_scale: Option<f32>,
    pk_status: u32,
    pk_time: u32,
    pk_changed: u32,
    pk_cursor: u32,
    pk_buttons: u32,
    pk_x: i32,
    pk_y: i32,
    pk_normal_pressure: u32,
    orientation: Option<WtOrientation>,
) -> Option<u64> {
    let cursor_bits = ctx
        .meta
        .cursor_buttons
        .get(pk_cursor as usize)
        .copied()
        .unwrap_or_default();
    let canonical_buttons = remap_wintab_buttons(pk_buttons, cursor_bits);
    let in_contact = wintab_tip_in_contact(canonical_buttons);
    let ts_ms = if pk_time > 0 {
        f64::from(pk_time)
    } else {
        qpc_now_ms(state.qpc_freq_hz)
    };

    let now_qpc = qpc_now_ms(state.qpc_freq_hz).max(1.0) as u64;
    let ctx_hctx = ctx.hctx as usize;
    if state.has_active_wintab_cursor.load(Ordering::Acquire) {
        let active_cursor = state.active_wintab_cursor.load(Ordering::Acquire);
        let active_hctx = state.active_wintab_hctx.load(Ordering::Acquire);
        let different_owner = active_cursor != pk_cursor
            || (active_hctx != 0 && ctx_hctx != 0 && active_hctx != ctx_hctx);
        if different_owner {
            // Mirror Windows Ink single-pen ownership: a second cursor/context never steals or ends
            // an active contacting stroke, and hovering secondary cursors cannot interrupt hover,
            // unless an earlier merged proximity exit has gone stale past the grace period.
            let owner_in_contact = state.wintab_cursor_in_contact.load(Ordering::Acquire);
            let stale_merged_contact = owner_in_contact
                && is_merged_wintab_contact_stale(
                    state
                        .wintab_merged_exit_pending_qpc_ms
                        .load(Ordering::Acquire),
                    state
                        .wintab_last_owner_sample_qpc_ms
                        .load(Ordering::Acquire),
                    now_qpc,
                );
            if stale_merged_contact {
                clear_wintab_cursor_ownership(state);
            } else if owner_in_contact || !in_contact {
                return None;
            }
            let _ = push_wintab_event_raw(
                state,
                producer,
                WindowsTabletEvent::Proximity {
                    in_range: false,
                    eraser: false,
                    timestamp_ms: ts_ms,
                    driver: ActiveStylusDriver::Wintab,
                },
            );
        }
    }
    state.active_wintab_hctx.store(ctx_hctx, Ordering::Release);
    state
        .active_wintab_cursor
        .store(pk_cursor, Ordering::Release);
    state
        .has_active_wintab_cursor
        .store(true, Ordering::Release);
    state
        .wintab_last_owner_sample_qpc_ms
        .store(now_qpc, Ordering::Release);
    state
        .wintab_merged_exit_pending_qpc_ms
        .store(0, Ordering::Release);
    let pkt_caps =
        resolve_wintab_caps_for_cursor(pk_cursor, &ctx.meta.device_caps, &ctx.meta.default_caps);
    let (screen_x, screen_y) = ctx.meta.mapping.map_packet_to_screen_px(pk_x, pk_y);
    let screen_x_px = screen_x.round() as i32;
    let screen_y_px = screen_y.round() as i32;
    state
        .wintab_cursor_in_contact
        .store(in_contact, Ordering::Release);
    let verified_fresh_entry = state.wintab_fresh_entry_seen.load(Ordering::Acquire);
    if !in_contact {
        state.wintab_fresh_entry_seen.store(true, Ordering::Release);
    }
    let prev_buttons = state
        .wintab_prev_buttons
        .swap(canonical_buttons, Ordering::AcqRel);
    let fresh_contact_start = in_contact
        && verified_fresh_entry
        && (prev_buttons & 1) == 0
        && (pk_changed & PK_BUTTONS) != 0;
    let transition_ts = encode_wintab_transition_ts(pk_time, now_qpc);
    if (prev_buttons & 1) == 0 && (canonical_buttons & 1) != 0 {
        state
            .wintab_pending_tip_down_x
            .store(screen_x_px, Ordering::Release);
        state
            .wintab_pending_tip_down_y
            .store(screen_y_px, Ordering::Release);
        state
            .wintab_pending_tip_down_ms
            .store(transition_ts, Ordering::Release);
    }
    if ((canonical_buttons & !1) & !(prev_buttons & !1)) != 0 {
        state
            .wintab_pending_barrel_down_x
            .store(screen_x_px, Ordering::Release);
        state
            .wintab_pending_barrel_down_y
            .store(screen_y_px, Ordering::Release);
        state
            .wintab_pending_barrel_down_ms
            .store(transition_ts, Ordering::Release);
    }
    let pressure = normalize_wintab_pressure(
        pk_normal_pressure,
        pkt_caps.min_pressure,
        pkt_caps.max_pressure,
    );
    let cursor_orient_ok = pkt_caps.supports_orient
        && ctx
            .meta
            .cursor_supports_orient
            .get(pk_cursor as usize)
            .copied()
            .unwrap_or(true);
    let (tilt_x_deg, tilt_y_deg, neg_alt_eraser) = match orientation {
        Some(orient) if cursor_orient_ok => wintab_orientation_to_tilt_deg_with_res(
            orient.or_azimuth,
            orient.or_altitude,
            pkt_caps.azimuth_max,
            pkt_caps.altitude_max,
            pkt_caps.azimuth_units,
            pkt_caps.azimuth_resolution,
            pkt_caps.altitude_units,
            pkt_caps.altitude_resolution,
        ),
        _ => (0.0, 0.0, false),
    };
    let twist_deg = match orientation {
        Some(orient) if cursor_orient_ok => wintab_twist_to_deg(
            orient.or_twist,
            pkt_caps.twist_max,
            pkt_caps.twist_units,
            pkt_caps.twist_resolution,
        ),
        _ => 0.0,
    };
    let eraser = (pk_status & TPS_INVERT) != 0 || neg_alt_eraser;
    Some(push_wintab_event_raw(
        state,
        producer,
        WindowsTabletEvent::Sample {
            screen_x,
            screen_y,
            client_origin_px: captured_origin,
            scale_factor: captured_scale,
            pressure,
            tilt_x_deg,
            tilt_y_deg,
            twist_deg,
            in_contact,
            fresh_contact_start,
            eraser,
            buttons: canonical_buttons,
            timestamp_ms: ts_ms,
            driver: ActiveStylusDriver::Wintab,
        },
    ))
}

fn discard_wintab_packets(ctx: &SubclassWintabCtx) {
    // Pass NULL to WTPacketsGet so Wintab flushes queued packets in-driver without copying into
    // a fixed struct whose size could lag behind a pending layout change.
    const MAX_DISCARD_BATCH: i32 = 256;
    for _ in 0..4 {
        let n =
            unsafe { (ctx.api.wt_packets_get)(ctx.hctx, MAX_DISCARD_BATCH, core::ptr::null_mut()) };
        if n <= 0 {
            break;
        }
    }
    ctx.has_serial.store(false, Ordering::Release);
}

fn drain_wintab_packets_up_to(
    state: &SubclassSharedState,
    producer: &RingProducer<SequencedTabletEvent>,
    ctx: &SubclassWintabCtx,
    target_serial: Option<u32>,
) {
    if state.wintab_needs_revalidation.load(Ordering::Acquire) {
        if state.wintab_cursor_in_contact.load(Ordering::Acquire) {
            clear_wintab_cursor_ownership(state);
            clear_wintab_emulated_mouse_holds(state);
            push_wintab_event_and_wake(
                state,
                producer,
                WindowsTabletEvent::Deactivated {
                    driver: Some(ActiveStylusDriver::Wintab),
                },
            );
        } else if state.has_active_wintab_cursor.load(Ordering::Acquire) {
            clear_wintab_cursor_ownership(state);
            push_wintab_event_and_wake(
                state,
                producer,
                WindowsTabletEvent::Proximity {
                    in_range: false,
                    eraser: false,
                    timestamp_ms: qpc_now_ms(state.qpc_freq_hz),
                    driver: ActiveStylusDriver::Wintab,
                },
            );
        }
        discard_wintab_packets(ctx);
        return;
    }
    if let Some(target) = target_serial.filter(|&s| s != 0) {
        if ctx.has_serial.load(Ordering::Acquire)
            && wintab_serial_reached(ctx.last_serial.load(Ordering::Acquire), target)
        {
            return;
        }
    }

    const MAX_PACKETS_PER_MSG: usize = 256;
    let (captured_origin, captured_scale) = read_cached_window_geometry(state);
    let mut last_seq = None;
    let mut reported_queue_err = false;
    match ctx.packet_layout {
        WintabPacketLayout::WithOrientation => {
            for _ in 0..MAX_PACKETS_PER_MSG {
                let mut pkt = WintabPacketWithOrientation::default();
                let n = unsafe { (ctx.api.wt_packets_get)(ctx.hctx, 1, (&raw mut pkt).cast()) };
                if n <= 0 {
                    break;
                }
                ctx.last_serial
                    .store(pkt.pk_serial_number, Ordering::Release);
                ctx.has_serial.store(true, Ordering::Release);
                if (pkt.pk_status & TPS_QUEUE_ERR) != 0 && !reported_queue_err {
                    clear_wintab_cursor_ownership(state);
                    last_seq = Some(push_wintab_event_raw(
                        state,
                        producer,
                        WindowsTabletEvent::QueueOverflowed {
                            driver: Some(ActiveStylusDriver::Wintab),
                        },
                    ));
                    reported_queue_err = true;
                }
                if let Some(seq) = push_wintab_sample(
                    state,
                    producer,
                    ctx,
                    captured_origin,
                    captured_scale,
                    pkt.pk_status,
                    pkt.pk_time,
                    pkt.pk_changed,
                    pkt.pk_cursor,
                    pkt.pk_buttons,
                    pkt.pk_x,
                    pkt.pk_y,
                    pkt.pk_normal_pressure,
                    Some(pkt.pk_orientation),
                ) {
                    last_seq = Some(seq);
                }
                if let Some(target) = target_serial {
                    if target == 0 || wintab_serial_reached(pkt.pk_serial_number, target) {
                        break;
                    }
                }
            }
        }
        WintabPacketLayout::Basic => {
            for _ in 0..MAX_PACKETS_PER_MSG {
                let mut pkt = WintabPacketBasic::default();
                let n = unsafe { (ctx.api.wt_packets_get)(ctx.hctx, 1, (&raw mut pkt).cast()) };
                if n <= 0 {
                    break;
                }
                ctx.last_serial
                    .store(pkt.pk_serial_number, Ordering::Release);
                ctx.has_serial.store(true, Ordering::Release);
                if (pkt.pk_status & TPS_QUEUE_ERR) != 0 && !reported_queue_err {
                    clear_wintab_cursor_ownership(state);
                    last_seq = Some(push_wintab_event_raw(
                        state,
                        producer,
                        WindowsTabletEvent::QueueOverflowed {
                            driver: Some(ActiveStylusDriver::Wintab),
                        },
                    ));
                    reported_queue_err = true;
                }
                if let Some(seq) = push_wintab_sample(
                    state,
                    producer,
                    ctx,
                    captured_origin,
                    captured_scale,
                    pkt.pk_status,
                    pkt.pk_time,
                    pkt.pk_changed,
                    pkt.pk_cursor,
                    pkt.pk_buttons,
                    pkt.pk_x,
                    pkt.pk_y,
                    pkt.pk_normal_pressure,
                    None,
                ) {
                    last_seq = Some(seq);
                }
                if let Some(target) = target_serial {
                    if target == 0 || wintab_serial_reached(pkt.pk_serial_number, target) {
                        break;
                    }
                }
            }
        }
    }
    if let Some(seq) = last_seq {
        push_wake_marker(state, seq);
    }
}

struct CollectorInner {
    collector_hwnd: Hwnd,
    main_hwnd: Hwnd,
    shared: Arc<SubclassSharedState>,
    wintab_producer: RingProducer<SequencedTabletEvent>,
    cmd_rx: mpsc::Receiver<CollectorCmd>,
    wintab_api: Option<WintabApi>,
    contexts: Vec<SubclassWintabCtx>,
    requested_pref: StylusBackendPref,
    active_driver: ActiveStylusDriver,
    fallback_reason: Option<String>,
    wintab_dev_count: u32,
    wintab_retry_attempts: u8,
    last_wintab_retry: Option<std::time::Instant>,
    last_snapshot_cursor: Option<u32>,
    shutting_down: bool,
}

struct CollectorWindowState {
    attached: AtomicBool,
    cmd_deferred: AtomicBool,
    inner: std::cell::RefCell<CollectorInner>,
}

impl CollectorInner {
    fn unload_wintab_api_if_idle(&mut self) {
        if self.contexts.is_empty() {
            if let Some(api) = self.wintab_api.take() {
                if !api.module.is_null() {
                    unsafe {
                        let _ = FreeLibrary(api.module);
                    }
                }
            }
        }
    }

    fn close_all_contexts(&mut self) {
        let taken = core::mem::take(&mut self.contexts);
        for stale in taken {
            unsafe {
                let _ = (stale.api.wt_close)(stale.hctx);
            }
        }
        self.unload_wintab_api_if_idle();
    }

    fn publish_snapshot(&mut self) {
        let mut snap = WintabCollectorSnapshot {
            active_driver: self.active_driver,
            wintab_dll_loaded: self.wintab_api.is_some(),
            fallback_reason: self.fallback_reason.clone(),
            ..Default::default()
        };
        if self.active_driver == ActiveStylusDriver::Wintab && !self.contexts.is_empty() {
            let active_csr_opt = self
                .shared
                .has_active_wintab_cursor
                .load(Ordering::Acquire)
                .then(|| self.shared.active_wintab_cursor.load(Ordering::Acquire));
            self.last_snapshot_cursor = active_csr_opt;
            let matched_ctx = active_csr_opt.and_then(|active_csr| {
                self.contexts.iter().find(|ctx| {
                    ctx.meta.device_caps.iter().any(|d| {
                        d.num_cursors > 0
                            && active_csr >= d.first_cursor
                            && active_csr < d.first_cursor.saturating_add(d.num_cursors)
                    })
                })
            });
            let ctx = matched_ctx.unwrap_or(&self.contexts[0]);
            let with_orient = ctx.packet_layout == WintabPacketLayout::WithOrientation;
            let caps = if let Some(active_csr) = active_csr_opt {
                resolve_wintab_caps_for_cursor(
                    active_csr,
                    &ctx.meta.device_caps,
                    &ctx.meta.default_caps,
                )
            } else {
                &ctx.meta.default_caps
            };
            snap.device_name = caps.device_name.clone();
            snap.max_pressure = (caps.max_pressure - caps.min_pressure).max(0) as u32;
            snap.supports_tilt = with_orient && caps.supports_orient;
            snap.supports_rotation = with_orient && caps.supports_orient && caps.twist_max > 0;
            snap.reported_rate_hz = caps.pkt_rate_hz;
        } else {
            self.last_snapshot_cursor = None;
        }
        if let Ok(mut guard) = self.shared.collector_snapshot.lock() {
            *guard = snap;
        }
        self.shared
            .active_driver_code
            .store(encode_driver(self.active_driver), Ordering::Release);
    }

    fn set_preference(&mut self, pref: StylusBackendPref, enable_now: bool) {
        self.requested_pref = pref;
        self.wintab_retry_attempts = 0;
        self.last_wintab_retry = None;

        let want_wintab = matches!(pref, StylusBackendPref::Wintab);
        if want_wintab && self.wintab_api.is_none() {
            self.wintab_api = WintabApi::try_load();
        }

        let prev_driver = self.active_driver;
        let wt_available = if want_wintab {
            if !self.contexts.is_empty() {
                let all_live = self.contexts.iter().all(|ctx| {
                    let mut live_lc = LogContextW::default();
                    let live_ok = ctx
                        .api
                        .wt_get_w
                        .is_none_or(|wt_get| unsafe { wt_get(ctx.hctx, &raw mut live_lc) != 0 });
                    live_ok
                        && unsafe { verify_wintab_ctx_activated(ctx.api, ctx.hctx, enable_now) }
                        && has_connected_wintab_cursor(ctx.api)
                });
                if all_live {
                    true
                } else {
                    clear_wintab_emulated_mouse_holds(&self.shared);
                    self.close_all_contexts();
                    self.wintab_api = WintabApi::try_load();
                    let (reopened, probed_count) = self
                        .wintab_api
                        .map(|api| probe_and_open_wintab(api, self.collector_hwnd, enable_now))
                        .unwrap_or_default();
                    self.wintab_dev_count = probed_count;
                    let ok = !reopened.is_empty();
                    self.contexts = reopened;
                    if !ok {
                        self.unload_wintab_api_if_idle();
                    }
                    self.shared
                        .wintab_needs_revalidation
                        .store(false, Ordering::Release);
                    ok
                }
            } else {
                self.unload_wintab_api_if_idle();
                self.wintab_api = WintabApi::try_load();
                if let Some(api) = self.wintab_api {
                    let (opened, probed_count) =
                        probe_and_open_wintab(api, self.collector_hwnd, enable_now);
                    self.wintab_dev_count = probed_count;
                    let ok = !opened.is_empty();
                    self.contexts = opened;
                    if !ok {
                        self.unload_wintab_api_if_idle();
                    }
                    self.shared
                        .wintab_needs_revalidation
                        .store(false, Ordering::Release);
                    ok
                } else {
                    false
                }
            }
        } else {
            clear_wintab_emulated_mouse_holds(&self.shared);
            let existing = core::mem::take(&mut self.contexts);
            let mut disabled_ctxs = Vec::with_capacity(existing.len());
            let mut failed_ctxs = Vec::new();
            for ctx in existing {
                let disabled = ctx
                    .api
                    .wt_enable
                    .is_some_and(|wt_enable| unsafe { wt_enable(ctx.hctx, 0) != 0 });
                if disabled {
                    disabled_ctxs.push(ctx);
                } else {
                    failed_ctxs.push(ctx);
                }
            }
            for stale in failed_ctxs {
                unsafe {
                    let _ = (stale.api.wt_close)(stale.hctx);
                }
            }
            self.contexts = disabled_ctxs;
            self.unload_wintab_api_if_idle();
            !self.contexts.is_empty()
        };

        let (driver, reason) = resolve_windows_driver(pref, wt_available);
        if driver != prev_driver {
            clear_ink_pointer_ownership(&self.shared);
            clear_wintab_cursor_ownership(&self.shared);
            clear_wintab_emulated_mouse_holds(&self.shared);
        }
        self.shared
            .wintab_reactivate_failed
            .store(false, Ordering::Release);
        self.active_driver = driver;
        self.fallback_reason = reason.map(str::to_owned);
        self.publish_snapshot();
        if !self.shutting_down {
            push_wake_marker(&self.shared, self.shared.next_seq.load(Ordering::Acquire));
        }
    }

    fn set_active(&mut self, active: bool) {
        let enable_wt = active && self.active_driver == ActiveStylusDriver::Wintab;
        let existing = self.contexts.clone();
        for ctx in existing {
            let mut live_lc = LogContextW::default();
            let live_ok = if enable_wt {
                ctx.api
                    .wt_get_w
                    .is_none_or(|wt_get| unsafe { wt_get(ctx.hctx, &raw mut live_lc) != 0 })
            } else {
                true
            };
            if enable_wt {
                if !live_ok || !unsafe { verify_wintab_ctx_activated(ctx.api, ctx.hctx, true) } {
                    self.shared
                        .wintab_reactivate_failed
                        .store(true, Ordering::Release);
                    push_wintab_event_and_wake(
                        &self.shared,
                        &self.wintab_producer,
                        WindowsTabletEvent::DeviceChanged,
                    );
                }
            } else if let Some(wt_enable) = ctx.api.wt_enable {
                unsafe {
                    let _ = wt_enable(ctx.hctx, 0);
                }
            }
        }
    }

    fn refresh_mapping(&mut self) {
        self.wintab_retry_attempts = 0;
        self.last_wintab_retry = None;
        if let Some(first) = self.contexts.first().cloned() {
            let api = first.api;
            let dev_count = query_wintab_device_count(api).unwrap_or(0);
            let mut def_lc = LogContextW::default();
            let got_def = dev_count > 0
                && unsafe { (api.wt_info_w)(WTI_DEFSYSCTX, 0, (&raw mut def_lc).cast()) } != 0;
            let reactivate_failed = self
                .shared
                .wintab_reactivate_failed
                .swap(false, Ordering::AcqRel);
            let has_cursor = dev_count > 0 && has_connected_wintab_cursor(api);
            self.wintab_dev_count = dev_count;
            struct RefreshedEntry {
                hctx: Hctx,
                mapping: WintabCoordMapping,
                default_caps: WintabDeviceCaps,
                device_caps: Vec<WintabDeviceCaps>,
            }
            let existing = self.contexts.clone();
            let mut refreshed_entries: Vec<RefreshedEntry> = Vec::with_capacity(existing.len());
            let mut invalid_hctxs: Vec<Hctx> = Vec::new();
            let is_fg = is_hwnd_foreground(self.main_hwnd);
            let single_ctx = existing.len() == 1;
            let mut needs_reopen = dev_count == 0 || !has_cursor || reactivate_failed;
            if !needs_reopen {
                let (vx, vy, vw, vh) = virtual_screen_rect();
                for ctx in &existing {
                    let mut live_lc = LogContextW::default();
                    let mut live_valid = match api.wt_get_w {
                        Some(wt_get) => unsafe { wt_get(ctx.hctx, &raw mut live_lc) != 0 },
                        None => true,
                    };
                    if live_valid
                        && is_fg
                        && self.active_driver == ActiveStylusDriver::Wintab
                        && api.wt_get_w.is_some()
                    {
                        let ctx_inactive = (live_lc.lc_status & CXS_DISABLED) != 0
                            || (single_ctx && (live_lc.lc_status & CXS_OBSCURED) != 0);
                        if ctx_inactive {
                            let reactivated =
                                unsafe { verify_wintab_ctx_activated(api, ctx.hctx, true) };
                            if reactivated {
                                live_valid = api.wt_get_w.is_none_or(|wt_get| unsafe {
                                    wt_get(ctx.hctx, &raw mut live_lc) != 0
                                });
                            } else {
                                invalid_hctxs.push(ctx.hctx);
                                continue;
                            }
                        }
                    }
                    let target_dev = if api.wt_get_w.is_some() && live_valid {
                        live_lc.lc_device
                    } else {
                        ctx.meta.device_index
                    };
                    let same_device = live_valid
                        && (api.wt_get_w.is_none() || live_lc.lc_device == ctx.meta.device_index);
                    let dev_in_range = target_dev == u32::MAX || target_dev < dev_count;
                    let refreshed = if same_device && dev_in_range {
                        query_wintab_context_caps(api, target_dev, dev_count)
                    } else {
                        None
                    };
                    let caps_changed = refreshed.as_ref().is_some_and(|(dc, all)| {
                        *dc != ctx.meta.default_caps || *all != ctx.meta.device_caps
                    });
                    let layout_changed = refreshed.as_ref().is_some_and(|(dc, _)| {
                        caps_changed
                            && dc.supports_orient
                                != (ctx.packet_layout == WintabPacketLayout::WithOrientation)
                    });
                    let live_layout_mismatch = api.wt_get_w.is_some()
                        && live_valid
                        && validate_wintab_packet_layout(live_lc.lc_pkt_data)
                            != Some(ctx.packet_layout);
                    let Some((default_caps, device_caps)) = refreshed else {
                        invalid_hctxs.push(ctx.hctx);
                        continue;
                    };
                    if layout_changed || live_layout_mismatch {
                        invalid_hctxs.push(ctx.hctx);
                        continue;
                    }
                    let has_live_out = api.wt_get_w.is_some()
                        && live_lc.lc_out_ext_x != 0
                        && live_lc.lc_out_ext_y != 0;
                    let has_live_sys = api.wt_get_w.is_some()
                        && live_lc.lc_sys_ext_x != 0
                        && live_lc.lc_sys_ext_y != 0;
                    let (out_org_x, out_org_y, out_ext_x, out_ext_y) = if has_live_out {
                        (
                            live_lc.lc_out_org_x,
                            live_lc.lc_out_org_y,
                            live_lc.lc_out_ext_x,
                            live_lc.lc_out_ext_y,
                        )
                    } else {
                        (
                            ctx.meta.mapping.out_org_x,
                            ctx.meta.mapping.out_org_y,
                            ctx.meta.mapping.out_ext_x,
                            ctx.meta.mapping.out_ext_y,
                        )
                    };
                    let mut dev_def_lc = LogContextW::default();
                    let got_dev_def = target_dev != u32::MAX
                        && unsafe {
                            (api.wt_info_w)(
                                WTI_DSCTXS.saturating_add(target_dev),
                                0,
                                (&raw mut dev_def_lc).cast(),
                            ) != 0
                        }
                        && dev_def_lc.lc_sys_ext_x != 0
                        && dev_def_lc.lc_sys_ext_y != 0;
                    let live_sys_opt = has_live_sys.then_some((
                        live_lc.lc_sys_org_x,
                        live_lc.lc_sys_org_y,
                        live_lc.lc_sys_ext_x,
                        live_lc.lc_sys_ext_y,
                    ));
                    let default_sys_opt = if got_dev_def {
                        Some((
                            dev_def_lc.lc_sys_org_x,
                            dev_def_lc.lc_sys_org_y,
                            dev_def_lc.lc_sys_ext_x,
                            dev_def_lc.lc_sys_ext_y,
                        ))
                    } else if got_def && def_lc.lc_sys_ext_x != 0 && def_lc.lc_sys_ext_y != 0 {
                        Some((
                            def_lc.lc_sys_org_x,
                            def_lc.lc_sys_org_y,
                            def_lc.lc_sys_ext_x,
                            def_lc.lc_sys_ext_y,
                        ))
                    } else {
                        None
                    };
                    let refresh_action =
                        resolve_wintab_sys_refresh((vx, vy, vw, vh), live_sys_opt, default_sys_opt);
                    let (sys_org_x, sys_org_y, sys_ext_x, sys_ext_y) = match refresh_action {
                        WintabSysRefreshAction::Reopen => {
                            invalid_hctxs.push(ctx.hctx);
                            continue;
                        }
                        WintabSysRefreshAction::KeepLive => {
                            live_sys_opt.or(default_sys_opt).unwrap_or((0, 0, 0, 0))
                        }
                    };
                    let mapping = WintabCoordMapping::from_context_and_virtual_screen(
                        out_org_x, out_org_y, out_ext_x, out_ext_y, sys_org_x, sys_org_y,
                        sys_ext_x, sys_ext_y, vx, vy, vw, vh,
                    );
                    refreshed_entries.push(RefreshedEntry {
                        hctx: ctx.hctx,
                        mapping,
                        default_caps,
                        device_caps,
                    });
                }
                if refreshed_entries.is_empty() {
                    needs_reopen = true;
                }
            }

            if needs_reopen {
                clear_wintab_cursor_ownership(&self.shared);
                clear_wintab_emulated_mouse_holds(&self.shared);
                self.close_all_contexts();
                if matches!(self.requested_pref, StylusBackendPref::Wintab) {
                    self.wintab_api = WintabApi::try_load();
                    if let Some(fresh_api) = self.wintab_api {
                        let enable_now = is_hwnd_foreground(self.main_hwnd);
                        let (reopened, probed_count) =
                            probe_and_open_wintab(fresh_api, self.collector_hwnd, enable_now);
                        self.wintab_dev_count = probed_count;
                        if !reopened.is_empty() {
                            clear_ink_pointer_ownership(&self.shared);
                            clear_wintab_emulated_mouse_holds(&self.shared);
                            self.contexts = reopened;
                            self.shared
                                .wintab_needs_revalidation
                                .store(false, Ordering::Release);
                            self.active_driver = ActiveStylusDriver::Wintab;
                            self.fallback_reason = None;
                            self.publish_snapshot();
                            let _ = push_wintab_event_raw(
                                &self.shared,
                                &self.wintab_producer,
                                WindowsTabletEvent::Deactivated {
                                    driver: Some(ActiveStylusDriver::Wintab),
                                },
                            );
                            return;
                        }
                    }
                    self.unload_wintab_api_if_idle();
                }
                if matches!(self.requested_pref, StylusBackendPref::Wintab) {
                    clear_ink_pointer_ownership(&self.shared);
                    clear_wintab_emulated_mouse_holds(&self.shared);
                    self.active_driver = ActiveStylusDriver::WindowsInk;
                    self.fallback_reason =
                        Some("Wintab tablet disconnected; fell back to Windows Ink".to_owned());
                    self.publish_snapshot();
                    self.shared
                        .wintab_needs_revalidation
                        .store(false, Ordering::Release);
                    let _ = push_wintab_event_raw(
                        &self.shared,
                        &self.wintab_producer,
                        WindowsTabletEvent::Deactivated {
                            driver: Some(ActiveStylusDriver::Wintab),
                        },
                    );
                }
                return;
            }

            let (cursor_buttons, cursor_supports_orient) = query_wintab_cursor_metadata(api);
            let active_csr_opt = self
                .shared
                .has_active_wintab_cursor
                .load(Ordering::Acquire)
                .then(|| self.shared.active_wintab_cursor.load(Ordering::Acquire));
            let active_hctx_closed = !invalid_hctxs.is_empty()
                && invalid_hctxs.iter().any(|&h| {
                    (h as usize) == self.shared.active_wintab_hctx.load(Ordering::Acquire)
                });
            let active_csr_inactive = active_csr_opt.is_some_and(|active_csr| {
                let mut csr_active: u32 = 1;
                let ok = unsafe {
                    (api.wt_info_w)(
                        WTI_CURSORS.saturating_add(active_csr),
                        CSR_ACTIVE,
                        (&raw mut csr_active).cast(),
                    )
                };
                ok != 0 && csr_active == 0
            });
            let mut active_cursor_disconnected = active_hctx_closed;
            let (vx, vy, vw, vh) = virtual_screen_rect();
            let mut removed_ctxs = Vec::new();
            let mut covered_devs: Vec<u32> = Vec::new();
            let mut has_merged_ctx = false;
            if !invalid_hctxs.is_empty() {
                let existing = core::mem::take(&mut self.contexts);
                let mut kept = Vec::with_capacity(existing.len());
                for stored in existing {
                    if invalid_hctxs.contains(&stored.hctx) {
                        removed_ctxs.push(stored);
                    } else {
                        kept.push(stored);
                    }
                }
                self.contexts = kept;
            }
            for stored in &mut self.contexts {
                if let Some(entry) = refreshed_entries.iter().find(|e| e.hctx == stored.hctx) {
                    stored.meta = Arc::new(WintabDeviceMeta {
                        device_index: stored.meta.device_index,
                        default_caps: entry.default_caps.clone(),
                        device_caps: entry.device_caps.clone(),
                        msg_base: stored.meta.msg_base,
                        mapping: entry.mapping,
                        cursor_buttons: cursor_buttons.clone(),
                        cursor_supports_orient: cursor_supports_orient.clone(),
                    });
                }
                if stored.meta.device_index == u32::MAX {
                    has_merged_ctx = true;
                } else if !covered_devs.contains(&stored.meta.device_index) {
                    covered_devs.push(stored.meta.device_index);
                }
            }
            if let Some(active_csr) = active_csr_opt {
                let has_cursor_ranges = self
                    .contexts
                    .iter()
                    .any(|c| c.meta.device_caps.iter().any(|d| d.num_cursors > 0));
                let has_device_caps = self.contexts.iter().any(|c| !c.meta.device_caps.is_empty());
                let csr_missing = has_cursor_ranges
                    && !self.contexts.iter().any(|c| {
                        c.meta.device_caps.iter().any(|d| {
                            d.num_cursors > 0
                                && active_csr >= d.first_cursor
                                && active_csr < d.first_cursor.saturating_add(d.num_cursors)
                        })
                    });
                if active_csr_inactive || csr_missing || !has_device_caps {
                    active_cursor_disconnected = true;
                }
            }
            for stale in removed_ctxs {
                unsafe {
                    let _ = (stale.api.wt_close)(stale.hctx);
                }
            }
            if !has_merged_ctx && matches!(self.requested_pref, StylusBackendPref::Wintab) {
                let enable_now = is_hwnd_foreground(self.main_hwnd);
                let mut added_ctxs = Vec::new();
                for dev_idx in 0..dev_count.min(32) {
                    if covered_devs.contains(&dev_idx) {
                        continue;
                    }
                    if let Some(new_ctx) = unsafe {
                        open_device_wintab_ctx(
                            api,
                            self.collector_hwnd,
                            enable_now,
                            dev_idx,
                            dev_count,
                            got_def,
                            def_lc,
                            (vx, vy, vw, vh),
                        )
                    } {
                        added_ctxs.push(new_ctx);
                    }
                }
                self.contexts.extend(added_ctxs);
            }
            if active_cursor_disconnected {
                clear_wintab_cursor_ownership(&self.shared);
                clear_wintab_emulated_mouse_holds(&self.shared);
                push_wintab_event_and_wake(
                    &self.shared,
                    &self.wintab_producer,
                    WindowsTabletEvent::Proximity {
                        in_range: false,
                        eraser: false,
                        timestamp_ms: qpc_now_ms(self.shared.qpc_freq_hz),
                        driver: ActiveStylusDriver::Wintab,
                    },
                );
            }
            self.publish_snapshot();
            let was_revalidating = self
                .shared
                .wintab_needs_revalidation
                .swap(false, Ordering::AcqRel);
            if !active_cursor_disconnected
                && was_revalidating
                && self.active_driver == ActiveStylusDriver::Wintab
            {
                let ctxs = self.contexts.clone();
                for ctx in &ctxs {
                    drain_wintab_packets_up_to(&self.shared, &self.wintab_producer, ctx, None);
                }
            }
        } else if matches!(self.requested_pref, StylusBackendPref::Wintab) {
            self.unload_wintab_api_if_idle();
            self.wintab_api = WintabApi::try_load();
            if let Some(api) = self.wintab_api {
                let enable_now = is_hwnd_foreground(self.main_hwnd);
                let (opened, probed_count) =
                    probe_and_open_wintab(api, self.collector_hwnd, enable_now);
                self.wintab_dev_count = probed_count;
                if !opened.is_empty() {
                    clear_ink_pointer_ownership(&self.shared);
                    clear_wintab_cursor_ownership(&self.shared);
                    clear_wintab_emulated_mouse_holds(&self.shared);
                    self.shared
                        .wintab_reactivate_failed
                        .store(false, Ordering::Release);
                    self.contexts = opened;
                    self.shared
                        .wintab_needs_revalidation
                        .store(false, Ordering::Release);
                    self.active_driver = ActiveStylusDriver::Wintab;
                    self.fallback_reason = None;
                    self.publish_snapshot();
                } else {
                    self.unload_wintab_api_if_idle();
                }
            }
        }
    }

    fn retire_stale_merged_proximity_exit(&self) {
        if self.active_driver != ActiveStylusDriver::Wintab
            || !self.shared.wintab_cursor_in_contact.load(Ordering::Acquire)
        {
            return;
        }
        let exit_ms = self
            .shared
            .wintab_merged_exit_pending_qpc_ms
            .load(Ordering::Acquire);
        if exit_ms == 0 {
            return;
        }
        let last_ms = self
            .shared
            .wintab_last_owner_sample_qpc_ms
            .load(Ordering::Acquire);
        let now_qpc = qpc_now_ms(self.shared.qpc_freq_hz).max(1.0) as u64;
        if is_merged_wintab_contact_stale(exit_ms, last_ms, now_qpc) {
            clear_wintab_cursor_ownership(&self.shared);
            push_wintab_event_and_wake(
                &self.shared,
                &self.wintab_producer,
                WindowsTabletEvent::Proximity {
                    in_range: false,
                    eraser: false,
                    timestamp_ms: now_qpc as f64,
                    driver: ActiveStylusDriver::Wintab,
                },
            );
        }
    }

    fn poll_recovery(&mut self) -> bool {
        const FAST_WINTAB_RETRIES: u8 = 15;
        const FAST_RETRY_INTERVAL: std::time::Duration = std::time::Duration::from_secs(1);
        const BACKOFF_RETRY_INTERVAL: std::time::Duration = std::time::Duration::from_secs(5);

        self.retire_stale_merged_proximity_exit();
        if !matches!(self.requested_pref, StylusBackendPref::Wintab) {
            return false;
        }
        let now = std::time::Instant::now();
        if self.active_driver == ActiveStylusDriver::Wintab {
            let close_signaled = self.shared.wintab_reactivate_failed.load(Ordering::Acquire);
            let needs_revalidation = self
                .shared
                .wintab_needs_revalidation
                .load(Ordering::Acquire);
            if !close_signaled
                && !needs_revalidation
                && self
                    .last_wintab_retry
                    .is_some_and(|prev| now.duration_since(prev) < FAST_RETRY_INTERVAL)
            {
                return false;
            }
            self.last_wintab_retry = Some(now);
            let is_fg = is_hwnd_foreground(self.main_hwnd);
            let single_ctx = self.contexts.len() == 1;
            let unhealthy = close_signaled
                || needs_revalidation
                || self.contexts.is_empty()
                || self.contexts.iter().any(|c| {
                    let mut live_lc = LogContextW::default();
                    query_wintab_device_count(c.api).unwrap_or(0) == 0
                        || !has_connected_wintab_cursor(c.api)
                        || c.api.wt_get_w.is_some_and(|wt_get| {
                            let get_failed = unsafe { wt_get(c.hctx, &raw mut live_lc) == 0 };
                            get_failed
                                || (is_fg
                                    && ((live_lc.lc_status & CXS_DISABLED) != 0
                                        || (single_ctx && (live_lc.lc_status & CXS_OBSCURED) != 0)))
                        })
                });
            if unhealthy {
                self.refresh_mapping();
                return true;
            }
            return false;
        }
        let interval = if self.wintab_retry_attempts < FAST_WINTAB_RETRIES {
            FAST_RETRY_INTERVAL
        } else {
            BACKOFF_RETRY_INTERVAL
        };
        if self
            .last_wintab_retry
            .is_some_and(|prev| now.duration_since(prev) < interval)
        {
            return false;
        }
        self.last_wintab_retry = Some(now);
        self.wintab_retry_attempts = self.wintab_retry_attempts.saturating_add(1);

        self.unload_wintab_api_if_idle();
        self.wintab_api = WintabApi::try_load();
        let Some(api) = self.wintab_api else {
            return false;
        };
        if query_wintab_device_count(api).unwrap_or(0) == 0 || !has_connected_wintab_cursor(api) {
            self.unload_wintab_api_if_idle();
            return false;
        }
        let enable_now = is_hwnd_foreground(self.main_hwnd);
        let (opened, probed_count) = probe_and_open_wintab(api, self.collector_hwnd, enable_now);
        self.wintab_dev_count = probed_count;
        if !opened.is_empty() {
            clear_ink_pointer_ownership(&self.shared);
            clear_wintab_cursor_ownership(&self.shared);
            clear_wintab_emulated_mouse_holds(&self.shared);
            self.shared
                .wintab_reactivate_failed
                .store(false, Ordering::Release);
            self.contexts = opened;
            self.shared
                .wintab_needs_revalidation
                .store(false, Ordering::Release);
            self.active_driver = ActiveStylusDriver::Wintab;
            self.fallback_reason = None;
            self.publish_snapshot();
            self.wintab_retry_attempts = 0;
            true
        } else {
            self.unload_wintab_api_if_idle();
            false
        }
    }

    fn process_pending_cmds(&mut self) -> bool {
        if self.shutting_down {
            return true;
        }
        loop {
            match self.cmd_rx.try_recv() {
                Ok(cmd) => match cmd {
                    CollectorCmd::SetPreference { pref, enable_now } => {
                        self.set_preference(pref, enable_now);
                    }
                    CollectorCmd::SetActive { active } => {
                        self.set_active(active);
                    }
                    CollectorCmd::RefreshMapping => loop {
                        self.shared
                            .wintab_refresh_pending
                            .store(false, Ordering::Release);
                        self.refresh_mapping();
                        self.shared
                            .wintab_refresh_in_flight
                            .store(false, Ordering::Release);
                        if self.shared.wintab_refresh_pending.load(Ordering::Acquire)
                            && self
                                .shared
                                .wintab_refresh_in_flight
                                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                                .is_ok()
                        {
                            continue;
                        }
                        break;
                    },
                    CollectorCmd::PollRecovery => {
                        let _ = self.poll_recovery();
                        self.shared
                            .wintab_recovery_in_flight
                            .store(false, Ordering::Release);
                    }
                    CollectorCmd::Shutdown => {
                        self.shutting_down = true;
                        self.close_all_contexts();
                        self.shared
                            .wintab_recovery_in_flight
                            .store(false, Ordering::Release);
                        self.shared
                            .wintab_refresh_in_flight
                            .store(false, Ordering::Release);
                        self.shared
                            .wintab_refresh_pending
                            .store(false, Ordering::Release);
                        self.shared.collector_hwnd.store(0, Ordering::Release);
                        return true;
                    }
                },
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.shutting_down = true;
                    self.close_all_contexts();
                    self.shared
                        .wintab_recovery_in_flight
                        .store(false, Ordering::Release);
                    self.shared
                        .wintab_refresh_in_flight
                        .store(false, Ordering::Release);
                    self.shared
                        .wintab_refresh_pending
                        .store(false, Ordering::Release);
                    self.shared.collector_hwnd.store(0, Ordering::Release);
                    return true;
                }
            }
        }
    }

    fn handle_wintab_message(&mut self, msg: u32, wparam: usize, lparam: isize) -> Option<isize> {
        if self.shutting_down {
            return None;
        }
        let mut idx = 0usize;
        while idx < self.contexts.len() {
            let ctx = self.contexts[idx].clone();
            idx += 1;
            let base = ctx.meta.msg_base;
            if msg == base {
                if (lparam as usize) == (ctx.hctx as usize) {
                    if self.active_driver == ActiveStylusDriver::Wintab {
                        drain_wintab_packets_up_to(
                            &self.shared,
                            &self.wintab_producer,
                            &ctx,
                            Some(wparam as u32),
                        );
                        let cur_cursor = self
                            .shared
                            .has_active_wintab_cursor
                            .load(Ordering::Acquire)
                            .then(|| self.shared.active_wintab_cursor.load(Ordering::Acquire));
                        if cur_cursor != self.last_snapshot_cursor {
                            self.publish_snapshot();
                        }
                    } else {
                        discard_wintab_packets(&ctx);
                    }
                    return Some(0);
                }
            } else if msg == base.saturating_add(2) {
                if wparam == (ctx.hctx as usize) {
                    self.shared
                        .wintab_reactivate_failed
                        .store(true, Ordering::Release);
                    push_wintab_event_and_wake(
                        &self.shared,
                        &self.wintab_producer,
                        WindowsTabletEvent::DeviceChanged,
                    );
                }
            } else if msg == base.saturating_add(3) {
                if wparam == 0 || wparam == (ctx.hctx as usize) {
                    self.shared
                        .wintab_needs_revalidation
                        .store(true, Ordering::Release);
                    push_wintab_event_and_wake(
                        &self.shared,
                        &self.wintab_producer,
                        WindowsTabletEvent::DeviceChanged,
                    );
                }
            } else if msg == base.saturating_add(5)
                && self.active_driver == ActiveStylusDriver::Wintab
            {
                if wparam == 0 || wparam == (ctx.hctx as usize) {
                    let in_range = (lparam & 0xFFFF) != 0;
                    let is_merged_multi =
                        self.wintab_dev_count > 1 && ctx.meta.device_index == u32::MAX;
                    if !in_range
                        && should_ignore_merged_wintab_proximity_exit(
                            is_merged_multi,
                            self.shared.wintab_cursor_in_contact.load(Ordering::Acquire),
                        )
                    {
                        let now_qpc = qpc_now_ms(self.shared.qpc_freq_hz).max(1.0) as u64;
                        let _ = self
                            .shared
                            .wintab_merged_exit_pending_qpc_ms
                            .compare_exchange(0, now_qpc, Ordering::AcqRel, Ordering::Acquire);
                        return Some(0);
                    }
                    let active_hctx = self.shared.active_wintab_hctx.load(Ordering::Acquire);
                    let owned_by_other =
                        wparam != 0 && active_hctx != 0 && active_hctx != (ctx.hctx as usize);
                    if owned_by_other
                        && (!in_range
                            || self.shared.wintab_cursor_in_contact.load(Ordering::Acquire))
                    {
                        return Some(0);
                    }
                    if !in_range {
                        clear_wintab_cursor_ownership(&self.shared);
                    }
                    // Context switches/refocusing can emit WT_PROXIMITY entry while tip is held;
                    // `wintab_fresh_entry_seen` must only be armed on an actual `!in_contact` packet.
                    push_wintab_event_and_wake(
                        &self.shared,
                        &self.wintab_producer,
                        WindowsTabletEvent::Proximity {
                            in_range,
                            eraser: false,
                            timestamp_ms: qpc_now_ms(self.shared.qpc_freq_hz),
                            driver: ActiveStylusDriver::Wintab,
                        },
                    );
                    return Some(0);
                }
            } else if msg == base.saturating_add(6) {
                push_wintab_event_and_wake(
                    &self.shared,
                    &self.wintab_producer,
                    WindowsTabletEvent::DeviceChanged,
                );
            }
        }
        None
    }
}

unsafe extern "system" fn collector_wndproc(
    hwnd: Hwnd,
    msg: u32,
    wparam: usize,
    lparam: isize,
) -> isize {
    if msg == WM_NCCREATE && lparam != 0 {
        let cs = &*(lparam as *const CreateStructW);
        let ptr = cs.lp_create_params as *const CollectorWindowState;
        if !ptr.is_null() {
            (*ptr).attached.store(true, Ordering::Release);
        }
        let _ = SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lp_create_params as isize);
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const CollectorWindowState;
    if msg == WM_NCDESTROY {
        if !state_ptr.is_null() {
            let _ = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let rc_state = Rc::from_raw(state_ptr);
            if let Ok(mut inner) = rc_state.inner.try_borrow_mut() {
                inner.close_all_contexts();
                inner
                    .shared
                    .wintab_recovery_in_flight
                    .store(false, Ordering::Release);
                inner
                    .shared
                    .wintab_refresh_in_flight
                    .store(false, Ordering::Release);
                inner
                    .shared
                    .wintab_refresh_pending
                    .store(false, Ordering::Release);
                inner.shared.collector_hwnd.store(0, Ordering::Release);
            }
            drop(rc_state);
        }
        PostQuitMessage(0);
        return 0;
    }

    if !state_ptr.is_null() {
        let state = &*state_ptr;
        if msg == WM_APP_COLLECTOR_CMD {
            let should_destroy = match state.inner.try_borrow_mut() {
                Ok(mut inner) => {
                    state.cmd_deferred.store(false, Ordering::Release);
                    inner.process_pending_cmds()
                }
                Err(_) => {
                    // Re-entered synchronously while Wintab DLL pumped messages: defer to outer collector loop
                    // rather than reposting inside the nested pump.
                    state.cmd_deferred.store(true, Ordering::Release);
                    false
                }
            };
            if should_destroy {
                let _ = DestroyWindow(hwnd);
            }
            return 0;
        }
        // Dispatch all WM_USER+ messages (arbitrary Wintab lcMsgBase overrides may be < 0x7FF0).
        if msg >= 0x0400 {
            if let Ok(mut inner) = state.inner.try_borrow_mut() {
                if let Some(ret) = inner.handle_wintab_message(msg, wparam, lparam) {
                    return ret;
                }
            }
        }
    }

    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn ensure_collector_window_class(h_instance: Hmodule) -> Result<(), ()> {
    static CLASS_REGISTERED: OnceLock<bool> = OnceLock::new();
    let ok = *CLASS_REGISTERED.get_or_init(|| {
        let class_name = wide_null("SaierWintabCollectorWnd");
        let wc = WndClassExW {
            cb_size: size_of::<WndClassExW>() as u32,
            style: 0,
            lpfn_wnd_proc: collector_wndproc,
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance,
            h_icon: core::ptr::null_mut(),
            h_cursor: core::ptr::null_mut(),
            hbr_background: core::ptr::null_mut(),
            lpsz_menu_name: core::ptr::null(),
            lpsz_class_name: class_name.as_ptr(),
            h_icon_sm: core::ptr::null_mut(),
        };
        unsafe { RegisterClassExW(&raw const wc) != 0 }
    });
    if ok {
        Ok(())
    } else {
        Err(())
    }
}

fn spawn_wintab_collector(
    shared: Arc<SubclassSharedState>,
    main_hwnd: Hwnd,
    wintab_producer: RingProducer<SequencedTabletEvent>,
    cmd_rx: mpsc::Receiver<CollectorCmd>,
    pref: StylusBackendPref,
    enable_now: bool,
) -> Option<std::thread::JoinHandle<()>> {
    let main_hwnd_send = SendHwnd(main_hwnd);
    let (ready_tx, ready_rx) = mpsc::sync_channel::<bool>(1);
    let handle = std::thread::Builder::new()
        .name("saier-wintab-collector".to_owned())
        .spawn(move || unsafe {
            let main_hwnd_send = main_hwnd_send;
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            let h_instance = GetModuleHandleW(core::ptr::null());
            if ensure_collector_window_class(h_instance).is_err() {
                let _ = ready_tx.try_send(false);
                return;
            }
            let window_state = Rc::new(CollectorWindowState {
                attached: AtomicBool::new(false),
                cmd_deferred: AtomicBool::new(false),
                inner: std::cell::RefCell::new(CollectorInner {
                    collector_hwnd: core::ptr::null_mut(),
                    main_hwnd: main_hwnd_send.0,
                    shared: Arc::clone(&shared),
                    wintab_producer,
                    cmd_rx,
                    wintab_api: None,
                    contexts: Vec::new(),
                    requested_pref: pref,
                    active_driver: ActiveStylusDriver::SdlNative,
                    fallback_reason: None,
                    wintab_dev_count: 0,
                    wintab_retry_attempts: 0,
                    last_wintab_retry: None,
                    last_snapshot_cursor: None,
                    shutting_down: false,
                }),
            });
            let raw_state = Rc::into_raw(Rc::clone(&window_state));
            let class_name = wide_null("SaierWintabCollectorWnd");
            let window_name = wide_null("SaierWintabCollector");
            // Tool/no-activate invisible top-level window (never WS_CHILD/HWND_MESSAGE so Wintab
            // sees a valid top-level Win32 message queue on this dedicated collector thread).
            let collector_hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                class_name.as_ptr(),
                window_name.as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                h_instance,
                raw_state as *mut c_void,
            );
            if collector_hwnd.is_null() {
                if !window_state.attached.load(Ordering::Acquire) {
                    drop(Rc::from_raw(raw_state));
                }
                let _ = ready_tx.try_send(false);
                return;
            }
            {
                let mut inner = window_state.inner.borrow_mut();
                inner.collector_hwnd = collector_hwnd;
                inner
                    .shared
                    .collector_hwnd
                    .store(collector_hwnd as usize, Ordering::Release);
            }
            if shared.collector_shutdown_requested.load(Ordering::Acquire) {
                let _ = DestroyWindow(collector_hwnd);
                let _ = ready_tx.try_send(false);
                return;
            }
            {
                let mut inner = window_state.inner.borrow_mut();
                inner.set_preference(pref, enable_now);
            }
            let _ = ready_tx.try_send(true);

            let mut msg: WinMsg = core::mem::zeroed();
            let mut quit = false;
            while !quit {
                while PeekMessageW(&raw mut msg, core::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if msg.message == WM_QUIT {
                        quit = true;
                        break;
                    }
                    let _ = TranslateMessage(&raw const msg);
                    let _ = DispatchMessageW(&raw const msg);
                }
                if quit {
                    break;
                }
                if window_state.cmd_deferred.swap(false, Ordering::AcqRel) {
                    let should_destroy = match window_state.inner.try_borrow_mut() {
                        Ok(mut inner) => inner.process_pending_cmds(),
                        Err(_) => {
                            window_state.cmd_deferred.store(true, Ordering::Release);
                            false
                        }
                    };
                    if should_destroy && shared.collector_hwnd.load(Ordering::Acquire) != 0 {
                        let _ = DestroyWindow(collector_hwnd);
                        continue;
                    }
                    if window_state.cmd_deferred.load(Ordering::Acquire) {
                        continue;
                    }
                }
                if shared.collector_shutdown_requested.load(Ordering::Acquire) {
                    if shared.collector_hwnd.load(Ordering::Acquire) != 0 {
                        let _ = DestroyWindow(collector_hwnd);
                    }
                    while PeekMessageW(&raw mut msg, core::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                        if msg.message == WM_QUIT {
                            break;
                        }
                        let _ = TranslateMessage(&raw const msg);
                        let _ = DispatchMessageW(&raw const msg);
                    }
                    break;
                }
                let ev = shared.collector_shutdown_event.load(Ordering::Acquire) as *mut c_void;
                if !ev.is_null() {
                    let handles = [ev];
                    let _ = MsgWaitForMultipleObjects(
                        1,
                        handles.as_ptr(),
                        0,
                        WAIT_INFINITE,
                        QS_ALLINPUT,
                    );
                } else {
                    let _ = MsgWaitForMultipleObjects(0, core::ptr::null(), 0, 50, QS_ALLINPUT);
                }
            }
        })
        .ok()?;
    match ready_rx.recv_timeout(std::time::Duration::from_millis(1500)) {
        Ok(false) => {
            let _ = handle.join();
            None
        }
        _ => Some(handle),
    }
}

unsafe extern "system" fn tablet_subclass_proc(
    hwnd: Hwnd,
    msg: u32,
    wparam: usize,
    lparam: isize,
    _u_id_subclass: usize,
    dw_ref_data: usize,
) -> isize {
    if dw_ref_data != 0 {
        let state = &*(dw_ref_data as *const SubclassSharedState);
        let active_driver = decode_driver(state.active_driver_code.load(Ordering::Acquire));

        match msg {
            WM_ACTIVATE => {
                let active = (wparam & 0xFFFF) != 0;
                let _ = post_collector_cmd(state, CollectorCmd::SetActive { active });
                if !active {
                    clear_ink_pointer_ownership(state);
                    clear_wintab_cursor_ownership(state);
                    clear_wintab_emulated_mouse_holds(state);
                    if active_driver != ActiveStylusDriver::SdlNative {
                        push_ui_event_and_wake(
                            state,
                            WindowsTabletEvent::Deactivated { driver: None },
                        );
                    }
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONUP
            | WM_RBUTTONDBLCLK | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_MBUTTONDBLCLK
                if active_driver == ActiveStylusDriver::Wintab =>
            {
                let msg_time = GetMessageTime() as u32;
                let extra_tagged = is_win32_tablet_extra_info(GetMessageExtraInfo() as usize);
                let client_x = (lparam & 0xFFFF) as i16 as i32;
                let client_y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                let mut pt = WinPoint {
                    x: client_x,
                    y: client_y,
                };
                let _ = ClientToScreen(hwnd, &raw mut pt);
                let now_qpc = qpc_now_ms(state.qpc_freq_hz).max(1.0) as u64;
                let suppress_barrel = state.wintab_suppress_barrel_mouse.load(Ordering::Acquire);
                let in_canvas_rect = state.wintab_canvas_rect_valid.load(Ordering::Acquire)
                    && client_x >= state.wintab_canvas_min_x.load(Ordering::Acquire)
                    && client_x < state.wintab_canvas_max_x.load(Ordering::Acquire)
                    && client_y >= state.wintab_canvas_min_y.load(Ordering::Acquire)
                    && client_y < state.wintab_canvas_max_y.load(Ordering::Acquire);
                let suppress_barrel_here = suppress_barrel && in_canvas_rect;
                let try_consume_down = |pending_ms: &AtomicU64,
                                        pending_x: &AtomicI32,
                                        pending_y: &AtomicI32,
                                        held: &AtomicBool,
                                        enabled: bool|
                 -> bool {
                    if !enabled {
                        held.store(false, Ordering::Release);
                        return false;
                    }
                    let pending_ts = pending_ms.load(Ordering::Acquire);
                    let edge_px = (
                        pending_x.load(Ordering::Acquire),
                        pending_y.load(Ordering::Acquire),
                    );
                    if extra_tagged
                        || wintab_mouse_matches_transition(
                            (pt.x, pt.y),
                            edge_px,
                            pending_ts,
                            msg_time,
                            now_qpc,
                        )
                    {
                        pending_ms.store(0, Ordering::Release);
                        held.store(true, Ordering::Release);
                        true
                    } else {
                        // A forwarded down belongs to a real mouse press; clear any stale
                        // suppressed-down state (e.g. if the prior pen lifted outside the window).
                        held.store(false, Ordering::Release);
                        false
                    }
                };
                let intercept = match msg {
                    WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => try_consume_down(
                        &state.wintab_pending_tip_down_ms,
                        &state.wintab_pending_tip_down_x,
                        &state.wintab_pending_tip_down_y,
                        &state.wintab_emulated_left_held,
                        true,
                    ),
                    WM_LBUTTONUP => {
                        state
                            .wintab_emulated_left_held
                            .swap(false, Ordering::AcqRel)
                            || extra_tagged
                    }
                    WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => try_consume_down(
                        &state.wintab_pending_barrel_down_ms,
                        &state.wintab_pending_barrel_down_x,
                        &state.wintab_pending_barrel_down_y,
                        &state.wintab_emulated_right_held,
                        suppress_barrel_here,
                    ),
                    WM_RBUTTONUP => state
                        .wintab_emulated_right_held
                        .swap(false, Ordering::AcqRel),
                    WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => try_consume_down(
                        &state.wintab_pending_barrel_down_ms,
                        &state.wintab_pending_barrel_down_x,
                        &state.wintab_pending_barrel_down_y,
                        &state.wintab_emulated_middle_held,
                        suppress_barrel_here,
                    ),
                    WM_MBUTTONUP => state
                        .wintab_emulated_middle_held
                        .swap(false, Ordering::AcqRel),
                    _ => false,
                };
                if intercept {
                    return 0;
                }
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                if let Ok(mut guard) = state.ink_rect_cache.try_lock() {
                    *guard = None;
                }
                state
                    .wintab_needs_revalidation
                    .store(true, Ordering::Release);
                push_ui_event_and_wake(state, WindowsTabletEvent::DeviceChanged);
                let ret = DefSubclassProc(hwnd, msg, wparam, lparam);
                update_cached_window_geometry(hwnd, state);
                return ret;
            }
            WM_MOVE | WM_SIZE | WM_WINDOWPOSCHANGED => {
                let ret = DefSubclassProc(hwnd, msg, wparam, lparam);
                update_cached_window_geometry(hwnd, state);
                return ret;
            }
            WM_DEVICECHANGE | WM_POINTERDEVICECHANGE => {
                if let Ok(mut guard) = state.ink_rect_cache.try_lock() {
                    *guard = None;
                }
                state
                    .ink_device_change_pending
                    .store(true, Ordering::Release);
                push_ui_event_and_wake(state, WindowsTabletEvent::DeviceChanged);
            }
            WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP | WM_POINTERLEAVE
                if active_driver == ActiveStylusDriver::WindowsInk =>
            {
                if let Some(api) = state.pointer_api {
                    let pointer_id = (wparam & 0xFFFF) as u32;
                    let msg_pointer_flags = ((wparam >> 16) & 0xFFFF) as u32;
                    push_pointer_pen_history(hwnd, state, api, pointer_id, msg, msg_pointer_flags);
                }
            }
            WM_POINTERCAPTURECHANGED if active_driver == ActiveStylusDriver::WindowsInk => {
                let lost_id = (wparam & 0xFFFF) as u32;
                if lost_id != 0
                    && state
                        .active_ink_pointer_id
                        .compare_exchange(lost_id, 0, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                {
                    state.ink_pointer_in_contact.store(false, Ordering::Release);
                    push_ui_event_and_wake(
                        state,
                        WindowsTabletEvent::Proximity {
                            in_range: false,
                            eraser: false,
                            timestamp_ms: qpc_now_ms(state.qpc_freq_hz),
                            driver: ActiveStylusDriver::WindowsInk,
                        },
                    );
                }
            }
            _ => {}
        }
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

/// Native Windows tablet host managing `wintab32.dll`, `WM_POINTER` history, and feedback suppression.
pub struct WindowsTabletHost {
    hwnd: Hwnd,
    ui_consumer: RingConsumer<SequencedTabletEvent>,
    wintab_consumer: RingConsumer<SequencedTabletEvent>,
    staged: VecDeque<SequencedTabletEvent>,
    drain_scratch: Vec<SequencedTabletEvent>,
    shared: Arc<SubclassSharedState>,
    collector_thread: Option<std::thread::JoinHandle<()>>,
    subclass_installed: bool,
    prop_installed: bool,
    requested_pref: StylusBackendPref,
    active_driver: ActiveStylusDriver,
    fallback_reason: Option<String>,
    rate_estimator: SampleRateEstimator,
}

impl WindowsTabletHost {
    /// Attaches native tablet capture & Windows Ink feedback suppression to the SDL3 window's `HWND`.
    #[must_use]
    pub fn attach(window: &sdl3::video::Window, pref: StylusBackendPref) -> Self {
        let hwnd = window
            .window_handle()
            .ok()
            .and_then(|h| match h.as_raw() {
                RawWindowHandle::Win32(win32) => Some(win32.hwnd.get() as Hwnd),
                _ => None,
            })
            .unwrap_or(core::ptr::null_mut());

        let (ui_producer, ui_consumer) = SpscRingBuffer::new(1024).split();
        let (wintab_producer, wintab_consumer) = SpscRingBuffer::new(1024).split();
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let pointer_api = WinPointerApi::try_load();
        let get_dpi_for_window = unsafe { try_load_get_dpi_for_window() };
        let qpc_freq_hz = qpc_freq_hz();
        let wake_event_type = unsafe { sdl3::sys::events::SDL_RegisterEvents(1) };

        let prop_installed = if !hwnd.is_null() {
            let prop_name = wide_null("MicrosoftTabletPenServiceProperty");
            unsafe {
                SetPropW(
                    hwnd,
                    prop_name.as_ptr(),
                    TABLET_FEEDBACK_MASK as *mut c_void,
                ) != 0
            }
        } else {
            false
        };

        let shared = Arc::new(SubclassSharedState {
            ui_producer,
            collector_hwnd: AtomicUsize::new(0),
            collector_shutdown_requested: AtomicBool::new(false),
            collector_shutdown_event: AtomicUsize::new(0),
            collector_cmd_tx: Mutex::new(Some(cmd_tx)),
            collector_snapshot: Mutex::new(WintabCollectorSnapshot::default()),
            active_driver_code: AtomicU8::new(encode_driver(ActiveStylusDriver::SdlNative)),
            ink_packets_seen: AtomicBool::new(false),
            active_ink_pointer_id: AtomicU32::new(0),
            ink_pointer_in_contact: AtomicBool::new(false),
            ink_caps_mask: AtomicU32::new(0),
            last_ink_source_device: AtomicUsize::new(0),
            qpc_freq_hz,
            wake_event_type,
            next_seq: AtomicU64::new(1),
            main_window_geometry: AtomicWindowGeometry::default(),
            has_active_wintab_cursor: AtomicBool::new(false),
            active_wintab_cursor: AtomicU32::new(0),
            active_wintab_hctx: AtomicUsize::new(0),
            wintab_cursor_in_contact: AtomicBool::new(false),
            wintab_last_owner_sample_qpc_ms: AtomicU64::new(0),
            wintab_merged_exit_pending_qpc_ms: AtomicU64::new(0),
            wintab_fresh_entry_seen: AtomicBool::new(false),
            wintab_recovery_in_flight: AtomicBool::new(false),
            wintab_refresh_in_flight: AtomicBool::new(false),
            wintab_refresh_pending: AtomicBool::new(false),
            wintab_prev_buttons: AtomicU32::new(0),
            wintab_pending_tip_down_ms: AtomicU64::new(0),
            wintab_pending_tip_down_x: AtomicI32::new(0),
            wintab_pending_tip_down_y: AtomicI32::new(0),
            wintab_pending_barrel_down_ms: AtomicU64::new(0),
            wintab_pending_barrel_down_x: AtomicI32::new(0),
            wintab_pending_barrel_down_y: AtomicI32::new(0),
            wintab_emulated_left_held: AtomicBool::new(false),
            wintab_emulated_right_held: AtomicBool::new(false),
            wintab_emulated_middle_held: AtomicBool::new(false),
            wintab_suppress_barrel_mouse: AtomicBool::new(true),
            wintab_canvas_rect_valid: AtomicBool::new(false),
            wintab_canvas_min_x: AtomicI32::new(0),
            wintab_canvas_min_y: AtomicI32::new(0),
            wintab_canvas_max_x: AtomicI32::new(0),
            wintab_canvas_max_y: AtomicI32::new(0),
            wintab_reactivate_failed: AtomicBool::new(false),
            wintab_needs_revalidation: AtomicBool::new(false),
            pending_device_change: AtomicBool::new(false),
            ink_device_change_pending: AtomicBool::new(false),
            overflowed: AtomicBool::new(false),
            pointer_api,
            get_dpi_for_window,
            ink_rect_cache: Mutex::new(None),
        });

        let subclass_installed = if !hwnd.is_null() {
            let raw_ptr = Arc::into_raw(Arc::clone(&shared)) as usize;
            let ok =
                unsafe { SetWindowSubclass(hwnd, tablet_subclass_proc, SUBCLASS_ID, raw_ptr) != 0 };
            if !ok {
                unsafe {
                    drop(Arc::from_raw(raw_ptr as *const SubclassSharedState));
                }
            }
            ok
        } else {
            false
        };

        let mut collector_thread = None;
        let (active_driver, fallback_reason) = if subclass_installed {
            if let Some(reg) = pointer_api.and_then(|api| api.register_pointer_device_notifications)
            {
                unsafe {
                    let _ = reg(hwnd, 0);
                }
            }
            let shutdown_ev =
                unsafe { CreateEventW(core::ptr::null_mut(), 1, 0, core::ptr::null()) };
            shared
                .collector_shutdown_event
                .store(shutdown_ev as usize, Ordering::Release);
            update_cached_window_geometry(hwnd, &shared);
            let enable_now = is_hwnd_foreground(hwnd);
            collector_thread = spawn_wintab_collector(
                Arc::clone(&shared),
                hwnd,
                wintab_producer,
                cmd_rx,
                pref,
                enable_now,
            );
            if collector_thread.is_some() {
                if let Ok(guard) = shared.collector_snapshot.lock() {
                    (guard.active_driver, guard.fallback_reason.clone())
                } else {
                    let (driver, reason) = resolve_windows_driver(pref, false);
                    (driver, reason.map(str::to_owned))
                }
            } else {
                let (driver, reason) = resolve_windows_driver(pref, false);
                let reason_owned = reason.map(str::to_owned);
                if let Ok(mut guard) = shared.collector_snapshot.lock() {
                    guard.active_driver = driver;
                    guard.fallback_reason = reason_owned.clone();
                }
                shared
                    .active_driver_code
                    .store(encode_driver(driver), Ordering::Release);
                (driver, reason_owned)
            }
        } else {
            (
                ActiveStylusDriver::SdlNative,
                Some(
                    "Win32 tablet window subclass could not be installed; using SDL3 input"
                        .to_owned(),
                ),
            )
        };

        Self {
            hwnd,
            ui_consumer,
            wintab_consumer,
            staged: VecDeque::new(),
            drain_scratch: Vec::new(),
            shared,
            collector_thread,
            subclass_installed,
            prop_installed,
            requested_pref: pref,
            active_driver,
            fallback_reason,
            rate_estimator: SampleRateEstimator::default(),
        }
    }

    fn sync_from_collector_snapshot(&mut self) -> bool {
        if self.collector_thread.is_none() {
            return false;
        }
        if let Ok(snap) = self.shared.collector_snapshot.lock().map(|g| g.clone()) {
            let changed = snap.active_driver != self.active_driver;
            if changed {
                self.rate_estimator.clear();
            }
            self.active_driver = snap.active_driver;
            self.fallback_reason = snap.fallback_reason;
            changed
        } else {
            false
        }
    }

    fn pull_both_rings(&mut self) {
        let before = self.staged.len();
        self.drain_scratch.clear();
        let _ = self.ui_consumer.drain_into(&mut self.drain_scratch);
        self.staged.extend(self.drain_scratch.drain(..));
        let _ = self.wintab_consumer.drain_into(&mut self.drain_scratch);
        self.staged.extend(self.drain_scratch.drain(..));
        if self.staged.len() > before && self.staged.len() > 1 {
            self.staged.make_contiguous().sort_by_key(|ev| ev.seq);
        }
    }

    /// Hot-switches between `Auto`, `Windows Ink`, and `Wintab` without restarting the studio.
    pub fn set_preference(&mut self, pref: StylusBackendPref) {
        self.requested_pref = pref;
        self.rate_estimator.clear();
        if !self.subclass_installed {
            self.active_driver = ActiveStylusDriver::SdlNative;
            self.fallback_reason = Some(
                "Win32 tablet window subclass could not be installed; using SDL3 input".to_owned(),
            );
            return;
        }

        let enable_now = is_hwnd_foreground(self.hwnd);
        if post_collector_cmd(
            &self.shared,
            CollectorCmd::SetPreference { pref, enable_now },
        ) {
            let _ = self.sync_from_collector_snapshot();
        } else {
            let (driver, reason) = resolve_windows_driver(pref, false);
            let reason_owned = reason.map(str::to_owned);
            self.active_driver = driver;
            self.fallback_reason = reason_owned.clone();
            if let Ok(mut guard) = self.shared.collector_snapshot.lock() {
                guard.active_driver = driver;
                guard.fallback_reason = reason_owned;
            }
            self.shared
                .active_driver_code
                .store(encode_driver(driver), Ordering::Release);
        }
    }

    /// Refreshes display/DPI mappings, invalidates Windows Ink device rects, and validates hot-plug state.
    pub fn handle_device_or_display_change(&mut self) {
        if !self.hwnd.is_null() {
            update_cached_window_geometry(self.hwnd, &self.shared);
        }
        let ink_dev_changed = self
            .shared
            .ink_device_change_pending
            .swap(false, Ordering::AcqRel);
        let active_ink_id = self.shared.active_ink_pointer_id.load(Ordering::Acquire);
        if active_ink_id == 0 {
            if ink_dev_changed {
                let prev_dev = self.shared.last_ink_source_device.load(Ordering::Acquire);
                let disconnected = self
                    .shared
                    .pointer_api
                    .is_some_and(|api| !is_pointer_device_present(api, prev_dev));
                if disconnected {
                    self.shared
                        .last_ink_source_device
                        .store(0, Ordering::Release);
                    self.shared.ink_caps_mask.store(0, Ordering::Release);
                    self.rate_estimator.clear();
                }
            }
        } else if ink_dev_changed {
            if let Some(api) = self.shared.pointer_api {
                let active_dev = self.shared.last_ink_source_device.load(Ordering::Acquire);
                if !is_pointer_device_present(api, active_dev) {
                    clear_ink_pointer_ownership(&self.shared);
                    self.shared
                        .last_ink_source_device
                        .store(0, Ordering::Release);
                    self.shared.ink_caps_mask.store(0, Ordering::Release);
                    self.rate_estimator.clear();
                    push_ui_event_and_wake(
                        &self.shared,
                        WindowsTabletEvent::Proximity {
                            in_range: false,
                            eraser: false,
                            timestamp_ms: qpc_now_ms(self.shared.qpc_freq_hz),
                            driver: ActiveStylusDriver::WindowsInk,
                        },
                    );
                }
            }
        }
        if let Ok(mut guard) = self.shared.ink_rect_cache.lock() {
            *guard = None;
        }
        if self.hwnd.is_null() || !self.subclass_installed {
            return;
        }

        let _ = self.sync_from_collector_snapshot();
        self.shared
            .wintab_refresh_pending
            .store(true, Ordering::Release);
        if self
            .shared
            .wintab_refresh_in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
            && !post_collector_cmd(&self.shared, CollectorCmd::RefreshMapping)
        {
            self.shared
                .wintab_refresh_in_flight
                .store(false, Ordering::Release);
            self.shared
                .wintab_refresh_pending
                .store(false, Ordering::Release);
        }
    }

    /// Polls cached collector driver state asynchronously and queues a background recovery check
    /// when `Wintab` is requested without blocking the desktop frame loop.
    pub fn poll_wintab_recovery(&mut self) -> bool {
        if !self.subclass_installed || self.hwnd.is_null() {
            return false;
        }
        let synced = self.sync_from_collector_snapshot();
        if matches!(self.requested_pref, StylusBackendPref::Wintab)
            && self
                .shared
                .wintab_recovery_in_flight
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            && !post_collector_cmd(&self.shared, CollectorCmd::PollRecovery)
        {
            self.shared
                .wintab_recovery_in_flight
                .store(false, Ordering::Release);
        }
        synced
    }

    /// Returns the custom `SDL_Event` type registered for chronological wake markers (`0` if unavailable).
    #[must_use]
    pub fn wake_event_type(&self) -> u32 {
        self.shared.wake_event_type
    }

    /// Reconstructs the monotonic sequence number encoded in an SDL user wake marker.
    #[must_use]
    pub fn decode_wake_seq(code: i32, data1: *mut c_void) -> u64 {
        (u64::from(code as u32) << 32) | ((data1 as usize as u64) & 0xFFFF_FFFF)
    }

    /// Drains staged and queued stylus packets up to `max_seq` (`None` = drain all) and updates measured Hz.
    pub fn drain_events_up_to(
        &mut self,
        max_seq: Option<u64>,
        out: &mut Vec<WindowsTabletEvent>,
    ) -> usize {
        if self.subclass_installed
            && decode_driver(self.shared.active_driver_code.load(Ordering::Acquire))
                != self.active_driver
        {
            let _ = self.sync_from_collector_snapshot();
        }
        self.pull_both_rings();

        let start_len = out.len();
        if self.shared.overflowed.swap(false, Ordering::AcqRel) {
            let saw_device_change = self
                .shared
                .pending_device_change
                .swap(false, Ordering::AcqRel)
                || self
                    .staged
                    .iter()
                    .any(|ev| matches!(ev.event, WindowsTabletEvent::DeviceChanged));
            self.staged.clear();
            if saw_device_change {
                out.push(WindowsTabletEvent::DeviceChanged);
            }
            out.push(WindowsTabletEvent::QueueOverflowed { driver: None });
            return out.len() - start_len;
        }

        let mut emitted_device_change = false;
        while let Some(front) = self.staged.front() {
            if let Some(limit) = max_seq {
                if front.seq > limit {
                    break;
                }
            }
            let Some(entry) = self.staged.pop_front() else {
                break;
            };
            match &entry.event {
                WindowsTabletEvent::Sample { timestamp_ms, .. } => {
                    self.rate_estimator.record(*timestamp_ms);
                }
                WindowsTabletEvent::DeviceChanged => {
                    emitted_device_change = true;
                    self.shared
                        .pending_device_change
                        .store(false, Ordering::Release);
                }
                _ => {}
            }
            out.push(entry.event);
        }
        if !emitted_device_change
            && max_seq.is_none()
            && self
                .shared
                .pending_device_change
                .swap(false, Ordering::AcqRel)
        {
            out.push(WindowsTabletEvent::DeviceChanged);
        }
        out.len() - start_len
    }

    /// Returns the currently active stylus driver backend.
    #[must_use]
    pub const fn active_driver(&self) -> ActiveStylusDriver {
        self.active_driver
    }

    /// Updates whether Wintab-emulated right/middle mouse clicks should be suppressed inside
    /// `canvas_client_px` (physical window client pixels) because Saier handles pen barrel actions
    /// natively on the canvas, while keeping barrel clicks over UI panels/controls intact.
    pub fn set_wintab_barrel_suppression(
        &self,
        suppress: bool,
        canvas_client_px: Option<(i32, i32, i32, i32)>,
    ) {
        if let Some((min_x, min_y, max_x, max_y)) = canvas_client_px {
            self.shared
                .wintab_canvas_min_x
                .store(min_x, Ordering::Release);
            self.shared
                .wintab_canvas_min_y
                .store(min_y, Ordering::Release);
            self.shared
                .wintab_canvas_max_x
                .store(max_x, Ordering::Release);
            self.shared
                .wintab_canvas_max_y
                .store(max_y, Ordering::Release);
            self.shared
                .wintab_canvas_rect_valid
                .store(true, Ordering::Release);
        } else {
            self.shared
                .wintab_canvas_rect_valid
                .store(false, Ordering::Release);
        }
        self.shared
            .wintab_suppress_barrel_mouse
            .store(suppress, Ordering::Release);
    }

    /// Discards any queued or staged samples emitted by a different driver (e.g. before hot-plug switch).
    pub fn discard_events_not_from_driver(&mut self, expected: ActiveStylusDriver) {
        self.pull_both_rings();
        self.staged
            .retain(|entry| entry.event.keep_for_driver(expected));
    }

    /// Returns the window's physical client-area origin `(x, y)` in virtual desktop screen pixels.
    #[must_use]
    pub fn client_origin_px(&self) -> (i32, i32) {
        if self.hwnd.is_null() {
            return (0, 0);
        }
        let mut pt = WinPoint::default();
        if unsafe { ClientToScreen(self.hwnd, &raw mut pt) } != 0 {
            (pt.x, pt.y)
        } else {
            (0, 0)
        }
    }

    /// Returns `true` when this native host is actively delivering pen input (suppressing duplicate SDL3 pen events).
    #[must_use]
    pub fn is_consuming_pen_input(&self) -> bool {
        if !self.subclass_installed {
            return false;
        }
        let active_driver = decode_driver(self.shared.active_driver_code.load(Ordering::Acquire));
        active_driver == ActiveStylusDriver::Wintab
            || (active_driver == ActiveStylusDriver::WindowsInk
                && self.shared.ink_packets_seen.load(Ordering::Acquire))
    }

    /// Returns a snapshot of active driver capabilities and measured input rate for UI & diagnostics.
    #[must_use]
    pub fn runtime_info(&self) -> StylusRuntimeInfo {
        let ink_caps = self.shared.ink_caps_mask.load(Ordering::Relaxed);
        let synced_driver_code = self.shared.active_driver_code.load(Ordering::Acquire);
        let snap = self
            .shared
            .collector_snapshot
            .lock()
            .ok()
            .map(|g| g.clone())
            .unwrap_or_default();
        let (active_driver, fallback_reason) = if self.subclass_installed {
            (decode_driver(synced_driver_code), snap.fallback_reason)
        } else {
            (self.active_driver, self.fallback_reason.clone())
        };
        if active_driver == ActiveStylusDriver::Wintab {
            StylusRuntimeInfo {
                requested_pref: self.requested_pref,
                active_driver,
                wintab_dll_loaded: snap.wintab_dll_loaded,
                device_name: snap.device_name,
                max_pressure: snap.max_pressure,
                supports_tilt: snap.supports_tilt,
                supports_rotation: snap.supports_rotation,
                reported_rate_hz: snap.reported_rate_hz,
                measured_rate_hz: self.rate_estimator.hz(),
                ink_feedback_suppressed: self.prop_installed,
                fallback_reason,
            }
        } else {
            StylusRuntimeInfo {
                requested_pref: self.requested_pref,
                active_driver,
                wintab_dll_loaded: snap.wintab_dll_loaded,
                device_name: String::new(),
                max_pressure: if active_driver == ActiveStylusDriver::WindowsInk
                    && (ink_caps & INK_CAP_PRESSURE) != 0
                {
                    1024
                } else {
                    0
                },
                supports_tilt: active_driver == ActiveStylusDriver::WindowsInk
                    && (ink_caps & INK_CAP_TILT) != 0,
                supports_rotation: active_driver == ActiveStylusDriver::WindowsInk
                    && (ink_caps & INK_CAP_ROTATION) != 0,
                reported_rate_hz: 0,
                measured_rate_hz: self.rate_estimator.hz(),
                ink_feedback_suppressed: self.prop_installed,
                fallback_reason,
            }
        }
    }
}

impl Drop for WindowsTabletHost {
    fn drop(&mut self) {
        self.shared
            .collector_shutdown_requested
            .store(true, Ordering::Release);
        let _ = post_collector_cmd(&self.shared, CollectorCmd::Shutdown);
        let shutdown_ev =
            self.shared.collector_shutdown_event.load(Ordering::Acquire) as *mut c_void;
        if !shutdown_ev.is_null() {
            unsafe {
                let _ = SetEvent(shutdown_ev);
            }
        }
        if let Ok(mut guard) = self.shared.collector_cmd_tx.lock() {
            *guard = None;
        }
        if let Some(handle) = self.collector_thread.take() {
            let _ = handle.join();
        }
        let ev = self
            .shared
            .collector_shutdown_event
            .swap(0, Ordering::AcqRel) as *mut c_void;
        if !ev.is_null() {
            unsafe {
                let _ = CloseHandle(ev);
            }
        }

        if self.subclass_installed && !self.hwnd.is_null() {
            unsafe {
                let _ = RemoveWindowSubclass(self.hwnd, tablet_subclass_proc, SUBCLASS_ID);
                // Reclaim the extra Arc ref handed to `SetWindowSubclass`.
                let ptr = Arc::as_ptr(&self.shared);
                Arc::decrement_strong_count(ptr);
            }
            self.subclass_installed = false;
        }

        if self.prop_installed && !self.hwnd.is_null() {
            let prop_name = wide_null("MicrosoftTabletPenServiceProperty");
            unsafe {
                let _ = RemovePropW(self.hwnd, prop_name.as_ptr());
            }
            self.prop_installed = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use core::mem::offset_of;

    use super::*;

    #[test]
    fn wintab_and_win32_pointer_abi_sizes_match_c_headers() {
        assert_eq!(size_of::<WtAxis>(), 16);
        assert_eq!(size_of::<WtOrientation>(), 12);
        assert_eq!(size_of::<LogContextW>(), 212);
        assert_eq!(size_of::<WintabPacketBasic>(), 36);
        assert_eq!(size_of::<WintabPacketWithOrientation>(), 48);
        assert_eq!(offset_of!(WintabPacketWithOrientation, pk_x), 24);
        assert_eq!(offset_of!(WintabPacketWithOrientation, pk_y), 28);
        assert_eq!(
            offset_of!(WintabPacketWithOrientation, pk_normal_pressure),
            32
        );
        assert_eq!(offset_of!(WintabPacketWithOrientation, pk_orientation), 36);

        if cfg!(target_pointer_width = "64") {
            assert_eq!(size_of::<PointerInfo>(), 96);
            assert_eq!(size_of::<PointerPenInfo>(), 120);
            assert_eq!(size_of::<PointerDeviceInfo>(), 1080);
            assert_eq!(size_of::<WinMsg>(), 48);
            assert_eq!(offset_of!(PointerPenInfo, pressure), 104);
            assert_eq!(offset_of!(PointerPenInfo, tilt_x), 112);
            assert_eq!(offset_of!(PointerPenInfo, tilt_y), 116);
        }
    }

    #[test]
    fn validate_wintab_packet_layout_accepts_only_exact_layouts() {
        assert_eq!(
            validate_wintab_packet_layout(SAIER_WINTAB_PKTDATA_WITH_ORIENT),
            Some(WintabPacketLayout::WithOrientation)
        );
        assert_eq!(
            validate_wintab_packet_layout(SAIER_WINTAB_PKTDATA_BASIC),
            Some(WintabPacketLayout::Basic)
        );
        // Any stripped required field (e.g. PK_X or PK_CURSOR cleared by a buggy driver) must be rejected.
        assert_eq!(
            validate_wintab_packet_layout(SAIER_WINTAB_PKTDATA_WITH_ORIENT & !PK_CURSOR),
            None
        );
        assert_eq!(
            validate_wintab_packet_layout(SAIER_WINTAB_PKTDATA_BASIC | PK_STATUS),
            Some(WintabPacketLayout::Basic)
        );
        assert_eq!(
            validate_wintab_packet_layout(SAIER_WINTAB_PKTDATA_BASIC & !PK_TIME),
            None
        );
    }
}
