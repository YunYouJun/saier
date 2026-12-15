//! Cross-platform OS clipboard codecs and zero-dependency Win32 `"PNG"` + `CF_DIBV5` I/O.
//!
//! Preserves full 8-bit straight sRGB alpha across Windows clipboard transfers with browsers,
//! QQ/WeChat, PureRef, Photoshop, Clip Studio Paint, and SAI2.

use std::sync::atomic::{AtomicUsize, Ordering};

use saier_scene::{f32_to_u16, linear_to_srgb_u8, srgb_u8_to_linear, u16_to_f32};

/// Normalize text from platform clipboards before character/byte offset calculations.
#[must_use]
pub fn normalize_clipboard_text(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

const MAX_CLIPBOARD_DIM: u32 = 16_384;
const MAX_CLIPBOARD_PIXELS: usize = 64_000_000;
const BI_RGB: u32 = 0;
const BI_BITFIELDS: u32 = 3;
const LCS_SRGB: u32 = 0x7352_4742;
const LCS_GM_IMAGES: u32 = 4;

static CLIPBOARD_OWNER_HWND: AtomicUsize = AtomicUsize::new(0);

/// Sets (or clears with `0`) the Win32 `HWND` used when publishing images to the system clipboard.
pub fn set_clipboard_owner_hwnd(hwnd: usize) {
    CLIPBOARD_OWNER_HWND.store(hwnd, Ordering::Relaxed);
}

/// Decoded straight sRGB RGBA8 image transferred to or from the OS clipboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OsClipboardImage {
    pub width: u32,
    pub height: u32,
    pub rgba8: Vec<u8>,
}

/// Unpremultiplies linear `u16` canvas pixels into packed straight sRGB `RGBA8` bytes.
#[must_use]
pub fn premul_linear_u16_to_straight_srgb_rgba8(pixels: &[[u16; 4]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pixels.len() * 4);
    for px in pixels {
        let a = u16_to_f32(px[3]).clamp(0.0, 1.0);
        if a <= 1e-4 {
            out.extend_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        let a8 = (a * 255.0).round().clamp(0.0, 255.0) as u8;
        if a8 == 0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        let r = linear_to_srgb_u8((u16_to_f32(px[0]) / a).clamp(0.0, 1.0));
        let g = linear_to_srgb_u8((u16_to_f32(px[1]) / a).clamp(0.0, 1.0));
        let b = linear_to_srgb_u8((u16_to_f32(px[2]) / a).clamp(0.0, 1.0));
        out.extend_from_slice(&[r, g, b, a8]);
    }
    out
}

/// Converts packed straight sRGB `RGBA8` bytes into premultiplied linear `u16` canvas pixels.
#[must_use]
pub fn straight_srgb_rgba8_to_premul_linear_u16(rgba8: &[u8]) -> Vec<[u16; 4]> {
    let mut out = Vec::with_capacity(rgba8.len() / 4);
    for px in rgba8.as_chunks::<4>().0 {
        let a = f32::from(px[3]) / 255.0;
        if a <= 1e-4 {
            out.push([0, 0, 0, 0]);
            continue;
        }
        let lr = srgb_u8_to_linear(px[0]) * a;
        let lg = srgb_u8_to_linear(px[1]) * a;
        let lb = srgb_u8_to_linear(px[2]) * a;
        out.push([
            f32_to_u16(lr),
            f32_to_u16(lg),
            f32_to_u16(lb),
            f32_to_u16(a),
        ]);
    }
    out
}

/// Encodes straight sRGB `RGBA8` pixels into a Windows `CF_DIBV5` (`BITMAPV5HEADER` + bottom-up BGRA) buffer.
pub fn encode_rgba8_to_dibv5(width: u32, height: u32, rgba8: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || width > MAX_CLIPBOARD_DIM || height > MAX_CLIPBOARD_DIM {
        return Err(format!(
            "invalid clipboard image dimensions {width}x{height}"
        ));
    }
    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .filter(|&n| n <= MAX_CLIPBOARD_PIXELS)
        .ok_or_else(|| "clipboard image exceeds pixel budget".to_owned())?;
    let expected_len = pixel_count
        .checked_mul(4)
        .ok_or_else(|| "clipboard image byte count overflow".to_owned())?;
    if rgba8.len() < expected_len {
        return Err("RGBA buffer shorter than declared dimensions".to_owned());
    }
    let image_size =
        u32::try_from(expected_len).map_err(|_| "CF_DIBV5 image size exceeds u32".to_owned())?;

    let mut out = vec![0u8; 124 + expected_len];
    out[0..4].copy_from_slice(&124u32.to_le_bytes()); // bV5Size
    out[4..8].copy_from_slice(&(width as i32).to_le_bytes()); // bV5Width
    out[8..12].copy_from_slice(&(height as i32).to_le_bytes()); // bV5Height (bottom-up)
    out[12..14].copy_from_slice(&1u16.to_le_bytes()); // bV5Planes
    out[14..16].copy_from_slice(&32u16.to_le_bytes()); // bV5BitCount
    out[16..20].copy_from_slice(&BI_BITFIELDS.to_le_bytes()); // bV5Compression
    out[20..24].copy_from_slice(&image_size.to_le_bytes()); // bV5SizeImage
    out[40..44].copy_from_slice(&0x00FF_0000u32.to_le_bytes()); // bV5RedMask
    out[44..48].copy_from_slice(&0x0000_FF00u32.to_le_bytes()); // bV5GreenMask
    out[48..52].copy_from_slice(&0x0000_00FFu32.to_le_bytes()); // bV5BlueMask
    out[52..56].copy_from_slice(&0xFF00_0000u32.to_le_bytes()); // bV5AlphaMask
    out[56..60].copy_from_slice(&LCS_SRGB.to_le_bytes()); // bV5CSType
    out[108..112].copy_from_slice(&LCS_GM_IMAGES.to_le_bytes()); // bV5Intent

    let row_bytes = (width as usize) * 4;
    let pixels_out = &mut out[124..];
    for y in 0..height as usize {
        let src_row = &rgba8[y * row_bytes..(y + 1) * row_bytes];
        let dst_y = (height as usize) - 1 - y;
        let dst_row = &mut pixels_out[dst_y * row_bytes..(dst_y + 1) * row_bytes];
        for (src_px, dst_px) in src_row
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
        {
            if src_px[3] == 0 {
                dst_px.copy_from_slice(&[0, 0, 0, 0]);
            } else {
                dst_px[0] = src_px[2]; // B
                dst_px[1] = src_px[1]; // G
                dst_px[2] = src_px[0]; // R
                dst_px[3] = src_px[3]; // A
            }
        }
    }

    Ok(out)
}

#[inline]
fn read_u16_le(bytes: &[u8], off: usize) -> Option<u16> {
    let slice = bytes.get(off..off + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

#[inline]
fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    let slice = bytes.get(off..off + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[inline]
fn read_i32_le(bytes: &[u8], off: usize) -> Option<i32> {
    let slice = bytes.get(off..off + 4)?;
    Some(i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[inline]
fn extract_masked_u8(word: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max_val = mask >> shift;
    let raw = (word & mask) >> shift;
    if max_val == 255 {
        raw as u8
    } else if max_val == 0 {
        0
    } else {
        ((u64::from(raw) * 255 + (u64::from(max_val) / 2)) / u64::from(max_val)) as u8
    }
}

/// Decodes `CF_DIB` or `CF_DIBV5` Windows clipboard bytes into straight sRGB `RGBA8`.
pub fn decode_dib_to_rgba8(bytes: &[u8]) -> Result<OsClipboardImage, String> {
    if bytes.len() < 40 {
        return Err("DIB buffer smaller than BITMAPINFOHEADER".to_owned());
    }
    let bi_size = read_u32_le(bytes, 0).ok_or_else(|| "missing biSize".to_owned())? as usize;
    if bi_size < 40 || bi_size > bytes.len() {
        return Err(format!("invalid DIB header size {bi_size}"));
    }
    let raw_w = read_i32_le(bytes, 4).ok_or_else(|| "missing biWidth".to_owned())?;
    let raw_h = read_i32_le(bytes, 8).ok_or_else(|| "missing biHeight".to_owned())?;
    let planes = read_u16_le(bytes, 12).ok_or_else(|| "missing biPlanes".to_owned())?;
    let bpp = read_u16_le(bytes, 14).ok_or_else(|| "missing biBitCount".to_owned())?;
    let compression = read_u32_le(bytes, 16).ok_or_else(|| "missing biCompression".to_owned())?;
    let clr_used = read_u32_le(bytes, 32).ok_or_else(|| "missing biClrUsed".to_owned())?;

    if planes != 1 || raw_w <= 0 || raw_h == 0 {
        return Err("unsupported DIB plane or sign dimensions".to_owned());
    }
    let width = raw_w as u32;
    let top_down = raw_h < 0;
    let height = raw_h.unsigned_abs();
    if width > MAX_CLIPBOARD_DIM || height > MAX_CLIPBOARD_DIM {
        return Err(format!("DIB dimensions {width}x{height} exceed cap"));
    }
    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .filter(|&n| n <= MAX_CLIPBOARD_PIXELS)
        .ok_or_else(|| "DIB pixel count overflow".to_owned())?;

    let palette_bytes = (clr_used as usize)
        .checked_mul(4)
        .ok_or_else(|| "DIB palette size overflow".to_owned())?;

    let (pixel_offset, r_mask, g_mask, b_mask, a_mask) = match (bpp, compression) {
        (32, BI_RGB) => {
            let off = bi_size
                .checked_add(palette_bytes)
                .ok_or_else(|| "DIB offset overflow".to_owned())?;
            let a_mask = if bi_size >= 56 {
                read_u32_le(bytes, 52).unwrap_or(0)
            } else {
                0
            };
            (off, 0x00FF_0000, 0x0000_FF00, 0x0000_00FF, a_mask)
        }
        (32, BI_BITFIELDS) => {
            if bi_size == 40 {
                let off = 52usize
                    .checked_add(palette_bytes)
                    .ok_or_else(|| "DIB offset overflow".to_owned())?;
                if bytes.len() < 52 {
                    return Err("DIB BI_BITFIELDS missing RGB masks".to_owned());
                }
                let r = read_u32_le(bytes, 40).unwrap_or(0x00FF_0000);
                let g = read_u32_le(bytes, 44).unwrap_or(0x0000_FF00);
                let b = read_u32_le(bytes, 48).unwrap_or(0x0000_00FF);
                (off, r, g, b, 0)
            } else {
                if bi_size < 52 {
                    return Err("unsupported DIB header size for BI_BITFIELDS".to_owned());
                }
                let off = bi_size
                    .checked_add(palette_bytes)
                    .ok_or_else(|| "DIB offset overflow".to_owned())?;
                let r = read_u32_le(bytes, 40).unwrap_or(0x00FF_0000);
                let g = read_u32_le(bytes, 44).unwrap_or(0x0000_FF00);
                let b = read_u32_le(bytes, 48).unwrap_or(0x0000_00FF);
                let a = if bi_size >= 56 {
                    read_u32_le(bytes, 52).unwrap_or(0)
                } else {
                    0
                };
                (off, r, g, b, a)
            }
        }
        (24, BI_RGB) => {
            let off = bi_size
                .checked_add(palette_bytes)
                .ok_or_else(|| "DIB offset overflow".to_owned())?;
            (off, 0, 0, 0, 0)
        }
        _ => {
            return Err(format!(
                "unsupported DIB format (bpp={bpp}, compression={compression})"
            ));
        }
    };

    let row_stride = ((width as usize) * usize::from(bpp)).div_ceil(32) * 4;
    let required_pixel_bytes = row_stride
        .checked_mul(height as usize)
        .ok_or_else(|| "DIB stride overflow".to_owned())?;
    if pixel_offset
        .checked_add(required_pixel_bytes)
        .is_none_or(|end| end > bytes.len())
    {
        return Err("DIB pixel payload truncated".to_owned());
    }

    let pixel_data = &bytes[pixel_offset..pixel_offset + required_pixel_bytes];
    let mut rgba8 = vec![0u8; pixel_count * 4];
    let dst_row_bytes = (width as usize) * 4;

    if bpp == 24 {
        for src_y in 0..height as usize {
            let dst_y = if top_down {
                src_y
            } else {
                (height as usize) - 1 - src_y
            };
            let src_row =
                &pixel_data[src_y * row_stride..src_y * row_stride + (width as usize) * 3];
            let dst_row = &mut rgba8[dst_y * dst_row_bytes..(dst_y + 1) * dst_row_bytes];
            for (bgr, dst) in src_row
                .as_chunks::<3>()
                .0
                .iter()
                .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
            {
                dst[0] = bgr[2];
                dst[1] = bgr[1];
                dst[2] = bgr[0];
                dst[3] = 255;
            }
        }
        return Ok(OsClipboardImage {
            width,
            height,
            rgba8,
        });
    }

    let rgb_union = r_mask | g_mask | b_mask;
    let implicit_alpha_mask = if a_mask != 0 {
        a_mask
    } else if (rgb_union & 0xFF00_0000) == 0 {
        0xFF00_0000
    } else {
        0
    };
    let mut any_non_zero_alpha = false;
    for src_y in 0..height as usize {
        let dst_y = if top_down {
            src_y
        } else {
            (height as usize) - 1 - src_y
        };
        let src_row = &pixel_data[src_y * row_stride..src_y * row_stride + dst_row_bytes];
        let dst_row = &mut rgba8[dst_y * dst_row_bytes..(dst_y + 1) * dst_row_bytes];
        for (src_px, dst_px) in src_row
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
        {
            let word = u32::from_le_bytes([src_px[0], src_px[1], src_px[2], src_px[3]]);
            let r = extract_masked_u8(word, r_mask);
            let g = extract_masked_u8(word, g_mask);
            let b = extract_masked_u8(word, b_mask);
            let a = if implicit_alpha_mask != 0 {
                extract_masked_u8(word, implicit_alpha_mask)
            } else {
                255
            };
            if a != 0 {
                any_non_zero_alpha = true;
            }
            dst_px[0] = r;
            dst_px[1] = g;
            dst_px[2] = b;
            dst_px[3] = a;
        }
    }

    // Standard 32-bit BI_RGB / BI_BITFIELDS without an explicit alpha mask often leaves byte 3 as 0x00.
    if a_mask == 0 && implicit_alpha_mask != 0 && !any_non_zero_alpha {
        for dst_px in rgba8.as_chunks_mut::<4>().0 {
            dst_px[3] = 255;
        }
    }

    Ok(OsClipboardImage {
        width,
        height,
        rgba8,
    })
}

/// Decodes a clipboard PNG payload with header dimension bounds checks and 16-bit -> 8-bit normalization.
pub fn decode_clipboard_png_rgba8(bytes: &[u8]) -> Result<OsClipboardImage, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(
        png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA,
    );
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("read clipboard PNG header failed: {e}"))?;
    let (width, height) = {
        let info = reader.info();
        (info.width, info.height)
    };
    if width == 0 || height == 0 || width > MAX_CLIPBOARD_DIM || height > MAX_CLIPBOARD_DIM {
        return Err(format!(
            "clipboard PNG dimensions {width}x{height} exceed cap"
        ));
    }
    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .filter(|&n| n <= MAX_CLIPBOARD_PIXELS)
        .ok_or_else(|| "clipboard PNG pixel count exceeds budget".to_owned())?;
    let buf_size = reader
        .output_buffer_size()
        .ok_or_else(|| "clipboard PNG output buffer size overflow".to_owned())?;
    if buf_size > MAX_CLIPBOARD_PIXELS.saturating_mul(8) {
        return Err("clipboard PNG decoded buffer exceeds limit".to_owned());
    }
    let mut buf = vec![0u8; buf_size];
    let frame = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("decode clipboard PNG frame failed: {e}"))?;
    if frame.bit_depth != png::BitDepth::Eight {
        return Err(format!(
            "unsupported clipboard PNG bit depth {:?} after normalization",
            frame.bit_depth
        ));
    }
    let raw = &buf[..frame.buffer_size()];
    let rgba8: Vec<u8> = match frame.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => raw
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[1], px[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => raw
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|px| [px[0], px[0], px[0], px[1]])
            .collect(),
        png::ColorType::Grayscale => raw.iter().flat_map(|&v| [v, v, v, 255]).collect(),
        other => return Err(format!("unsupported clipboard PNG color type {other:?}")),
    };
    if rgba8.len() != pixel_count * 4 {
        return Err("clipboard PNG decoded byte count mismatch".to_owned());
    }
    Ok(OsClipboardImage {
        width,
        height,
        rgba8,
    })
}

/// Returns the platform clipboard sequence counter when supported (`Windows`), else `None`.
#[must_use]
pub fn clipboard_sequence_number() -> Option<u32> {
    #[cfg(target_os = "windows")]
    {
        Some(windows_impl::sequence_number())
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

/// Returns `true` when the OS clipboard currently exposes a supported image format (`PNG`, `CF_DIBV5`, `CF_DIB`).
#[must_use]
pub fn has_clipboard_image() -> bool {
    #[cfg(target_os = "windows")]
    {
        windows_impl::has_image()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Writes an image onto the OS clipboard (`"PNG"` + `CF_DIBV5` on Windows) with full alpha preserved.
pub fn write_clipboard_image(img: &OsClipboardImage) -> Result<Option<u32>, String> {
    #[cfg(target_os = "windows")]
    {
        windows_impl::write_image(img).map(Some)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = img;
        Ok(None)
    }
}

/// Reads an image from the OS clipboard (`"PNG"` > `"image/png"` > `CF_DIBV5` > `CF_DIB` on Windows).
#[must_use]
pub fn read_clipboard_image() -> Option<OsClipboardImage> {
    #[cfg(target_os = "windows")]
    {
        windows_impl::read_image()
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

#[cfg(target_os = "windows")]
mod windows_impl {
    use core::ffi::c_void;
    use std::sync::atomic::Ordering;
    use std::sync::OnceLock;
    use std::time::Duration;

    use super::{
        decode_clipboard_png_rgba8, decode_dib_to_rgba8, encode_rgba8_to_dibv5, OsClipboardImage,
        CLIPBOARD_OWNER_HWND,
    };

    const CF_DIB: u32 = 8;
    const CF_DIBV5: u32 = 17;
    const GMEM_MOVEABLE: u32 = 0x0002;
    const HWND_MESSAGE: *mut c_void = -3isize as *mut c_void;

    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(hwnd_new_owner: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(u_format: u32, h_mem: *mut c_void) -> *mut c_void;
        fn GetClipboardData(u_format: u32) -> *mut c_void;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn RegisterClipboardFormatW(lpsz_format: *const u16) -> u32;
        fn GetClipboardSequenceNumber() -> u32;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            hwnd_parent: *mut c_void,
            h_menu: *mut c_void,
            h_instance: *mut c_void,
            lp_param: *mut c_void,
        ) -> *mut c_void;
        fn DestroyWindow(hwnd: *mut c_void) -> i32;
    }

    struct OwnedClipboardWindow(*mut c_void);

    impl OwnedClipboardWindow {
        fn create_message_only() -> Result<Self, String> {
            let class_w: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let title_w: Vec<u16> = "\0".encode_utf16().collect();
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    class_w.as_ptr(),
                    title_w.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                )
            };
            if hwnd.is_null() {
                Err("CreateWindowExW(HWND_MESSAGE) failed for clipboard owner".to_owned())
            } else {
                Ok(Self(hwnd))
            }
        }
    }

    impl Drop for OwnedClipboardWindow {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = DestroyWindow(self.0);
                }
            }
        }
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> *mut c_void;
        fn GlobalFree(h_mem: *mut c_void) -> *mut c_void;
        fn GlobalLock(h_mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(h_mem: *mut c_void) -> i32;
        fn GlobalSize(h_mem: *mut c_void) -> usize;
    }

    struct ClipboardGuard;

    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }

    fn png_format_id() -> u32 {
        static FMT: OnceLock<u32> = OnceLock::new();
        *FMT.get_or_init(|| {
            let wide: Vec<u16> = "PNG\0".encode_utf16().collect();
            unsafe { RegisterClipboardFormatW(wide.as_ptr()) }
        })
    }

    fn mime_png_format_id() -> u32 {
        static FMT: OnceLock<u32> = OnceLock::new();
        *FMT.get_or_init(|| {
            let wide: Vec<u16> = "image/png\0".encode_utf16().collect();
            unsafe { RegisterClipboardFormatW(wide.as_ptr()) }
        })
    }

    fn open_clipboard_with_retry(owner_hwnd: *mut c_void) -> Result<ClipboardGuard, String> {
        for attempt in 0..8 {
            if unsafe { OpenClipboard(owner_hwnd) } != 0 {
                return Ok(ClipboardGuard);
            }
            if attempt < 7 {
                std::thread::sleep(Duration::from_millis(12));
            }
        }
        Err("OpenClipboard failed after retries".to_owned())
    }

    fn alloc_hglobal_bytes(data: &[u8]) -> Result<*mut c_void, String> {
        unsafe {
            let hmem = GlobalAlloc(GMEM_MOVEABLE, data.len());
            if hmem.is_null() {
                return Err("GlobalAlloc failed for clipboard payload".to_owned());
            }
            let ptr = GlobalLock(hmem);
            if ptr.is_null() {
                let _ = GlobalFree(hmem);
                return Err("GlobalLock failed for clipboard payload".to_owned());
            }
            core::ptr::copy_nonoverlapping(data.as_ptr(), ptr.cast::<u8>(), data.len());
            let _ = GlobalUnlock(hmem);
            Ok(hmem)
        }
    }

    unsafe fn set_clipboard_bytes(format: u32, data: &[u8]) -> Result<(), String> {
        if format == 0 {
            return Err("invalid clipboard format ID 0".to_owned());
        }
        let hmem = alloc_hglobal_bytes(data)?;
        if SetClipboardData(format, hmem).is_null() {
            let _ = GlobalFree(hmem);
            return Err(format!("SetClipboardData({format}) failed"));
        }
        Ok(())
    }

    unsafe fn read_format_bytes(format: u32) -> Option<Vec<u8>> {
        if format == 0 || IsClipboardFormatAvailable(format) == 0 {
            return None;
        }
        let hmem = GetClipboardData(format);
        if hmem.is_null() {
            return None;
        }
        let size = GlobalSize(hmem);
        if size == 0 || size > 128 * 1024 * 1024 {
            return None;
        }
        let ptr = GlobalLock(hmem);
        if ptr.is_null() {
            return None;
        }
        let bytes = core::slice::from_raw_parts(ptr.cast::<u8>(), size).to_vec();
        let _ = GlobalUnlock(hmem);
        Some(bytes)
    }

    pub fn sequence_number() -> u32 {
        unsafe { GetClipboardSequenceNumber() }
    }

    pub fn has_image() -> bool {
        let png_fmt = png_format_id();
        let mime_png = mime_png_format_id();
        unsafe {
            (png_fmt != 0 && IsClipboardFormatAvailable(png_fmt) != 0)
                || (mime_png != 0 && IsClipboardFormatAvailable(mime_png) != 0)
                || IsClipboardFormatAvailable(CF_DIBV5) != 0
                || IsClipboardFormatAvailable(CF_DIB) != 0
        }
    }

    pub fn write_image(img: &OsClipboardImage) -> Result<u32, String> {
        let expected = (img.width as usize)
            .checked_mul(img.height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| "clipboard image byte size overflow".to_owned())?;
        if img.width == 0 || img.height == 0 || img.rgba8.len() < expected {
            return Err("invalid clipboard RGBA8 image".to_owned());
        }
        let rgba = &img.rgba8[..expected];
        let png_bytes = saier_storage::encode_rgba8_to_compact_png(rgba, img.width, img.height)
            .map_err(|e| e.to_string())?;
        let dibv5_bytes = encode_rgba8_to_dibv5(img.width, img.height, rgba)?;
        let png_fmt = png_format_id();

        let configured_owner = CLIPBOARD_OWNER_HWND.load(Ordering::Relaxed);
        let temp_owner: Option<OwnedClipboardWindow>;
        let owner_hwnd: *mut c_void = if configured_owner != 0 {
            temp_owner = None;
            configured_owner as *mut c_void
        } else {
            let owned = OwnedClipboardWindow::create_message_only()?;
            let ptr = owned.0;
            temp_owner = Some(owned);
            ptr
        };
        let _keep_owner_until_closed = temp_owner;

        let _guard = open_clipboard_with_retry(owner_hwnd)?;
        unsafe {
            if EmptyClipboard() == 0 {
                return Err("EmptyClipboard failed".to_owned());
            }
            if png_fmt != 0 {
                set_clipboard_bytes(png_fmt, &png_bytes)?;
            }
            set_clipboard_bytes(CF_DIBV5, &dibv5_bytes)?;
        }
        Ok(unsafe { GetClipboardSequenceNumber() })
    }

    pub fn read_image() -> Option<OsClipboardImage> {
        let png_fmt = png_format_id();
        let mime_png = mime_png_format_id();

        let candidates = {
            let _guard = open_clipboard_with_retry(core::ptr::null_mut()).ok()?;
            let mut list: Vec<(bool, Vec<u8>)> = Vec::new();
            unsafe {
                if let Some(bytes) = read_format_bytes(png_fmt) {
                    list.push((true, bytes));
                }
                if let Some(bytes) = read_format_bytes(mime_png) {
                    list.push((true, bytes));
                }
                if let Some(bytes) = read_format_bytes(CF_DIBV5) {
                    list.push((false, bytes));
                }
                if let Some(bytes) = read_format_bytes(CF_DIB) {
                    list.push((false, bytes));
                }
            }
            list
        };

        for (is_png, bytes) in candidates {
            let decoded = if is_png {
                decode_clipboard_png_rgba8(&bytes).ok()
            } else {
                decode_dib_to_rgba8(&bytes).ok()
            };
            if decoded.is_some() {
                return decoded;
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premul_linear_and_straight_srgb_roundtrip_preserves_partial_alpha() {
        let src_rgba = vec![
            0, 0, 0, 0, // transparent edge
            220, 64, 32, 64, // quarter alpha anti-aliased fringe
            30, 180, 240, 128, // half alpha
            250, 210, 40, 255, // solid
        ];
        let premul = straight_srgb_rgba8_to_premul_linear_u16(&src_rgba);
        assert_eq!(premul[0], [0, 0, 0, 0]);
        let dst_rgba = premul_linear_u16_to_straight_srgb_rgba8(&premul);
        assert_eq!(&dst_rgba[0..4], &[0, 0, 0, 0]);
        for i in (4..src_rgba.len()).step_by(4) {
            let dr = (i16::from(dst_rgba[i]) - i16::from(src_rgba[i])).abs();
            let dg = (i16::from(dst_rgba[i + 1]) - i16::from(src_rgba[i + 1])).abs();
            let db = (i16::from(dst_rgba[i + 2]) - i16::from(src_rgba[i + 2])).abs();
            let da = (i16::from(dst_rgba[i + 3]) - i16::from(src_rgba[i + 3])).abs();
            assert!(da <= 1, "alpha drift at pixel {}: {}", i / 4, da);
            assert!(
                dr <= 3 && dg <= 3 && db <= 3,
                "rgb drift at pixel {}: ({}, {}, {})",
                i / 4,
                dr,
                dg,
                db
            );
        }
    }

    #[test]
    fn dibv5_roundtrip_preserves_alpha_and_bottom_up_orientation() {
        let src = OsClipboardImage {
            width: 3,
            height: 2,
            rgba8: vec![
                // row 0 (top)
                255, 0, 0, 255, //
                0, 255, 0, 128, //
                0, 0, 0, 0, //
                // row 1 (bottom)
                0, 0, 255, 64, //
                200, 150, 50, 192, //
                255, 255, 255, 255,
            ],
        };
        let dibv5 = encode_rgba8_to_dibv5(src.width, src.height, &src.rgba8).unwrap();
        assert_eq!(u32::from_le_bytes(dibv5[0..4].try_into().unwrap()), 124);
        let decoded = decode_dib_to_rgba8(&dibv5).unwrap();
        assert_eq!(decoded, src);
    }

    #[test]
    fn dib_decoder_handles_top_down_bitfields_24bit_and_opaque_zero_alpha_32bit() {
        // 1) Top-down (negative height) 32-bit BI_RGB with all-zero alpha promotes alpha to 255.
        let mut dib_top_down = vec![0u8; 40 + 2 * 2 * 4];
        dib_top_down[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib_top_down[4..8].copy_from_slice(&2i32.to_le_bytes());
        dib_top_down[8..12].copy_from_slice(&(-2i32).to_le_bytes());
        dib_top_down[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib_top_down[14..16].copy_from_slice(&32u16.to_le_bytes());
        dib_top_down[40..44].copy_from_slice(&[10, 20, 30, 0]);
        dib_top_down[44..48].copy_from_slice(&[40, 50, 60, 0]);
        let decoded_top = decode_dib_to_rgba8(&dib_top_down).unwrap();
        assert_eq!(
            &decoded_top.rgba8[0..8],
            &[30, 20, 10, 255, 60, 50, 40, 255]
        );

        // 2) 40-byte BITMAPINFOHEADER + 12-byte BI_BITFIELDS masks (BGR565/BGRX8888 layout).
        let mut dib_bf40 = vec![0u8; 52 + 4];
        dib_bf40[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib_bf40[4..8].copy_from_slice(&1i32.to_le_bytes());
        dib_bf40[8..12].copy_from_slice(&1i32.to_le_bytes());
        dib_bf40[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib_bf40[14..16].copy_from_slice(&32u16.to_le_bytes());
        dib_bf40[16..20].copy_from_slice(&BI_BITFIELDS.to_le_bytes());
        dib_bf40[40..44].copy_from_slice(&0x00FF_0000u32.to_le_bytes());
        dib_bf40[44..48].copy_from_slice(&0x0000_FF00u32.to_le_bytes());
        dib_bf40[48..52].copy_from_slice(&0x0000_00FFu32.to_le_bytes());
        dib_bf40[52..56].copy_from_slice(&[55, 110, 220, 0]);
        let decoded_bf = decode_dib_to_rgba8(&dib_bf40).unwrap();
        assert_eq!(decoded_bf.rgba8, vec![220, 110, 55, 255]);

        // 3) 24-bit BI_RGB 1x1 row (3 bytes + 1 padding byte).
        let mut dib24 = vec![0u8; 40 + 4];
        dib24[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib24[4..8].copy_from_slice(&1i32.to_le_bytes());
        dib24[8..12].copy_from_slice(&1i32.to_le_bytes());
        dib24[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib24[14..16].copy_from_slice(&24u16.to_le_bytes());
        dib24[40..44].copy_from_slice(&[12, 34, 56, 0]);
        let decoded24 = decode_dib_to_rgba8(&dib24).unwrap();
        assert_eq!(decoded24.rgba8, vec![56, 34, 12, 255]);

        // 4) Malformed or oversized headers reject cleanly.
        assert!(decode_dib_to_rgba8(&[0u8; 16]).is_err());
        let mut oversized = vec![0u8; 40];
        oversized[0..4].copy_from_slice(&40u32.to_le_bytes());
        oversized[4..8].copy_from_slice(&50_000i32.to_le_bytes());
        oversized[8..12].copy_from_slice(&10i32.to_le_bytes());
        oversized[12..14].copy_from_slice(&1u16.to_le_bytes());
        oversized[14..16].copy_from_slice(&32u16.to_le_bytes());
        assert!(decode_dib_to_rgba8(&oversized).is_err());

        // 5) 10-bit RGB BI_BITFIELDS without an alpha mask uses top-byte color bits; must stay opaque.
        let mut dib_rgb10 = vec![0u8; 56 + 4];
        dib_rgb10[0..4].copy_from_slice(&56u32.to_le_bytes());
        dib_rgb10[4..8].copy_from_slice(&1i32.to_le_bytes());
        dib_rgb10[8..12].copy_from_slice(&1i32.to_le_bytes());
        dib_rgb10[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib_rgb10[14..16].copy_from_slice(&32u16.to_le_bytes());
        dib_rgb10[16..20].copy_from_slice(&BI_BITFIELDS.to_le_bytes());
        dib_rgb10[40..44].copy_from_slice(&0x3FF0_0000u32.to_le_bytes());
        dib_rgb10[44..48].copy_from_slice(&0x000F_FC00u32.to_le_bytes());
        dib_rgb10[48..52].copy_from_slice(&0x0000_03FFu32.to_le_bytes());
        dib_rgb10[52..56].copy_from_slice(&0u32.to_le_bytes());
        // Red = 512 (0x200 << 20 => 0x2000_0000, non-zero in high byte), Green = 0, Blue = 1023.
        dib_rgb10[56..60].copy_from_slice(&0x2000_03FFu32.to_le_bytes());
        let decoded_rgb10 = decode_dib_to_rgba8(&dib_rgb10).unwrap();
        assert_eq!(decoded_rgb10.rgba8[3], 255);
        assert_eq!(decoded_rgb10.rgba8[2], 255);
    }

    #[test]
    fn png_clipboard_decoder_strips_16bit_and_rejects_oversized_headers() {
        // 1) 16-bit RGBA PNG must strip down cleanly to RGBA8 without byte-splitting corruption.
        let mut png16 = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png16, 1, 1);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Sixteen);
            let mut w = enc.write_header().unwrap();
            let sample16 = [
                0x80u8, 0x00, // R ~ 128
                0x40, 0x00, // G ~ 64
                0xFF, 0xFF, // B = 255
                0x80, 0x00, // A ~ 128
            ];
            w.write_image_data(&sample16).unwrap();
        }
        let decoded = decode_clipboard_png_rgba8(&png16).unwrap();
        assert_eq!(decoded.width, 1);
        assert_eq!(decoded.height, 1);
        assert_eq!(decoded.rgba8.len(), 4);
        assert!((i16::from(decoded.rgba8[0]) - 128).abs() <= 1);
        assert!((i16::from(decoded.rgba8[1]) - 64).abs() <= 1);
        assert_eq!(decoded.rgba8[2], 255);
        assert!((i16::from(decoded.rgba8[3]) - 128).abs() <= 1);

        // 2) Oversized PNG header (> MAX_CLIPBOARD_DIM) rejects before pixel allocation.
        let mut fake_huge = Vec::new();
        {
            let enc = png::Encoder::new(&mut fake_huge, 20_000, 20_000);
            let _ = enc.write_header();
        }
        assert!(decode_clipboard_png_rgba8(&fake_huge).is_err());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_system_clipboard_png_and_dibv5_roundtrip_preserves_alpha() {
        let sample = OsClipboardImage {
            width: 2,
            height: 2,
            rgba8: vec![
                255, 32, 16, 255, //
                16, 220, 64, 96, //
                0, 0, 0, 0, //
                40, 80, 240, 180,
            ],
        };
        let seq = write_clipboard_image(&sample).expect("clipboard write must succeed");
        assert!(seq.is_some());
        assert!(has_clipboard_image());
        let read_back = read_clipboard_image().expect("clipboard image read back");
        assert_eq!(read_back, sample);
    }
}
