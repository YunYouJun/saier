use std::collections::HashMap;
use std::path::Path;

use saier_command::{AuthorKind, DocumentStore, KernelCommand, NodeKind, TileDelta, TreeOp};
use saier_scene::{
    composite_roi, f32_to_u16, linear_to_srgb_u8, srgb_u8_to_linear, u16_to_f32, BlendMode,
    ColorGamut, ColorProfile, DocumentSnapshot, NodeContent, NodeId, RectU32, SceneNode,
    SemanticMeta, SemanticRole, TileBuffer, TileCoord, TileSource, TILE_SIZE,
};

use crate::error::StorageError;

/// Summary metrics returned after exporting a document to Adobe `.psd`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PsdExportStats {
    pub width: u32,
    pub height: u32,
    pub layer_count: usize,
    pub bytes_written: usize,
}

/// Exports `snapshot` to a standard Adobe PSD v1 (8-bit RGB+Alpha, layered + composite) file.
pub fn export_psd_to_path<T: TileSource>(
    snapshot: &DocumentSnapshot,
    pool: &T,
    path: impl AsRef<Path>,
) -> Result<PsdExportStats, StorageError> {
    let bytes = encode_psd_bytes(snapshot, pool)?;
    std::fs::write(path, &bytes).map_err(StorageError::Compression)?;
    let layers = collect_leaf_layers(snapshot);
    Ok(PsdExportStats {
        width: snapshot.canvas_size.0,
        height: snapshot.canvas_size.1,
        layer_count: layers.len(),
        bytes_written: bytes.len(),
    })
}

/// Encodes `snapshot` into an Adobe PSD v1 byte stream.
pub fn encode_psd_bytes<T: TileSource>(
    snapshot: &DocumentSnapshot,
    pool: &T,
) -> Result<Vec<u8>, StorageError> {
    let (width, height) = snapshot.canvas_size;
    if width == 0 || height == 0 {
        return Err(StorageError::InvalidFormat(
            "canvas dimensions must be non-zero".to_owned(),
        ));
    }

    let layers = collect_leaf_layers(snapshot);
    let layer_count = i16::try_from(layers.len())
        .map_err(|_| StorageError::InvalidFormat("too many layers for PSD v1".to_owned()))?;

    let pixel_count = (width as usize) * (height as usize);
    let raw_chan_len = 2usize + pixel_count;
    let raw_chan_len_u32 = u32::try_from(raw_chan_len)
        .map_err(|_| StorageError::InvalidFormat("canvas too large for PSD v1".to_owned()))?;

    let mut out = Vec::with_capacity(pixel_count * 4 * (layers.len() + 1) + 4096);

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

    // 3. Image Resources Section
    push_u32(&mut out, 0);

    // 4. Layer and Mask Information Section
    let mut layer_info = Vec::new();
    push_i16(&mut layer_info, layer_count);

    let mut layer_planes: Vec<[Vec<u8>; 4]> = Vec::with_capacity(layers.len());

    for node in &layers {
        let planes = extract_layer_argb_planes(node, pool, width, height);
        layer_planes.push(planes);

        push_i32(&mut layer_info, 0); // top
        push_i32(&mut layer_info, 0); // left
        push_i32(&mut layer_info, height as i32); // bottom
        push_i32(&mut layer_info, width as i32); // right
        push_u16(&mut layer_info, 4); // channels: A, R, G, B

        for ch_id in [-1i16, 0i16, 1i16, 2i16] {
            push_i16(&mut layer_info, ch_id);
            push_u32(&mut layer_info, raw_chan_len_u32);
        }

        layer_info.extend_from_slice(b"8BIM");
        layer_info.extend_from_slice(&blend_mode_to_psd(node.blend_mode));
        layer_info.push((node.opacity.clamp(0.0, 1.0) * 255.0).round() as u8);
        layer_info.push(u8::from(node.clipping_mask));
        let mut flags = 0u8;
        if node.lock_alpha {
            flags |= 0x01;
        }
        if !node.visible {
            flags |= 0x02; // PSD convention: bit 1 set means hidden
        }
        layer_info.push(flags);
        layer_info.push(0); // filler

        // Extra Data
        let mut extra = Vec::new();
        push_u32(&mut extra, 0); // layer mask data length
        push_u32(&mut extra, 0); // layer blending ranges length

        // Pascal string padded to 4-byte multiple
        let raw_name = node.name.as_bytes();
        let pascal_len = raw_name.len().min(255);
        extra.push(pascal_len as u8);
        extra.extend_from_slice(&raw_name[..pascal_len]);
        let unpadded = 1 + pascal_len;
        let pad = (4 - (unpadded % 4)) % 4;
        extra.extend(std::iter::repeat_n(0u8, pad));

        // Additional Layer Info: Unicode layer name ('luni') so CJK names survive intact
        let utf16: Vec<u16> = node.name.encode_utf16().collect();
        let mut luni = Vec::with_capacity(4 + utf16.len() * 2 + 2);
        push_u32(&mut luni, utf16.len() as u32);
        for cu in &utf16 {
            push_u16(&mut luni, *cu);
        }
        while luni.len() % 4 != 0 {
            luni.push(0);
        }
        extra.extend_from_slice(b"8BIM");
        extra.extend_from_slice(b"luni");
        push_u32(&mut extra, luni.len() as u32);
        extra.extend_from_slice(&luni);

        push_u32(&mut layer_info, extra.len() as u32);
        layer_info.extend_from_slice(&extra);
    }

    // Channel image data (compression 0 = raw) for each layer in exact record order.
    for planes in &layer_planes {
        for plane in planes {
            push_u16(&mut layer_info, 0); // raw uncompressed
            layer_info.extend_from_slice(plane);
        }
    }

    while layer_info.len() % 4 != 0 {
        layer_info.push(0);
    }

    let mut layer_mask_section = Vec::with_capacity(4 + layer_info.len() + 4);
    push_u32(&mut layer_mask_section, layer_info.len() as u32);
    layer_mask_section.extend_from_slice(&layer_info);
    push_u32(&mut layer_mask_section, 0); // global layer mask info

    push_u32(&mut out, layer_mask_section.len() as u32);
    out.extend_from_slice(&layer_mask_section);

    // 5. Merged Composite Image Data (planar R, G, B, A)
    let flat = composite_roi(snapshot, pool, RectU32::new(0, 0, width, height));
    push_u16(&mut out, 0); // raw uncompressed
    for ch in 0..4usize {
        for px in flat.chunks_exact(4) {
            out.push(px[ch]);
        }
    }

    Ok(out)
}

/// Imports an Adobe `.psd` file (8-bit RGB, raw or PackBits RLE) into a fresh [`DocumentStore`].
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

    if width == 0 || height == 0 {
        return Err(StorageError::InvalidFormat(
            "PSD dimensions must be non-zero".to_owned(),
        ));
    }
    if depth != 8 || color_mode != 3 {
        return Err(StorageError::InvalidFormat(format!(
            "only 8-bit RGB PSD is supported (got depth={depth}, mode={color_mode})"
        )));
    }

    let color_mode_len = r.read_u32()? as usize;
    r.skip(color_mode_len)?;

    let resources_len = r.read_u32()? as usize;
    r.skip(resources_len)?;

    let layer_section_len = r.read_u32()? as usize;
    let layer_section_end = r.pos + layer_section_len;

    let mut imported_layers = Vec::new();
    if layer_section_len >= 4 {
        let layer_info_len = r.read_u32()? as usize;
        if layer_info_len >= 2 {
            let layer_info_end = r.pos + layer_info_len;
            let raw_count = r.read_i16()?;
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
                let mut blend_key = [0u8; 4];
                blend_key.copy_from_slice(r.read_bytes(4)?);
                let opacity = f32::from(r.read_u8()?) / 255.0;
                let clipping = r.read_u8()? != 0;
                let flags = r.read_u8()?;
                let _filler = r.read_u8()?;
                let extra_len = r.read_u32()? as usize;
                let extra_end = r.pos + extra_len;

                let mask_len = r.read_u32()? as usize;
                r.skip(mask_len)?;
                let ranges_len = r.read_u32()? as usize;
                r.skip(ranges_len)?;

                let pascal_len = usize::from(r.read_u8()?);
                let pascal_bytes = r.read_bytes(pascal_len)?;
                let mut layer_name = String::from_utf8_lossy(pascal_bytes).into_owned();
                let unpadded = 1 + pascal_len;
                let pad = (4 - (unpadded % 4)) % 4;
                r.skip(pad)?;

                while r.pos + 12 <= extra_end {
                    let tag_sig = r.read_bytes(4)?;
                    let tag_key = r.read_bytes(4)?;
                    let blk_len = r.read_u32()? as usize;
                    let blk_padded = blk_len + (blk_len % 2);
                    if (tag_sig == b"8BIM" || tag_sig == b"8B64")
                        && tag_key == b"luni"
                        && blk_len >= 4
                        && r.pos + blk_len <= extra_end
                    {
                        let u_len = r.read_u32()? as usize;
                        let mut utf16 = Vec::with_capacity(u_len);
                        for _ in 0..u_len {
                            if r.pos + 2 <= extra_end {
                                utf16.push(r.read_u16()?);
                            }
                        }
                        if let Ok(decoded) = String::from_utf16(&utf16) {
                            if !decoded.is_empty() {
                                layer_name = decoded;
                            }
                        }
                        let consumed = 4 + u_len * 2;
                        if blk_padded > consumed {
                            r.skip(blk_padded - consumed)?;
                        }
                    } else if r.pos + blk_padded <= extra_end {
                        r.skip(blk_padded)?;
                    } else {
                        break;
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
                    blend_mode: psd_to_blend_mode(blend_key),
                    opacity,
                    clipping,
                    lock_alpha: (flags & 0x01) != 0,
                    visible: (flags & 0x02) == 0,
                });
            }

            for spec in specs {
                let lw = (spec.right - spec.left).max(0) as u32;
                let lh = (spec.bottom - spec.top).max(0) as u32;
                let mut ch_a: Option<Vec<u8>> = None;
                let mut ch_r: Option<Vec<u8>> = None;
                let mut ch_g: Option<Vec<u8>> = None;
                let mut ch_b: Option<Vec<u8>> = None;

                for (ch_id, data_len) in &spec.ch_info {
                    let ch_end = r.pos + *data_len;
                    if ch_end > layer_info_end {
                        return Err(StorageError::InvalidFormat(
                            "truncated PSD layer channel".to_owned(),
                        ));
                    }
                    if *data_len >= 2 && lw > 0 && lh > 0 {
                        let comp = r.read_u16()?;
                        let payload = r.read_bytes(data_len - 2)?;
                        let decoded = decode_channel(comp, payload, lw, lh)?;
                        match ch_id {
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

                imported_layers.push((spec, lw, lh, ch_a, ch_r, ch_g, ch_b));
            }
        }
    }

    r.pos = layer_section_end.min(bytes.len());

    let mut store = DocumentStore::new(
        width,
        height,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::DisplayP3,
        },
    );

    if imported_layers.is_empty() && r.pos + 2 <= bytes.len() {
        // Fallback: import flattened composite image data into one layer.
        let comp = r.read_u16()?;
        let chans = usize::from(total_channels.max(3));
        let remaining = &bytes[r.pos..];
        let planes = decode_composite_channels(comp, remaining, width, height, chans)?;
        let tiles = planes_to_tile_map(
            width,
            height,
            0,
            0,
            width,
            height,
            planes.get(3).map(Vec::as_slice),
            Some(planes[0].as_slice()),
            Some(planes[1].as_slice()),
            Some(planes[2].as_slice()),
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

    let mut tx_cmds = Vec::new();
    for (spec, lw, lh, ch_a, ch_r, ch_g, ch_b) in imported_layers {
        let nid = store.alloc_node_id();
        let tiles = planes_to_tile_map(
            width,
            height,
            spec.left,
            spec.top,
            lw,
            lh,
            ch_a.as_deref(),
            ch_r.as_deref(),
            ch_g.as_deref(),
            ch_b.as_deref(),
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
            parent: NodeId(0),
            index: None,
            name: if spec.name.is_empty() {
                "PSD 图层".to_owned()
            } else {
                spec.name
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
}

fn collect_leaf_layers(snapshot: &DocumentSnapshot) -> Vec<&SceneNode> {
    fn walk<'a>(snapshot: &'a DocumentSnapshot, id: NodeId, out: &mut Vec<&'a SceneNode>) {
        let Some(node) = snapshot.node(id) else {
            return;
        };
        if id != snapshot.root_id
            && matches!(
                node.content,
                NodeContent::Raster { .. } | NodeContent::Vector { .. }
            )
        {
            out.push(node);
        }
        for &cid in &node.children {
            walk(snapshot, cid, out);
        }
    }
    let mut out = Vec::new();
    walk(snapshot, snapshot.root_id, &mut out);
    out
}

fn extract_layer_argb_planes<T: TileSource>(
    node: &SceneNode,
    pool: &T,
    width: u32,
    height: u32,
) -> [Vec<u8>; 4] {
    let px_count = (width as usize) * (height as usize);
    let mut a_plane = vec![0u8; px_count];
    let mut r_plane = vec![0u8; px_count];
    let mut g_plane = vec![0u8; px_count];
    let mut b_plane = vec![0u8; px_count];

    let Some(tiles) = node.tiles() else {
        return [a_plane, r_plane, g_plane, b_plane];
    };

    for (&coord, &tid) in tiles.iter() {
        let Some(tile) = pool.get_tile(tid) else {
            continue;
        };
        let (ox, oy) = coord.pixel_origin();
        let x0 = ox.max(0);
        let y0 = oy.max(0);
        let x1 = (ox + TILE_SIZE as i32).min(width as i32);
        let y1 = (oy + TILE_SIZE as i32).min(height as i32);
        for doc_y in y0..y1 {
            let ly = (doc_y - oy) as u32;
            let row = (doc_y as usize) * (width as usize);
            for doc_x in x0..x1 {
                let lx = (doc_x - ox) as u32;
                let px = tile.get_pixel(lx, ly);
                let alpha = u16_to_f32(px[3]).clamp(0.0, 1.0);
                if alpha <= 1e-6 {
                    continue;
                }
                let idx = row + (doc_x as usize);
                a_plane[idx] = (alpha * 255.0).round() as u8;
                r_plane[idx] = linear_to_srgb_u8(u16_to_f32(px[0]) / alpha);
                g_plane[idx] = linear_to_srgb_u8(u16_to_f32(px[1]) / alpha);
                b_plane[idx] = linear_to_srgb_u8(u16_to_f32(px[2]) / alpha);
            }
        }
    }

    [a_plane, r_plane, g_plane, b_plane]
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
) -> HashMap<TileCoord, TileBuffer> {
    let mut map: HashMap<TileCoord, TileBuffer> = HashMap::new();
    if lw == 0 || lh == 0 {
        return map;
    }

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
            let coord = TileCoord::from_pixel(doc_x, doc_y);
            let (ox, oy) = coord.pixel_origin();
            let lx = (doc_x - ox) as u32;
            let ly = (doc_y - oy) as u32;
            let buf = map.entry(coord).or_default();
            buf.set_pixel(
                lx,
                ly,
                [
                    f32_to_u16(srgb_u8_to_linear(r_u8) * a),
                    f32_to_u16(srgb_u8_to_linear(g_u8) * a),
                    f32_to_u16(srgb_u8_to_linear(b_u8) * a),
                    f32_to_u16(a),
                ],
            );
        }
    }
    map
}

fn decode_channel(comp: u16, payload: &[u8], w: u32, h: u32) -> Result<Vec<u8>, StorageError> {
    let expected = (w as usize) * (h as usize);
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
) -> Result<Vec<Vec<u8>>, StorageError> {
    let plane_len = (w as usize) * (h as usize);
    match comp {
        0 => {
            let mut out = Vec::with_capacity(channels);
            for ch in 0..channels {
                let start = ch * plane_len;
                let end = start + plane_len;
                if end > payload.len() {
                    break;
                }
                out.push(payload[start..end].to_vec());
            }
            if out.len() < 3 {
                return Err(StorageError::InvalidFormat(
                    "PSD composite image truncated".to_owned(),
                ));
            }
            Ok(out)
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
            let mut out = Vec::with_capacity(channels);
            for ch in 0..channels {
                let mut plane = Vec::with_capacity(plane_len);
                for row in 0..rows {
                    let idx = (ch * rows + row) * 2;
                    let count = u16::from_be_bytes([payload[idx], payload[idx + 1]]) as usize;
                    if pos + count > payload.len() {
                        return Err(StorageError::InvalidFormat(
                            "PSD composite RLE row truncated".to_owned(),
                        ));
                    }
                    decode_packbits_row(&payload[pos..pos + count], w as usize, &mut plane);
                    pos += count;
                }
                plane.resize(plane_len, 0);
                out.push(plane);
            }
            Ok(out)
        }
        other => Err(StorageError::InvalidFormat(format!(
            "unsupported PSD composite compression {other}"
        ))),
    }
}

fn decode_packbits_row(src: &[u8], row_width: usize, dst: &mut Vec<u8>) {
    let start_len = dst.len();
    let mut i = 0usize;
    while i < src.len() && dst.len() - start_len < row_width {
        let n = src[i] as i8;
        i += 1;
        if n >= 0 {
            let count = (n as usize) + 1;
            let take = count.min(src.len().saturating_sub(i));
            dst.extend_from_slice(&src[i..i + take]);
            i += take;
        } else if n != -128 {
            let count = ((-n) as usize) + 1;
            if i < src.len() {
                dst.extend(std::iter::repeat_n(src[i], count));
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

    fn read_u32(&mut self) -> Result<u32, StorageError> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_i32(&mut self) -> Result<i32, StorageError> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}
