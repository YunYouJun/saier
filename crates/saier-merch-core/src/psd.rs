//! Layered Adobe Photoshop PSD v1 (`8BPS`) encoder with embedded DPI (`0x03ED`),
//! UTF-16BE Unicode layer names (`luni`), RGB/CMYK channels, and PackBits RLE compression.
//!
//! Mirrors `packages/print/src/psd.ts`.

use crate::cmyk::rgba_to_cmyk_bytes;
use crate::MerchCoreError;

/// One full-canvas layer stored inside an exported PSD archive.
pub struct PsdLayer<'a> {
    pub name: &'a str,
    pub rgba: &'a [u8],
    pub visible: bool,
}

fn packbits_encode_row(row: &[u8]) -> Vec<u8> {
    let n = row.len();
    let mut out = Vec::with_capacity(n + n / 64 + 4);
    let mut i = 0;
    while i < n {
        let mut run = 1usize;
        while i + run < n && run < 128 && row[i + run] == row[i] {
            run += 1;
        }
        if run >= 3 || (run == 2 && i + run == n) {
            out.push((257 - run) as u8);
            out.push(row[i]);
            i += run;
            continue;
        }
        let start = i;
        let mut lit = 0usize;
        while i < n && lit < 128 {
            if i + 2 < n && row[i] == row[i + 1] && row[i] == row[i + 2] {
                break;
            }
            i += 1;
            lit += 1;
        }
        out.push((lit - 1) as u8);
        out.extend_from_slice(&row[start..start + lit]);
    }
    out
}

fn encode_plane_rle(plane: &[u8], width: usize, height: usize) -> (Vec<u16>, Vec<u8>) {
    let mut lengths = Vec::with_capacity(height);
    let mut data = Vec::with_capacity(plane.len() / 2);
    for y in 0..height {
        let encoded = packbits_encode_row(&plane[y * width..(y + 1) * width]);
        lengths.push(encoded.len() as u16);
        data.extend_from_slice(&encoded);
    }
    (lengths, data)
}

fn extract_color_planes(
    rgba: &[u8],
    width: usize,
    height: usize,
    cmyk: bool,
    matte_white: bool,
) -> Vec<Vec<u8>> {
    let total = width * height;
    if cmyk {
        let sep = rgba_to_cmyk_bytes(rgba, width, height, matte_white);
        let mut c = vec![0u8; total];
        let mut m = vec![0u8; total];
        let mut y = vec![0u8; total];
        let mut k = vec![0u8; total];
        for i in 0..total {
            let o = i * 4;
            // Photoshop stores CMYK channels inverted (255 = 0% ink, 0 = 100% ink).
            c[i] = 255 - sep[o];
            m[i] = 255 - sep[o + 1];
            y[i] = 255 - sep[o + 2];
            k[i] = 255 - sep[o + 3];
        }
        return vec![c, m, y, k];
    }

    let mut r = vec![0u8; total];
    let mut g = vec![0u8; total];
    let mut b = vec![0u8; total];
    for i in 0..total {
        let o = i * 4;
        let a = rgba[o + 3];
        if matte_white && a < 255 {
            let af = f64::from(a) / 255.0;
            let inv = 1.0 - af;
            r[i] = (f64::from(rgba[o]) * af + 255.0 * inv).round() as u8;
            g[i] = (f64::from(rgba[o + 1]) * af + 255.0 * inv).round() as u8;
            b[i] = (f64::from(rgba[o + 2]) * af + 255.0 * inv).round() as u8;
        } else {
            r[i] = rgba[o];
            g[i] = rgba[o + 1];
            b[i] = rgba[o + 2];
        }
    }
    vec![r, g, b]
}

fn extract_alpha_plane(rgba: &[u8], width: usize, height: usize) -> Vec<u8> {
    let total = width * height;
    let mut a = vec![0u8; total];
    for i in 0..total {
        a[i] = rgba[i * 4 + 3];
    }
    a
}

fn build_resolution_info_block(dpi: f64) -> Vec<u8> {
    let fixed = (dpi * 65_536.0).round() as u32;
    let mut w = Vec::with_capacity(28);
    w.extend_from_slice(b"8BIM");
    w.extend_from_slice(&0x03EDu16.to_be_bytes());
    w.extend_from_slice(&0u16.to_be_bytes()); // empty pascal name padded to even
    w.extend_from_slice(&16u32.to_be_bytes());
    w.extend_from_slice(&fixed.to_be_bytes());
    w.extend_from_slice(&1u16.to_be_bytes()); // hResUnit: ppi
    w.extend_from_slice(&1u16.to_be_bytes()); // widthUnit: inch
    w.extend_from_slice(&fixed.to_be_bytes());
    w.extend_from_slice(&1u16.to_be_bytes()); // vResUnit: ppi
    w.extend_from_slice(&1u16.to_be_bytes()); // heightUnit: inch
    w
}

fn build_luni_block(name: &str) -> Vec<u8> {
    let utf16: Vec<u16> = name.encode_utf16().collect();
    let payload_len = 4 + utf16.len() * 2;
    let padded_len = if payload_len.is_multiple_of(4) {
        payload_len
    } else {
        payload_len + (4 - payload_len % 4)
    };
    let mut w = Vec::with_capacity(12 + padded_len);
    w.extend_from_slice(b"8BIMluni");
    w.extend_from_slice(&(padded_len as u32).to_be_bytes());
    w.extend_from_slice(&(utf16.len() as u32).to_be_bytes());
    for unit in utf16 {
        w.extend_from_slice(&unit.to_be_bytes());
    }
    w.resize(12 + padded_len, 0);
    w
}

fn encode_layer_extra(name: &str) -> Vec<u8> {
    let mut w = Vec::with_capacity(64 + name.len() * 2);
    w.extend_from_slice(&0u32.to_be_bytes()); // mask length
    w.extend_from_slice(&0u32.to_be_bytes()); // blending ranges length

    let ascii: Vec<u8> = name
        .chars()
        .map(|ch| if ch.is_ascii() { ch as u8 } else { b'?' })
        .take(255)
        .collect();
    w.push(ascii.len() as u8);
    w.extend_from_slice(&ascii);
    let pad = (4 - ((ascii.len() + 1) % 4)) % 4;
    w.extend(std::iter::repeat_n(0u8, pad));

    w.extend_from_slice(&build_luni_block(name));
    w
}

/// Encode a layered PSD v1 (`8BPS`) file with embedded DPI, Unicode layer names, and RGB/CMYK support.
pub fn export_layered_psd(
    width: u32,
    height: u32,
    dpi: f64,
    cmyk: bool,
    layers: &[PsdLayer<'_>],
    composite_rgba: &[u8],
) -> Result<Vec<u8>, MerchCoreError> {
    if width == 0 || height == 0 {
        return Err(MerchCoreError::InvalidInput(
            "PSD dimensions must be non-zero".to_owned(),
        ));
    }
    if layers.is_empty() {
        return Err(MerchCoreError::InvalidInput(
            "PSD requires at least one layer".to_owned(),
        ));
    }
    let w = width as usize;
    let h = height as usize;
    let expected = w
        .checked_mul(h)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| MerchCoreError::InvalidInput("PSD buffer overflow".to_owned()))?;
    if composite_rgba.len() < expected || layers.iter().any(|l| l.rgba.len() < expected) {
        return Err(MerchCoreError::InvalidInput(
            "PSD layer RGBA buffer too small".to_owned(),
        ));
    }

    let composite_channels: u16 = if cmyk { 4 } else { 3 };
    let channel_ids: &[i16] = if cmyk {
        &[-1, 0, 1, 2, 3]
    } else {
        &[-1, 0, 1, 2]
    };

    let mut out = Vec::with_capacity(expected.min(8 * 1024 * 1024));

    // Header (26 bytes)
    out.extend_from_slice(b"8BPS");
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&[0u8; 6]);
    out.extend_from_slice(&composite_channels.to_be_bytes());
    out.extend_from_slice(&height.to_be_bytes());
    out.extend_from_slice(&width.to_be_bytes());
    out.extend_from_slice(&8u16.to_be_bytes());
    out.extend_from_slice(&(if cmyk { 4u16 } else { 3u16 }).to_be_bytes());

    // Color mode data (empty)
    out.extend_from_slice(&0u32.to_be_bytes());

    // Image resources (ResolutionInfo)
    let res = build_resolution_info_block(dpi);
    out.extend_from_slice(&(res.len() as u32).to_be_bytes());
    out.extend_from_slice(&res);

    // Layer and mask info
    struct EncodedLayer {
        extra: Vec<u8>,
        visible: bool,
        channels: Vec<(i16, Vec<u16>, Vec<u8>, u32)>,
    }

    let mut encoded_layers = Vec::with_capacity(layers.len());
    for layer in layers {
        let mut planes = vec![extract_alpha_plane(layer.rgba, w, h)];
        planes.extend(extract_color_planes(layer.rgba, w, h, cmyk, false));
        let mut channels = Vec::with_capacity(planes.len());
        for (idx, plane) in planes.iter().enumerate() {
            let (lengths, data) = encode_plane_rle(plane, w, h);
            let byte_len = (2 + h * 2 + data.len()) as u32;
            channels.push((channel_ids[idx], lengths, data, byte_len));
        }
        encoded_layers.push(EncodedLayer {
            extra: encode_layer_extra(layer.name),
            visible: layer.visible,
            channels,
        });
    }

    let mut layer_info = Vec::new();
    layer_info.extend_from_slice(&(encoded_layers.len() as i16).to_be_bytes());
    for el in &encoded_layers {
        layer_info.extend_from_slice(&0i32.to_be_bytes()); // top
        layer_info.extend_from_slice(&0i32.to_be_bytes()); // left
        layer_info.extend_from_slice(&(height as i32).to_be_bytes()); // bottom
        layer_info.extend_from_slice(&(width as i32).to_be_bytes()); // right
        layer_info.extend_from_slice(&(el.channels.len() as u16).to_be_bytes());
        for (id, _, _, byte_len) in &el.channels {
            layer_info.extend_from_slice(&id.to_be_bytes());
            layer_info.extend_from_slice(&byte_len.to_be_bytes());
        }
        layer_info.extend_from_slice(b"8BIMnorm");
        layer_info.push(255); // opacity
        layer_info.push(0); // clipping
        layer_info.push(if el.visible { 0 } else { 0x02 }); // bit 1 = invisible
        layer_info.push(0); // filler
        layer_info.extend_from_slice(&(el.extra.len() as u32).to_be_bytes());
        layer_info.extend_from_slice(&el.extra);
    }

    for el in &encoded_layers {
        for (_, lengths, data, _) in &el.channels {
            layer_info.extend_from_slice(&1u16.to_be_bytes()); // PackBits RLE
            for len in lengths {
                layer_info.extend_from_slice(&len.to_be_bytes());
            }
            layer_info.extend_from_slice(data);
        }
    }

    if !layer_info.len().is_multiple_of(2) {
        layer_info.push(0);
    }

    let layer_mask_len = 4 + layer_info.len() + 4;
    out.extend_from_slice(&(layer_mask_len as u32).to_be_bytes());
    out.extend_from_slice(&(layer_info.len() as u32).to_be_bytes());
    out.extend_from_slice(&layer_info);
    out.extend_from_slice(&0u32.to_be_bytes()); // global mask info

    // Composite merged image data (matted over white)
    let comp_planes = extract_color_planes(composite_rgba, w, h, cmyk, true);
    let comp_rle: Vec<(Vec<u16>, Vec<u8>)> = comp_planes
        .iter()
        .map(|p| encode_plane_rle(p, w, h))
        .collect();
    out.extend_from_slice(&1u16.to_be_bytes());
    for (lengths, _) in &comp_rle {
        for len in lengths {
            out.extend_from_slice(&len.to_be_bytes());
        }
    }
    for (_, data) in &comp_rle {
        out.extend_from_slice(data);
    }

    Ok(out)
}
