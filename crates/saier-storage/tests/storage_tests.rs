use saier_brush::BrushDab;
use saier_command::{
    AuthorKind, CommitId, DocumentStore, KernelCommand, LiveStrokeSession, NodeKind,
    NodePropsPatch, TreeOp,
};
use saier_scene::{
    f32_to_u16, BlendMode, ColorGamut, ColorProfile, NodeContent, NodeId, SemanticMeta,
    SemanticRole, TileBuffer, TileCoord,
};
use saier_storage::{
    decode_image_file_to_rgba8, decode_psd_bytes, encode_psd_bytes, encode_rgba8_to_jpeg,
    export_rgba8_to_jpeg_path, SaierProjectDb,
};

fn paint_dot(store: &mut DocumentStore, layer_id: NodeId, x: f32, y: f32, color: [f32; 4]) {
    let snap = store.snapshot("main").unwrap();
    let mut sess = LiveStrokeSession::begin(&snap, layer_id, false).unwrap();
    sess.paint_dab(
        &snap,
        store.pool(),
        &BrushDab {
            x,
            y,
            radius: 10.0,
            opacity: 1.0,
            hardness: 0.9,
            color,
            ..BrushDab::default()
        },
    );
    sess.commit(store, "main", AuthorKind::Human, "pen", 1)
        .unwrap();
}

#[test]
fn sqlite_zstd_incremental_save_and_reload_preserves_history_and_timelapse() {
    let tmp_dir = std::env::temp_dir().join(format!("saier-storage-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db_path = tmp_dir.join("project.saier");

    let mut store = DocumentStore::new(
        1024,
        1024,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::DisplayP3,
        },
    );
    let layer_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create Base",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: layer_id,
                parent: NodeId(0),
                index: None,
                name: "Base".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta {
                    role: SemanticRole::BaseColor,
                    ..Default::default()
                },
            }),
        )
        .unwrap();

    paint_dot(&mut store, layer_id, 50.0, 50.0, [1.0, 0.1, 0.2, 1.0]);
    paint_dot(&mut store, layer_id, 600.0, 600.0, [0.1, 0.4, 1.0, 1.0]);

    let mut db = SaierProjectDb::open(&db_path).unwrap();
    let save1 = db.save_store(&store).unwrap();
    assert_eq!(save1.written_tiles, 2);
    assert_eq!(save1.skipped_existing_tiles, 0);

    // Add a stroke on a new tile and verify incremental save skips previously stored tiles!
    paint_dot(&mut store, layer_id, 900.0, 900.0, [0.2, 0.9, 0.3, 1.0]);
    let save2 = db.save_store(&store).unwrap();
    assert_eq!(save2.written_tiles, 1);
    assert_eq!(save2.skipped_existing_tiles, 2);

    db.append_timelapse_frame(CommitId(2), "human", 256, 256, &[1, 2, 3, 4])
        .unwrap();
    let frames = db.load_timelapse_frames().unwrap();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].commit_id, CommitId(2));

    db.save_trajectory_blob(&[9, 8, 7, 6, 5]).unwrap();
    assert_eq!(
        db.load_trajectory_blob().unwrap(),
        Some(vec![9, 8, 7, 6, 5])
    );

    assert_eq!(db.load_preview_png().unwrap(), None);
    db.save_preview_png(256, 192, &[0x89, 0x50, 0x4E, 0x47])
        .unwrap();
    assert_eq!(
        db.load_preview_png().unwrap(),
        Some((256, 192, vec![0x89, 0x50, 0x4E, 0x47]))
    );

    let mut reloaded = db.load_store().unwrap();
    assert_eq!(
        reloaded.snapshot("main").unwrap().to_outline(),
        store.snapshot("main").unwrap().to_outline()
    );
    assert_eq!(
        reloaded
            .snapshot("main")
            .unwrap()
            .node(layer_id)
            .unwrap()
            .tiles()
            .unwrap()
            .len(),
        3
    );

    // Undo still works cleanly on the reloaded History DAG!
    reloaded.undo("main").unwrap();
    assert_eq!(
        reloaded
            .snapshot("main")
            .unwrap()
            .node(layer_id)
            .unwrap()
            .tiles()
            .unwrap()
            .len(),
        2
    );

    drop(db);
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn psd_export_and_import_round_trips_cjk_layers_and_blend_modes() {
    let mut store = DocumentStore::new(
        128,
        128,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::DisplayP3,
        },
    );
    let bg_id = store.alloc_node_id();
    let ink_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Setup PSD layers",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "Setup PSD layers".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: bg_id,
                        parent: NodeId(0),
                        index: None,
                        name: "底色层".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: ink_id,
                        parent: NodeId(0),
                        index: None,
                        name: "线稿".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id: ink_id,
                        patch: NodePropsPatch {
                            blend_mode: Some(BlendMode::Multiply),
                            opacity: Some(0.8),
                            visible: Some(true),
                            clipping_mask: Some(true),
                            ..Default::default()
                        },
                    }),
                ],
            },
        )
        .unwrap();

    paint_dot(&mut store, bg_id, 64.0, 64.0, [0.9, 0.7, 0.2, 1.0]);
    paint_dot(&mut store, ink_id, 64.0, 64.0, [0.1, 0.2, 0.9, 1.0]);

    let snap = store.snapshot("main").unwrap();
    let bytes = encode_psd_bytes(&snap, store.pool()).unwrap();
    assert_eq!(&bytes[0..4], b"8BPS");

    let decoded = decode_psd_bytes(&bytes).unwrap();
    let d_snap = decoded.snapshot("main").unwrap();
    assert_eq!(d_snap.canvas_size, (128, 128));
    let children = &d_snap.node(d_snap.root_id).unwrap().children;
    assert_eq!(children.len(), 2);

    let l0 = d_snap.node(children[0]).unwrap();
    let l1 = d_snap.node(children[1]).unwrap();
    assert_eq!(l0.name, "底色层");
    assert_eq!(l1.name, "线稿");
    assert_eq!(l1.blend_mode, BlendMode::Multiply);
    assert!((l1.opacity - 0.8).abs() < 0.02);
    assert!(l1.clipping_mask);
    assert!(!l1.tiles().unwrap().is_empty());

    // Verify PackBits RLE produces a meaningfully smaller PSD than raw 4*W*H*(L+1).
    let raw_baseline = 128 * 128 * 4 * 3;
    assert!(bytes.len() < raw_baseline / 2);
}

#[test]
fn psd_nested_groups_and_layer_masks_roundtrip() {
    let mut store = DocumentStore::new(
        128,
        128,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::DisplayP3,
        },
    );
    let gid = store.alloc_node_id();
    let cid = store.alloc_node_id();
    let mut mask_buf = TileBuffer::new_empty();
    for y in 0..32 {
        for x in 0..32 {
            let v = f32_to_u16(0.5);
            mask_buf.set_pixel(x, y, [v, v, v, v]);
        }
    }
    let mask_tid = store.pool_mut().insert(mask_buf).unwrap();

    store
        .commit(
            "main",
            "Create group + masked layer",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "Group+Mask".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: gid,
                        parent: NodeId(0),
                        index: None,
                        name: "角色文件夹".to_owned(),
                        kind: NodeKind::Group,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: cid,
                        parent: gid,
                        index: None,
                        name: "上色".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::SetLayerMask {
                        node_id: cid,
                        enabled: true,
                        clear_mask: false,
                        init_fill_tiles: Some(vec![(TileCoord { x: 0, y: 0 }, mask_tid)]),
                    }),
                ],
            },
        )
        .unwrap();
    paint_dot(&mut store, cid, 48.0, 48.0, [0.8, 0.2, 0.3, 1.0]);

    let snap = store.snapshot("main").unwrap();
    let psd = encode_psd_bytes(&snap, store.pool()).unwrap();
    let restored = decode_psd_bytes(&psd).unwrap();
    let r_snap = restored.snapshot("main").unwrap();
    let root_children = &r_snap.node(r_snap.root_id).unwrap().children;
    assert_eq!(root_children.len(), 1);
    let grp = r_snap.node(root_children[0]).unwrap();
    assert!(matches!(grp.content, NodeContent::Group));
    assert_eq!(grp.name, "角色文件夹");
    assert_eq!(grp.children.len(), 1);
    let leaf = r_snap.node(grp.children[0]).unwrap();
    assert_eq!(leaf.name, "上色");
    assert!(leaf.mask_tiles.is_some());
    assert!(leaf.mask_enabled);
}

#[test]
fn jpeg_export_and_decode_roundtrip() {
    let w = 32u32;
    let h = 24u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            rgba[i] = ((x * 8) & 0xFF) as u8;
            rgba[i + 1] = ((y * 10) & 0xFF) as u8;
            rgba[i + 2] = 180;
            rgba[i + 3] = 255;
        }
    }
    let jpg_bytes = encode_rgba8_to_jpeg(&rgba, w, h, 90).unwrap();
    assert_eq!(&jpg_bytes[0..2], &[0xFF, 0xD8]); // SOI
    assert_eq!(&jpg_bytes[2..4], &[0xFF, 0xE0]); // APP0 JFIF
    assert!(jpg_bytes.windows(2).any(|m| m == [0xFF, 0xC0])); // SOF0 Baseline DCT
    assert_eq!(&jpg_bytes[jpg_bytes.len() - 2..], &[0xFF, 0xD9]); // EOI

    let tmp_dir = std::env::temp_dir().join(format!("saier_img_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    // Native PNG decode roundtrip (zero external dependencies on any OS)
    let tmp_png = tmp_dir.join("native.png");
    {
        let file = std::fs::File::create(&tmp_png).unwrap();
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        writer.write_image_data(&rgba).unwrap();
    }
    let (pw, ph, p_rgba) = decode_image_file_to_rgba8(&tmp_png).unwrap();
    assert_eq!((pw, ph), (w, h));
    assert_eq!(p_rgba, rgba);

    // JPEG file write + optional external decoder check (always available on macOS/Windows)
    let tmp_jpg = tmp_dir.join("out.jpg");
    export_rgba8_to_jpeg_path(&rgba, w, h, 90, &tmp_jpg).unwrap();
    assert!(tmp_jpg.exists());
    match decode_image_file_to_rgba8(&tmp_jpg) {
        Ok((dw, dh, decoded)) => {
            assert_eq!((dw, dh), (w, h));
            assert_eq!(decoded.len(), (w * h * 4) as usize);
        }
        Err(err) => {
            if cfg!(any(target_os = "macos", target_os = "windows")) {
                panic!("expected built-in OS image transcoder on macOS/Windows, got: {err}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&tmp_dir);
}
