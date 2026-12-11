use std::collections::BTreeMap;

use saier_brush::{erase_vector_strokes_at, VectorEraseMode};
use saier_scene::{
    composite_roi, BlendMode, ColorGamut, ColorProfile, LayerBlendSpace, NodeContent, NodeId,
    RectU32, RulerLayerKind, TileCoord,
};
use saier_storage::{
    decode_sai2_bytes, decode_sai2_bytes_with_limits, import_sai2_from_path,
    import_sai2_from_path_with_limits, Sai2DecodeLimits, Sai2ImportDiagnosticSeverity,
    SaierProjectDb, StagedProjectDir, StorageError,
};

struct BitWriter {
    buf: u64,
    bits: u32,
    out: Vec<u8>,
}

impl BitWriter {
    fn new() -> Self {
        Self {
            buf: 0,
            bits: 0,
            out: Vec::new(),
        }
    }

    fn push_bits(&mut self, val: u64, n: u32) {
        self.buf |= (val & ((1u64 << n) - 1)) << self.bits;
        self.bits += n;
        while self.bits >= 8 {
            self.out.push((self.buf & 0xff) as u8);
            self.buf >>= 8;
            self.bits -= 8;
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bits > 0 {
            self.out.push((self.buf & 0xff) as u8);
        }
        self.out
    }
}

fn encode_dpcm_symbols(symbols: &[i16]) -> Vec<u8> {
    let mut bw = BitWriter::new();
    let mut i = 0;
    while i < symbols.len() {
        if symbols[i] == 0 {
            let mut run = 0usize;
            while i + run < symbols.len() && symbols[i + run] == 0 && run < 135 {
                run += 1;
            }
            if run >= 8 {
                bw.push_bits(1u64 << 7, 8);
                bw.push_bits(1, 1);
                bw.push_bits((run - 8) as u64, 7);
                i += run;
                continue;
            }
            bw.push_bits(0b01, 2);
            i += 1;
            continue;
        }
        let v = i32::from(symbols[i]);
        let neg = v < 0;
        let target = v.unsigned_abs() + 1;
        let op = (31 - target.leading_zeros()).clamp(1, 14);
        let first_set = op / 2;
        let next_bit = u64::from(op & 1);
        bw.push_bits(1u64 << first_set, first_set + 1);
        bw.push_bits(next_bit, 1);
        let low = u64::from(target & ((1u32 << op) - 1));
        bw.push_bits(low, op);
        bw.push_bits(u64::from(neg), 1);
        i += 1;
    }
    bw.finish()
}

fn encode_plane_deltas(plane: &[u16; 1024]) -> Vec<i16> {
    let mut deltas = vec![0i16; 1024];
    for y in 0..32 {
        for x in 0..32 {
            let left = if x > 0 {
                i32::from(plane[y * 32 + x - 1])
            } else {
                0
            };
            let up = if y > 0 {
                i32::from(plane[(y - 1) * 32 + x])
            } else {
                0
            };
            let ul = if x > 0 && y > 0 {
                i32::from(plane[(y - 1) * 32 + x - 1])
            } else {
                0
            };
            let pred = (left + up - ul).clamp(0, 0x4000);
            deltas[y * 32 + x] = (i32::from(plane[y * 32 + x]) - pred) as i16;
        }
    }
    deltas
}

#[derive(Copy, Clone)]
enum BlockFill<const N: usize> {
    Dpcm([u16; N]),
    Solid([u16; N]),
}

fn encode_sparse_blocks<const N: usize>(
    tile_x: i32,
    tile_y: i32,
    tile_w: u32,
    tile_h: u32,
    active_tiles: &[(i32, i32, BlockFill<N>)],
) -> Vec<u8> {
    let mut tile_map: BTreeMap<(i32, i32), BlockFill<N>> = BTreeMap::new();
    for &(tx, ty, fill) in active_tiles {
        tile_map.insert((tx, ty), fill);
    }

    let mut row_blobs: Vec<Vec<u8>> = Vec::with_capacity(tile_h as usize);
    for ry in 0..tile_h {
        let ty = tile_y + ry as i32;
        let mut row = Vec::new();
        let mut tx = tile_x;
        let max_tx = tile_x + tile_w as i32;

        while tx < max_tx {
            let x_nib = tx.rem_euclid(16) as u8;
            if let Some(&fill) = tile_map.get(&(tx, ty)) {
                match fill {
                    BlockFill::Dpcm(vals) => {
                        let mut syms = Vec::with_capacity(N * 1024);
                        for &ch_val in &vals {
                            let plane = [ch_val; 1024];
                            syms.extend(encode_plane_deltas(&plane));
                        }
                        let payload = encode_dpcm_symbols(&syms);
                        row.push(0xff);
                        row.push(0xa0 | x_nib);
                        row.extend_from_slice(&(payload.len() as u16).to_le_bytes());
                        row.extend_from_slice(&payload);
                    }
                    BlockFill::Solid(vals) => {
                        row.push(0xff);
                        row.push(0x50 | x_nib);
                        for &v in &vals {
                            row.extend_from_slice(&v.to_le_bytes());
                        }
                    }
                }
                tx += 1;
            } else {
                let mut skip = 0usize;
                while tx + (skip as i32) < max_tx && !tile_map.contains_key(&(tx + skip as i32, ty))
                {
                    skip += 1;
                }
                let count_arg = (skip - 1) as u16;
                row.push(0xff);
                row.push(x_nib);
                row.extend_from_slice(&count_arg.to_le_bytes());
                tx += skip as i32;
            }
        }
        let end_nib = max_tx.rem_euclid(16) as u8;
        row.push(0xff);
        row.push(0xf0 | end_nib);
        row_blobs.push(row);
    }

    let mut out = Vec::new();
    out.extend_from_slice(b"dpcm");
    for rb in &row_blobs {
        out.extend_from_slice(&(rb.len() as u32).to_le_bytes());
    }
    for rb in row_blobs {
        out.extend_from_slice(&rb);
    }
    out
}

fn encode_intg_solid(width: u32, height: u32, bgra8: [u8; 4]) -> Vec<u8> {
    let tiles_x = width.div_ceil(256);
    let tiles_y = height.div_ceil(256);
    let mut tile_blobs: Vec<Vec<u8>> = Vec::new();

    for ty in 0..tiles_y {
        let sy = (height - ty * 256).min(256) as usize;
        for tx in 0..tiles_x {
            let sx = (width - tx * 256).min(256) as usize;
            let mut tile = Vec::new();
            tile.push(0xff);
            tile.push(tx as u8);
            for row in 0..sy {
                let mut syms = vec![0i16; sx * 4];
                if row == 0 {
                    for (c, &ch_val) in bgra8.iter().enumerate() {
                        syms[c * sx] = i16::from(ch_val);
                    }
                }
                tile.extend_from_slice(&encode_dpcm_symbols(&syms));
            }
            tile_blobs.push(tile);
        }
    }

    let mut out = Vec::new();
    out.extend_from_slice(b"dpcm");
    for tb in &tile_blobs {
        out.extend_from_slice(&(tb.len() as u32).to_le_bytes());
    }
    for (idx, tb) in tile_blobs.iter().enumerate() {
        out.extend_from_slice(tb);
        if (idx + 1) % (tiles_x as usize) == 0 {
            out.extend_from_slice(&[0xff, tiles_x as u8]);
        }
    }
    out
}

struct LayrBuilder<'a> {
    id: u32,
    link_group_id: u32,
    name_number: u32,
    pfid: Option<u32>,
    kind: &'a [u8; 4],
    tile_x: i32,
    tile_y: i32,
    tile_w: u32,
    tile_h: u32,
    blend: &'a [u8; 4],
    opacity: u32,
    flags: u32,
    name: &'a str,
    fringe: Option<(bool, u8)>,
    has_texture: bool,
    lmsk: Option<(u32, i32, i32, u32, u32, [u8; 4])>,
}

fn build_layr_chunk(spec: &LayrBuilder<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"layr");
    out.extend_from_slice(&spec.id.to_le_bytes());
    out.extend_from_slice(&spec.link_group_id.to_le_bytes());
    out.extend_from_slice(&spec.name_number.to_le_bytes());
    out.extend_from_slice(spec.kind);
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&spec.tile_x.to_le_bytes());
    out.extend_from_slice(&spec.tile_y.to_le_bytes());
    out.extend_from_slice(&spec.tile_w.to_le_bytes());
    out.extend_from_slice(&spec.tile_h.to_le_bytes());
    out.extend_from_slice(spec.blend);
    out.extend_from_slice(&spec.opacity.to_le_bytes());
    out.extend_from_slice(&spec.flags.to_le_bytes());

    let utf16: Vec<u16> = spec.name.encode_utf16().collect();
    let mut name_val = Vec::with_capacity(2 + utf16.len() * 2);
    name_val.extend_from_slice(&(utf16.len() as u16).to_le_bytes());
    for cu in utf16 {
        name_val.extend_from_slice(&cu.to_le_bytes());
    }
    out.extend_from_slice(b"name");
    out.extend_from_slice(&(name_val.len() as u32).to_le_bytes());
    out.extend_from_slice(&name_val);

    if let Some(parent_id) = spec.pfid {
        out.extend_from_slice(b"pfid");
        out.extend_from_slice(&4u32.to_le_bytes());
        out.extend_from_slice(&parent_id.to_le_bytes());
    }

    if let Some((enabled, strength)) = spec.fringe {
        out.extend_from_slice(b"frng");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.push(u8::from(enabled));
        out.push(strength);
    }

    if let Some((mid, mx, my, mw, mh, mflags)) = spec.lmsk {
        out.extend_from_slice(b"lmsk");
        out.extend_from_slice(&24u32.to_le_bytes());
        out.extend_from_slice(&mid.to_le_bytes());
        out.extend_from_slice(&mx.to_le_bytes());
        out.extend_from_slice(&my.to_le_bytes());
        out.extend_from_slice(&mw.to_le_bytes());
        out.extend_from_slice(&mh.to_le_bytes());
        out.extend_from_slice(&mflags);
    }

    if spec.has_texture {
        out.extend_from_slice(b"texn");
        out.extend_from_slice(&4u32.to_le_bytes());
        out.extend_from_slice(b"PAPR");
    }

    out.extend_from_slice(&0u32.to_le_bytes());
    out
}

fn assemble_sai2_file(
    width: u32,
    height: u32,
    printing_resolution_raw: u32,
    canvas_bg_flags: u8,
    canvas_bg_color: u32,
    chunks: &[([u8; 4], u32, Vec<u8>)],
) -> Vec<u8> {
    let table_len = chunks.len() * 16;
    let data_start = 64 + table_len;
    let mut offsets = Vec::with_capacity(chunks.len());
    let mut cur = data_start;
    for (_, _, payload) in chunks {
        offsets.push(cur as u64);
        cur += payload.len();
    }

    let mut out = Vec::with_capacity(cur);
    out.extend_from_slice(b"SAI-CANVAS-TYPE0");
    out.push(0x00);
    out.push(canvas_bg_flags);
    out.push(0x03);
    out.push(0x00);
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&printing_resolution_raw.to_le_bytes());
    out.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    out.extend_from_slice(&canvas_bg_color.to_le_bytes());
    out.extend_from_slice(b"norm");

    for (i, (tag, oid, _)) in chunks.iter().enumerate() {
        out.extend_from_slice(tag);
        out.extend_from_slice(&oid.to_le_bytes());
        out.extend_from_slice(&offsets[i].to_le_bytes());
    }
    for (_, _, payload) in chunks {
        out.extend_from_slice(payload);
    }
    out
}

#[test]
fn imports_linked_layers_with_numbered_names_in_srgb() {
    let color14 =
        |bgra: [u8; 4]| bgra.map(|channel| ((u32::from(channel) * 0x4000 + 127) / 255) as u16);
    let folder = LayrBuilder {
        id: 1,
        link_group_id: 0,
        name_number: 0,
        pfid: None,
        kind: b"fold",
        tile_x: 0,
        tile_y: 0,
        tile_w: 1,
        tile_h: 1,
        blend: b"norm",
        opacity: 100,
        flags: 0x0001_0000,
        name: "角色",
        fringe: None,
        has_texture: false,
        lmsk: None,
    };
    let shadow = LayrBuilder {
        id: 2,
        link_group_id: 3,
        name_number: 0x8000_0004,
        kind: b"norm",
        blend: b"mult",
        flags: 0x0001_0001,
        name: "图层9",
        ..folder
    };
    let base = LayrBuilder {
        id: 3,
        link_group_id: 3,
        name_number: 9,
        blend: b"norm",
        name: "图层",
        ..shadow
    };
    let chunks = [
        (*b"layr", folder.id, build_layr_chunk(&folder)),
        (*b"layr", shadow.id, build_layr_chunk(&shadow)),
        (
            *b"lpix",
            shadow.id,
            encode_sparse_blocks(
                0,
                0,
                1,
                1,
                &[(0, 0, BlockFill::Solid(color14([188, 154, 144, 255])))],
            ),
        ),
        (*b"layr", base.id, build_layr_chunk(&base)),
        (
            *b"lpix",
            base.id,
            encode_sparse_blocks(
                0,
                0,
                1,
                1,
                &[(0, 0, BlockFill::Solid(color14([142, 139, 101, 255])))],
            ),
        ),
    ];
    let bytes = assemble_sai2_file(32, 32, 0, 0, 0, &chunks);
    let outcome = decode_sai2_bytes(&bytes).unwrap();
    assert!(!outcome
        .report
        .diagnostics
        .iter()
        .any(|d| d.code == "orphaned_layer_parent"));

    let snap = outcome.store.snapshot("main").unwrap();
    assert_eq!(snap.layer_blend_space, LayerBlendSpace::EncodedRgb);
    assert_eq!(
        snap.color_profile,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::Srgb,
        },
    );
    let root = snap.node(snap.root_id).unwrap();
    assert_eq!(root.children.len(), 1);
    let folder = snap.node(root.children[0]).unwrap();
    assert_eq!(folder.name, "角色");
    assert_eq!(folder.children.len(), 2);
    assert_eq!(snap.node(folder.children[0]).unwrap().name, "图层9");
    let shadow = snap.node(folder.children[1]).unwrap();
    assert_eq!(shadow.name, "图层9 (4)");
    assert_eq!(shadow.blend_mode, BlendMode::Multiply);
    let roi = RectU32::new(10, 10, 1, 1);
    let expected = [57, 84, 105, 255];
    assert_eq!(composite_roi(&snap, outcome.store.pool(), roi), expected);

    let legacy = saier_scene::DocumentSnapshot {
        layer_blend_space: LayerBlendSpace::LinearRgb,
        ..snap
    };
    assert_eq!(
        composite_roi(&legacy, outcome.store.pool(), roi),
        [54, 82, 103, 255]
    );

    let staged = StagedProjectDir::create().unwrap();
    let file = staged.db_path();
    {
        let mut db = SaierProjectDb::open(&file).unwrap();
        db.save_store(&outcome.store).unwrap();
    }
    let reopened = SaierProjectDb::open_readonly(&file)
        .unwrap()
        .load_store()
        .unwrap();
    assert!(reopened
        .all_commits()
        .all(|commit| { commit.snapshot.layer_blend_space == LayerBlendSpace::EncodedRgb }));
    let snap = reopened.snapshot("main").unwrap();
    assert_eq!(snap.layer_blend_space, LayerBlendSpace::EncodedRgb);
    assert_eq!(composite_roi(&snap, reopened.pool(), roi), expected);
}

#[test]
fn imports_multilayer_sai2_with_depth_folders_lmsk_polarity_solid_blocks_and_stacking() {
    // 11610709 / 65536 * 2.54 ≈ 450.0 DPI.
    // SAI2 lists layers TOP TO BOTTOM, with nesting depth in low byte of flags (no pfid!).
    // Top: Folder (id=3, depth=0) with lmsk -> mask_object_id=12 concealing block (0,0), leaving (1,0) visible
    //   Inside folder: Clipped Shine layer (id=4, depth=1, clipping 0x0100_0000)
    //   Inside folder: Base fill layer inside folder (id=5, depth=1) using 0x5N solid block
    // Bottom: Base raster layer (id=2, depth=0, lock_alpha 0x0000_0100, off-canvas tile (-1,0))
    let chunks = vec![
        // Folder (id=3, depth=0, top in SAI2 panel)
        (
            *b"layr",
            3,
            build_layr_chunk(&LayrBuilder {
                id: 3,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"fold",
                tile_x: 0,
                tile_y: 0,
                tile_w: 2,
                tile_h: 1,
                blend: b"pass",
                opacity: 80,
                flags: 0x0001_0000, // visible, depth=0
                name: "角色组",
                fringe: None,
                has_texture: false,
                lmsk: Some((12, 0, 0, 2, 1, [1, 1, 1, 0])),
            }),
        ),
        (
            *b"mpix",
            12,
            // Concealment 0x4000 (fully hidden) at block (0,0), block (1,0) omitted => visible!
            encode_sparse_blocks(0, 0, 2, 1, &[(0, 0, BlockFill::Solid([0x4000]))]),
        ),
        // Child inside folder (depth=1, clipped + texn)
        (
            *b"layr",
            4,
            build_layr_chunk(&LayrBuilder {
                id: 4,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"norm",
                tile_x: 0,
                tile_y: 0,
                tile_w: 2,
                tile_h: 1,
                blend: b"lumi",
                opacity: 50,
                flags: 0x0101_0001, // clipping (0x0100_0000) + visible (0x0001_0000) + depth=1
                name: "ハイライト",
                fringe: None,
                has_texture: true,
                lmsk: None,
            }),
        ),
        (
            *b"lpix",
            4,
            encode_sparse_blocks(
                0,
                0,
                2,
                1,
                &[(1, 0, BlockFill::Dpcm([0x4000, 0x4000, 0, 0x4000]))],
            ),
        ),
        // Second child inside folder (depth=1, solid green at (1, 0))
        (
            *b"layr",
            5,
            build_layr_chunk(&LayrBuilder {
                id: 5,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"norm",
                tile_x: 0,
                tile_y: 0,
                tile_w: 2,
                tile_h: 1,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0001, // visible + depth=1
                name: "FolderBase",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (
            *b"lpix",
            5,
            encode_sparse_blocks(
                0,
                0,
                2,
                1,
                &[(1, 0, BlockFill::Solid([0, 0x4000, 0, 0x4000]))],
            ),
        ),
        // Bottom root layer (depth=0, lock_alpha 0x0000_0100, off-canvas (-1,0), on-canvas (0,0))
        (
            *b"layr",
            2,
            build_layr_chunk(&LayrBuilder {
                id: 2,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"norm",
                tile_x: -1,
                tile_y: 0,
                tile_w: 3,
                tile_h: 2,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0100, // visible + lock_alpha + depth=0
                name: "底色 Base",
                fringe: Some((true, 40)),
                has_texture: false,
                lmsk: None,
            }),
        ),
        (
            *b"lpix",
            2,
            encode_sparse_blocks(
                -1,
                0,
                3,
                2,
                &[
                    (-1, 0, BlockFill::Solid([0x4000, 0, 0, 0x4000])), // off-canvas blue at x=[-32..-1]
                    (0, 0, BlockFill::Dpcm([0, 0, 0x4000, 0x4000])),   // red at [0..32, 0..32)
                    (1, 0, BlockFill::Solid([0x4000, 0, 0, 0x4000])), // blue at [32..64, 0..32), covered by folder!
                ],
            ),
        ),
    ];

    // canvas_bg_flags = 0 (transparent background)
    let sai2_bytes = assemble_sai2_file(128, 128, 11_610_709, 0x00, 0xff808080, &chunks);
    let outcome = decode_sai2_bytes(&sai2_bytes).expect("decode valid multi-layer sai2");

    assert_eq!(outcome.report.width, 128);
    assert_eq!(outcome.report.height, 128);
    assert!((outcome.report.dpi.unwrap() - 450.0).abs() < 0.25);
    assert_eq!(outcome.report.imported_layer_count, 3);
    assert_eq!(outcome.report.imported_group_count, 1);
    assert_eq!(outcome.report.imported_mask_count, 1);
    assert!(!outcome.report.used_integrated_fallback);
    assert!(!outcome.report.has_warnings());
    assert!(outcome
        .report
        .diagnostics
        .iter()
        .any(|d| d.code == "layer_texture_not_mapped"));

    let snap = outcome.store.snapshot("main").unwrap();
    let root = snap.node(NodeId(0)).unwrap();
    // Bottom-to-top: [底色 Base, 角色组]
    assert_eq!(root.children.len(), 2);

    let base_node = snap.node(root.children[0]).unwrap();
    assert_eq!(base_node.name, "底色 Base");
    assert!(base_node.lock_alpha);
    assert!(!base_node.clipping_mask);
    assert!((base_node.watercolor_fringe - 0.4).abs() < 1e-4);
    // Off-canvas paint at (-1, 0) in 256x256 coords (x=-16, y=10) is preserved!
    let off_tiles = base_node.tiles().unwrap();
    assert!(off_tiles.contains_key(&TileCoord { x: -1, y: 0 }));

    let group_node = snap.node(root.children[1]).unwrap();
    assert_eq!(group_node.name, "角色组");
    assert!(matches!(group_node.content, NodeContent::Group));
    assert_eq!(group_node.blend_mode, BlendMode::PassThrough);
    assert!((group_node.opacity - 0.8).abs() < 1e-4);
    assert!(group_node.mask_tiles.is_some());
    assert!(group_node.mask_enabled);
    // Bottom-to-top inside group: [FolderBase, ハイライト]
    assert_eq!(group_node.children.len(), 2);
    assert_eq!(
        snap.node(group_node.children[0]).unwrap().name,
        "FolderBase"
    );
    let highlight_node = snap.node(group_node.children[1]).unwrap();
    assert_eq!(highlight_node.name, "ハイライト");
    assert_eq!(highlight_node.blend_mode, BlendMode::Shine);
    assert!(highlight_node.clipping_mask);

    // Composite and verify:
    // - (10, 10): only Base red (0..32) since folder mask hides (0,0)
    // - (40, 10): folder (green base + cyan shine) covers Base blue!
    // - (80, 80): transparent
    let rgba = composite_roi(&snap, outcome.store.pool(), RectU32::new(0, 0, 128, 128));
    let p10 = &rgba[(10 * 128 + 10) * 4..(10 * 128 + 10) * 4 + 4];
    assert!(p10[0] > 200 && p10[1] < 20 && p10[2] < 20 && p10[3] == 255);

    let p40 = &rgba[(10 * 128 + 40) * 4..(10 * 128 + 40) * 4 + 4];
    assert!(
        p40[1] > 180,
        "top folder green/cyan should cover bottom blue: {p40:?}"
    );

    let p80 = &rgba[(80 * 128 + 80) * 4..(80 * 128 + 80) * 4 + 4];
    assert_eq!(p80, &[0, 0, 0, 0]);
}

#[test]
fn preserves_opaque_canvas_background_when_enabled() {
    let chunks = vec![
        (
            *b"layr",
            2,
            build_layr_chunk(&LayrBuilder {
                id: 2,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"norm",
                tile_x: 0,
                tile_y: 0,
                tile_w: 1,
                tile_h: 1,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "Dot",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (
            *b"lpix",
            2,
            encode_sparse_blocks(
                0,
                0,
                1,
                1,
                &[(0, 0, BlockFill::Solid([0, 0, 0x4000, 0x4000]))],
            ),
        ),
    ];

    // White opaque background (canvas_bg_flags = 1)
    let white_sai2 = assemble_sai2_file(64, 64, 0, 0x01, 0xff808080, &chunks);
    let out_white = decode_sai2_bytes(&white_sai2).unwrap();
    let snap_w = out_white.store.snapshot("main").unwrap();
    let rgba_w = composite_roi(&snap_w, out_white.store.pool(), RectU32::new(0, 0, 64, 64));
    assert_eq!(
        &rgba_w[(50 * 64 + 50) * 4..(50 * 64 + 50) * 4 + 4],
        &[255, 255, 255, 255]
    );

    // Custom opaque background (canvas_bg_flags = 2, 0xff104080 -> R=0x10, G=0x40, B=0x80)
    let custom_sai2 = assemble_sai2_file(64, 64, 0, 0x02, 0xff104080, &chunks);
    let out_custom = decode_sai2_bytes(&custom_sai2).unwrap();
    let snap_c = out_custom.store.snapshot("main").unwrap();
    let rgba_c = composite_roi(&snap_c, out_custom.store.pool(), RectU32::new(0, 0, 64, 64));
    let bg_px = &rgba_c[(50 * 64 + 50) * 4..(50 * 64 + 50) * 4 + 4];
    assert_eq!(bg_px[3], 255);
    assert!((i32::from(bg_px[0]) - 0x10).abs() <= 1);
    assert!((i32::from(bg_px[1]) - 0x40).abs() <= 1);
    assert!((i32::from(bg_px[2]) - 0x80).abs() <= 1);
}

#[test]
fn maps_all_sai2_blend_modes_including_native_aliases_and_emits_diagnostics() {
    let mapping: [(&[u8; 4], BlendMode); 29] = [
        (b"norm", BlendMode::Normal),
        (b"pass", BlendMode::PassThrough),
        (b"mul ", BlendMode::Multiply),
        (b"scrn", BlendMode::Screen),
        (b"over", BlendMode::Overlay),
        (b"add ", BlendMode::AddGlow),
        (b"sub ", BlendMode::LinearBurn),
        (b"lumi", BlendMode::Shine),
        (b"shin", BlendMode::Shine),
        (b"shad", BlendMode::Shade),
        (b"lush", BlendMode::ShadeShine),
        (b"sbad", BlendMode::ShadeShine),
        (b"bin ", BlendMode::BinaryColor),
        (b"ddge", BlendMode::ColorDodge),
        (b"burn", BlendMode::ColorBurn),
        (b"lbrn", BlendMode::LinearBurn),
        (b"dark", BlendMode::Darken),
        (b"lite", BlendMode::Lighten),
        (b"litn", BlendMode::Lighten),
        (b"sflt", BlendMode::SoftLight),
        (b"slit", BlendMode::SoftLight),
        (b"hdlt", BlendMode::HardLight),
        (b"hlit", BlendMode::HardLight),
        (b"glow", BlendMode::AddGlow),
        (b"hue ", BlendMode::Hue),
        (b"sat ", BlendMode::Saturation),
        (b"colr", BlendMode::Color),
        (b"col ", BlendMode::Color),
        (b"lum ", BlendMode::Luminosity),
    ];

    let mut chunks = Vec::new();
    for (idx, (fourcc, _)) in mapping.iter().enumerate() {
        let id = (idx + 10) as u32;
        chunks.push((
            *b"layr",
            id,
            build_layr_chunk(&LayrBuilder {
                id,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"norm",
                tile_x: 0,
                tile_y: 0,
                tile_w: 1,
                tile_h: 1,
                blend: fourcc,
                opacity: 100,
                flags: 0x0001_0000,
                name: "M",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ));
    }
    chunks.push((
        *b"layr",
        99,
        build_layr_chunk(&LayrBuilder {
            id: 99,
            link_group_id: 0,
            name_number: 0,
            pfid: None,
            kind: b"norm",
            tile_x: 0,
            tile_y: 0,
            tile_w: 1,
            tile_h: 1,
            blend: b"xyz?",
            opacity: 100,
            flags: 0x0001_0000,
            name: "UnknownBlend",
            fringe: None,
            has_texture: false,
            lmsk: None,
        }),
    ));

    let bytes = assemble_sai2_file(64, 64, 0, 0x00, 0xff808080, &chunks);
    let outcome = decode_sai2_bytes(&bytes).unwrap();
    let snap = outcome.store.snapshot("main").unwrap();
    let root = snap.node(NodeId(0)).unwrap();
    assert_eq!(root.children.len(), mapping.len() + 1);

    // SAI2 top-to-bottom was reversed to bottom-to-top in Saier's children list.
    for (idx, (_, expected_mode)) in mapping.iter().enumerate() {
        let rev_idx = mapping.len() - idx;
        let node = snap.node(root.children[rev_idx]).unwrap();
        assert_eq!(node.blend_mode, *expected_mode);
    }
    let unknown_node = snap.node(root.children[0]).unwrap();
    assert_eq!(unknown_node.blend_mode, BlendMode::Normal);
    assert!(outcome
        .report
        .diagnostics
        .iter()
        .any(|d| d.code == "blend_mode_fallback"
            && d.severity == Sai2ImportDiagnosticSeverity::Warning
            && d.message.contains("xyz?")
            && d.message.contains("Normal")));
    assert!(outcome
        .report
        .diagnostics
        .iter()
        .any(|d| d.code == "blend_mode_fallback"
            && d.severity == Sai2ImportDiagnosticSeverity::Warning
            && d.message.contains("sbad")
            && d.message.contains("ShadeShine")));
}

#[test]
fn handles_non_raster_layers_selection_mask_and_folder_intg_fallback() {
    // Case A: liwk with cached lpix, text without lpix, orphaned parent_id, and top-level `mask` chunk
    let chunks_a = vec![
        (
            *b"layr",
            10,
            build_layr_chunk(&LayrBuilder {
                id: 10,
                link_group_id: 0,
                name_number: 0,
                pfid: Some(999),
                kind: b"liwk",
                tile_x: 0,
                tile_y: 0,
                tile_w: 1,
                tile_h: 1,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "ペン入れ",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (
            *b"lpix",
            10,
            encode_sparse_blocks(
                0,
                0,
                1,
                1,
                &[(0, 0, BlockFill::Dpcm([0x4000, 0, 0, 0x4000]))],
            ),
        ),
        (
            *b"layr",
            11,
            build_layr_chunk(&LayrBuilder {
                id: 11,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"text",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "台词",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (*b"mask", 1, vec![0u8; 8]),
    ];
    let bytes_a = assemble_sai2_file(64, 64, 0, 0x00, 0xff808080, &chunks_a);
    let out_a = decode_sai2_bytes(&bytes_a).unwrap();
    assert_eq!(out_a.report.imported_layer_count, 1);
    assert!(out_a
        .report
        .diagnostics
        .iter()
        .any(|d| d.code == "rasterized_non_raster_layer"
            && d.severity == Sai2ImportDiagnosticSeverity::Warning));
    assert!(out_a
        .report
        .diagnostics
        .iter()
        .any(|d| d.code == "unsupported_layer_type"
            && d.severity == Sai2ImportDiagnosticSeverity::Unsupported));
    assert!(out_a
        .report
        .diagnostics
        .iter()
        .any(|d| d.code == "orphaned_layer_parent"));
    assert!(out_a
        .report
        .diagnostics
        .iter()
        .any(|d| d.code == "selection_mask_omitted"));

    // Case B: Folder containing only unsupported vector layer (no decodable paint) -> triggers intg fallback!
    let intg = encode_intg_solid(64, 64, [255, 128, 0, 255]);
    let chunks_b = vec![
        (
            *b"layr",
            20,
            build_layr_chunk(&LayrBuilder {
                id: 20,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"fold",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"pass",
                opacity: 100,
                flags: 0x0001_0000,
                name: "VectorOnlyFolder",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (
            *b"layr",
            21,
            build_layr_chunk(&LayrBuilder {
                id: 21,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"liwk",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0001,
                name: "UncachedLinework",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (*b"intg", 0, intg),
    ];
    let bytes_b = assemble_sai2_file(64, 64, 0, 0x00, 0xff808080, &chunks_b);
    let out_b = decode_sai2_bytes(&bytes_b).unwrap();
    assert!(out_b.report.used_integrated_fallback);
    assert_eq!(out_b.report.imported_layer_count, 1);
    assert!(out_b
        .report
        .diagnostics
        .iter()
        .any(|d| d.code == "integrated_composite_fallback"));

    let snap = out_b.store.snapshot("main").unwrap();
    let rgba = composite_roi(&snap, out_b.store.pool(), RectU32::new(0, 0, 64, 64));
    let px = &rgba[0..4];
    assert_eq!(px[0], 0);
    assert!((i32::from(px[1]) - 128).abs() <= 1);
    assert_eq!(px[2], 255);
    assert_eq!(px[3], 255);
}

#[test]
fn enforces_decode_limits_and_rejects_corrupt_files_without_panic() {
    let chunks = vec![
        (
            *b"layr",
            1,
            build_layr_chunk(&LayrBuilder {
                id: 1,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"norm",
                tile_x: 0,
                tile_y: 0,
                tile_w: 2,
                tile_h: 1,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "Layer1",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (
            *b"lpix",
            1,
            encode_sparse_blocks(
                0,
                0,
                2,
                1,
                &[(0, 0, BlockFill::Dpcm([0, 0x4000, 0, 0x4000]))],
            ),
        ),
    ];
    let valid = assemble_sai2_file(64, 64, 0, 0x00, 0xff808080, &chunks);

    let tmp = std::env::temp_dir().join(format!("saier_m8_01_test_{}.sai2", std::process::id()));
    std::fs::write(&tmp, &valid).unwrap();
    let loaded = import_sai2_from_path(&tmp).unwrap();
    let _ = std::fs::remove_file(&tmp);
    assert_eq!(loaded.report.imported_layer_count, 1);

    // Limits enforcement: reject dimension & tile budget limits before huge allocation.
    assert!(matches!(
        decode_sai2_bytes_with_limits(
            &valid,
            Sai2DecodeLimits {
                max_canvas_dim: 32,
                max_decoded_tiles: 100,
                ..Sai2DecodeLimits::default()
            }
        ),
        Err(StorageError::InvalidFormat(_))
    ));
    assert!(matches!(
        decode_sai2_bytes_with_limits(
            &valid,
            Sai2DecodeLimits {
                max_canvas_dim: 1024,
                max_decoded_tiles: 0,
                ..Sai2DecodeLimits::default()
            }
        ),
        Err(StorageError::InvalidFormat(_))
    ));

    // Adversarial cases must return Err cleanly, never panic
    assert!(matches!(
        decode_sai2_bytes(b"NOT-A-SAI2-FILE"),
        Err(StorageError::InvalidFormat(_))
    ));
    assert!(matches!(
        decode_sai2_bytes(&valid[..32]),
        Err(StorageError::InvalidFormat(_))
    ));

    let mut bad_dims = valid.clone();
    bad_dims[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(decode_sai2_bytes(&bad_dims).is_err());

    let mut bad_table = valid.clone();
    bad_table[32..36].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(decode_sai2_bytes(&bad_table).is_err());

    let mut bad_offset = valid.clone();
    bad_offset[64 + 8..64 + 16].copy_from_slice(&999_999_999u64.to_le_bytes());
    assert!(decode_sai2_bytes(&bad_offset).is_err());

    let lpix_off =
        u64::from_le_bytes(valid[64 + 16 + 8..64 + 16 + 16].try_into().unwrap()) as usize;
    let mut bad_lpix = valid.clone();
    bad_lpix[lpix_off + 8] = 0x00;
    assert!(decode_sai2_bytes(&bad_lpix).is_err());

    let mut bad_lpix_tag = valid;
    bad_lpix_tag[lpix_off] = b'X';
    assert!(decode_sai2_bytes(&bad_lpix_tag).is_err());
}

fn push_liwk_param(buf: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
    buf.extend_from_slice(tag);
    buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    buf.extend_from_slice(payload);
}

fn encode_liwk_single_stroke(
    stroke_id: u32,
    rgba14: [u16; 4],
    brush_size: f32,
    brush_density: f32,
    pen_tip_type: u32,
    points: &[([f64; 2], f32)],
) -> Vec<u8> {
    let mut strk = Vec::new();
    // 8-byte container preamble
    strk.extend_from_slice(&1u32.to_le_bytes());
    strk.extend_from_slice(&0u32.to_le_bytes());

    let mut scol = Vec::with_capacity(8);
    // BGRA order in SAI2
    scol.extend_from_slice(&rgba14[2].to_le_bytes());
    scol.extend_from_slice(&rgba14[1].to_le_bytes());
    scol.extend_from_slice(&rgba14[0].to_le_bytes());
    scol.extend_from_slice(&rgba14[3].to_le_bytes());
    push_liwk_param(&mut strk, b"scol", &scol);

    let mut inkd = vec![0u8; 24];
    inkd[0..4].copy_from_slice(&brush_size.to_le_bytes());
    inkd[4..8].copy_from_slice(&brush_density.to_le_bytes());
    inkd[20..24].copy_from_slice(&pen_tip_type.to_le_bytes());
    push_liwk_param(&mut strk, b"inkd", &inkd);
    strk.extend_from_slice(&0u32.to_le_bytes());

    // container_id
    strk.extend_from_slice(&stroke_id.to_le_bytes());
    // 32-byte stroke header
    let mut hdr = [0u8; 32];
    hdr[0..4].copy_from_slice(&stroke_id.to_le_bytes());
    strk.extend_from_slice(&hdr);

    // 64-byte Bezier anchor points
    for (idx, &(pos, pressure)) in points.iter().enumerate() {
        let pt_id = (idx + 1) as u32;
        strk.extend_from_slice(&pt_id.to_le_bytes());
        strk.extend_from_slice(&pos[0].to_le_bytes());
        strk.extend_from_slice(&pos[1].to_le_bytes());
        strk.extend_from_slice(&0.0f64.to_le_bytes());
        strk.extend_from_slice(&0.0f64.to_le_bytes());
        strk.extend_from_slice(&0.0f64.to_le_bytes());
        strk.extend_from_slice(&0.0f64.to_le_bytes());
        strk.extend_from_slice(&pressure.to_le_bytes());
        strk.extend_from_slice(&1.0f32.to_le_bytes());
        strk.extend_from_slice(&0u32.to_le_bytes());
    }
    strk.extend_from_slice(&0u32.to_le_bytes());
    // Optional pressure-point table terminator
    strk.extend_from_slice(&0u32.to_le_bytes());

    let mut liwk = Vec::new();
    liwk.extend_from_slice(b"strk");
    liwk.extend_from_slice(&(strk.len() as u32).to_le_bytes());
    liwk.extend_from_slice(&strk);
    liwk.extend_from_slice(&0u32.to_le_bytes());
    liwk
}

fn encode_pers_2p_chunk(vp1: [f32; 2], vp2: [f32; 2], origin: [f32; 2], grid: u32) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"pers");
    push_liwk_param(&mut out, b"kind", &2u32.to_le_bytes());
    let mut p1 = Vec::with_capacity(8);
    p1.extend_from_slice(&vp1[0].to_le_bytes());
    p1.extend_from_slice(&vp1[1].to_le_bytes());
    push_liwk_param(&mut out, b"vp1 ", &p1);
    let mut p2 = Vec::with_capacity(8);
    p2.extend_from_slice(&vp2[0].to_le_bytes());
    p2.extend_from_slice(&vp2[1].to_le_bytes());
    push_liwk_param(&mut out, b"vp2 ", &p2);
    let mut org = Vec::with_capacity(8);
    org.extend_from_slice(&origin[0].to_le_bytes());
    org.extend_from_slice(&origin[1].to_le_bytes());
    push_liwk_param(&mut out, b"orig", &org);
    push_liwk_param(&mut out, b"grid", &grid.to_le_bytes());
    push_liwk_param(&mut out, b"snap", &[1u8]);
    out.extend_from_slice(&0u32.to_le_bytes());
    out
}

#[test]
fn cycle2_hardening_limits_hierarchy_intg_and_selection_mask() {
    // 1. Deeply nested folders (> 64 levels) return InvalidFormat cleanly (no stack overflow).
    for use_explicit_parent in [false, true] {
        let mut deep_chunks = Vec::new();
        for id in 1u32..=70 {
            let depth = if use_explicit_parent { 0 } else { id - 1 };
            deep_chunks.push((
                *b"layr",
                id,
                build_layr_chunk(&LayrBuilder {
                    id,
                    link_group_id: 0,
                    name_number: 0,
                    pfid: (use_explicit_parent && id > 1).then_some(id - 1),
                    kind: b"fold",
                    tile_x: 0,
                    tile_y: 0,
                    tile_w: 0,
                    tile_h: 0,
                    blend: b"pass",
                    opacity: 100,
                    flags: 0x0001_0000 | depth,
                    name: "F",
                    fringe: None,
                    has_texture: false,
                    lmsk: None,
                }),
            ));
        }
        let deep_bytes = assemble_sai2_file(64, 64, 0, 0x00, 0xff808080, &deep_chunks);
        assert!(matches!(
            decode_sai2_bytes(&deep_bytes),
            Err(StorageError::InvalidFormat(message)) if message.contains("folder nesting depth")
        ));
    }

    // 2. Empty text layer (no decodable paint, omitted) -> falls back to strict intg.
    let intg = encode_intg_solid(64, 64, [0, 255, 0, 255]);
    let blank_norm_chunks = vec![
        (
            *b"layr",
            1,
            build_layr_chunk(&LayrBuilder {
                id: 1,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"text",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "UncachedText",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (*b"intg", 0, intg.clone()),
    ];
    let blank_norm_bytes = assemble_sai2_file(64, 64, 0, 0x00, 0xff808080, &blank_norm_chunks);
    let blank_out = decode_sai2_bytes(&blank_norm_bytes).unwrap();
    assert!(blank_out.report.used_integrated_fallback);

    // 3. Strict intg marker verification rejects malformed tile framing.
    let mut bad_intg = intg;
    bad_intg[4 + 4] = 0x00; // corrupt leading 0xff marker of first intg tile
    let bad_intg_chunks = vec![(*b"intg", 0, bad_intg)];
    let bad_intg_bytes = assemble_sai2_file(64, 64, 0, 0x00, 0xff808080, &bad_intg_chunks);
    assert!(matches!(
        decode_sai2_bytes(&bad_intg_bytes),
        Err(StorageError::CorruptData(_))
    ));

    // 4. Extreme negative block origin returns InvalidFormat instead of overflow/panic.
    let neg_chunks = vec![
        (
            *b"layr",
            1,
            build_layr_chunk(&LayrBuilder {
                id: 1,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"norm",
                tile_x: i32::MIN,
                tile_y: 0,
                tile_w: 1,
                tile_h: 1,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "ExtremeOrigin",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (
            *b"lpix",
            1,
            encode_sparse_blocks(
                i32::MIN,
                0,
                1,
                1,
                &[(i32::MIN, 0, BlockFill::Solid([0x4000, 0, 0, 0x4000]))],
            ),
        ),
    ];
    let neg_bytes = assemble_sai2_file(64, 64, 0, 0x00, 0xff808080, &neg_chunks);
    assert!(matches!(
        decode_sai2_bytes(&neg_bytes),
        Err(StorageError::InvalidFormat(_))
    ));

    // 5. Standalone dpcm `mask` selection chunk + mask tile budget + max_file_bytes check.
    let sel_dpcm = encode_sparse_blocks::<1>(0, 0, 2, 2, &[(0, 0, BlockFill::Solid([0x4000]))]);
    let sel_chunks = vec![
        (
            *b"layr",
            1,
            build_layr_chunk(&LayrBuilder {
                id: 1,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"norm",
                tile_x: 0,
                tile_y: 0,
                tile_w: 1,
                tile_h: 1,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "Base",
                fringe: None,
                has_texture: false,
                lmsk: Some((1, 0, 0, 1, 1, [1, 1, 1, 0])),
            }),
        ),
        (
            *b"lpix",
            1,
            encode_sparse_blocks(
                0,
                0,
                1,
                1,
                &[(0, 0, BlockFill::Solid([0x4000, 0, 0, 0x4000]))],
            ),
        ),
        (
            *b"mpix",
            1,
            encode_sparse_blocks::<1>(0, 0, 1, 1, &[(0, 0, BlockFill::Solid([0x4000]))]),
        ),
        (*b"mask", 1, sel_dpcm),
    ];
    let sel_bytes = assemble_sai2_file(64, 64, 0, 0x00, 0xff808080, &sel_chunks);
    let sel_out = decode_sai2_bytes(&sel_bytes).unwrap();
    let selection = sel_out
        .selection_mask
        .as_ref()
        .expect("dpcm selection mask should decode");
    assert!(!selection.is_empty());
    assert!(selection.is_selected(4, 4));
    assert!(!selection.is_selected(40, 40));

    assert!(matches!(
        decode_sai2_bytes_with_limits(
            &sel_bytes,
            Sai2DecodeLimits {
                max_mask_tile_entries: 0,
                ..Sai2DecodeLimits::default()
            }
        ),
        Err(StorageError::InvalidFormat(_))
    ));

    let tmp_limit =
        std::env::temp_dir().join(format!("saier_m8_file_limit_{}.sai2", std::process::id()));
    std::fs::write(&tmp_limit, &sel_bytes).unwrap();
    let over_limit = import_sai2_from_path_with_limits(
        &tmp_limit,
        Sai2DecodeLimits {
            max_file_bytes: 32,
            ..Sai2DecodeLimits::default()
        },
    );
    let _ = std::fs::remove_file(&tmp_limit);
    assert!(matches!(over_limit, Err(StorageError::InvalidFormat(_))));
}

#[test]
fn imports_liwk_vector_strokes_and_pers_perspective_rulers() {
    let liwk_payload = encode_liwk_single_stroke(
        101,
        [0x4000, 0x1000, 0x0800, 0x4000],
        6.0,
        0.9,
        1,
        &[([8.0, 12.0], 0.5), ([24.0, 28.0], 0.9), ([52.0, 44.0], 0.4)],
    );
    let pers_payload = encode_pers_2p_chunk([-80.0, 32.0], [180.0, 32.0], [64.0, 32.0], 8);
    let bad_pers_payload = b"persXXXX".to_vec();

    let chunks = vec![
        (
            *b"layr",
            10,
            build_layr_chunk(&LayrBuilder {
                id: 10,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"liwk",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "InksVector",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (*b"liwk", 10, liwk_payload),
        (
            *b"layr",
            11,
            build_layr_chunk(&LayrBuilder {
                id: 11,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"pers",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "2PRuler",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (*b"pers", 11, pers_payload),
        (
            *b"layr",
            12,
            build_layr_chunk(&LayrBuilder {
                id: 12,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"pers",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "UnknownRuler",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (*b"pers", 12, bad_pers_payload),
    ];

    let bytes = assemble_sai2_file(64, 64, 0, 0x00, 0xffffffff, &chunks);
    let outcome = decode_sai2_bytes(&bytes).unwrap();
    assert_eq!(outcome.report.imported_vector_layer_count, 1);
    assert_eq!(outcome.report.imported_ruler_count, 1);
    assert!(!outcome.report.used_integrated_fallback);
    assert!(outcome
        .report
        .diagnostics
        .iter()
        .any(|d| d.code == "perspective_ruler_unsupported_variant"));

    let snap = outcome.store.snapshot("main").unwrap();
    let mut found_vec = None;
    let mut found_ruler = None;
    for child in &snap.node(snap.root_id).unwrap().children {
        let node = snap.node(*child).unwrap();
        match &node.content {
            NodeContent::Vector {
                strokes,
                cached_tiles,
            } => {
                found_vec = Some((node.name.clone(), strokes.clone(), cached_tiles.is_empty()));
            }
            NodeContent::Ruler(spec) => {
                found_ruler = Some((node.name.clone(), spec.clone()));
            }
            _ => {}
        }
    }

    let (vec_name, strokes, cache_empty) = found_vec.expect("liwk should import as Vector node");
    assert_eq!(vec_name, "InksVector");
    assert!(!cache_empty);
    assert_eq!(strokes.len(), 1);
    assert!((strokes[0].color[0] - 1.0).abs() < 1e-4);
    assert!(strokes[0].points.len() >= 3);

    // Vector layer composites visibly and supports vector editing operations
    let rgba = composite_roi(&snap, outcome.store.pool(), RectU32::new(0, 0, 64, 64));
    assert!(rgba
        .as_chunks::<4>()
        .0
        .iter()
        .any(|px| px[0] > 180 && px[3] > 200));

    let mut next_id = 500u64;
    let after_erase = erase_vector_strokes_at(
        &strokes,
        [24.0, 28.0],
        20.0,
        VectorEraseMode::WholeStroke,
        &mut next_id,
    );
    assert!(after_erase.is_empty());

    let (ruler_name, spec) = found_ruler.expect("pers should import as Ruler node");
    assert_eq!(ruler_name, "2PRuler");
    assert_eq!(spec.kind, RulerLayerKind::Perspective2P);
    assert_eq!(spec.vp_a, [-80.0, 32.0]);
    assert_eq!(spec.vp_b, [180.0, 32.0]);
    assert_eq!(spec.grid_density, 8);
    assert!(spec.snap_enabled);
}

type TestLiwkAnchor = ([f64; 2], [f64; 2], [f64; 2], f32, f32);

#[allow(clippy::too_many_arguments)]
fn encode_liwk_stroke_with_pressures(
    stroke_id: u32,
    rgba14: [u16; 4],
    brush_size: f32,
    anchors: &[TestLiwkAnchor],
    pressure_pts: &[(u32, f64, f32, f32)],
) -> Vec<u8> {
    let mut strk = Vec::new();
    strk.extend_from_slice(&1u32.to_le_bytes());
    strk.extend_from_slice(&0u32.to_le_bytes());

    let mut scol = Vec::with_capacity(8);
    scol.extend_from_slice(&rgba14[2].to_le_bytes());
    scol.extend_from_slice(&rgba14[1].to_le_bytes());
    scol.extend_from_slice(&rgba14[0].to_le_bytes());
    scol.extend_from_slice(&rgba14[3].to_le_bytes());
    push_liwk_param(&mut strk, b"scol", &scol);

    let mut inkd = vec![0u8; 24];
    inkd[0..4].copy_from_slice(&brush_size.to_le_bytes());
    inkd[4..8].copy_from_slice(&1.0f32.to_le_bytes());
    push_liwk_param(&mut strk, b"inkd", &inkd);
    strk.extend_from_slice(&0u32.to_le_bytes());

    strk.extend_from_slice(&stroke_id.to_le_bytes());
    let mut hdr = [0u8; 32];
    hdr[0..4].copy_from_slice(&stroke_id.to_le_bytes());
    strk.extend_from_slice(&hdr);

    for (idx, &(pos, ctrl_before, ctrl_after, pressure, width_scale)) in anchors.iter().enumerate()
    {
        let pt_id = (idx + 1) as u32;
        strk.extend_from_slice(&pt_id.to_le_bytes());
        strk.extend_from_slice(&pos[0].to_le_bytes());
        strk.extend_from_slice(&pos[1].to_le_bytes());
        strk.extend_from_slice(&ctrl_before[0].to_le_bytes());
        strk.extend_from_slice(&ctrl_before[1].to_le_bytes());
        strk.extend_from_slice(&ctrl_after[0].to_le_bytes());
        strk.extend_from_slice(&ctrl_after[1].to_le_bytes());
        strk.extend_from_slice(&pressure.to_le_bytes());
        strk.extend_from_slice(&width_scale.to_le_bytes());
        strk.extend_from_slice(&0u32.to_le_bytes());
    }
    strk.extend_from_slice(&0u32.to_le_bytes());

    let mut current_seg: Option<u32> = None;
    for (idx, &(seg_start_id, curve_param, pressure, width_scale)) in
        pressure_pts.iter().enumerate()
    {
        if current_seg != Some(seg_start_id) {
            if current_seg.is_some() {
                strk.extend_from_slice(&0u32.to_le_bytes());
            }
            strk.extend_from_slice(&seg_start_id.to_le_bytes());
            current_seg = Some(seg_start_id);
        }
        let pp_id = (idx + 100) as u32;
        strk.extend_from_slice(&pp_id.to_le_bytes());
        strk.extend_from_slice(&curve_param.to_le_bytes());
        strk.extend_from_slice(&pressure.to_le_bytes());
        strk.extend_from_slice(&width_scale.to_le_bytes());
        strk.extend_from_slice(&0u32.to_le_bytes());
    }
    if current_seg.is_some() {
        strk.extend_from_slice(&0u32.to_le_bytes());
    }
    strk.extend_from_slice(&0u32.to_le_bytes());

    let mut liwk = Vec::new();
    liwk.extend_from_slice(b"strk");
    liwk.extend_from_slice(&(strk.len() as u32).to_le_bytes());
    liwk.extend_from_slice(&strk);
    liwk.extend_from_slice(&0u32.to_le_bytes());
    liwk
}

#[test]
fn codex_m8_fixes_vector_budget_alpha_lock_pressure_arc_length_ruler_fallback_and_limits() {
    // 1. [P1] Vector stroke rasterization enforces tile budget and ignores huge out-of-bounds coordinates.
    let multi_tile_liwk = encode_liwk_single_stroke(
        1,
        [0x4000, 0, 0, 0x4000],
        8.0,
        1.0,
        0,
        &[([16.0, 16.0], 1.0), ([900.0, 900.0], 1.0)],
    );
    let budget_chunks = vec![
        (
            *b"layr",
            1,
            build_layr_chunk(&LayrBuilder {
                id: 1,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"liwk",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "WideVec",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (*b"liwk", 1, multi_tile_liwk),
    ];
    let budget_bytes = assemble_sai2_file(1024, 1024, 0, 0x00, 0xffffffff, &budget_chunks);
    assert!(matches!(
        decode_sai2_bytes_with_limits(
            &budget_bytes,
            Sai2DecodeLimits {
                max_decoded_tiles: 1,
                ..Sai2DecodeLimits::default()
            }
        ),
        Err(StorageError::InvalidFormat(_))
    ));

    // Extreme out-of-bounds anchor (1e9) completes quickly without OOM or panic.
    let huge_oob_liwk = encode_liwk_single_stroke(
        2,
        [0, 0, 0x4000, 0x4000],
        4.0,
        1.0,
        0,
        &[([-1.0e9, 32.0], 1.0), ([1.0e9, 32.0], 1.0)],
    );
    let oob_chunks = vec![
        (
            *b"layr",
            1,
            build_layr_chunk(&LayrBuilder {
                id: 1,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"liwk",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "HugeOob",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (*b"liwk", 1, huge_oob_liwk),
    ];
    let oob_bytes = assemble_sai2_file(64, 64, 0, 0x00, 0xffffffff, &oob_chunks);
    assert!(decode_sai2_bytes(&oob_bytes).is_ok());

    // 2. [P2] Alpha-locked `liwk` layer renders visible strokes and preserves lock_alpha on layer node.
    let locked_liwk = encode_liwk_single_stroke(
        3,
        [0x4000, 0, 0, 0x4000],
        6.0,
        1.0,
        0,
        &[([8.0, 32.0], 1.0), ([56.0, 32.0], 1.0)],
    );
    let locked_chunks = vec![
        (
            *b"layr",
            1,
            build_layr_chunk(&LayrBuilder {
                id: 1,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"liwk",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0100, // visible + lock_alpha
                name: "LockedVec",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (*b"liwk", 1, locked_liwk),
    ];
    let locked_bytes = assemble_sai2_file(64, 64, 0, 0x00, 0xffffffff, &locked_chunks);
    let locked_out = decode_sai2_bytes(&locked_bytes).unwrap();
    let locked_snap = locked_out.store.snapshot("main").unwrap();
    let locked_rgba = composite_roi(
        &locked_snap,
        locked_out.store.pool(),
        RectU32::new(0, 0, 64, 64),
    );
    assert!(
        locked_rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[0] > 180 && px[3] > 200),
        "alpha-locked liwk layer must render existing strokes visibly"
    );
    let vec_node = locked_snap
        .nodes
        .values()
        .find(|n| n.name == "LockedVec")
        .unwrap();
    assert!(vec_node.lock_alpha);
    if let NodeContent::Vector { strokes, .. } = &vec_node.content {
        assert!(!strokes[0].lock_alpha());
    } else {
        panic!("expected Vector node");
    }

    // 3. [P2] Pressure taper (`0.0`), `> 1.0` pressure scaling (`5.0`), & arc-length Bezier lookup.
    // Handles strongly skewed toward start `(0, 0)` so arc-length `0.5` has much higher `x` than raw `t = 0.5`.
    // Wait: P0=(0,0), C1=(0,0), C2=(0,0), P3=(100,0): B(t) = (t^3 * 100, 0).
    // At raw t=0.5, x = 12.5! At arc-length 0.5 (halfway along 0..100), x = 50.0 (t = 0.5^(1/3) ≈ 0.7937)!
    let skewed_liwk = encode_liwk_stroke_with_pressures(
        4,
        [0x4000, 0, 0, 0x4000],
        4.0,
        &[
            ([0.0, 20.0], [0.0, 20.0], [0.0, 20.0], 0.0, 1.0),
            ([100.0, 20.0], [0.0, 20.0], [100.0, 20.0], 1.0, 1.0),
        ],
        &[(1, 0.5, 5.0, 1.0)],
    );
    let skewed_chunks = vec![
        (
            *b"layr",
            1,
            build_layr_chunk(&LayrBuilder {
                id: 1,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"liwk",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "ArcPressure",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (*b"liwk", 1, skewed_liwk),
    ];
    let skewed_bytes = assemble_sai2_file(128, 64, 0, 0x00, 0xffffffff, &skewed_chunks);
    let skewed_out = decode_sai2_bytes(&skewed_bytes).unwrap();
    let skewed_snap = skewed_out.store.snapshot("main").unwrap();
    let skewed_node = skewed_snap
        .nodes
        .values()
        .find(|n| n.name == "ArcPressure")
        .unwrap();
    let NodeContent::Vector { strokes, .. } = &skewed_node.content else {
        panic!("expected Vector node");
    };
    let st = &strokes[0];
    assert!(
        (st.width - 20.0).abs() < 1e-3,
        "brush_size=4 * max_pressure=5.0 should scale stroke width to 20.0, got {}",
        st.width
    );
    assert!(
        st.points.first().unwrap().pressure.abs() < 1e-4,
        "zero-pressure taper start must stay 0.0"
    );
    assert!(
        (st.points.last().unwrap().pressure - 0.2).abs() < 1e-3,
        "1.0 pressure anchor relative to max 5.0 should be 0.2"
    );
    let spike_pt = st
        .points
        .iter()
        .find(|p| p.pressure > 0.9)
        .expect("5.0 pressure point should normalize to 1.0");
    assert!(
        (spike_pt.x - 50.0).abs() < 3.5,
        "arc-length 0.5 point should sit near x=50 rather than raw t=0.5 x=12.5, got {}",
        spike_pt.x
    );

    // 4. [P2] Preserve decoded `pers` rulers when falling back to `intg` (e.g. omitted text + preview intg).
    let intg = encode_intg_solid(64, 64, [20, 40, 200, 255]);
    let pers = encode_pers_2p_chunk([-50.0, 32.0], [150.0, 32.0], [32.0, 32.0], 6);
    let ruler_fallback_chunks = vec![
        (
            *b"layr",
            1,
            build_layr_chunk(&LayrBuilder {
                id: 1,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"text",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "UncachedText",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (
            *b"layr",
            2,
            build_layr_chunk(&LayrBuilder {
                id: 2,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"pers",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "Template2P",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (*b"pers", 2, pers),
        (*b"intg", 0, intg),
    ];
    let rf_bytes = assemble_sai2_file(64, 64, 0, 0x00, 0xffffffff, &ruler_fallback_chunks);
    let rf_out = decode_sai2_bytes(&rf_bytes).unwrap();
    assert!(rf_out.report.used_integrated_fallback);
    assert_eq!(rf_out.report.imported_layer_count, 1);
    assert_eq!(rf_out.report.imported_ruler_count, 1);
    let rf_snap = rf_out.store.snapshot("main").unwrap();
    assert!(rf_snap
        .nodes
        .values()
        .any(|n| matches!(n.content, NodeContent::Ruler(_)) && n.name == "Template2P"));

    // 5. [P3] Byte-slice `max_file_bytes` & deduplicated 1-tile attached mask budget.
    assert!(matches!(
        decode_sai2_bytes_with_limits(
            &rf_bytes,
            Sai2DecodeLimits {
                max_file_bytes: 16,
                ..Sai2DecodeLimits::default()
            }
        ),
        Err(StorageError::InvalidFormat(_))
    ));

    let single_tile_mask_chunks = vec![
        (
            *b"layr",
            1,
            build_layr_chunk(&LayrBuilder {
                id: 1,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"norm",
                tile_x: 0,
                tile_y: 0,
                tile_w: 1,
                tile_h: 1,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "OneTile",
                fringe: None,
                has_texture: false,
                lmsk: Some((1, 0, 0, 1, 1, [1, 1, 1, 0])),
            }),
        ),
        (
            *b"lpix",
            1,
            encode_sparse_blocks(
                0,
                0,
                1,
                1,
                &[(0, 0, BlockFill::Solid([0x4000, 0, 0, 0x4000]))],
            ),
        ),
        (
            *b"mpix",
            1,
            encode_sparse_blocks::<1>(0, 0, 1, 1, &[(0, 0, BlockFill::Solid([0x4000]))]),
        ),
    ];
    let one_tile_bytes = assemble_sai2_file(64, 64, 0, 0x00, 0xffffffff, &single_tile_mask_chunks);
    assert!(decode_sai2_bytes_with_limits(
        &one_tile_bytes,
        Sai2DecodeLimits {
            max_mask_tile_entries: 1,
            ..Sai2DecodeLimits::default()
        }
    )
    .is_ok());
}

#[test]
fn codex_p1_p2_sai2_fidelity_work_budget_duplicate_id_linear_srgb_and_templates() {
    // 1. [P1] Duplicate anchor ID in `liwk` returns CorruptData instead of quadratic pressure replay.
    let dup_liwk = {
        let mut base = encode_liwk_stroke_with_pressures(
            1,
            [0x4000, 0, 0, 0x4000],
            4.0,
            &[
                ([10.0, 10.0], [10.0, 10.0], [10.0, 10.0], 1.0, 1.0),
                ([30.0, 30.0], [30.0, 30.0], [30.0, 30.0], 1.0, 1.0),
            ],
            &[],
        );
        // Second anchor point starts right after 8-byte strk header + params + cid + 32-byte stroke hdr + 64-byte point 1.
        // Locate point_id=2 (little endian 2u32 at offset where pos1=(30.0)) and patch it to 1u32.
        let pos = base
            .windows(8)
            .position(|w| w == 30.0f64.to_le_bytes())
            .expect("should find second anchor X coordinate");
        base[pos - 4..pos].copy_from_slice(&1u32.to_le_bytes());
        base
    };
    let dup_chunks = vec![
        (
            *b"layr",
            1,
            build_layr_chunk(&LayrBuilder {
                id: 1,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"liwk",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "DupIdVec",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (*b"liwk", 1, dup_liwk),
    ];
    let dup_bytes = assemble_sai2_file(64, 64, 0, 0x00, 0xffffffff, &dup_chunks);
    assert!(matches!(
        decode_sai2_bytes(&dup_bytes),
        Err(StorageError::CorruptData(_))
    ));

    // 2. [P1] Vector rasterization cumulative pixel-work budget rejects heavy single-tile overlaps.
    let dense_liwk = encode_liwk_single_stroke(
        2,
        [0x4000, 0, 0, 0x4000],
        40.0,
        1.0,
        0,
        &[([32.0, 32.0], 1.0), ([180.0, 180.0], 1.0)],
    );
    let work_chunks = vec![
        (
            *b"layr",
            1,
            build_layr_chunk(&LayrBuilder {
                id: 1,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"liwk",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "WorkBudget",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (*b"liwk", 1, dense_liwk),
    ];
    let work_bytes = assemble_sai2_file(256, 256, 0, 0x00, 0xffffffff, &work_chunks);
    assert!(matches!(
        decode_sai2_bytes_with_limits(
            &work_bytes,
            Sai2DecodeLimits {
                max_vector_work_pixels: 500,
                ..Sai2DecodeLimits::default()
            }
        ),
        Err(StorageError::InvalidFormat(_))
    ));

    // 3. [P1] Full-pressure 8px dot at (32, 32) renders with ~8px diameter (not 2.5x = 20px).
    let dot_liwk = encode_liwk_single_stroke(
        3,
        [0x4000, 0, 0, 0x4000],
        8.0,
        1.0,
        0,
        &[([32.0, 32.0], 1.0)],
    );
    let dot_chunks = vec![
        (
            *b"layr",
            1,
            build_layr_chunk(&LayrBuilder {
                id: 1,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"liwk",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "Dot8px",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (*b"liwk", 1, dot_liwk),
    ];
    let dot_bytes = assemble_sai2_file(64, 64, 0, 0x00, 0x00000000, &dot_chunks);
    let dot_out = decode_sai2_bytes(&dot_bytes).unwrap();
    let dot_snap = dot_out.store.snapshot("main").unwrap();
    let dot_rgba = composite_roi(&dot_snap, dot_out.store.pool(), RectU32::new(0, 0, 64, 64));
    let px_at = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 64 + x) * 4;
        [
            dot_rgba[i],
            dot_rgba[i + 1],
            dot_rgba[i + 2],
            dot_rgba[i + 3],
        ]
    };
    assert!(px_at(32, 32)[3] > 200, "center (32, 32) must be opaque");
    assert_eq!(
        px_at(32 + 8, 32)[3],
        0,
        "8px-diameter dot must not extend 8px from center (no 2.5x bloat)"
    );

    // 4. [P2] Mid-gray `scol` [0x2000, 0x2000, 0x2000, 0x4000] renders to linear ~127-128 sRGB,
    // matching an identically-colored `lpix` raster layer.
    let gray_liwk = encode_liwk_single_stroke(
        4,
        [0x2000, 0x2000, 0x2000, 0x4000],
        24.0,
        1.0,
        0,
        &[([16.0, 16.0], 1.0), ([48.0, 16.0], 1.0)],
    );
    let gray_vec_chunks = vec![
        (
            *b"layr",
            1,
            build_layr_chunk(&LayrBuilder {
                id: 1,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"liwk",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "GrayVec",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (*b"liwk", 1, gray_liwk),
    ];
    let gray_vec_bytes = assemble_sai2_file(64, 64, 0, 0x00, 0x00000000, &gray_vec_chunks);
    let gray_vec_out = decode_sai2_bytes(&gray_vec_bytes).unwrap();
    let gray_vec_snap = gray_vec_out.store.snapshot("main").unwrap();
    let gray_vec_rgba = composite_roi(
        &gray_vec_snap,
        gray_vec_out.store.pool(),
        RectU32::new(0, 0, 64, 64),
    );
    let mid = ((16 * 64 + 32) * 4) as usize;
    assert!(
        (i32::from(gray_vec_rgba[mid]) - 128).abs() <= 2,
        "midgray linear-sRGB liwk stroke should composite near 128, got {}",
        gray_vec_rgba[mid]
    );

    // 5. [P2] Blank template with valid empty `norm` layer + `fold` + `intg` preserves layer structure.
    let tpl_intg = encode_intg_solid(64, 64, [255, 255, 255, 255]);
    let tpl_chunks = vec![
        (
            *b"layr",
            1,
            build_layr_chunk(&LayrBuilder {
                id: 1,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"fold",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"pass",
                opacity: 100,
                flags: 0x0001_0000,
                name: "TemplateFolder",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (
            *b"layr",
            2,
            build_layr_chunk(&LayrBuilder {
                id: 2,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"norm",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0001,
                name: "EmptySketch",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (*b"intg", 0, tpl_intg),
    ];
    let tpl_bytes = assemble_sai2_file(64, 64, 0, 0x00, 0x00ffffff, &tpl_chunks);
    let tpl_out = decode_sai2_bytes(&tpl_bytes).unwrap();
    assert!(!tpl_out.report.used_integrated_fallback);
    assert_eq!(tpl_out.report.imported_layer_count, 1);
    assert_eq!(tpl_out.report.imported_group_count, 1);
    let tpl_snap = tpl_out.store.snapshot("main").unwrap();
    assert!(tpl_snap.nodes.values().any(|n| n.name == "EmptySketch"));

    // 6. [P2] Pen tip `1` stays on `"pen"` preset with hardness `0.65`, and 1% edge pressure point is retained
    // & interpolated into curved segments instead of being discarded.
    let tip_bytes_raw = {
        let mut strk = Vec::new();
        strk.extend_from_slice(&1u32.to_le_bytes());
        strk.extend_from_slice(&0u32.to_le_bytes());
        let scol = [0u16, 0u16, 0x4000u16, 0x4000u16];
        let mut scol_bytes = Vec::with_capacity(8);
        for c in scol {
            scol_bytes.extend_from_slice(&c.to_le_bytes());
        }
        push_liwk_param(&mut strk, b"scol", &scol_bytes);
        let mut inkd = vec![0u8; 24];
        inkd[0..4].copy_from_slice(&6.0f32.to_le_bytes());
        inkd[4..8].copy_from_slice(&1.0f32.to_le_bytes());
        inkd[20..24].copy_from_slice(&1u32.to_le_bytes()); // pen_tip_type = 1
        push_liwk_param(&mut strk, b"inkd", &inkd);
        strk.extend_from_slice(&0u32.to_le_bytes());
        strk.extend_from_slice(&5u32.to_le_bytes());
        let mut hdr = [0u8; 32];
        hdr[0..4].copy_from_slice(&5u32.to_le_bytes());
        strk.extend_from_slice(&hdr);
        for (i, &(pos, cb, ca, pr)) in [
            ([0.0f64, 0.0], [0.0f64, 0.0], [30.0f64, 40.0], 0.2f32),
            ([100.0f64, 0.0], [70.0f64, 40.0], [100.0f64, 0.0], 0.2f32),
        ]
        .iter()
        .enumerate()
        {
            strk.extend_from_slice(&((i + 1) as u32).to_le_bytes());
            strk.extend_from_slice(&pos[0].to_le_bytes());
            strk.extend_from_slice(&pos[1].to_le_bytes());
            strk.extend_from_slice(&cb[0].to_le_bytes());
            strk.extend_from_slice(&cb[1].to_le_bytes());
            strk.extend_from_slice(&ca[0].to_le_bytes());
            strk.extend_from_slice(&ca[1].to_le_bytes());
            strk.extend_from_slice(&pr.to_le_bytes());
            strk.extend_from_slice(&1.0f32.to_le_bytes());
            strk.extend_from_slice(&0u32.to_le_bytes());
        }
        strk.extend_from_slice(&0u32.to_le_bytes());
        // segment 1 pressure control at 0.01 (1% -> would be dropped by old >0.02 threshold) and 0.15
        strk.extend_from_slice(&1u32.to_le_bytes());
        strk.extend_from_slice(&100u32.to_le_bytes());
        strk.extend_from_slice(&0.01f64.to_le_bytes());
        strk.extend_from_slice(&0.9f32.to_le_bytes());
        strk.extend_from_slice(&1.0f32.to_le_bytes());
        strk.extend_from_slice(&0u32.to_le_bytes());
        strk.extend_from_slice(&101u32.to_le_bytes());
        strk.extend_from_slice(&0.15f64.to_le_bytes());
        strk.extend_from_slice(&0.9f32.to_le_bytes());
        strk.extend_from_slice(&1.0f32.to_le_bytes());
        strk.extend_from_slice(&0u32.to_le_bytes());
        strk.extend_from_slice(&0u32.to_le_bytes());
        strk.extend_from_slice(&0u32.to_le_bytes());
        let mut liwk = Vec::new();
        liwk.extend_from_slice(b"strk");
        liwk.extend_from_slice(&(strk.len() as u32).to_le_bytes());
        liwk.extend_from_slice(&strk);
        liwk.extend_from_slice(&0u32.to_le_bytes());
        liwk
    };
    let tip_chunks = vec![
        (
            *b"layr",
            1,
            build_layr_chunk(&LayrBuilder {
                id: 1,
                link_group_id: 0,
                name_number: 0,
                pfid: None,
                kind: b"liwk",
                tile_x: 0,
                tile_y: 0,
                tile_w: 0,
                tile_h: 0,
                blend: b"norm",
                opacity: 100,
                flags: 0x0001_0000,
                name: "SoftTipVec",
                fringe: None,
                has_texture: false,
                lmsk: None,
            }),
        ),
        (*b"liwk", 1, tip_bytes_raw),
    ];
    let tip_bytes = assemble_sai2_file(128, 64, 0, 0x00, 0xffffffff, &tip_chunks);
    let tip_out = decode_sai2_bytes(&tip_bytes).unwrap();
    let tip_snap = tip_out.store.snapshot("main").unwrap();
    let tip_node = tip_snap
        .nodes
        .values()
        .find(|n| n.name == "SoftTipVec")
        .unwrap();
    let NodeContent::Vector { strokes, .. } = &tip_node.content else {
        panic!("expected Vector node");
    };
    assert_eq!(strokes[0].brush_preset_id, "pen");
    assert_eq!(
        strokes[0].style.as_ref().and_then(|s| s.hardness),
        Some(0.65)
    );
    // Pressure control at 0.01 was retained (anchor + 0.01 + 0.15 + curvature samples + end anchor >= 6 points)
    assert!(strokes[0].points.len() >= 6);
    assert!(strokes[0]
        .points
        .iter()
        .any(|p| p.pressure > 0.85 && p.x < 5.0));

    // Duplicate single-object-ID layer chunk (two `liwk` chunks for layer_id=1) is rejected.
    let dup_bytes = assemble_sai2_file(
        64,
        64,
        0,
        0x00,
        0xffffffff,
        &[
            (
                *b"layr",
                1,
                build_layr_chunk(&LayrBuilder {
                    id: 1,
                    link_group_id: 0,
                    name_number: 0,
                    pfid: None,
                    kind: b"liwk",
                    tile_x: 0,
                    tile_y: 0,
                    tile_w: 0,
                    tile_h: 0,
                    blend: b"norm",
                    opacity: 100,
                    flags: 0x0001_0000,
                    name: "DupVec",
                    fringe: None,
                    has_texture: false,
                    lmsk: None,
                }),
            ),
            (
                *b"liwk",
                1,
                encode_liwk_single_stroke(
                    1,
                    [0, 0, 0, 0x4000],
                    4.0,
                    1.0,
                    0,
                    &[([4.0, 4.0], 1.0), ([20.0, 20.0], 1.0)],
                ),
            ),
            (
                *b"liwk",
                1,
                encode_liwk_single_stroke(
                    2,
                    [0x4000, 0, 0, 0x4000],
                    4.0,
                    1.0,
                    0,
                    &[([8.0, 8.0], 1.0), ([30.0, 30.0], 1.0)],
                ),
            ),
        ],
    );
    assert!(matches!(
        decode_sai2_bytes(&dup_bytes),
        Err(StorageError::InvalidFormat(_))
    ));

    // Straight 2-point segment with an endpoint pressure override at curve_parameter=1.0
    // carries that resolved pressure onto the destination anchor even without interior samples.
    let end_p_bytes = assemble_sai2_file(
        64,
        64,
        0,
        0x00,
        0xffffffff,
        &[
            (
                *b"layr",
                1,
                build_layr_chunk(&LayrBuilder {
                    id: 1,
                    link_group_id: 0,
                    name_number: 0,
                    pfid: None,
                    kind: b"liwk",
                    tile_x: 0,
                    tile_y: 0,
                    tile_w: 0,
                    tile_h: 0,
                    blend: b"norm",
                    opacity: 100,
                    flags: 0x0001_0000,
                    name: "EndPressure",
                    fringe: None,
                    has_texture: false,
                    lmsk: None,
                }),
            ),
            (
                *b"liwk",
                1,
                encode_liwk_stroke_with_pressures(
                    1,
                    [0, 0, 0, 0x4000],
                    8.0,
                    &[
                        ([8.0, 32.0], [8.0, 32.0], [8.0, 32.0], 0.5, 1.0),
                        ([56.0, 32.0], [56.0, 32.0], [56.0, 32.0], 0.5, 1.0),
                    ],
                    &[(1, 1.0, 0.25, 1.0)],
                ),
            ),
        ],
    );
    let end_p_out = decode_sai2_bytes(&end_p_bytes).unwrap();
    let end_p_snap = end_p_out.store.snapshot("main").unwrap();
    let end_p_node = end_p_snap
        .nodes
        .values()
        .find(|n| n.name == "EndPressure")
        .unwrap();
    let NodeContent::Vector {
        strokes: ep_strokes,
        ..
    } = &end_p_node.content
    else {
        panic!("expected Vector node");
    };
    let last_pt = ep_strokes[0].points.last().unwrap();
    assert!(
        (last_pt.pressure - 0.25).abs() < 1e-4,
        "expected carried endpoint pressure 0.25, got {}",
        last_pt.pressure
    );

    // Empty valid `liwk` layer (0 strokes) is preserved as an editable empty Vector layer.
    let empty_liwk_bytes = assemble_sai2_file(
        64,
        64,
        0,
        0x00,
        0xffffffff,
        &[
            (
                *b"layr",
                1,
                build_layr_chunk(&LayrBuilder {
                    id: 1,
                    link_group_id: 0,
                    name_number: 0,
                    pfid: None,
                    kind: b"liwk",
                    tile_x: 0,
                    tile_y: 0,
                    tile_w: 0,
                    tile_h: 0,
                    blend: b"norm",
                    opacity: 100,
                    flags: 0x0001_0000,
                    name: "EmptyVec",
                    fringe: None,
                    has_texture: false,
                    lmsk: None,
                }),
            ),
            (*b"liwk", 1, 0u32.to_le_bytes().to_vec()),
        ],
    );
    let empty_out = decode_sai2_bytes(&empty_liwk_bytes).unwrap();
    assert!(!empty_out.report.used_integrated_fallback);
    assert_eq!(empty_out.report.imported_vector_layer_count, 1);
    let empty_snap = empty_out.store.snapshot("main").unwrap();
    let empty_node = empty_snap
        .nodes
        .values()
        .find(|n| n.name == "EmptyVec")
        .unwrap();
    assert!(matches!(
        &empty_node.content,
        NodeContent::Vector { strokes, .. } if strokes.is_empty()
    ));
}
