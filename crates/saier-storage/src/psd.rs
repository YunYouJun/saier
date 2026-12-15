use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use saier_command::{AuthorKind, DocumentStore, KernelCommand, NodeKind, TileDelta, TreeOp};
use saier_scene::{
    build_icc_profile_bytes, composite_roi_encoded_for_gamut, encoded_u8_to_linear_gamut,
    f32_to_u16, linear_to_encoded_u8_gamut, u16_to_f32, BlendMode, ColorGamut, ColorProfile,
    DocumentSnapshot, NodeContent, NodeId, ParsedIccProfile, RectU32, SceneNode, SemanticMeta,
    SemanticRole, TileBuffer, TileCoord, TileSource, TILE_SIZE,
};

use crate::error::StorageError;

const MAX_PSD_DIM: u32 = 30_000;
const MAX_PSD_CHANNEL_BYTES: usize = 128 * 1024 * 1024;
const MAX_PSD_DECODED_BYTES: usize = 512 * 1024 * 1024;
const MAX_PSD_MASK_TILE_ENTRIES: usize = 250_000;

fn validate_canvas(width: u32, height: u32) -> Result<(), StorageError> {
    if !(1..=MAX_PSD_DIM).contains(&width) || !(1..=MAX_PSD_DIM).contains(&height) {
        return Err(StorageError::InvalidFormat(
            "PSD v1 dimensions must be in 1..=30000".into(),
        ));
    }
    Ok(())
}

fn charge_channels(
    total: &mut usize,
    w: u32,
    h: u32,
    channels: usize,
) -> Result<usize, StorageError> {
    let plane = (w as usize)
        .checked_mul(h as usize)
        .filter(|&n| n <= MAX_PSD_CHANNEL_BYTES)
        .ok_or_else(|| StorageError::InvalidFormat("PSD channel exceeds byte budget".into()))?;
    *total = channels
        .checked_mul(plane)
        .and_then(|n| total.checked_add(n))
        .filter(|&n| n <= MAX_PSD_DECODED_BYTES)
        .ok_or_else(|| StorageError::InvalidFormat("PSD decoded byte budget exceeded".into()))?;
    Ok(plane)
}

fn psd_u16(n: usize) -> Result<u16, StorageError> {
    u16::try_from(n).map_err(|_| StorageError::InvalidFormat("PSD v1 count exceeds u16".into()))
}

fn psd_u32(n: usize) -> Result<u32, StorageError> {
    u32::try_from(n).map_err(|_| StorageError::InvalidFormat("PSD v1 length exceeds u32".into()))
}

const LSPF_LOCKED: u32 = 0x8000_0000 | 0x02 | 0x04;

/// Non-fatal lossy conversion warning detected while preparing a `.psd` export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PsdExportWarning {
    pub code: String,
    pub layer_name: String,
    pub message: String,
    pub hidden_child_count: usize,
}

/// Summary metrics returned after exporting a document to Adobe `.psd`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PsdExportStats {
    pub width: u32,
    pub height: u32,
    pub layer_count: usize,
    pub bytes_written: usize,
    pub warnings: Vec<PsdExportWarning>,
}

fn should_bake_effect_group(snapshot: &DocumentSnapshot, node: &SceneNode) -> bool {
    let has_group_fx = node.watercolor_fringe > 0.001
        || node.paper_texture.as_ref().is_some_and(|t| t.is_active());
    has_group_fx
        && node
            .children
            .iter()
            .any(|cid| snapshot.node(*cid).is_some())
}

/// Inspects `snapshot` for editable groups or features that must be flattened during PSD export.
#[must_use]
pub fn inspect_psd_export_warnings(snapshot: &DocumentSnapshot) -> Vec<PsdExportWarning> {
    fn count_descendants(
        snapshot: &DocumentSnapshot,
        children: &[NodeId],
        parent_hidden: bool,
    ) -> (usize, usize) {
        let mut total = 0usize;
        let mut hidden = 0usize;
        for &cid in children {
            let Some(child) = snapshot.node(cid) else {
                continue;
            };
            let is_hidden = parent_hidden || !child.visible;
            total += 1;
            if is_hidden {
                hidden += 1;
            }
            if !child.children.is_empty() {
                let (sub_total, sub_hidden) =
                    count_descendants(snapshot, &child.children, is_hidden);
                total += sub_total;
                hidden += sub_hidden;
            }
        }
        (total, hidden)
    }

    fn walk(snapshot: &DocumentSnapshot, id: NodeId, out: &mut Vec<PsdExportWarning>) {
        let Some(node) = snapshot.node(id) else {
            return;
        };
        if id == snapshot.root_id {
            for &cid in &node.children {
                walk(snapshot, cid, out);
            }
            return;
        }
        if matches!(node.content, NodeContent::Group) {
            if should_bake_effect_group(snapshot, node) {
                let (total_descendants, hidden_descendants) =
                    count_descendants(snapshot, &node.children, false);
                if total_descendants > 0 {
                    let message = if hidden_descendants > 0 {
                        format!(
                            "Group '{}' has watercolor fringe / paper texture and will be flattened into one raster layer on PSD export ({hidden_descendants} hidden descendant layer(s) omitted).",
                            node.name
                        )
                    } else {
                        format!(
                            "Group '{}' has watercolor fringe / paper texture and will be flattened into one raster layer on PSD export.",
                            node.name
                        )
                    };
                    out.push(PsdExportWarning {
                        code: "flattened_effect_group".to_owned(),
                        layer_name: node.name.clone(),
                        message,
                        hidden_child_count: hidden_descendants,
                    });
                }
                return;
            }
            for &cid in &node.children {
                walk(snapshot, cid, out);
            }
        }
    }

    let mut out = Vec::new();
    walk(snapshot, snapshot.root_id, &mut out);
    out
}

/// Exports `snapshot` to a standard Adobe PSD v1 (8-bit RGB+Alpha, layered + composite) file.
pub fn export_psd_to_path<T: TileSource + Sync>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    path: impl AsRef<Path>,
) -> Result<PsdExportStats, StorageError> {
    let bytes = encode_psd_bytes(snapshot, pool)?;
    std::fs::write(path, &bytes).map_err(StorageError::Compression)?;
    let layer_count = collect_psd_items(snapshot)
        .into_iter()
        .filter(|it| !matches!(it, PsdExportItem::GroupDivider))
        .count();
    let warnings = inspect_psd_export_warnings(snapshot);
    Ok(PsdExportStats {
        width: snapshot.canvas_size.0,
        height: snapshot.canvas_size.1,
        layer_count,
        bytes_written: bytes.len(),
        warnings,
    })
}

/// Encodes `snapshot` into an Adobe PSD v1 byte stream.
pub fn encode_psd_bytes<T: TileSource + Sync>(
    snapshot: &DocumentSnapshot,
    pool: &T,
) -> Result<Vec<u8>, StorageError> {
    let (width, height) = snapshot.canvas_size;
    validate_canvas(width, height)?;

    let items = collect_psd_items(snapshot);
    let layer_count = i16::try_from(items.len())
        .map_err(|_| StorageError::InvalidFormat("too many layers for PSD v1".to_owned()))?;

    let mut out = Vec::new();

    // 1. File Header (26 bytes)
    out.extend_from_slice(b"8BPS");
    push_u16(&mut out, 1); // version 1
    out.extend_from_slice(&[0u8; 6]); // reserved
    push_u16(&mut out, 4); // composite channels (R, G, B, A)
    push_u32(&mut out, height);
    push_u32(&mut out, width);
    push_u16(&mut out, 8); // bits per channel
    push_u16(&mut out, 3); // RGB color mode

    // 2. Color Mode Data Section
    push_u32(&mut out, 0);

    // 3. Image Resources Section (0x03ED ResolutionInfo + 0x040F ICC Profile)
    let doc_gamut = snapshot.color_profile.gamut();
    let icc_bytes = build_icc_profile_bytes(doc_gamut);
    let mut res_block = Vec::with_capacity(48 + icc_bytes.len());
    let dpi_fixed = psd_u32((snapshot.dpi.clamp(1.0, 2400.0) * 65536.0).round() as usize)?;
    res_block.extend_from_slice(b"8BIM");
    push_u16(&mut res_block, 0x03ED);
    res_block.extend_from_slice(&[0u8, 0u8]); // empty Pascal name (even)
    push_u32(&mut res_block, 16);
    push_u32(&mut res_block, dpi_fixed); // hRes (16.16)
    push_u16(&mut res_block, 1); // hResUnit = px/inch
    push_u16(&mut res_block, 2); // widthUnit = cm
    push_u32(&mut res_block, dpi_fixed); // vRes (16.16)
    push_u16(&mut res_block, 1); // vResUnit = px/inch
    push_u16(&mut res_block, 2); // heightUnit = cm
                                 // 0x040F: Embedded ICC Profile matching document gamut
    res_block.extend_from_slice(b"8BIM");
    push_u16(&mut res_block, 0x040F);
    res_block.extend_from_slice(&[0u8, 0u8]); // empty Pascal name (even)
    push_u32(&mut res_block, psd_u32(icc_bytes.len())?);
    res_block.extend_from_slice(&icc_bytes);
    if !icc_bytes.len().is_multiple_of(2) {
        res_block.push(0);
    }
    push_u32(&mut out, psd_u32(res_block.len())?);
    out.extend_from_slice(&res_block);

    // 4. Layer and Mask Information Section
    let mut layer_info = Vec::new();
    // A negative count marks the fourth merged channel as transparency.
    push_i16(&mut layer_info, -layer_count);

    let mut layer_channel_blobs: Vec<Vec<Vec<u8>>> = Vec::with_capacity(items.len());

    for item in &items {
        let (node_opt, lsct_type, name, blend_mode, opacity, clipping, flags) = match item {
            PsdExportItem::GroupDivider => (
                None,
                Some(3u32),
                "</Layer group>",
                BlendMode::Normal,
                1.0_f32,
                false,
                0u8,
            ),
            PsdExportItem::GroupHeader(node)
            | PsdExportItem::Leaf(node)
            | PsdExportItem::BakedGroup(node) => {
                let flags = u8::from(node.lock_alpha) | (u8::from(!node.visible) << 1);
                let blend = match item {
                    PsdExportItem::BakedGroup(_) if node.blend_mode == BlendMode::PassThrough => {
                        BlendMode::Normal
                    }
                    _ => node.blend_mode,
                };
                (
                    Some(*node),
                    matches!(item, PsdExportItem::GroupHeader(_)).then_some(1u32),
                    node.name.as_str(),
                    blend,
                    node.opacity,
                    node.clipping_mask,
                    flags,
                )
            }
        };

        let mut ch_ids: Vec<i16> = vec![-1, 0, 1, 2];
        let (bounds, mut ch_blobs) = match item {
            PsdExportItem::Leaf(node) | PsdExportItem::BakedGroup(node) => {
                let (roi, planes) = if matches!(item, PsdExportItem::BakedGroup(_))
                    || !node.transform.is_identity()
                {
                    extract_rendered_argb_planes(snapshot, node, pool, width, height, doc_gamut)
                } else {
                    extract_layer_argb_planes(node, pool, width, height, doc_gamut)
                };
                let bounds = tight_bounds(&planes[0], roi, 0);
                let blobs = planes
                    .iter()
                    .map(|plane| encode_packbits_plane(plane, roi, bounds))
                    .collect::<Result<Vec<_>, _>>()?;
                (bounds, blobs)
            }
            _ => (EMPTY_RECT, vec![vec![0, 0]; 4]),
        };
        let mask = if let Some((node, tiles)) =
            node_opt.and_then(|node| node.mask_tiles.as_ref().map(|tiles| (node, tiles)))
        {
            let roi = tile_bounds(tiles.keys(), width, height, 0);
            let plane = extract_mask_plane(node, pool, roi);
            // Missing tiles are black. Count them without materializing the full canvas.
            let mut black = width as usize * height as usize - plane.len();
            let mut white = 0;
            for &v in &plane {
                black += usize::from(v == 0);
                white += usize::from(v == 255);
            }
            let default = if white > black { 255 } else { 0 };
            let canvas = RectU32::new(0, 0, width, height);
            let (roi, plane) = if default == 255 && roi != canvas {
                (canvas, extract_mask_plane(node, pool, canvas))
            } else {
                (roi, plane)
            };
            let rect = tight_bounds(&plane, roi, default);
            ch_ids.push(-2);
            ch_blobs.push(encode_packbits_plane(&plane, roi, rect)?);
            Some((rect, default, node.mask_enabled))
        } else {
            None
        };

        push_rect(&mut layer_info, bounds);
        push_u16(&mut layer_info, psd_u16(ch_ids.len())?);

        for (idx, ch_id) in ch_ids.iter().enumerate() {
            let chan_len = psd_u32(ch_blobs[idx].len())?;
            push_i16(&mut layer_info, *ch_id);
            push_u32(&mut layer_info, chan_len);
        }
        layer_channel_blobs.push(ch_blobs);

        layer_info.extend_from_slice(b"8BIM");
        layer_info.extend_from_slice(&blend_mode_to_psd(blend_mode));
        layer_info.push((opacity.clamp(0.0, 1.0) * 255.0).round() as u8);
        layer_info.push(u8::from(clipping));
        layer_info.push(flags);
        layer_info.push(0); // filler

        // Extra Data
        let mut extra = Vec::new();
        if let Some((rect, default, mask_enabled)) = mask {
            push_u32(&mut extra, 20);
            push_rect(&mut extra, rect);
            extra.push(default);
            extra.push(if mask_enabled { 0x00 } else { 0x02 }); // flags (bit 1 = disabled)
            extra.extend_from_slice(&[0u8; 2]);
        } else {
            push_u32(&mut extra, 0); // layer mask data length
        }
        push_u32(&mut extra, 0); // layer blending ranges length

        // Pascal string padded to 4-byte multiple
        let raw_name = name.as_bytes();
        let pascal_len = raw_name.len().min(255);
        extra.push(pascal_len as u8);
        extra.extend_from_slice(&raw_name[..pascal_len]);
        let unpadded = 1 + pascal_len;
        let pad = (4 - (unpadded % 4)) % 4;
        extra.extend(std::iter::repeat_n(0u8, pad));

        // Additional Layer Info: Unicode layer name ('luni') so CJK names survive intact
        let utf16: Vec<u16> = name.encode_utf16().collect();
        let mut luni = Vec::with_capacity(4 + utf16.len() * 2 + 2);
        push_u32(&mut luni, psd_u32(utf16.len())?);
        for cu in &utf16 {
            push_u16(&mut luni, *cu);
        }
        while luni.len() % 4 != 0 {
            luni.push(0);
        }
        extra.extend_from_slice(b"8BIM");
        extra.extend_from_slice(b"luni");
        push_u32(&mut extra, psd_u32(luni.len())?);
        extra.extend_from_slice(&luni);

        if let Some(div_type) = lsct_type {
            extra.extend_from_slice(b"8BIM");
            extra.extend_from_slice(b"lsct");
            push_u32(&mut extra, if div_type == 1 { 12 } else { 4 });
            push_u32(&mut extra, div_type);
            if div_type == 1 {
                extra.extend_from_slice(b"8BIM");
                extra.extend_from_slice(&blend_mode_to_psd(blend_mode));
            }
        }
        if let Some(node) = node_opt {
            let lspf = u32::from(node.lock_alpha) | if node.locked { LSPF_LOCKED } else { 0 };
            if lspf != 0 {
                extra.extend_from_slice(b"8BIMlspf");
                push_u32(&mut extra, 4);
                push_u32(&mut extra, lspf);
            }
        }

        push_u32(&mut layer_info, psd_u32(extra.len())?);
        layer_info.extend_from_slice(&extra);
    }

    // Channel image data for each layer in exact record order.
    for blobs in &layer_channel_blobs {
        for blob in blobs {
            layer_info.extend_from_slice(blob);
        }
    }

    while layer_info.len() % 4 != 0 {
        layer_info.push(0);
    }

    let mut layer_mask_section = Vec::with_capacity(4 + layer_info.len() + 4);
    push_u32(&mut layer_mask_section, psd_u32(layer_info.len())?);
    layer_mask_section.extend_from_slice(&layer_info);
    push_u32(&mut layer_mask_section, 0); // global layer mask info

    push_u32(&mut out, psd_u32(layer_mask_section.len())?);
    out.extend_from_slice(&layer_mask_section);

    // 5. Merged Composite Image Data (PackBits RLE planar R, G, B, A)
    let flat = composite_roi_encoded_for_gamut(
        snapshot,
        pool,
        RectU32::new(0, 0, width, height),
        doc_gamut,
    );
    push_u16(&mut out, 1); // PackBits RLE
    let rows = height as usize;
    let w = width as usize;
    let mut comp_counts = Vec::with_capacity(rows * 4 * 2);
    let mut comp_data = Vec::new();
    let mut row_buf = Vec::with_capacity(w);
    for ch in 0..4usize {
        for y in 0..rows {
            row_buf.clear();
            let row_start = y * w;
            for x in 0..w {
                row_buf.push(flat[(row_start + x) * 4 + ch]);
            }
            let encoded = encode_packbits_row(&row_buf);
            push_u16(&mut comp_counts, psd_u16(encoded.len())?);
            comp_data.extend_from_slice(&encoded);
        }
    }
    out.extend_from_slice(&comp_counts);
    out.extend_from_slice(&comp_data);

    Ok(out)
}

/// Imports an Adobe `.psd` file (8-bit RGB, raw, PackBits RLE or ZIP) into a fresh [`DocumentStore`].
pub fn import_psd_from_path(path: impl AsRef<Path>) -> Result<DocumentStore, StorageError> {
    let bytes = std::fs::read(path).map_err(StorageError::Compression)?;
    decode_psd_bytes(&bytes)
}

/// Decodes an Adobe `.psd` byte slice into a fresh [`DocumentStore`].
pub fn decode_psd_bytes(bytes: &[u8]) -> Result<DocumentStore, StorageError> {
    let mut r = Cursor::new(bytes);
    let sig = r.read_bytes(4)?;
    if sig != b"8BPS" {
        return Err(StorageError::InvalidFormat(
            "not an 8BPS PSD file".to_owned(),
        ));
    }
    let version = r.read_u16()?;
    if version != 1 {
        return Err(StorageError::InvalidFormat(format!(
            "unsupported PSD version {version}"
        )));
    }
    r.skip(6)?; // reserved
    let total_channels = r.read_u16()?;
    let height = r.read_u32()?;
    let width = r.read_u32()?;
    let depth = r.read_u16()?;
    let color_mode = r.read_u16()?;

    validate_canvas(width, height)?;
    if depth != 8 || color_mode != 3 {
        return Err(StorageError::InvalidFormat(format!(
            "only 8-bit RGB PSD is supported (got depth={depth}, mode={color_mode})"
        )));
    }

    let color_mode_len = r.read_u32()? as usize;
    r.skip(color_mode_len)?;

    let resources_len = r.read_u32()? as usize;
    let resources_end = (r.pos + resources_len).min(bytes.len());
    let mut has_alpha_identifier = false;
    let mut parsed_dpi: Option<f32> = None;
    let mut parsed_icc: Option<ParsedIccProfile> = None;
    while r.pos + 12 <= resources_end {
        let sig = r.read_bytes(4)?;
        if sig != b"8BIM" {
            break;
        }
        let res_id = r.read_u16()?;
        let name_len = usize::from(r.read_bytes(1)?[0]);
        r.skip(name_len)?;
        if (1 + name_len) % 2 != 0 && r.pos < resources_end {
            r.skip(1)?;
        }
        let data_len = r.read_u32()? as usize;
        let data_start = r.pos;
        if res_id == 0x03ED && data_len >= 16 && r.pos + 16 <= resources_end {
            let h_res_fixed = r.read_u32()?;
            let _h_res_unit = r.read_u16()?;
            let dpi = (h_res_fixed as f32) / 65536.0;
            if dpi.is_finite() && dpi >= 1.0 {
                parsed_dpi = Some(dpi.clamp(1.0, 2400.0));
            }
        } else if res_id == 0x041D
            && data_len >= 4
            && data_len <= resources_end.saturating_sub(data_start)
        {
            // Each complete u32 identifies a saved channel, including identifier zero.
            // Names (0x0415) alone do not declare an identifier.
            has_alpha_identifier = true;
        } else if res_id == 0x040F && data_len >= 132 && data_start + data_len <= resources_end {
            let icc_slice = r.read_bytes(data_len)?;
            if parsed_icc.is_none() {
                parsed_icc = ParsedIccProfile::parse(icc_slice);
            }
        }
        r.pos = (data_start + data_len + (data_len % 2)).min(resources_end);
    }
    r.pos = resources_end;

    let layer_section_len = r.read_u32()? as usize;
    let layer_section_end = r.pos + layer_section_len;

    let mut total_decoded_bytes = 0;
    let mut raw_count = 0;
    let mut imported_layers = Vec::new();
    if layer_section_len >= 4 {
        let layer_info_len = r.read_u32()? as usize;
        if layer_info_len >= 2 {
            let layer_info_end = r.pos + layer_info_len;
            raw_count = r.read_i16()?;
            let layer_count = raw_count.unsigned_abs() as usize;

            let mut specs = Vec::with_capacity(layer_count);
            for _ in 0..layer_count {
                let top = r.read_i32()?;
                let left = r.read_i32()?;
                let bottom = r.read_i32()?;
                let right = r.read_i32()?;
                let ch_count = r.read_u16()? as usize;
                let mut ch_info = Vec::with_capacity(ch_count);
                for _ in 0..ch_count {
                    let id = r.read_i16()?;
                    let data_len = r.read_u32()? as usize;
                    ch_info.push((id, data_len));
                }
                let blend_sig = r.read_bytes(4)?;
                if blend_sig != b"8BIM" {
                    return Err(StorageError::InvalidFormat(
                        "invalid layer blend signature".to_owned(),
                    ));
                }
                let blend_key = r.read_key()?;
                let opacity = f32::from(r.read_u8()?) / 255.0;
                let clipping = r.read_u8()? != 0;
                let flags = r.read_u8()?;
                let _filler = r.read_u8()?;
                let extra_len = r.read_u32()? as usize;
                let extra_end = r.pos + extra_len;

                let mask_len = r.read_u32()? as usize;
                let mut mask_rect = None;
                let mut mask_enabled = true;
                let mut mask_default_color = 0;
                let mut mask_relative = false;
                let mut mask_inverted = false;
                if mask_len >= 20 {
                    let m_top = r.read_i32()?;
                    let m_left = r.read_i32()?;
                    let m_bottom = r.read_i32()?;
                    let m_right = r.read_i32()?;
                    mask_default_color = r.read_u8()?;
                    let m_flags = r.read_u8()?;
                    let _m_pad = r.read_bytes(2)?;
                    mask_rect = Some((m_top, m_left, m_bottom, m_right));
                    mask_relative = m_flags & 1 != 0;
                    mask_inverted = m_flags & 4 != 0;
                    mask_enabled = (m_flags & 0x02) == 0;
                    if mask_len > 20 {
                        r.skip(mask_len - 20)?;
                    }
                } else {
                    r.skip(mask_len)?;
                }
                let ranges_len = r.read_u32()? as usize;
                r.skip(ranges_len)?;

                let pascal_len = usize::from(r.read_u8()?);
                let pascal_bytes = r.read_bytes(pascal_len)?;
                let mut layer_name = String::from_utf8_lossy(pascal_bytes).into_owned();
                let unpadded = 1 + pascal_len;
                let pad = (4 - (unpadded % 4)) % 4;
                r.skip(pad)?;

                let mut lsct_type = None;
                let mut lsct_blend_mode = None;
                let mut lspf = 0;
                while r.pos + 12 <= extra_end {
                    let tag_sig = r.read_bytes(4)?;
                    let tag_key = r.read_bytes(4)?;
                    let blk_len = r.read_u32()? as usize;
                    let blk_padded = blk_len + (blk_len % 2);
                    if r.pos + blk_len > extra_end {
                        break;
                    }
                    let mut block = Cursor::new(r.read_bytes(blk_len)?);
                    if blk_padded > blk_len && r.pos < extra_end {
                        r.skip(1)?;
                    }
                    if !matches!(tag_sig, b"8BIM" | b"8B64") || blk_len < 4 {
                        continue;
                    }
                    match tag_key {
                        b"luni" => {
                            let len = block.read_u32()? as usize;
                            if len > 0 && len <= (blk_len - 4) / 2 {
                                let utf16 = (0..len)
                                    .map(|_| block.read_u16())
                                    .collect::<Result<Vec<_>, _>>()?;
                                if let Ok(decoded) = String::from_utf16(&utf16) {
                                    layer_name = decoded;
                                }
                            }
                        }
                        b"lsct" | b"lsdk" => {
                            lsct_type = Some(block.read_u32()?);
                            if blk_len >= 12 && block.read_bytes(4)? == b"8BIM" {
                                lsct_blend_mode = Some(psd_to_blend_mode(block.read_key()?));
                            }
                        }
                        b"lspf" => lspf = block.read_u32()?,
                        _ => {}
                    }
                }
                r.pos = extra_end;

                specs.push(ParsedLayerSpec {
                    name: layer_name,
                    top,
                    left,
                    bottom,
                    right,
                    ch_info,
                    blend_mode: lsct_blend_mode
                        .filter(|_| matches!(lsct_type, Some(1 | 2)))
                        .unwrap_or_else(|| psd_to_blend_mode(blend_key)),
                    opacity,
                    clipping,
                    lock_alpha: flags & 1 != 0 || lspf & 1 != 0,
                    locked: lspf & LSPF_LOCKED != 0,
                    visible: (flags & 0x02) == 0,
                    lsct_type,
                    mask_rect,
                    mask_relative,
                    mask_default_color,
                    mask_inverted,
                    mask_enabled,
                });
            }

            for spec in specs {
                let lw = spec.right.saturating_sub(spec.left).max(0) as u32;
                let lh = spec.bottom.saturating_sub(spec.top).max(0) as u32;
                let (mw, mh) = spec.mask_rect.map_or((0, 0), |(mt, ml, mb, mr)| {
                    (
                        mr.saturating_sub(ml).max(0) as u32,
                        mb.saturating_sub(mt).max(0) as u32,
                    )
                });
                let mut ch_a: Option<Vec<u8>> = None;
                let mut ch_r: Option<Vec<u8>> = None;
                let mut ch_g: Option<Vec<u8>> = None;
                let mut ch_b: Option<Vec<u8>> = None;
                let mut ch_mask: Option<Vec<u8>> = None;

                for (ch_id, data_len) in &spec.ch_info {
                    let ch_end = r
                        .pos
                        .checked_add(*data_len)
                        .filter(|&end| end <= layer_info_end && end <= bytes.len())
                        .ok_or_else(|| {
                            StorageError::InvalidFormat("truncated PSD layer channel".into())
                        })?;
                    if !matches!(*ch_id, -2..=2) {
                        r.pos = ch_end;
                        continue;
                    }
                    let (cw, ch) = if *ch_id == -2 { (mw, mh) } else { (lw, lh) };
                    if *data_len >= 2 && cw > 0 && ch > 0 {
                        let comp = r.read_u16()?;
                        let payload = r.read_bytes(data_len - 2)?;
                        let expected = charge_channels(&mut total_decoded_bytes, cw, ch, 1)?;
                        let decoded = decode_channel(comp, payload, cw, ch, expected)?;
                        match ch_id {
                            -2 => ch_mask = Some(decoded),
                            -1 => ch_a = Some(decoded),
                            0 => ch_r = Some(decoded),
                            1 => ch_g = Some(decoded),
                            2 => ch_b = Some(decoded),
                            _ => {}
                        }
                    } else {
                        r.pos = ch_end;
                    }
                }

                imported_layers.push((spec, lw, lh, ch_a, ch_r, ch_g, ch_b, ch_mask));
            }
        }
    }

    r.pos = layer_section_end.min(bytes.len());

    let imported_gamut = parsed_icc.as_ref().map_or(ColorGamut::Srgb, |icc| {
        icc.classify_gamut().unwrap_or(ColorGamut::DisplayP3)
    });
    let mut store = DocumentStore::new(
        width,
        height,
        ColorProfile::LinearRgba16 {
            gamut: imported_gamut,
        },
    );

    if imported_layers.is_empty() && r.pos + 2 <= bytes.len() {
        // Fallback: import flattened composite image data into one layer.
        let comp = r.read_u16()?;
        let chans = usize::from(total_channels.max(3));
        let remaining = &bytes[r.pos..];
        let plane_len = charge_channels(&mut total_decoded_bytes, width, height, chans)?;
        let decoded = decode_composite_channels(comp, remaining, width, height, chans, plane_len)?;
        let mut planes = decoded.chunks_exact(plane_len);
        let (red, green, blue) = (planes.next(), planes.next(), planes.next());
        let alpha = if raw_count < 0 || !has_alpha_identifier {
            planes.next()
        } else {
            None
        };
        let tiles = planes_to_tile_map(
            width,
            height,
            0,
            0,
            width,
            height,
            alpha,
            red,
            green,
            blue,
            parsed_icc.as_ref(),
            imported_gamut,
        );
        let nid = store.alloc_node_id();
        let mut deltas = Vec::new();
        for (coord, buf) in tiles {
            if let Some(tid) = store.pool_mut().insert(buf) {
                deltas.push(TileDelta {
                    coord,
                    before: None,
                    after: Some(tid),
                });
            }
        }
        let mut cmds = vec![KernelCommand::MutateSceneTree(TreeOp::CreateNode {
            id: nid,
            parent: NodeId(0),
            index: None,
            name: "PSD 背景".to_owned(),
            kind: NodeKind::Raster,
            semantic: SemanticMeta {
                role: SemanticRole::Background,
                ..Default::default()
            },
        })];
        if !deltas.is_empty() {
            cmds.push(KernelCommand::PatchRasterTiles {
                layer_id: nid,
                deltas,
                source_meta: None,
            });
        }
        if let Some(dpi) = parsed_dpi {
            cmds.push(KernelCommand::SetCanvasDpi { dpi });
        }
        let _ = store.commit(
            "main",
            "导入 PSD 合并图像",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "导入 PSD".to_owned(),
                author: AuthorKind::Human,
                commands: cmds,
            },
        );
        return Ok(store);
    }

    let mut stack: Vec<Vec<PsdImportedNode>> = vec![Vec::new()];
    for (spec, lw, lh, ch_a, ch_r, ch_g, ch_b, ch_mask) in imported_layers {
        match spec.lsct_type {
            Some(3) => {
                stack.push(Vec::new());
            }
            Some(1 | 2) => {
                if stack.len() > 1 {
                    let children = stack.pop().unwrap_or_default();
                    let grp = PsdImportedNode::Group {
                        spec,
                        ch_mask,
                        children,
                    };
                    if let Some(parent_vec) = stack.last_mut() {
                        parent_vec.push(grp);
                    }
                }
            }
            _ => {
                if let Some(parent_vec) = stack.last_mut() {
                    parent_vec.push(PsdImportedNode::Leaf {
                        spec,
                        lw,
                        lh,
                        ch_a,
                        ch_r,
                        ch_g,
                        ch_b,
                        ch_mask,
                    });
                }
            }
        }
    }
    while stack.len() > 1 {
        let orphan_children = stack.pop().unwrap_or_default();
        if let Some(parent_vec) = stack.last_mut() {
            parent_vec.extend(orphan_children);
        }
    }
    let root_nodes = stack.pop().unwrap_or_default();

    let mut tx_cmds = Vec::new();
    let mut mask_entries_left = MAX_PSD_MASK_TILE_ENTRIES;
    emit_psd_imported_nodes(
        &root_nodes,
        NodeId(0),
        width,
        height,
        parsed_icc.as_ref(),
        imported_gamut,
        &mut store,
        &mut tx_cmds,
        &mut mask_entries_left,
    )?;

    if let Some(dpi) = parsed_dpi {
        tx_cmds.push(KernelCommand::SetCanvasDpi { dpi });
    }
    if !tx_cmds.is_empty() {
        let _ = store.commit(
            "main",
            "导入 PSD 多图层",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "导入 PSD".to_owned(),
                author: AuthorKind::Human,
                commands: tx_cmds,
            },
        );
    }

    Ok(store)
}

enum PsdExportItem<'a> {
    GroupDivider,
    GroupHeader(&'a SceneNode),
    Leaf(&'a SceneNode),
    BakedGroup(&'a SceneNode),
}

enum PsdImportedNode {
    Group {
        spec: ParsedLayerSpec,
        ch_mask: Option<Vec<u8>>,
        children: Vec<PsdImportedNode>,
    },
    Leaf {
        spec: ParsedLayerSpec,
        lw: u32,
        lh: u32,
        ch_a: Option<Vec<u8>>,
        ch_r: Option<Vec<u8>>,
        ch_g: Option<Vec<u8>>,
        ch_b: Option<Vec<u8>>,
        ch_mask: Option<Vec<u8>>,
    },
}

struct ParsedLayerSpec {
    name: String,
    top: i32,
    left: i32,
    bottom: i32,
    right: i32,
    ch_info: Vec<(i16, usize)>,
    blend_mode: BlendMode,
    opacity: f32,
    clipping: bool,
    lock_alpha: bool,
    visible: bool,
    lsct_type: Option<u32>,
    mask_rect: Option<(i32, i32, i32, i32)>,
    mask_enabled: bool,
    mask_default_color: u8,
    mask_inverted: bool,
    mask_relative: bool,
    locked: bool,
}

#[allow(clippy::too_many_arguments)]
fn emit_psd_imported_nodes(
    nodes: &[PsdImportedNode],
    parent: NodeId,
    width: u32,
    height: u32,
    parsed_icc: Option<&ParsedIccProfile>,
    dst_gamut: ColorGamut,
    store: &mut DocumentStore,
    tx_cmds: &mut Vec<KernelCommand>,
    mask_entries_left: &mut usize,
) -> Result<(), StorageError> {
    for node in nodes {
        match node {
            PsdImportedNode::Group {
                spec,
                ch_mask,
                children,
            } => {
                let gid = store.alloc_node_id();
                tx_cmds.push(KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                    id: gid,
                    parent,
                    index: None,
                    name: if spec.name.is_empty() {
                        "图层组".to_owned()
                    } else {
                        spec.name.clone()
                    },
                    kind: NodeKind::Group,
                    semantic: SemanticMeta::default(),
                }));
                tx_cmds.push(KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                    node_id: gid,
                    patch: saier_command::NodePropsPatch {
                        visible: Some(spec.visible),
                        opacity: Some(spec.opacity),
                        blend_mode: Some(spec.blend_mode),
                        clipping_mask: Some(spec.clipping),
                        lock_alpha: Some(spec.lock_alpha),
                        locked: Some(spec.locked),
                        ..Default::default()
                    },
                }));
                if let Some(cmd) = import_mask(
                    spec,
                    ch_mask.as_deref(),
                    gid,
                    width,
                    height,
                    store,
                    mask_entries_left,
                )? {
                    tx_cmds.push(cmd);
                }
                emit_psd_imported_nodes(
                    children,
                    gid,
                    width,
                    height,
                    parsed_icc,
                    dst_gamut,
                    store,
                    tx_cmds,
                    mask_entries_left,
                )?;
            }
            PsdImportedNode::Leaf {
                spec,
                lw,
                lh,
                ch_a,
                ch_r,
                ch_g,
                ch_b,
                ch_mask,
            } => {
                let nid = store.alloc_node_id();
                let tiles = planes_to_tile_map(
                    width,
                    height,
                    spec.left,
                    spec.top,
                    *lw,
                    *lh,
                    ch_a.as_deref(),
                    ch_r.as_deref(),
                    ch_g.as_deref(),
                    ch_b.as_deref(),
                    parsed_icc,
                    dst_gamut,
                );
                let mut deltas = Vec::new();
                for (coord, buf) in tiles {
                    if let Some(tid) = store.pool_mut().insert(buf) {
                        deltas.push(TileDelta {
                            coord,
                            before: None,
                            after: Some(tid),
                        });
                    }
                }
                tx_cmds.push(KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                    id: nid,
                    parent,
                    index: None,
                    name: if spec.name.is_empty() {
                        "PSD 图层".to_owned()
                    } else {
                        spec.name.clone()
                    },
                    kind: NodeKind::Raster,
                    semantic: SemanticMeta::default(),
                }));
                tx_cmds.push(KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                    node_id: nid,
                    patch: saier_command::NodePropsPatch {
                        visible: Some(spec.visible),
                        opacity: Some(spec.opacity),
                        blend_mode: Some(spec.blend_mode),
                        clipping_mask: Some(spec.clipping),
                        lock_alpha: Some(spec.lock_alpha),
                        locked: Some(spec.locked),
                        ..Default::default()
                    },
                }));
                if !deltas.is_empty() {
                    tx_cmds.push(KernelCommand::PatchRasterTiles {
                        layer_id: nid,
                        deltas,
                        source_meta: None,
                    });
                }
                if let Some(cmd) = import_mask(
                    spec,
                    ch_mask.as_deref(),
                    nid,
                    width,
                    height,
                    store,
                    mask_entries_left,
                )? {
                    tx_cmds.push(cmd);
                }
            }
        }
    }
    Ok(())
}

fn collect_psd_items(snapshot: &DocumentSnapshot) -> Vec<PsdExportItem<'_>> {
    fn walk<'a>(snapshot: &'a DocumentSnapshot, id: NodeId, out: &mut Vec<PsdExportItem<'a>>) {
        let Some(node) = snapshot.node(id) else {
            return;
        };
        if id == snapshot.root_id {
            for &cid in &node.children {
                walk(snapshot, cid, out);
            }
            return;
        }
        match node.content {
            NodeContent::Group => {
                if should_bake_effect_group(snapshot, node) {
                    out.push(PsdExportItem::BakedGroup(node));
                } else {
                    out.push(PsdExportItem::GroupDivider);
                    for &cid in &node.children {
                        walk(snapshot, cid, out);
                    }
                    out.push(PsdExportItem::GroupHeader(node));
                }
            }
            NodeContent::Raster { .. } | NodeContent::Vector { .. } | NodeContent::Text { .. } => {
                out.push(PsdExportItem::Leaf(node));
            }
            NodeContent::Adjustment(_) | NodeContent::Ruler(_) => {}
        }
    }
    let mut out = Vec::new();
    walk(snapshot, snapshot.root_id, &mut out);
    out
}

const EMPTY_RECT: RectU32 = RectU32::new(0, 0, 0, 0);

fn push_rect(out: &mut Vec<u8>, rect: RectU32) {
    for value in [rect.y, rect.x, rect.y + rect.height, rect.x + rect.width] {
        push_i32(out, value as i32);
    }
}

fn fringe_margin(node: &SceneNode) -> u32 {
    if node.watercolor_fringe > 0.001 {
        saier_scene::clamp_watercolor_fringe_radius(node.watercolor_fringe_radius).ceil() as u32
    } else {
        0
    }
}

fn tile_bounds<'a>(
    coords: impl Iterator<Item = &'a TileCoord>,
    width: u32,
    height: u32,
    margin: u32,
) -> RectU32 {
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    for coord in coords {
        let (x, y) = coord.pixel_origin();
        if x < 0 || y < 0 || x as u32 >= width || y as u32 >= height {
            continue;
        }
        left = left.min(x as u32);
        top = top.min(y as u32);
        right = right.max((x as u32 + TILE_SIZE).min(width));
        bottom = bottom.max((y as u32 + TILE_SIZE).min(height));
    }
    if right == 0 {
        return EMPTY_RECT;
    }
    RectU32::new(left, top, right - left, bottom - top).with_pixel_margin(margin, (width, height))
}

fn tight_bounds(plane: &[u8], roi: RectU32, default: u8) -> RectU32 {
    let (mut left, mut top, mut right, mut bottom) = (roi.width, roi.height, 0, 0);
    for (y, row) in plane.chunks(roi.width.max(1) as usize).enumerate() {
        if let Some(first) = row.iter().position(|&v| v != default) {
            let last = row.iter().rposition(|&v| v != default).unwrap();
            left = left.min(first as u32);
            right = right.max(last as u32 + 1);
            top = top.min(y as u32);
            bottom = y as u32 + 1;
        }
    }
    if right == 0 {
        return EMPTY_RECT;
    }
    RectU32::new(roi.x + left, roi.y + top, right - left, bottom - top)
}

fn extract_mask_plane<T: TileSource>(node: &SceneNode, pool: &T, roi: RectU32) -> Vec<u8> {
    let mut plane = vec![0u8; roi.width as usize * roi.height as usize];
    let Some(mask_tiles) = &node.mask_tiles else {
        return plane;
    };
    for (&coord, &tid) in mask_tiles.iter() {
        let Some(tile) = pool.get_tile(tid) else {
            continue;
        };
        let (ox, oy) = coord.pixel_origin();
        let x0 = ox.max(roi.x as i32);
        let y0 = oy.max(roi.y as i32);
        let x1 = (ox + TILE_SIZE as i32).min((roi.x + roi.width) as i32);
        let y1 = (oy + TILE_SIZE as i32).min((roi.y + roi.height) as i32);
        for doc_y in y0..y1 {
            let ly = (doc_y - oy) as u32;
            let row = (doc_y as u32 - roi.y) as usize * roi.width as usize;
            for doc_x in x0..x1 {
                let lx = (doc_x - ox) as u32;
                let a = u16_to_f32(tile.get_pixel(lx, ly)[3]).clamp(0.0, 1.0);
                plane[row + (doc_x as u32 - roi.x) as usize] = (a * 255.0).round() as u8;
            }
        }
    }
    plane
}

fn import_mask(
    spec: &ParsedLayerSpec,
    plane: Option<&[u8]>,
    node_id: NodeId,
    width: u32,
    height: u32,
    store: &mut DocumentStore,
    mask_entries_left: &mut usize,
) -> Result<Option<KernelCommand>, StorageError> {
    let Some((top, left, bottom, right)) = spec.mask_rect else {
        return Ok(None);
    };
    let offset = |v: i32, origin: i32| {
        v.checked_add(if spec.mask_relative { origin } else { 0 })
            .ok_or_else(|| StorageError::InvalidFormat("PSD mask coordinate overflow".into()))
    };
    let (left, right) = (offset(left, spec.left)?, offset(right, spec.left)?);
    let (top, bottom) = (offset(top, spec.top)?, offset(bottom, spec.top)?);
    let convert = |v: u8| if spec.mask_inverted { 255 - v } else { v };
    let outside = convert(spec.mask_default_color);
    let base = [u16::from(outside) * 257; 4];
    let new_tile = || {
        let mut tile = TileBuffer::new_empty();
        if outside != 0 {
            tile.as_pixels_mut().fill(base);
        }
        tile
    };
    let mut shared = None;
    let mut fill = Vec::new();
    let x0 = left.max(0) as u32;
    let y0 = top.max(0) as u32;
    let x1 = (right.max(0) as u32).min(width);
    let y1 = (bottom.max(0) as u32).min(height);
    let tile_range = |start: u32, end: u32, size: u32| {
        if outside == 0 {
            start / TILE_SIZE..end.div_ceil(TILE_SIZE)
        } else {
            0..size.div_ceil(TILE_SIZE)
        }
    };
    let stride = right.saturating_sub(left).max(0) as usize;
    let xs = tile_range(x0, x1, width);
    let ys = tile_range(y0, y1, height);
    *mask_entries_left = xs
        .len()
        .checked_mul(ys.len())
        .and_then(|n| mask_entries_left.checked_sub(n))
        .ok_or_else(|| StorageError::InvalidFormat("PSD mask tile entry budget exceeded".into()))?;
    for ty in ys {
        for tx in xs.clone() {
            let (ox, oy) = (tx * TILE_SIZE, ty * TILE_SIZE);
            let mut changed = None;
            if let Some(bytes) = plane {
                for y in oy.max(y0)..(oy + TILE_SIZE).min(y1) {
                    let row = (y as i32 - top) as usize * stride;
                    for x in ox.max(x0)..(ox + TILE_SIZE).min(x1) {
                        let value = convert(bytes[row + (x as i32 - left) as usize]);
                        if value != outside {
                            changed.get_or_insert_with(new_tile).set_pixel(
                                x - ox,
                                y - oy,
                                [u16::from(value) * 257; 4],
                            );
                        }
                    }
                }
            }
            // An untouched reveal-all tile only needs one pool entry, even at canvas edges.
            let tid = if let Some(tile) = changed {
                store.pool_mut().insert(tile)
            } else if outside != 0 {
                *shared.get_or_insert_with(|| store.pool_mut().insert(new_tile()))
            } else {
                None
            };
            if let Some(id) = tid {
                fill.push((
                    TileCoord {
                        x: tx as i32,
                        y: ty as i32,
                    },
                    id,
                ));
            }
        }
    }
    Ok(Some(KernelCommand::MutateSceneTree(TreeOp::SetLayerMask {
        node_id,
        enabled: spec.mask_enabled,
        clear_mask: false,
        init_fill_tiles: Some(fill),
    })))
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn write_psd_argb_pixel(
    a_plane: &mut [u8],
    r_plane: &mut [u8],
    g_plane: &mut [u8],
    b_plane: &mut [u8],
    idx: usize,
    doc_x: i32,
    doc_y: i32,
    px: [f32; 4],
    opacity_scale: f32,
    active_tex: Option<&saier_scene::LayerPaperTexture>,
    gamut: ColorGamut,
) {
    let eff_alpha = px[3].clamp(0.0, 1.0);
    if eff_alpha <= 1e-6 || opacity_scale <= 1e-6 {
        return;
    }
    let raw_alpha = (eff_alpha / opacity_scale).clamp(0.0, 1.0);
    let out_alpha = if let Some(tex) = active_tex {
        (raw_alpha * saier_scene::sample_layer_paper_texture_factor(doc_x, doc_y, tex))
            .clamp(0.0, 1.0)
    } else {
        raw_alpha
    };
    a_plane[idx] = (out_alpha * 255.0).round() as u8;
    r_plane[idx] = linear_to_encoded_u8_gamut(px[0] / eff_alpha, gamut);
    g_plane[idx] = linear_to_encoded_u8_gamut(px[1] / eff_alpha, gamut);
    b_plane[idx] = linear_to_encoded_u8_gamut(px[2] / eff_alpha, gamut);
}

fn collect_subtree_tile_coords(
    snapshot: &DocumentSnapshot,
    id: NodeId,
    coords: &mut std::collections::BTreeSet<TileCoord>,
    full_scan: &mut bool,
) {
    let Some(node) = snapshot.node(id) else {
        return;
    };
    if !node.transform.is_identity() || matches!(node.content, NodeContent::Adjustment(_)) {
        *full_scan = true;
        return;
    }
    if let Some(tiles) = node.tiles() {
        coords.extend(tiles.keys().copied());
    }
    for &cid in &node.children {
        collect_subtree_tile_coords(snapshot, cid, coords, full_scan);
        if *full_scan {
            return;
        }
    }
}

fn extract_rendered_argb_planes<T: TileSource>(
    snapshot: &DocumentSnapshot,
    node: &SceneNode,
    pool: &T,
    width: u32,
    height: u32,
    gamut: ColorGamut,
) -> (RectU32, [Vec<u8>; 4]) {
    let mut leaf_coords = std::collections::BTreeSet::new();
    let mut full_scan = false;
    collect_subtree_tile_coords(snapshot, node.id, &mut leaf_coords, &mut full_scan);
    let margin = fringe_margin(node);
    let roi = if full_scan {
        RectU32::new(0, 0, width, height)
    } else {
        tile_bounds(leaf_coords.iter(), width, height, margin)
    };
    if roi == EMPTY_RECT {
        return (roi, Default::default());
    }
    let px_count = roi.width as usize * roi.height as usize;
    let [mut a_plane, mut r_plane, mut g_plane, mut b_plane] =
        std::array::from_fn(|_| vec![0u8; px_count]);
    // Group fringe depends on the effective opacity. Preserve it during rendering
    // and undo the scale before writing alpha. Transformed leaves render at unity.
    let opacity = node.opacity.clamp(0.0, 1.0);
    let unit_node = (!matches!(node.content, NodeContent::Group) || opacity <= 1e-6).then(|| {
        let mut cloned = node.clone();
        cloned.opacity = 1.0;
        cloned
    });
    let render_node = unit_node.as_ref().unwrap_or(node);
    let opacity_scale = render_node.opacity.clamp(0.0, 1.0);

    let grid_w = width.div_ceil(TILE_SIZE) as i32;
    let grid_h = height.div_ceil(TILE_SIZE) as i32;
    let mut render_coords = std::collections::BTreeSet::new();
    if full_scan {
        for ty in 0..grid_h {
            for tx in 0..grid_w {
                render_coords.insert(TileCoord { x: tx, y: ty });
            }
        }
    } else {
        let pad_tiles = margin.div_ceil(TILE_SIZE) as i32;
        for coord in leaf_coords {
            for dy in -pad_tiles..=pad_tiles {
                for dx in -pad_tiles..=pad_tiles {
                    let tx = coord.x + dx;
                    let ty = coord.y + dy;
                    if (0..grid_w).contains(&tx) && (0..grid_h).contains(&ty) {
                        render_coords.insert(TileCoord { x: tx, y: ty });
                    }
                }
            }
        }
    }

    for coord in render_coords {
        let (ox, oy) = coord.pixel_origin();
        let x0 = (ox as u32).max(roi.x);
        let y0 = (oy as u32).max(roi.y);
        let x1 = (ox as u32 + TILE_SIZE).min(roi.x + roi.width);
        let y1 = (oy as u32 + TILE_SIZE).min(roi.y + roi.height);
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        let tile_roi = RectU32::new(x0, y0, x1 - x0, y1 - y0);
        let buf =
            saier_scene::composite_node_linear_unmasked_roi(snapshot, pool, render_node, tile_roi);
        for ry in 0..tile_roi.height {
            let doc_y = tile_roi.y + ry;
            let src_row = (ry as usize) * (tile_roi.width as usize);
            let dst_row = (doc_y - roi.y) as usize * roi.width as usize;
            for rx in 0..tile_roi.width {
                let doc_x = tile_roi.x + rx;
                write_psd_argb_pixel(
                    &mut a_plane,
                    &mut r_plane,
                    &mut g_plane,
                    &mut b_plane,
                    dst_row + (doc_x - roi.x) as usize,
                    doc_x as i32,
                    doc_y as i32,
                    buf[src_row + (rx as usize)],
                    opacity_scale,
                    None,
                    gamut,
                );
            }
        }
    }

    (roi, [a_plane, r_plane, g_plane, b_plane])
}

fn extract_layer_argb_planes<T: TileSource>(
    node: &SceneNode,
    pool: &T,
    width: u32,
    height: u32,
    gamut: ColorGamut,
) -> (RectU32, [Vec<u8>; 4]) {
    let Some(tiles) = node.tiles() else {
        return (EMPTY_RECT, Default::default());
    };
    let roi = tile_bounds(tiles.keys(), width, height, fringe_margin(node));
    if roi == EMPTY_RECT {
        return (roi, Default::default());
    }
    let px_count = roi.width as usize * roi.height as usize;
    let [mut a_plane, mut r_plane, mut g_plane, mut b_plane] =
        std::array::from_fn(|_| vec![0u8; px_count]);
    let active_tex = node.paper_texture.as_ref().filter(|t| t.is_active());
    let opacity = node.opacity.clamp(0.0, 1.0);

    if node.watercolor_fringe > 0.001 {
        let bake_opacity = if opacity > 1e-6 { opacity } else { 1.0 };
        let fringe = node.watercolor_fringe.clamp(0.0, 1.0);
        let fringe_radius =
            saier_scene::clamp_watercolor_fringe_radius(node.watercolor_fringe_radius);
        let margin = fringe_radius.ceil() as u32;
        let mut lin_buf: Vec<[f32; 4]> = Vec::new();
        for (&coord, &tid) in tiles.iter() {
            if pool.get_tile(tid).is_none() {
                continue;
            }
            let (ox, oy) = coord.pixel_origin();
            let x0 = ox.max(0) as u32;
            let y0 = oy.max(0) as u32;
            let x1 = (ox + TILE_SIZE as i32).min(width as i32).max(0) as u32;
            let y1 = (oy + TILE_SIZE as i32).min(height as i32).max(0) as u32;
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            let tile_roi = RectU32::new(x0, y0, x1 - x0, y1 - y0);
            let sample_roi = tile_roi.with_pixel_margin(margin, (width, height));
            let stride = sample_roi.width as usize;
            let sample_len = stride * (sample_roi.height as usize);
            lin_buf.clear();
            lin_buf.resize(sample_len, [0.0_f32; 4]);

            let tx0 = (sample_roi.x as i32).div_euclid(TILE_SIZE as i32);
            let ty0 = (sample_roi.y as i32).div_euclid(TILE_SIZE as i32);
            let tx1 = ((sample_roi.x + sample_roi.width - 1) as i32).div_euclid(TILE_SIZE as i32);
            let ty1 = ((sample_roi.y + sample_roi.height - 1) as i32).div_euclid(TILE_SIZE as i32);
            for sty in ty0..=ty1 {
                for stx in tx0..=tx1 {
                    let s_coord = TileCoord { x: stx, y: sty };
                    let Some(&s_tid) = tiles.get(&s_coord) else {
                        continue;
                    };
                    let Some(s_tile) = pool.get_tile(s_tid) else {
                        continue;
                    };
                    let (sox, soy) = s_coord.pixel_origin();
                    let sx0 = sox.max(sample_roi.x as i32);
                    let sy0 = soy.max(sample_roi.y as i32);
                    let sx1 =
                        (sox + TILE_SIZE as i32).min((sample_roi.x + sample_roi.width) as i32);
                    let sy1 =
                        (soy + TILE_SIZE as i32).min((sample_roi.y + sample_roi.height) as i32);
                    for doc_y in sy0..sy1 {
                        let ly = (doc_y - soy) as u32;
                        let row = ((doc_y as u32 - sample_roi.y) as usize) * stride;
                        for doc_x in sx0..sx1 {
                            let lx = (doc_x - sox) as u32;
                            let px = s_tile.get_pixel(lx, ly);
                            let idx = row + (doc_x as u32 - sample_roi.x) as usize;
                            lin_buf[idx] = [
                                u16_to_f32(px[0]) * bake_opacity,
                                u16_to_f32(px[1]) * bake_opacity,
                                u16_to_f32(px[2]) * bake_opacity,
                                u16_to_f32(px[3]) * bake_opacity,
                            ];
                        }
                    }
                }
            }
            saier_scene::apply_watercolor_fringe_to_linear_buffer(
                &mut lin_buf,
                sample_roi,
                tile_roi,
                fringe,
                fringe_radius,
            );
            for ry in 0..tile_roi.height {
                let doc_y = tile_roi.y + ry;
                let src_row = (ry as usize) * (tile_roi.width as usize);
                let dst_row = (doc_y - roi.y) as usize * roi.width as usize;
                for rx in 0..tile_roi.width {
                    let doc_x = tile_roi.x + rx;
                    write_psd_argb_pixel(
                        &mut a_plane,
                        &mut r_plane,
                        &mut g_plane,
                        &mut b_plane,
                        dst_row + (doc_x - roi.x) as usize,
                        doc_x as i32,
                        doc_y as i32,
                        lin_buf[src_row + (rx as usize)],
                        bake_opacity,
                        active_tex,
                        gamut,
                    );
                }
            }
        }
        return (roi, [a_plane, r_plane, g_plane, b_plane]);
    }

    for (&coord, &tid) in tiles.iter() {
        let Some(tile) = pool.get_tile(tid) else {
            continue;
        };
        let (ox, oy) = coord.pixel_origin();
        if ox < 0 || oy < 0 || ox as u32 >= width || oy as u32 >= height {
            continue;
        }
        let x0 = ox;
        let y0 = oy;
        let x1 = (ox + TILE_SIZE as i32).min(width as i32);
        let y1 = (oy + TILE_SIZE as i32).min(height as i32);
        for doc_y in y0..y1 {
            let ly = (doc_y - oy) as u32;
            let row = (doc_y as u32 - roi.y) as usize * roi.width as usize;
            for doc_x in x0..x1 {
                let lx = (doc_x - ox) as u32;
                let px = tile.get_pixel(lx, ly);
                write_psd_argb_pixel(
                    &mut a_plane,
                    &mut r_plane,
                    &mut g_plane,
                    &mut b_plane,
                    row + (doc_x as u32 - roi.x) as usize,
                    doc_x,
                    doc_y,
                    [
                        u16_to_f32(px[0]),
                        u16_to_f32(px[1]),
                        u16_to_f32(px[2]),
                        u16_to_f32(px[3]),
                    ],
                    1.0,
                    active_tex,
                    gamut,
                );
            }
        }
    }

    (roi, [a_plane, r_plane, g_plane, b_plane])
}

#[allow(clippy::too_many_arguments)]
fn planes_to_tile_map(
    canvas_w: u32,
    canvas_h: u32,
    left: i32,
    top: i32,
    lw: u32,
    lh: u32,
    ch_a: Option<&[u8]>,
    ch_r: Option<&[u8]>,
    ch_g: Option<&[u8]>,
    ch_b: Option<&[u8]>,
    parsed_icc: Option<&ParsedIccProfile>,
    dst_gamut: ColorGamut,
) -> HashMap<TileCoord, TileBuffer> {
    let mut map: HashMap<TileCoord, TileBuffer> = HashMap::new();
    if lw == 0 || lh == 0 {
        return map;
    }

    let prepared_icc = parsed_icc.map(|icc| icc.prepare_transform(dst_gamut));
    let x0 = left.max(0);
    let y0 = top.max(0);
    let x1 = left.saturating_add(lw as i32).min(canvas_w as i32);
    let y1 = top.saturating_add(lh as i32).min(canvas_h as i32);

    for doc_y in y0..y1 {
        let sy = (doc_y - top) as usize;
        let row = sy * (lw as usize);
        for doc_x in x0..x1 {
            let sx = (doc_x - left) as usize;
            let idx = row + sx;
            let a_u8 = ch_a.and_then(|p| p.get(idx).copied()).unwrap_or(255);
            if a_u8 == 0 {
                continue;
            }
            let r_u8 = ch_r.and_then(|p| p.get(idx).copied()).unwrap_or(0);
            let g_u8 = ch_g.and_then(|p| p.get(idx).copied()).unwrap_or(0);
            let b_u8 = ch_b.and_then(|p| p.get(idx).copied()).unwrap_or(0);
            let a = f32::from(a_u8) / 255.0;
            let lin = if let Some(ref icc_xf) = prepared_icc {
                icc_xf.transform_u8([r_u8, g_u8, b_u8])
            } else {
                [
                    encoded_u8_to_linear_gamut(r_u8, dst_gamut),
                    encoded_u8_to_linear_gamut(g_u8, dst_gamut),
                    encoded_u8_to_linear_gamut(b_u8, dst_gamut),
                ]
            };
            let coord = TileCoord::from_pixel(doc_x, doc_y);
            let (ox, oy) = coord.pixel_origin();
            let lx = (doc_x - ox) as u32;
            let ly = (doc_y - oy) as u32;
            let buf = map.entry(coord).or_default();
            buf.set_pixel(
                lx,
                ly,
                [
                    f32_to_u16(lin[0].clamp(0.0, 1.0) * a),
                    f32_to_u16(lin[1].clamp(0.0, 1.0) * a),
                    f32_to_u16(lin[2].clamp(0.0, 1.0) * a),
                    f32_to_u16(a),
                ],
            );
        }
    }
    map
}

fn decode_zip(
    comp: u16,
    payload: &[u8],
    width: usize,
    expected: usize,
) -> Result<Vec<u8>, StorageError> {
    let mut decoder = flate2::read::ZlibDecoder::new(payload);
    let mut bytes = Vec::with_capacity(expected + 1);
    decoder
        .by_ref()
        .take((expected as u64).saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| StorageError::InvalidFormat(format!("invalid PSD ZIP data: {e}")))?;
    if bytes.len() != expected || decoder.total_in() != payload.len() as u64 {
        return Err(StorageError::InvalidFormat(
            "invalid PSD ZIP length".to_owned(),
        ));
    }
    if comp == 3 {
        for row in bytes.chunks_exact_mut(width) {
            for x in 1..row.len() {
                row[x] = row[x].wrapping_add(row[x - 1]);
            }
        }
    }
    Ok(bytes)
}

fn decode_channel(
    comp: u16,
    payload: &[u8],
    w: u32,
    h: u32,
    expected: usize,
) -> Result<Vec<u8>, StorageError> {
    match comp {
        0 => {
            if payload.len() < expected {
                return Err(StorageError::InvalidFormat(
                    "PSD raw channel too short".to_owned(),
                ));
            }
            Ok(payload[..expected].to_vec())
        }
        1 => {
            let rows = h as usize;
            let counts_bytes = rows * 2;
            if payload.len() < counts_bytes {
                return Err(StorageError::InvalidFormat(
                    "PSD RLE scanline table truncated".to_owned(),
                ));
            }
            let mut out = Vec::with_capacity(expected);
            let mut pos = counts_bytes;
            for row in 0..rows {
                let count = u16::from_be_bytes([payload[row * 2], payload[row * 2 + 1]]) as usize;
                if pos + count > payload.len() {
                    return Err(StorageError::InvalidFormat(
                        "PSD RLE scanline payload truncated".to_owned(),
                    ));
                }
                decode_packbits_row(&payload[pos..pos + count], w as usize, &mut out);
                pos += count;
            }
            out.resize(expected, 0);
            Ok(out)
        }
        2 | 3 => decode_zip(comp, payload, w as usize, expected),
        other => Err(StorageError::InvalidFormat(format!(
            "unsupported PSD channel compression {other}"
        ))),
    }
}

fn decode_composite_channels(
    comp: u16,
    payload: &[u8],
    w: u32,
    h: u32,
    channels: usize,
    plane_len: usize,
) -> Result<Vec<u8>, StorageError> {
    // charge_channels has already checked this product.
    let expected = channels * plane_len;
    match comp {
        0 => {
            if payload.len() < 3 * plane_len {
                return Err(StorageError::InvalidFormat(
                    "PSD composite image truncated".into(),
                ));
            }
            Ok(payload[..expected.min(payload.len())].to_vec())
        }
        1 => {
            let rows = h as usize;
            let total_rows = rows * channels;
            let table_bytes = total_rows * 2;
            if payload.len() < table_bytes {
                return Err(StorageError::InvalidFormat(
                    "PSD composite RLE table truncated".to_owned(),
                ));
            }
            let mut pos = table_bytes;
            let mut out = Vec::with_capacity(expected);
            for ch in 0..channels {
                for row in 0..rows {
                    let idx = (ch * rows + row) * 2;
                    let count = u16::from_be_bytes([payload[idx], payload[idx + 1]]) as usize;
                    if pos + count > payload.len() {
                        return Err(StorageError::InvalidFormat(
                            "PSD composite RLE row truncated".to_owned(),
                        ));
                    }
                    decode_packbits_row(&payload[pos..pos + count], w as usize, &mut out);
                    pos += count;
                }
            }
            Ok(out)
        }
        2 | 3 => decode_zip(comp, payload, w as usize, expected),
        other => Err(StorageError::InvalidFormat(format!(
            "unsupported PSD composite compression {other}"
        ))),
    }
}

fn encode_packbits_plane(
    plane: &[u8],
    roi: RectU32,
    bounds: RectU32,
) -> Result<Vec<u8>, StorageError> {
    if bounds == EMPTY_RECT {
        return Ok(vec![0, 0]);
    }
    let mut out = vec![0; 2 + bounds.height as usize * 2];
    out[1] = 1; // PackBits, followed by one big-endian count per scanline.
    for y in 0..bounds.height {
        let start =
            (bounds.y - roi.y + y) as usize * roi.width as usize + (bounds.x - roi.x) as usize;
        let encoded = encode_packbits_row(&plane[start..start + bounds.width as usize]);
        let offset = 2 + y as usize * 2;
        out[offset..offset + 2].copy_from_slice(&(psd_u16(encoded.len())?).to_be_bytes());
        out.extend_from_slice(&encoded);
    }
    Ok(out)
}

fn encode_packbits_row(row: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(row.len());
    let mut i = 0usize;
    let n = row.len();
    while i < n {
        // Check for a run of identical bytes (min length 3, or 2 at end/before run).
        let mut run = 1usize;
        while i + run < n && run < 128 && row[i + run] == row[i] {
            run += 1;
        }
        if run >= 3 || (run == 2 && i + run == n) {
            out.push((-(run as isize - 1)) as i8 as u8);
            out.push(row[i]);
            i += run;
            continue;
        }
        let lit_start = i;
        let mut lit_len = 0usize;
        while i + lit_len < n && lit_len < 128 {
            let pos = i + lit_len;
            if pos + 2 < n && row[pos] == row[pos + 1] && row[pos] == row[pos + 2] {
                break;
            }
            lit_len += 1;
        }
        if lit_len == 0 {
            lit_len = 1;
        }
        out.push((lit_len - 1) as u8);
        out.extend_from_slice(&row[lit_start..lit_start + lit_len]);
        i += lit_len;
    }
    out
}

fn decode_packbits_row(src: &[u8], row_width: usize, dst: &mut Vec<u8>) {
    let start_len = dst.len();
    let mut i = 0usize;
    while i < src.len() && dst.len() - start_len < row_width {
        let n = src[i] as i8;
        i += 1;
        if n >= 0 {
            let count = (n as usize) + 1;
            let take = count
                .min(src.len() - i)
                .min(row_width - (dst.len() - start_len));
            dst.extend_from_slice(&src[i..i + take]);
            i += take;
        } else if n != -128 {
            let count = ((-n) as usize) + 1;
            if i < src.len() {
                dst.extend(std::iter::repeat_n(
                    src[i],
                    count.min(row_width - (dst.len() - start_len)),
                ));
                i += 1;
            }
        }
    }
    if dst.len() - start_len < row_width {
        dst.resize(start_len + row_width, 0);
    }
}

const fn blend_mode_to_psd(mode: BlendMode) -> [u8; 4] {
    match mode {
        BlendMode::Normal | BlendMode::Erase => *b"norm",
        BlendMode::Multiply => *b"mul ",
        BlendMode::Screen => *b"scrn",
        BlendMode::Overlay => *b"over",
        BlendMode::AddGlow => *b"lddg",
        BlendMode::Darken => *b"dark",
        BlendMode::Lighten => *b"lite",
        BlendMode::ColorDodge => *b"div ",
        BlendMode::ColorBurn => *b"idiv",
        BlendMode::LinearBurn => *b"lbrn",
        BlendMode::SoftLight => *b"sLit",
        BlendMode::HardLight => *b"hLit",
        BlendMode::ShadeShine => *b"vLit",
        BlendMode::Shade => *b"mul ",
        BlendMode::Shine => *b"scrn",
        BlendMode::BinaryColor => *b"norm",
        BlendMode::PassThrough => *b"pass",
        BlendMode::Hue => *b"hue ",
        BlendMode::Saturation => *b"sat ",
        BlendMode::Color => *b"colr",
        BlendMode::Luminosity => *b"lum ",
    }
}

const fn psd_to_blend_mode(key: [u8; 4]) -> BlendMode {
    match &key {
        b"mul " => BlendMode::Multiply,
        b"scrn" => BlendMode::Screen,
        b"over" => BlendMode::Overlay,
        b"lddg" => BlendMode::AddGlow,
        b"dark" => BlendMode::Darken,
        b"lite" => BlendMode::Lighten,
        b"div " => BlendMode::ColorDodge,
        b"idiv" => BlendMode::ColorBurn,
        b"lbrn" => BlendMode::LinearBurn,
        b"sLit" => BlendMode::SoftLight,
        b"hLit" => BlendMode::HardLight,
        b"vLit" => BlendMode::ShadeShine,
        b"pass" => BlendMode::PassThrough,
        b"hue " => BlendMode::Hue,
        b"sat " => BlendMode::Saturation,
        b"colr" => BlendMode::Color,
        b"lum " => BlendMode::Luminosity,
        _ => BlendMode::Normal,
    }
}

fn push_u16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_i16(buf: &mut Vec<u8>, v: i16) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_be_bytes());
}

fn push_i32(buf: &mut Vec<u8>, v: i32) {
    buf.extend_from_slice(&v.to_be_bytes());
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    const fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn skip(&mut self, n: usize) -> Result<(), StorageError> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| StorageError::InvalidFormat("PSD offset overflow".to_owned()))?;
        if end > self.data.len() {
            return Err(StorageError::InvalidFormat(
                "unexpected EOF in PSD".to_owned(),
            ));
        }
        self.pos = end;
        Ok(())
    }

    fn read_bytes(&mut self, n: usize) -> Result<&'a [u8], StorageError> {
        let start = self.pos;
        self.skip(n)?;
        Ok(&self.data[start..self.pos])
    }

    fn read_u8(&mut self) -> Result<u8, StorageError> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, StorageError> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn read_i16(&mut self) -> Result<i16, StorageError> {
        let b = self.read_bytes(2)?;
        Ok(i16::from_be_bytes([b[0], b[1]]))
    }

    fn read_key(&mut self) -> Result<[u8; 4], StorageError> {
        let mut key = [0; 4];
        key.copy_from_slice(self.read_bytes(4)?);
        Ok(key)
    }

    fn read_u32(&mut self) -> Result<u32, StorageError> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_i32(&mut self) -> Result<i32, StorageError> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}
