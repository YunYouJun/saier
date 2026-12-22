use std::sync::Arc;

use saier_brush::BrushDab;
use saier_command::{
    AuthorKind, CommitId, DocumentStore, KernelCommand, LiveStrokeSession, NodeKind,
    NodePropsPatch, TreeOp, VectorOp,
};
use saier_scene::{
    f32_to_u16, BlendMode, ColorGamut, ColorProfile, NodeContent, NodeId, SemanticMeta,
    SemanticRole, TileBuffer, TileCoord, VectorPoint, VectorStroke, VectorStrokeStyle,
    VectorStrokeTexture, VectorStrokeTip,
};
use saier_storage::{
    decode_image_file_to_rgba8, decode_image_file_to_rgba8_bounded, decode_psd_bytes,
    encode_psd_bytes, encode_rgba8_to_jpeg, export_psd_to_path, export_rgba8_to_jpeg_path,
    inspect_psd_export_warnings, SaierProjectDb, StorageError,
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
    let save2 = db.save_store_incremental(&store, false).unwrap();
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

#[test]
fn atomic_replace_preserves_busy_destination_and_wal() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-atomic-replace-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let dest_path = tmp_dir.join("dest.saier");
    let staging_path = tmp_dir.join("staging.saier");

    let mut store_orig = DocumentStore::new(32, 32, ColorProfile::default());
    let layer_orig = store_orig.alloc_node_id();
    store_orig
        .commit(
            "main",
            "Orig Layer",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: layer_orig,
                parent: NodeId(0),
                index: None,
                name: "Original".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();
    {
        let mut db = SaierProjectDb::open(&dest_path).unwrap();
        db.save_store(&store_orig).unwrap();
        db.checkpoint_and_close().unwrap();
    }

    // Hold destination in an exclusive transaction with WAL activity (uncheckpointed changes).
    let mut blocker_conn = rusqlite::Connection::open(&dest_path).unwrap();
    blocker_conn
        .execute_batch("PRAGMA journal_mode = WAL;")
        .unwrap();
    {
        let tx = blocker_conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Exclusive)
            .unwrap();
        tx.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('wal_guard', 'preserved')",
            [],
        )
        .unwrap();

        let mut store_new = DocumentStore::new(32, 32, ColorProfile::default());
        let layer_new = store_new.alloc_node_id();
        store_new
            .commit(
                "main",
                "Replacement Layer",
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                    id: layer_new,
                    parent: NodeId(0),
                    index: None,
                    name: "Replaced".to_owned(),
                    kind: NodeKind::Raster,
                    semantic: SemanticMeta::default(),
                }),
            )
            .unwrap();
        {
            let mut db_stage = SaierProjectDb::open(&staging_path).unwrap();
            db_stage.save_store(&store_new).unwrap();
            db_stage.checkpoint_and_close().unwrap();
        }

        // Must fail while destination is locked exclusively and MUST NOT delete destination WAL.
        let err =
            SaierProjectDb::replace_project_file_atomically(&staging_path, &dest_path).unwrap_err();
        let _ = err;
        assert!(staging_path.is_file());
        tx.commit().unwrap();
    }
    drop(blocker_conn);

    // Original WAL-committed metadata must still be intact.
    let verify_conn = rusqlite::Connection::open(&dest_path).unwrap();
    let val: String = verify_conn
        .query_row("SELECT value FROM meta WHERE key = 'wal_guard'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(val, "preserved");
    drop(verify_conn);

    // Concurrent ProjectWriteLock holder blocks atomic replacement without touching dest or staging.
    {
        let _write_guard = saier_storage::ProjectWriteLock::try_acquire(&dest_path).unwrap();
        let err =
            SaierProjectDb::replace_project_file_atomically(&staging_path, &dest_path).unwrap_err();
        assert!(
            matches!(err, saier_storage::StorageError::Io(ref io) if io.kind() == std::io::ErrorKind::WouldBlock),
            "expected WouldBlock while ProjectWriteLock held, got {err:?}"
        );
        assert!(staging_path.is_file());
    }

    // Now that the lock is released, atomic replacement succeeds and leaves no WAL sidecar.
    SaierProjectDb::replace_project_file_atomically(&staging_path, &dest_path).unwrap();
    assert!(!staging_path.exists());
    assert!(!tmp_dir.join("dest.saier-wal").exists());

    let db_after = SaierProjectDb::open(&dest_path).unwrap();
    let loaded = db_after.load_store().unwrap();
    let outline = loaded.snapshot("main").unwrap().to_outline();
    assert_eq!(outline.root.children[0].name, "Replaced");
    drop(db_after);
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[cfg(unix)]
#[test]
fn symlink_destination_shares_canonical_project_write_lock() {
    let tmp_dir =
        std::env::temp_dir().join(format!("saier_symlink_lock_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let real_path = tmp_dir.join("artwork.saier");
    let alias_path = tmp_dir.join("alias.saier");
    let staging_path = tmp_dir.join("staging.saier");

    let store_initial = DocumentStore::new(64, 64, ColorProfile::default());
    {
        let mut db = SaierProjectDb::open(&real_path).unwrap();
        db.save_store(&store_initial).unwrap();
        db.checkpoint_and_close().unwrap();
    }
    std::os::unix::fs::symlink(&real_path, &alias_path).unwrap();

    let mut store_replaced = DocumentStore::new(64, 64, ColorProfile::default());
    let nid = store_replaced.alloc_node_id();
    store_replaced
        .commit(
            "main",
            "Symlink replaced",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: nid,
                parent: NodeId(0),
                index: None,
                name: "SymlinkTarget".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();
    {
        let mut db = SaierProjectDb::open(&staging_path).unwrap();
        db.save_store(&store_replaced).unwrap();
        db.checkpoint_and_close().unwrap();
    }

    // Holding a write lock on the symlink blocks atomic replacement of its canonical target.
    {
        let _alias_lock = saier_storage::ProjectWriteLock::try_acquire(&alias_path).unwrap();
        let err =
            SaierProjectDb::replace_project_file_atomically(&staging_path, &real_path).unwrap_err();
        assert!(
            matches!(err, saier_storage::StorageError::Io(ref io) if io.kind() == std::io::ErrorKind::WouldBlock),
            "expected WouldBlock across symlink/target lock, got {err:?}"
        );
    }

    // Holding a write lock on the target also blocks acquiring the lock through the symlink.
    {
        let _real_lock = saier_storage::ProjectWriteLock::try_acquire(&real_path).unwrap();
        let err = saier_storage::ProjectWriteLock::try_acquire(&alias_path)
            .err()
            .expect("expected symlink lock to conflict with target lock");
        assert!(
            matches!(err, saier_storage::StorageError::Io(ref io) if io.kind() == std::io::ErrorKind::WouldBlock),
            "expected WouldBlock via symlink, got {err:?}"
        );
    }

    // Replacing via the symlink resolves to the canonical target while keeping the symlink intact.
    SaierProjectDb::replace_project_file_atomically(&staging_path, &alias_path).unwrap();
    assert!(std::fs::symlink_metadata(&alias_path)
        .unwrap()
        .file_type()
        .is_symlink());
    let db_after = SaierProjectDb::open(&real_path).unwrap();
    let loaded = db_after.load_store().unwrap();
    let outline = loaded.snapshot("main").unwrap().to_outline();
    assert_eq!(outline.root.children[0].name, "SymlinkTarget");
    drop(db_after);
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn hard_linked_project_refuses_write_lock_and_matches_identity() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-storage-hardlink-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let orig_path = tmp_dir.join("orig.saier");
    let link_path = tmp_dir.join("hardlink.saier");

    let mut store = DocumentStore::new(128, 128, ColorProfile::default());
    let layer_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create layer",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: layer_id,
                parent: NodeId(0),
                index: None,
                name: "Layer".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();

    {
        let mut db = SaierProjectDb::open(&orig_path).unwrap();
        db.save_store(&store).unwrap();
    }

    std::fs::hard_link(&orig_path, &link_path).unwrap();

    assert!(saier_storage::is_hard_linked_file(&orig_path));
    assert!(saier_storage::is_hard_linked_file(&link_path));
    assert_eq!(
        saier_storage::canonical_file_identity(&orig_path).unwrap(),
        saier_storage::canonical_file_identity(&link_path).unwrap()
    );

    let err = saier_storage::ProjectWriteLock::try_acquire(&orig_path)
        .err()
        .expect("expected hard-linked project to refuse write lock");
    assert!(
        matches!(err, saier_storage::StorageError::Io(ref io) if io.kind() == std::io::ErrorKind::InvalidInput),
        "expected InvalidInput for hard-linked file, got {err:?}"
    );
    let err_link = saier_storage::ProjectWriteLock::try_acquire(&link_path)
        .err()
        .expect("expected hard-link alias to refuse write lock");
    assert!(
        matches!(err_link, saier_storage::StorageError::Io(ref io) if io.kind() == std::io::ErrorKind::InvalidInput),
        "expected InvalidInput for hard-link alias, got {err_link:?}"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn checked_atomic_replace_rejects_stale_fingerprint() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-storage-fingerprint-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let dest_path = tmp_dir.join("project.saier");
    let staging_v1 = tmp_dir.join("staging-v1.saier");
    let staging_v2 = tmp_dir.join("staging-v2.saier");

    let mut store = DocumentStore::new(128, 128, ColorProfile::default());
    let layer_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Initial",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: layer_id,
                parent: NodeId(0),
                index: None,
                name: "Initial".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();

    {
        let mut db = SaierProjectDb::open(&dest_path).unwrap();
        db.save_store(&store).unwrap();
    }
    let initial_fp = saier_storage::project_file_fingerprint(&dest_path).unwrap();
    assert!(initial_fp.is_some());

    // External writer modifies `dest_path` -> fingerprint changes.
    paint_dot(&mut store, layer_id, 32.0, 32.0, [1.0, 0.0, 0.0, 1.0]);
    {
        let mut db = SaierProjectDb::open(&dest_path).unwrap();
        db.save_store(&store).unwrap();
    }
    let updated_fp = saier_storage::project_file_fingerprint(&dest_path).unwrap();
    assert_ne!(initial_fp, updated_fp);

    {
        let mut db = SaierProjectDb::open(&staging_v1).unwrap();
        db.save_store(&store).unwrap();
    }

    // Stale expected fingerprint must fail without clobbering.
    let stale_res = SaierProjectDb::replace_project_file_atomically_checked(
        &staging_v1,
        &dest_path,
        Some(initial_fp),
    );
    assert!(stale_res.is_err(), "expected stale fingerprint to fail");

    // Current expected fingerprint succeeds.
    {
        let mut db = SaierProjectDb::open(&staging_v2).unwrap();
        db.save_store(&store).unwrap();
    }
    SaierProjectDb::replace_project_file_atomically_checked(
        &staging_v2,
        &dest_path,
        Some(updated_fp),
    )
    .unwrap();

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn write_lock_and_lock_only_contend_and_readonly_open_creates_no_sidecars() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-storage-lock-readonly-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let proj_path = tmp_dir.join("project.saier");
    let mut store = DocumentStore::new(64, 64, ColorProfile::default());
    let layer_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: layer_id,
                parent: NodeId(0),
                index: None,
                name: "Layer".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();
    paint_dot(&mut store, layer_id, 24.0, 24.0, [0.2, 0.4, 0.8, 1.0]);

    {
        let mut db = SaierProjectDb::open(&proj_path).unwrap();
        db.save_store(&store).unwrap();
        db.checkpoint_and_close().unwrap();
    }

    let wal_path = std::path::PathBuf::from(format!("{}-wal", proj_path.display()));
    let shm_path = std::path::PathBuf::from(format!("{}-shm", proj_path.display()));
    assert!(!wal_path.exists());
    assert!(!shm_path.exists());

    let before_fp = saier_storage::project_file_fingerprint(&proj_path).unwrap();

    // Holding ProjectWriteLock blocks try_acquire_lock_only.
    {
        let _write_lock = saier_storage::ProjectWriteLock::try_acquire(&proj_path).unwrap();
        let lock_only_err = saier_storage::ProjectWriteLock::try_acquire_lock_only(&proj_path)
            .err()
            .expect("expected lock_only to fail while write lock is held");
        assert!(
            matches!(lock_only_err, saier_storage::StorageError::Io(ref io) if io.kind() == std::io::ErrorKind::WouldBlock),
            "expected WouldBlock, got {lock_only_err:?}"
        );
    }

    // Holding try_acquire_lock_only blocks ProjectWriteLock::try_acquire AND allows read-only SQLite open without sidecars.
    {
        let _read_lock =
            saier_storage::ProjectWriteLock::try_acquire_lock_only(&proj_path).unwrap();
        let write_err = saier_storage::ProjectWriteLock::try_acquire(&proj_path)
            .err()
            .expect("expected write lock to fail while lock_only is held");
        assert!(
            matches!(write_err, saier_storage::StorageError::Io(ref io) if io.kind() == std::io::ErrorKind::WouldBlock),
            "expected WouldBlock, got {write_err:?}"
        );

        let ro_db = SaierProjectDb::open_readonly(&proj_path).unwrap();
        let loaded = ro_db.load_store().unwrap();
        assert_eq!(loaded.snapshot("main").unwrap().canvas_size, (64, 64));
        assert!(ro_db.load_trajectory_blob().unwrap().is_none());
        assert!(ro_db.load_timelapse_frames().unwrap().is_empty());
        assert!(ro_db.load_staged_trajectories().unwrap().is_empty());
        assert!(ro_db.load_preview_png().unwrap().is_none());
    }

    assert!(!wal_path.exists(), "open_readonly must not create -wal");
    assert!(!shm_path.exists(), "open_readonly must not create -shm");
    assert_eq!(
        saier_storage::project_file_fingerprint(&proj_path).unwrap(),
        before_fp
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn readonly_open_on_legacy_wal_and_hardlink_creates_no_sidecars() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-storage-legacy-wal-readonly-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let mut store = DocumentStore::new(64, 64, ColorProfile::default());
    let layer_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: layer_id,
                parent: NodeId(0),
                index: None,
                name: "Layer".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();
    paint_dot(&mut store, layer_id, 24.0, 24.0, [0.9, 0.2, 0.2, 1.0]);

    // Case 1: DB header stays in WAL mode without switching to DELETE, read via hard-link alias.
    let wal_header_db = tmp_dir.join("wal_header.saier");
    {
        let mut db = SaierProjectDb::open(&wal_header_db).unwrap();
        db.save_store(&store).unwrap();
        // Drop without switching to DELETE mode: flush WAL via TRUNCATE or closing connection cleanly
        // leaves header journal_mode == WAL.
    }
    let _ = std::fs::remove_file(format!("{}-wal", wal_header_db.display()));
    let _ = std::fs::remove_file(format!("{}-shm", wal_header_db.display()));

    let alias_dir = tmp_dir.join("alias_dir");
    std::fs::create_dir_all(&alias_dir).unwrap();
    let alias_path = alias_dir.join("alias.saier");
    std::fs::hard_link(&wal_header_db, &alias_path).unwrap();
    let alias_wal = std::path::PathBuf::from(format!("{}-wal", alias_path.display()));
    let alias_shm = std::path::PathBuf::from(format!("{}-shm", alias_path.display()));
    let before_alias_fp = saier_storage::project_file_fingerprint(&alias_path).unwrap();

    {
        let canonical_alias = saier_storage::resolve_canonical_project_path(&alias_path).unwrap();
        let ro_db = SaierProjectDb::open_readonly(&canonical_alias).unwrap();
        let loaded = ro_db.load_store().unwrap();
        assert_eq!(loaded.snapshot("main").unwrap().canvas_size, (64, 64));
    }
    assert!(
        !alias_wal.exists(),
        "must not create -wal on hard-link alias"
    );
    assert!(
        !alias_shm.exists(),
        "must not create -shm on hard-link alias"
    );
    assert_eq!(
        saier_storage::project_file_fingerprint(&alias_path).unwrap(),
        before_alias_fp
    );

    // Case 2: Uncheckpointed legacy `-wal` sidecar present alongside WAL DB (no `-shm`).
    let unckpt_db = tmp_dir.join("uncheckpointed.saier");
    let unckpt_wal = std::path::PathBuf::from(format!("{}-wal", unckpt_db.display()));
    let unckpt_shm = std::path::PathBuf::from(format!("{}-shm", unckpt_db.display()));
    {
        // Keep connection open OR force PRAGMA wal_autocheckpoint = 0 so `-wal` remains populated.
        let mut db = SaierProjectDb::open(&unckpt_db).unwrap();
        db.save_store(&store).unwrap();
        // Copy out before closing so a real uncheckpointed `.saier` + `.saier-wal` pair exists without `-shm`.
        let copy_db = tmp_dir.join("frozen_unckpt.saier");
        let copy_wal = std::path::PathBuf::from(format!("{}-wal", copy_db.display()));
        let copy_shm = std::path::PathBuf::from(format!("{}-shm", copy_db.display()));
        std::fs::copy(&unckpt_db, &copy_db).unwrap();
        assert!(
            unckpt_wal.exists() && unckpt_wal.metadata().unwrap().len() > 0,
            "expected non-empty -wal while WAL writer connection is still open"
        );
        std::fs::copy(&unckpt_wal, &copy_wal).unwrap();
        drop(db);

        let before_copy_fp = saier_storage::project_file_fingerprint(&copy_db).unwrap();
        {
            let ro_db = SaierProjectDb::open_readonly(&copy_db).unwrap();
            let loaded = ro_db.load_store().unwrap();
            assert_eq!(loaded.snapshot("main").unwrap().canvas_size, (64, 64));
        }
        assert!(
            !copy_shm.exists(),
            "open_readonly must not create -shm beside source file even when -wal exists"
        );
        assert_eq!(
            saier_storage::project_file_fingerprint(&copy_db).unwrap(),
            before_copy_fp
        );
    }
    let _ = unckpt_shm;
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn v2_planar_delta_tile_roundtrip_and_orphan_prune_vacuum_work() {
    let tmp_dir = std::env::temp_dir().join(format!("saier-storage-v2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db_path = tmp_dir.join("v2.saier");

    let mut store = DocumentStore::new(512, 512, ColorProfile::default());
    let layer_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create Layer",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: layer_id,
                parent: NodeId(0),
                index: None,
                name: "Layer".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();

    // Populate a tile exercising smooth gradients, wraparound (65535 -> 0 -> 1), and noise.
    let tile_len = (saier_scene::TILE_SIZE as usize) * (saier_scene::TILE_SIZE as usize);
    let mut expected_pixels = Vec::with_capacity(tile_len);
    for i in 0..tile_len {
        let r = if i % 3 == 0 {
            65535u16
        } else {
            ((i * 257) % 65536) as u16
        };
        let g = ((i ^ (i >> 3)) & 0xFFFF) as u16;
        let b = (65535usize.saturating_sub(i % 65536)) as u16;
        let a = if i % 5 == 0 { 0u16 } else { 65535u16 };
        expected_pixels.push([r, g, b, a]);
    }
    let tile_buf = TileBuffer::from_raw_pixels(expected_pixels.clone()).unwrap();
    let before_tid = store.pool().get(saier_scene::TileId(0));
    assert!(before_tid.is_none());

    // Paint two overlapping tiles directly via paint_dot across multiple strokes, then keep a branch or undo.
    let base_commit = store.head_commit_id("main").unwrap();
    for step in 0..6u32 {
        let c = 0.15 * ((step + 1) as f32);
        paint_dot(
            &mut store,
            layer_id,
            100.0 + (step as f32) * 3.0,
            100.0,
            [c, 0.4, 0.8, 1.0],
        );
    }

    // Also attach the exact gradient+wraparound tile into a raster patch on a vector/raster node via commit.
    let wrap_tid = store.pool_mut().insert(tile_buf).unwrap();
    store
        .commit(
            "main",
            "Set wraparound tile",
            AuthorKind::Human,
            KernelCommand::PatchRasterTiles {
                layer_id,
                deltas: vec![saier_command::TileDelta {
                    coord: TileCoord { x: 1, y: 1 },
                    before: None,
                    after: Some(wrap_tid),
                }],
                source_meta: None,
            },
        )
        .unwrap();

    // Save with all intermediate commits first (creates 7 tiles on disk).
    {
        let mut db = SaierProjectDb::open(&db_path).unwrap();
        let stats1 = db.save_store(&store).unwrap();
        assert_eq!(stats1.written_tiles, 7);
        assert_eq!(stats1.pruned_tiles, 0);
        db.checkpoint_and_close().unwrap();
    }
    let size_before_prune = std::fs::metadata(&db_path).unwrap().len();

    // Verify lossless pixel roundtrip for the wraparound tile.
    {
        let db = SaierProjectDb::open_readonly(&db_path).unwrap();
        let reloaded = db.load_store().unwrap();
        let rt_tid = reloaded
            .snapshot("main")
            .unwrap()
            .node(layer_id)
            .unwrap()
            .tiles()
            .unwrap()[&TileCoord { x: 1, y: 1 }];
        assert_eq!(
            reloaded.pool().get(rt_tid).unwrap().as_pixels(),
            expected_pixels.as_slice()
        );
    }

    // Squash intermediate commits back to base_commit -> orphan tiles removed -> re-saving prunes & VACUUMs.
    store
        .squash_branch_commits_since("main", base_commit, "Squashed strokes", AuthorKind::Human)
        .unwrap();
    assert_eq!(store.pool().len(), 2);

    {
        let mut db = SaierProjectDb::open(&db_path).unwrap();
        let stats2 = db.save_store(&store).unwrap();
        assert_eq!(stats2.pruned_tiles, 5);
        assert_eq!(stats2.skipped_existing_tiles, 2);
        db.checkpoint_and_close().unwrap();
    }
    let size_after_prune = std::fs::metadata(&db_path).unwrap().len();
    assert!(
        size_after_prune < size_before_prune,
        "expected VACUUM after pruning 5 tiles to shrink .saier: before={size_before_prune}, after={size_after_prune}"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

fn sorted_dir_entries(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn write_lock_and_staged_save_leave_zero_extra_entries_in_project_dir() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-storage-zero-sidecars-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let proj_path = tmp_dir.join("cloud_sync.saier");
    let mut store = DocumentStore::new(64, 64, ColorProfile::default());
    let layer_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: layer_id,
                parent: NodeId(0),
                index: None,
                name: "Layer".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();
    paint_dot(&mut store, layer_id, 24.0, 24.0, [0.3, 0.7, 0.2, 1.0]);

    {
        let staging_dir = saier_storage::StagedProjectDir::create().unwrap();
        let staging_db = staging_dir.db_path();
        let mut db = SaierProjectDb::open(&staging_db).unwrap();
        db.save_store(&store).unwrap();
        db.checkpoint_and_close().unwrap();
        SaierProjectDb::replace_project_file_atomically_checked(
            &staging_db,
            &proj_path,
            Some(None),
        )
        .unwrap();
    }
    assert_eq!(sorted_dir_entries(&tmp_dir), vec!["cloud_sync.saier"]);

    {
        let _read_lock =
            saier_storage::ProjectWriteLock::try_acquire_lock_only(&proj_path).unwrap();
        let ro_db = SaierProjectDb::open_readonly(&proj_path).unwrap();
        assert_eq!(
            ro_db.source_fingerprint(),
            saier_storage::project_file_fingerprint(&proj_path).unwrap()
        );
        let loaded = ro_db.load_store().unwrap();
        assert_eq!(loaded.snapshot("main").unwrap().canvas_size, (64, 64));
    }
    assert_eq!(sorted_dir_entries(&tmp_dir), vec!["cloud_sync.saier"]);

    {
        let _write_lock = saier_storage::ProjectWriteLock::try_acquire(&proj_path).unwrap();
    }
    assert_eq!(sorted_dir_entries(&tmp_dir), vec!["cloud_sync.saier"]);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[cfg(unix)]
#[test]
fn readonly_open_succeeds_in_read_only_directory() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp_dir =
        std::env::temp_dir().join(format!("saier-storage-ro-dir-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let proj_path = tmp_dir.join("shared_ro.saier");
    let mut store = DocumentStore::new(64, 64, ColorProfile::default());
    let layer_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: layer_id,
                parent: NodeId(0),
                index: None,
                name: "Layer".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();
    {
        let staging_dir = saier_storage::StagedProjectDir::create().unwrap();
        let staging_db = staging_dir.db_path();
        let mut db = SaierProjectDb::open(&staging_db).unwrap();
        db.save_store(&store).unwrap();
        db.checkpoint_and_close().unwrap();
        SaierProjectDb::replace_project_file_atomically_checked(&staging_db, &proj_path, None)
            .unwrap();
    }

    let original_perms = std::fs::metadata(&tmp_dir).unwrap().permissions();
    let mut ro_perms = original_perms.clone();
    ro_perms.set_mode(0o555);
    std::fs::set_permissions(&tmp_dir, ro_perms).unwrap();

    let _lock = saier_storage::ProjectWriteLock::try_acquire_lock_only(&proj_path).unwrap();
    let ro_db = SaierProjectDb::open_readonly(&proj_path).unwrap();
    assert!(ro_db.source_fingerprint().is_some());
    let loaded = ro_db.load_store().unwrap();
    assert_eq!(loaded.snapshot("main").unwrap().canvas_size, (64, 64));
    drop(ro_db);
    drop(_lock);

    assert_eq!(sorted_dir_entries(&tmp_dir), vec!["shared_ro.saier"]);

    std::fs::set_permissions(&tmp_dir, original_perms).unwrap();
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn open_readonly_binds_source_fingerprint_for_direct_and_legacy_wal() {
    let tmp_dir =
        std::env::temp_dir().join(format!("saier-storage-fp-bind-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let mut store = DocumentStore::new(64, 64, ColorProfile::default());
    let layer_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: layer_id,
                parent: NodeId(0),
                index: None,
                name: "Layer".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();

    // 1. Clean DELETE-mode bundle.
    let clean_path = tmp_dir.join("clean.saier");
    {
        let mut db = SaierProjectDb::open(&clean_path).unwrap();
        db.save_store(&store).unwrap();
        db.checkpoint_and_close().unwrap();
    }
    let clean_expected = saier_storage::project_file_fingerprint(&clean_path).unwrap();
    {
        let ro = SaierProjectDb::open_readonly(&clean_path).unwrap();
        assert_eq!(ro.source_fingerprint(), clean_expected);
    }

    // 2. Legacy uncheckpointed WAL bundle.
    let wal_path = tmp_dir.join("legacy_wal.saier");
    {
        let mut db = SaierProjectDb::open(&wal_path).unwrap();
        db.save_store(&store).unwrap();
        // Drop without checkpoint_and_close so -wal sidecar remains if SQLite left frames in WAL,
        // and explicitly force an active -wal sidecar via raw rusqlite connection.
    }
    let conn = rusqlite::Connection::open(&wal_path).unwrap();
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         INSERT OR REPLACE INTO meta (key, value) VALUES ('legacy_wal_marker', '1');",
    )
    .unwrap();
    let wal_sidecar = std::path::PathBuf::from(format!("{}-wal", wal_path.display()));
    assert!(wal_sidecar.exists(), "expected active -wal sidecar");
    let wal_expected = saier_storage::project_file_fingerprint(&wal_path).unwrap();
    {
        let ro = SaierProjectDb::open_readonly(&wal_path).unwrap();
        assert_eq!(ro.source_fingerprint(), wal_expected);
        let _ = ro.load_store().unwrap();
    }
    drop(conn);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn cross_volume_copy_swap_revalidates_fingerprint_and_cleans_up_on_conflict() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-storage-copy-swap-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let dest_path = tmp_dir.join("project.saier");
    let mut store = DocumentStore::new(64, 64, ColorProfile::default());
    let layer_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Initial",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: layer_id,
                parent: NodeId(0),
                index: None,
                name: "Layer".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();
    paint_dot(&mut store, layer_id, 16.0, 16.0, [0.1, 0.2, 0.9, 1.0]);

    // Happy-path forced copy-swap onto existing destination preserves permissions & removes staging.
    {
        let staging_dir = saier_storage::StagedProjectDir::create().unwrap();
        let staging_db = staging_dir.db_path();
        let mut db = SaierProjectDb::open(&staging_db).unwrap();
        db.save_store(&store).unwrap();
        db.checkpoint_and_close().unwrap();
        SaierProjectDb::replace_project_file_atomically_with_test_hook(
            &staging_db,
            &dest_path,
            Some(None),
            true,
            None,
        )
        .unwrap();
        assert!(
            !staging_db.exists(),
            "copy-swap should remove consumed staging file"
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut p = std::fs::metadata(&dest_path).unwrap().permissions();
        p.set_mode(0o640);
        std::fs::set_permissions(&dest_path, p).unwrap();
    }

    let v1_fp = saier_storage::project_file_fingerprint(&dest_path).unwrap();
    let v1_bytes = std::fs::read(&dest_path).unwrap();

    // Update store to v2 and stage via forced copy-swap, injecting an external mutation after copy
    // before final commit. Must reject, leave v1 intact, and clean up sibling swap temp file.
    paint_dot(&mut store, layer_id, 40.0, 40.0, [0.9, 0.2, 0.1, 1.0]);
    let mut external_v1b = store.clone();
    paint_dot(
        &mut external_v1b,
        layer_id,
        50.0,
        50.0,
        [0.0, 0.9, 0.2, 1.0],
    );

    let staging_dir = saier_storage::StagedProjectDir::create().unwrap();
    let staging_db = staging_dir.db_path();
    {
        let mut db = SaierProjectDb::open(&staging_db).unwrap();
        db.save_store(&store).unwrap();
        db.checkpoint_and_close().unwrap();
    }

    let hook = || {
        let mut ext_db = SaierProjectDb::open(&dest_path).unwrap();
        ext_db.save_store(&external_v1b).unwrap();
        ext_db.checkpoint_and_close().unwrap();
    };
    let conflict_err = SaierProjectDb::replace_project_file_atomically_with_test_hook(
        &staging_db,
        &dest_path,
        Some(v1_fp),
        true,
        Some(&hook),
    )
    .unwrap_err();
    assert!(
        matches!(
            conflict_err,
            saier_storage::StorageError::ExternalConflict { .. }
        ),
        "expected ExternalConflict on mid-copy conflict, got {conflict_err:?}"
    );
    assert_eq!(sorted_dir_entries(&tmp_dir), vec!["project.saier"]);

    // Verify v1b from the external writer was NOT overwritten by the aborted save.
    let ro = SaierProjectDb::open_readonly(&dest_path).unwrap();
    let loaded = ro.load_store().unwrap();
    assert_ne!(std::fs::read(&dest_path).unwrap(), v1_bytes);
    assert_eq!(
        loaded.all_commits().count(),
        external_v1b.all_commits().count()
    );
    drop(ro);

    // Now test happy-path forced copy-swap overwriting dest_path preserves Unix permissions (0o640).
    let ext_fp = saier_storage::project_file_fingerprint(&dest_path).unwrap();
    SaierProjectDb::replace_project_file_atomically_with_test_hook(
        &staging_db,
        &dest_path,
        Some(ext_fp),
        true,
        None,
    )
    .unwrap();
    assert_eq!(sorted_dir_entries(&tmp_dir), vec!["project.saier"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            std::fs::metadata(&dest_path).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn atomic_no_clobber_rejects_existing_when_expected_absent() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-storage-no-clobber-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let dest_path = tmp_dir.join("new.saier");
    let store = DocumentStore::new(64, 64, ColorProfile::default());
    let staging_dir = saier_storage::StagedProjectDir::create().unwrap();
    let staging_db = staging_dir.db_path();
    {
        let mut db = SaierProjectDb::open(&staging_db).unwrap();
        db.save_store(&store).unwrap();
        db.checkpoint_and_close().unwrap();
    }

    // Destination does not exist -> Some(None) succeeds.
    SaierProjectDb::replace_project_file_atomically_checked(&staging_db, &dest_path, Some(None))
        .unwrap();
    let original = std::fs::read(&dest_path).unwrap();

    // Re-stage and attempt Some(None) again -> must fail without clobbering existing file.
    let staging_dir2 = saier_storage::StagedProjectDir::create().unwrap();
    let staging_db2 = staging_dir2.db_path();
    {
        let mut db = SaierProjectDb::open(&staging_db2).unwrap();
        db.save_store(&store).unwrap();
        db.checkpoint_and_close().unwrap();
    }
    let err = SaierProjectDb::replace_project_file_atomically_checked(
        &staging_db2,
        &dest_path,
        Some(None),
    )
    .unwrap_err();
    assert!(
        matches!(err, saier_storage::StorageError::Io(ref io) if io.kind() == std::io::ErrorKind::AlreadyExists)
    );
    assert_eq!(std::fs::read(&dest_path).unwrap(), original);
    assert_eq!(sorted_dir_entries(&tmp_dir), vec!["new.saier"]);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn replace_with_identity_rejects_swapped_empty_file() {
    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-storage-empty-identity-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let dest_path = tmp_dir.join("reserved.saier");
    let f1 = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&dest_path)
        .unwrap();
    let original_id = saier_storage::file_identity_from_handle(&f1).unwrap();
    drop(f1);

    // Swap `dest_path` with a DIFFERENT 0-byte file (create before rename so ext4/NTFS cannot recycle the freed inode/file-index).
    let replacement_path = tmp_dir.join("reserved-replacement.saier");
    let f2 = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&replacement_path)
        .unwrap();
    drop(f2);
    std::fs::rename(&replacement_path, &dest_path).unwrap();

    let store = DocumentStore::new(64, 64, ColorProfile::default());
    let staging_dir = saier_storage::StagedProjectDir::create().unwrap();
    let staging_db = staging_dir.db_path();
    {
        let mut db = SaierProjectDb::open(&staging_db).unwrap();
        db.save_store(&store).unwrap();
        db.checkpoint_and_close().unwrap();
    }

    let err = SaierProjectDb::replace_project_file_atomically_checked_with_identity(
        &staging_db,
        &dest_path,
        Some(Some((0, 0xcbf2_9ce4_8422_2325))),
        Some(&original_id),
    )
    .unwrap_err();
    assert!(
        matches!(err, saier_storage::StorageError::ExternalConflict { .. }),
        "expected ExternalConflict when empty reservation inode changed, got {err:?}"
    );
    assert_eq!(std::fs::metadata(&dest_path).unwrap().len(), 0);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn canvas_dpi_and_layer_props_roundtrip_across_saier_png_jpeg_and_psd() {
    use saier_command::NodePropsPatch;
    use saier_scene::LayerPaperTexture;
    use saier_storage::{
        decode_psd_bytes, encode_psd_bytes, encode_rgba8_to_jpeg_with_dpi,
        encode_rgba8_to_png_with_dpi,
    };

    let mut store = DocumentStore::new(64, 64, ColorProfile::default());
    let lid = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create + Set Props + DPI",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "setup".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: lid,
                        parent: NodeId(0),
                        index: None,
                        name: "Paper".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id: lid,
                        patch: NodePropsPatch {
                            locked: Some(true),
                            selection_source: Some(true),
                            paper_texture: Some(Some(LayerPaperTexture {
                                kind: "watercolor".to_owned(),
                                scale: 1.5,
                                strength: 0.6,
                            })),
                            ..Default::default()
                        },
                    }),
                    KernelCommand::SetCanvasDpi { dpi: 600.0 },
                ],
            },
        )
        .unwrap();

    // 1. .saier persistence roundtrip
    let tmp =
        std::env::temp_dir().join(format!("saier-dpi-roundtrip-{}.saier", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    {
        let mut db = SaierProjectDb::open(&tmp).unwrap();
        db.save_store(&store).unwrap();
        db.checkpoint_and_close().unwrap();
    }
    let loaded = SaierProjectDb::open_readonly(&tmp)
        .unwrap()
        .load_store()
        .unwrap();
    let _ = std::fs::remove_file(&tmp);
    let snap_loaded = loaded.snapshot("main").unwrap();
    assert!((snap_loaded.dpi - 600.0).abs() < 1e-3);
    let node_loaded = snap_loaded.node(lid).unwrap();
    assert!(node_loaded.locked);
    assert!(node_loaded.selection_source);
    assert_eq!(
        node_loaded.paper_texture.as_ref().map(|t| t.kind.as_str()),
        Some("watercolor")
    );

    // 2. PSD 0x03ED DPI roundtrip
    let psd_bytes = encode_psd_bytes(&snap_loaded, loaded.pool()).unwrap();
    let psd_store = decode_psd_bytes(&psd_bytes).unwrap();
    assert!((psd_store.snapshot("main").unwrap().dpi - 600.0).abs() < 0.1);

    // 3. PNG pHYs chunk + JPEG JFIF APP0 DPI check
    let rgba = vec![255u8; 8 * 8 * 4];
    let png_bytes = encode_rgba8_to_png_with_dpi(&rgba, 8, 8, false, false, 600.0).unwrap();
    assert!(png_bytes.windows(4).any(|w| w == b"pHYs"));
    let jpeg_bytes = encode_rgba8_to_jpeg_with_dpi(&rgba, 8, 8, 90, 600.0).unwrap();
    assert_eq!(jpeg_bytes[13], 1); // units = dots per inch
    assert_eq!(u16::from_be_bytes([jpeg_bytes[14], jpeg_bytes[15]]), 600);
}

#[test]
fn codex_psd_metric_unit_dpi_and_paper_texture_bake() {
    use saier_scene::{f32_to_u16, LayerPaperTexture, TileBuffer};
    use saier_storage::{decode_psd_bytes, encode_psd_bytes};

    let mut store = DocumentStore::new(16, 16, ColorProfile::default());
    let lid = store.alloc_node_id();
    let mut tile = TileBuffer::new_empty();
    for y in 0..16 {
        for x in 0..16 {
            tile.set_pixel(x, y, [f32_to_u16(0.8), 0, 0, f32_to_u16(1.0)]);
        }
    }
    let tid = store.pool_mut().insert(tile).unwrap();
    store
        .commit(
            "main",
            "setup",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "setup".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::SetCanvasDpi { dpi: 300.0 },
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: lid,
                        parent: NodeId(0),
                        index: None,
                        name: "Textured".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::PatchRasterTiles {
                        layer_id: lid,
                        deltas: vec![saier_command::TileDelta {
                            coord: TileCoord { x: 0, y: 0 },
                            before: None,
                            after: Some(tid),
                        }],
                        source_meta: None,
                    },
                    KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id: lid,
                        patch: NodePropsPatch {
                            paper_texture: Some(Some(LayerPaperTexture {
                                kind: "watercolor".to_owned(),
                                scale: 1.0,
                                strength: 1.0,
                            })),
                            ..Default::default()
                        },
                    }),
                ],
            },
        )
        .unwrap();

    let mut psd_bytes = encode_psd_bytes(&store.snapshot("main").unwrap(), store.pool()).unwrap();
    // Flip h_res_unit inside 8BIM 0x03ED resource from 1 (inch) to 2 (cm display unit) while keeping fixed PPI = 300.0
    if let Some(pos) = psd_bytes.windows(6).position(|w| w == b"8BIM\x03\xed") {
        // 8BIM(4) + 0x03ED(2) + pascal name "\0\0"(2) + size(4) + h_res_fixed(4) + h_res_unit(2)
        let unit_off = pos + 4 + 2 + 2 + 4 + 4;
        psd_bytes[unit_off] = 0;
        psd_bytes[unit_off + 1] = 2;
    }
    let decoded = decode_psd_bytes(&psd_bytes).unwrap();
    let d_snap = decoded.snapshot("main").unwrap();
    assert!(
        (d_snap.dpi - 300.0).abs() < 0.2,
        "metric display unit must not multiply fixed PPI by 2.54, got {}",
        d_snap.dpi
    );
    // Paper texture must be baked into layer alpha across the 16x16 region
    let layer_id = d_snap.node(d_snap.root_id).unwrap().children[0];
    let tiles = d_snap.node(layer_id).unwrap().tiles().unwrap();
    let t0 = decoded
        .pool()
        .get(*tiles.get(&TileCoord { x: 0, y: 0 }).unwrap())
        .unwrap();
    let mut alphas = Vec::new();
    for y in 0..16 {
        for x in 0..16 {
            alphas.push(t0.get_pixel(x, y)[3]);
        }
    }
    let min_a = *alphas.iter().min().unwrap();
    let max_a = *alphas.iter().max().unwrap();
    assert!(
        max_a > min_a + 1000,
        "expected baked paper texture variation in PSD layer alpha, min={min_a}, max={max_a}"
    );
}

#[test]
fn png_jpeg_and_psd_embed_and_extract_icc_profiles_accurately() {
    use saier_scene::{build_icc_profile_bytes, ParsedIccProfile};
    use saier_storage::{
        decode_image_file_with_icc, decode_psd_bytes, encode_psd_bytes,
        encode_rgba8_to_jpeg_with_profile, encode_rgba8_to_png_with_profile,
        extract_jpeg_icc_profile,
    };

    // 1. PNG Display P3 + Adobe RGB ICC roundtrip
    let rgba = vec![
        255, 40, 20, 255, 20, 220, 30, 255, 10, 40, 240, 255, 250, 250, 250, 255,
    ];
    for gamut in [ColorGamut::DisplayP3, ColorGamut::AdobeRgb] {
        let png_bytes =
            encode_rgba8_to_png_with_profile(&rgba, 2, 2, false, false, 300.0, gamut, None)
                .unwrap();
        let tmp_png = std::env::temp_dir().join(format!(
            "saier-icc-test-{}-{gamut:?}.png",
            std::process::id()
        ));
        std::fs::write(&tmp_png, &png_bytes).unwrap();
        let decoded = decode_image_file_with_icc(&tmp_png).unwrap();
        let _ = std::fs::remove_file(&tmp_png);
        assert_eq!(decoded.gamut, gamut);
        assert!(decoded.icc_profile.is_some());
        assert_eq!(decoded.rgba8, rgba);
    }

    // 2. JPEG APP2 ICC embed & extract roundtrip
    let jpg_bytes =
        encode_rgba8_to_jpeg_with_profile(&rgba, 2, 2, 92, 300.0, ColorGamut::DisplayP3, None)
            .unwrap();
    let extracted_jpg_icc =
        extract_jpeg_icc_profile(&jpg_bytes).expect("JPEG must contain APP2 ICC");
    let parsed_jpg_icc = ParsedIccProfile::parse(&extracted_jpg_icc).unwrap();
    assert_eq!(parsed_jpg_icc.classify_gamut(), Some(ColorGamut::DisplayP3));
    assert_eq!(
        extracted_jpg_icc,
        build_icc_profile_bytes(ColorGamut::DisplayP3)
    );

    // 3. PSD 0x040F ICC embed & decode roundtrip for AdobeRgb
    let mut store = DocumentStore::new(
        16,
        16,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::AdobeRgb,
        },
    );
    let lid = store.alloc_node_id();
    let mut tile = TileBuffer::new_empty();
    for y in 0..16 {
        for x in 0..16 {
            // Pure Adobe RGB saturated red [1.0, 0.0, 0.0]
            tile.set_pixel(x, y, [65_535, 0, 0, 65_535]);
        }
    }
    let tid = store.pool_mut().insert(tile).unwrap();
    store
        .commit(
            "main",
            "AdobeRGB PSD test",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "AdobeRGB".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: lid,
                        parent: NodeId(0),
                        index: None,
                        name: "Layer".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::PatchRasterTiles {
                        layer_id: lid,
                        deltas: vec![saier_command::TileDelta {
                            coord: TileCoord { x: 0, y: 0 },
                            before: None,
                            after: Some(tid),
                        }],
                        source_meta: None,
                    },
                ],
            },
        )
        .unwrap();

    let psd_bytes = encode_psd_bytes(&store.snapshot("main").unwrap(), store.pool()).unwrap();
    let decoded_psd = decode_psd_bytes(&psd_bytes).unwrap();
    let snap = decoded_psd.snapshot("main").unwrap();
    assert_eq!(snap.color_profile.gamut(), ColorGamut::AdobeRgb);
    let dec_lid = snap.node(snap.root_id).unwrap().children[0];
    let dec_tid = *snap
        .node(dec_lid)
        .unwrap()
        .tiles()
        .unwrap()
        .get(&TileCoord { x: 0, y: 0 })
        .unwrap();
    let px = decoded_psd.pool().get(dec_tid).unwrap().get_pixel(4, 4);
    assert!(
        px[0] > 64_000 && px[1] < 1000 && px[2] < 1000,
        "unexpected px={px:?}"
    );
}

#[test]
fn legacy_saier_without_color_managed_flag_migrates_display_p3_to_srgb_across_dag() {
    let tmp_dir =
        std::env::temp_dir().join(format!("saier-legacy-p3-migration-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let legacy_path = tmp_dir.join("legacy.saier");
    let managed_path = tmp_dir.join("managed.saier");

    let mut store = DocumentStore::new(
        32,
        32,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::DisplayP3,
        },
    );
    let lid = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create Layer",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: lid,
                parent: NodeId(0),
                index: None,
                name: "Layer".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();
    paint_dot(&mut store, lid, 16.0, 16.0, [1.0, 0.0, 0.0, 1.0]);

    // Save a modern color-managed DisplayP3 file and verify it stays DisplayP3.
    {
        let mut db = SaierProjectDb::open(&managed_path).unwrap();
        db.save_store(&store).unwrap();
        db.checkpoint_and_close().unwrap();
    }
    let managed_reloaded = SaierProjectDb::open(&managed_path)
        .unwrap()
        .load_store()
        .unwrap();
    assert_eq!(
        managed_reloaded
            .snapshot("main")
            .unwrap()
            .color_profile
            .gamut(),
        ColorGamut::DisplayP3
    );

    // Strip `color_managed` from `project_meta` to simulate a pre-M7-03 `.saier` file.
    std::fs::copy(&managed_path, &legacy_path).unwrap();
    {
        let conn = rusqlite::Connection::open(&legacy_path).unwrap();
        let meta_json: String = conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'project_meta'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let stripped = meta_json.replace(",\"color_managed\":true", "");
        conn.execute(
            "UPDATE meta SET value = ?1 WHERE key = 'project_meta'",
            [stripped],
        )
        .unwrap();
    }

    let mut migrated = SaierProjectDb::open(&legacy_path)
        .unwrap()
        .load_store()
        .unwrap();
    assert_eq!(
        migrated.snapshot("main").unwrap().color_profile.gamut(),
        ColorGamut::Srgb,
        "legacy DisplayP3 project must load as Srgb so existing artwork does not shift"
    );
    migrated.undo("main").unwrap();
    assert_eq!(
        migrated.snapshot("main").unwrap().color_profile.gamut(),
        ColorGamut::Srgb,
        "earlier commits in legacy undo DAG must also migrate to Srgb"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn png_chrm_distinguishes_rec2020_from_adobe_rgb_and_display_p3() {
    use saier_storage::decode_image_file_with_icc;

    let tmp_dir =
        std::env::temp_dir().join(format!("saier-png-chrm-classify-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let encode_chrm_png = |path: &std::path::Path, r: [f32; 2], g: [f32; 2], b: [f32; 2]| {
        let mut raw = Vec::new();
        {
            let mut enc2 = png::Encoder::new(&mut raw, 2, 2);
            enc2.set_color(png::ColorType::Rgba);
            enc2.set_depth(png::BitDepth::Eight);
            enc2.set_source_chromaticities(png::SourceChromaticities::new(
                (0.3127, 0.3290),
                (r[0], r[1]),
                (g[0], g[1]),
                (b[0], b[1]),
            ));
            let mut writer = enc2.write_header().unwrap();
            writer.write_image_data(&[255u8; 16]).unwrap();
        }
        std::fs::write(path, raw).unwrap();
    };

    let rec2020_path = tmp_dir.join("rec2020.png");
    let adobe_path = tmp_dir.join("adobe.png");
    let p3_path = tmp_dir.join("p3.png");
    let srgb_path = tmp_dir.join("srgb.png");
    encode_chrm_png(
        &rec2020_path,
        [0.708, 0.292],
        [0.170, 0.797],
        [0.131, 0.046],
    );
    encode_chrm_png(&adobe_path, [0.640, 0.330], [0.210, 0.710], [0.150, 0.060]);
    encode_chrm_png(&p3_path, [0.680, 0.320], [0.265, 0.690], [0.150, 0.060]);
    encode_chrm_png(&srgb_path, [0.640, 0.330], [0.300, 0.600], [0.150, 0.060]);

    assert_eq!(
        decode_image_file_with_icc(&rec2020_path).unwrap().gamut,
        ColorGamut::Rec2020
    );
    assert_eq!(
        decode_image_file_with_icc(&adobe_path).unwrap().gamut,
        ColorGamut::AdobeRgb
    );
    assert_eq!(
        decode_image_file_with_icc(&p3_path).unwrap().gamut,
        ColorGamut::DisplayP3
    );
    assert_eq!(
        decode_image_file_with_icc(&srgb_path).unwrap().gamut,
        ColorGamut::Srgb
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn saier_sqlite_roundtrip_preserves_media_tiles_impasto_lighting_and_legacy_defaults() {
    use saier_command::TileDelta;
    use saier_scene::{
        f32_to_u16, ImpastoLighting, TileBuffer, MEDIA_CH_GLOSS, MEDIA_CH_HEIGHT,
        MEDIA_CH_PRESENCE, MEDIA_CH_WETNESS,
    };

    let tmp_dir =
        std::env::temp_dir().join(format!("saier-storage-impasto-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db_path = tmp_dir.join("impasto.saier");

    let mut store = DocumentStore::new(128, 128, ColorProfile::default());
    let layer_id = store.alloc_node_id();
    let mut media_buf = TileBuffer::new_empty();
    media_buf.set_pixel(
        17,
        29,
        [
            f32_to_u16(0.75),
            f32_to_u16(0.40),
            f32_to_u16(0.90),
            f32_to_u16(0.75),
        ],
    );
    let expected_px = media_buf.get_pixel(17, 29);
    let media_tid = store.pool_mut().insert(media_buf).unwrap();

    let lighting = ImpastoLighting {
        enabled: true,
        azimuth_deg: 210.0,
        elevation_deg: 48.0,
        strength: 1.75,
        specular: 1.2,
    };

    store
        .commit(
            "main",
            "Setup impasto layer and lighting",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "impasto".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: layer_id,
                        parent: NodeId(0),
                        index: None,
                        name: "Impasto".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::PatchLayerMediaTiles {
                        layer_id,
                        deltas: vec![TileDelta {
                            coord: TileCoord { x: 0, y: 0 },
                            before: None,
                            after: Some(media_tid),
                        }],
                    },
                    KernelCommand::SetImpastoLighting { lighting },
                ],
            },
        )
        .unwrap();

    {
        let mut db = SaierProjectDb::open(&db_path).unwrap();
        db.save_store(&store).unwrap();
        db.checkpoint_and_close().unwrap();
    }

    let reloaded = SaierProjectDb::open_readonly(&db_path)
        .unwrap()
        .load_store()
        .unwrap();
    let snap = reloaded.snapshot("main").unwrap();
    assert_eq!(snap.impasto_lighting, lighting);
    let node = snap.node(layer_id).unwrap();
    let reloaded_tid = node
        .media_tiles
        .as_ref()
        .expect("media_tiles preserved")
        .get(&TileCoord { x: 0, y: 0 })
        .copied()
        .expect("media tile coord preserved");
    let reloaded_px = reloaded.pool().get(reloaded_tid).unwrap().get_pixel(17, 29);
    assert_eq!(reloaded_px[MEDIA_CH_HEIGHT], expected_px[MEDIA_CH_HEIGHT]);
    assert_eq!(reloaded_px[MEDIA_CH_WETNESS], expected_px[MEDIA_CH_WETNESS]);
    assert_eq!(reloaded_px[MEDIA_CH_GLOSS], expected_px[MEDIA_CH_GLOSS]);
    assert_eq!(
        reloaded_px[MEDIA_CH_PRESENCE],
        expected_px[MEDIA_CH_PRESENCE]
    );

    // Verify backward compatibility when persisted history JSON omits `impasto_lighting` and `media_tiles`.
    let legacy_path = tmp_dir.join("legacy_no_impasto.saier");
    {
        let mut legacy_store = DocumentStore::new(64, 64, ColorProfile::default());
        let lid = legacy_store.alloc_node_id();
        legacy_store
            .commit(
                "main",
                "Layer",
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                    id: lid,
                    parent: NodeId(0),
                    index: None,
                    name: "Plain".to_owned(),
                    kind: NodeKind::Raster,
                    semantic: SemanticMeta::default(),
                }),
            )
            .unwrap();
        let mut db = SaierProjectDb::open(&legacy_path).unwrap();
        db.save_store(&legacy_store).unwrap();
        db.checkpoint_and_close().unwrap();
    }
    {
        let conn = rusqlite::Connection::open(&legacy_path).unwrap();
        let blob: Vec<u8> = conn
            .query_row("SELECT zstd_blob FROM history WHERE id = 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        let json = String::from_utf8(zstd::decode_all(blob.as_slice()).unwrap()).unwrap();
        let mut patched_lines = Vec::new();
        for line in json.lines() {
            let mut val: serde_json::Value = serde_json::from_str(line).unwrap();
            if let Some(snap_obj) = val.get_mut("snapshot").and_then(|s| s.as_object_mut()) {
                snap_obj.remove("impasto_lighting");
                if let Some(nodes_arr) = snap_obj.get_mut("nodes").and_then(|n| n.as_array_mut()) {
                    for n in nodes_arr {
                        if let Some(n_obj) = n.as_object_mut() {
                            n_obj.remove("media_tiles");
                        }
                    }
                }
            }
            patched_lines.push(serde_json::to_string(&val).unwrap());
        }
        let patched_json = format!("{}\n", patched_lines.join("\n"));
        let recompressed = zstd::encode_all(patched_json.as_bytes(), 6).unwrap();
        conn.execute(
            "UPDATE history SET zstd_blob = ?1 WHERE id = 1",
            rusqlite::params![recompressed],
        )
        .unwrap();
    }
    let legacy_loaded = SaierProjectDb::open_readonly(&legacy_path)
        .unwrap()
        .load_store()
        .unwrap();
    let legacy_snap = legacy_loaded.snapshot("main").unwrap();
    assert_eq!(legacy_snap.impasto_lighting, ImpastoLighting::default());
    for node in legacy_snap.nodes.values() {
        assert!(node.media_tiles.is_none());
    }

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn watercolor_fringe_radius_roundtrips_with_legacy_fallback_and_psd_bake() {
    use saier_scene::{
        srgb_to_linear_f32, u16_to_f32, DEFAULT_WATERCOLOR_FRINGE_RADIUS,
        LEGACY_WATERCOLOR_FRINGE_RADIUS,
    };
    use saier_storage::{decode_psd_bytes, encode_psd_bytes};

    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-fringe-radius-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let path = tmp_dir.join("fringe.saier");

    let mut store = DocumentStore::new(64, 64, ColorProfile::default());
    let lid_fringed = store.alloc_node_id();
    let lid_plain = store.alloc_node_id();
    let mut tile = saier_scene::TileBuffer::new_empty();
    let peach = [
        saier_scene::f32_to_u16(srgb_to_linear_f32(1.0)),
        saier_scene::f32_to_u16(srgb_to_linear_f32(0.78)),
        saier_scene::f32_to_u16(srgb_to_linear_f32(0.65)),
        u16::MAX,
    ];
    for y in 12..52 {
        for x in 12..52 {
            tile.set_pixel(x, y, peach);
        }
    }
    let tid = store.pool_mut().insert(tile).unwrap();
    store
        .commit(
            "main",
            "setup fringe radius",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "setup".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: lid_fringed,
                        parent: NodeId(0),
                        index: None,
                        name: "Fringed".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::PatchRasterTiles {
                        layer_id: lid_fringed,
                        deltas: vec![saier_command::TileDelta {
                            coord: TileCoord { x: 0, y: 0 },
                            before: None,
                            after: Some(tid),
                        }],
                        source_meta: None,
                    },
                    KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id: lid_fringed,
                        patch: NodePropsPatch {
                            watercolor_fringe: Some(1.0),
                            watercolor_fringe_radius: Some(7.5),
                            ..Default::default()
                        },
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: lid_plain,
                        parent: NodeId(0),
                        index: None,
                        name: "Plain".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                ],
            },
        )
        .unwrap();

    // 1. Project save/load roundtrip preserves custom fringe radius.
    {
        let mut db = SaierProjectDb::open(&path).unwrap();
        db.save_store(&store).unwrap();
        db.checkpoint_and_close().unwrap();
    }
    let loaded = SaierProjectDb::open_readonly(&path)
        .unwrap()
        .load_store()
        .unwrap();
    let loaded_snap = loaded.snapshot("main").unwrap();
    assert!(
        (loaded_snap
            .node(lid_fringed)
            .unwrap()
            .watercolor_fringe_radius
            - 7.5)
            .abs()
            < 1e-4
    );
    assert!(
        (loaded_snap
            .node(lid_plain)
            .unwrap()
            .watercolor_fringe_radius
            - DEFAULT_WATERCOLOR_FRINGE_RADIUS)
            .abs()
            < 1e-4
    );

    // 2. PSD export bakes the watercolor fringe into the layer pixel planes (edge darker & richer than interior).
    let psd_bytes = encode_psd_bytes(&loaded_snap, loaded.pool()).unwrap();
    let psd_decoded = decode_psd_bytes(&psd_bytes).unwrap();
    let psd_snap = psd_decoded.snapshot("main").unwrap();
    let psd_layer_id = psd_snap.node(psd_snap.root_id).unwrap().children[0];
    let psd_tiles = psd_snap.node(psd_layer_id).unwrap().tiles().unwrap();
    let psd_t0 = psd_decoded
        .pool()
        .get(*psd_tiles.get(&TileCoord { x: 0, y: 0 }).unwrap())
        .unwrap();
    let interior = psd_t0.get_pixel(32, 32);
    let edge = psd_t0.get_pixel(12, 32);
    let inward_4px = psd_t0.get_pixel(16, 32);
    assert!(
        u16_to_f32(edge[1]) < u16_to_f32(interior[1]) - 0.15,
        "PSD layer must bake watercolor edge: edge={edge:?}, interior={interior:?}"
    );
    assert!(
        u16_to_f32(inward_4px[1]) < u16_to_f32(interior[1]) - 0.02,
        "PSD layer must reflect radius=7.5 inward band: inward={inward_4px:?}, interior={interior:?}"
    );

    // 3. Backward-compatibility: strip `watercolor_fringe_radius` from persisted JSON.
    // Fringed legacy nodes fall back to 1.0px; unfringed nodes default to 3.0px.
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        let blob: Vec<u8> = conn
            .query_row(
                "SELECT zstd_blob FROM history ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let json = String::from_utf8(zstd::decode_all(blob.as_slice()).unwrap()).unwrap();
        let mut patched_lines = Vec::new();
        for line in json.lines() {
            let mut val: serde_json::Value = serde_json::from_str(line).unwrap();
            if let Some(nodes_arr) = val
                .get_mut("snapshot")
                .and_then(|s| s.get_mut("nodes"))
                .and_then(|n| n.as_array_mut())
            {
                for n in nodes_arr {
                    if let Some(n_obj) = n.as_object_mut() {
                        n_obj.remove("watercolor_fringe_radius");
                    }
                }
            }
            patched_lines.push(serde_json::to_string(&val).unwrap());
        }
        let patched_json = format!("{}\n", patched_lines.join("\n"));
        let recompressed = zstd::encode_all(patched_json.as_bytes(), 6).unwrap();
        conn.execute(
            "UPDATE history SET zstd_blob = ?1 WHERE id = (SELECT MAX(id) FROM history)",
            rusqlite::params![recompressed],
        )
        .unwrap();
    }
    let legacy = SaierProjectDb::open_readonly(&path)
        .unwrap()
        .load_store()
        .unwrap();
    let legacy_snap = legacy.snapshot("main").unwrap();
    assert!(
        (legacy_snap
            .node(lid_fringed)
            .unwrap()
            .watercolor_fringe_radius
            - LEGACY_WATERCOLOR_FRINGE_RADIUS)
            .abs()
            < 1e-4
    );
    assert!(
        (legacy_snap
            .node(lid_plain)
            .unwrap()
            .watercolor_fringe_radius
            - DEFAULT_WATERCOLOR_FRINGE_RADIUS)
            .abs()
            < 1e-4
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn watercolor_fringe_psd_export_preserves_half_opacity_and_fringed_group() {
    use saier_scene::{composite_roi, srgb_to_linear_f32, RectU32};

    let full_rect = RectU32::new(0, 0, 64, 64);

    // Scenario 1: Half-opacity fringed raster layer preserves opacity without double-baking.
    {
        let mut store = DocumentStore::new(
            64,
            64,
            ColorProfile::LinearRgba16 {
                gamut: ColorGamut::Srgb,
            },
        );
        let lid = store.alloc_node_id();
        let mut tile = TileBuffer::new_empty();
        let pink = [
            f32_to_u16(srgb_to_linear_f32(0.95)),
            f32_to_u16(srgb_to_linear_f32(0.45)),
            f32_to_u16(srgb_to_linear_f32(0.55)),
            u16::MAX,
        ];
        for y in 16..48 {
            for x in 16..48 {
                tile.set_pixel(x, y, pink);
            }
        }
        let tid = store.pool_mut().insert(tile).unwrap();
        store
            .commit(
                "main",
                "half-opacity fringed raster",
                AuthorKind::Human,
                KernelCommand::Transaction {
                    label: "setup".to_owned(),
                    author: AuthorKind::Human,
                    commands: vec![
                        KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                            id: lid,
                            parent: NodeId(0),
                            index: None,
                            name: "HalfOpacityFringe".to_owned(),
                            kind: NodeKind::Raster,
                            semantic: SemanticMeta::default(),
                        }),
                        KernelCommand::PatchRasterTiles {
                            layer_id: lid,
                            deltas: vec![saier_command::TileDelta {
                                coord: TileCoord { x: 0, y: 0 },
                                before: None,
                                after: Some(tid),
                            }],
                            source_meta: None,
                        },
                        KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                            node_id: lid,
                            patch: NodePropsPatch {
                                opacity: Some(0.5),
                                watercolor_fringe: Some(1.0),
                                watercolor_fringe_radius: Some(6.0),
                                ..Default::default()
                            },
                        }),
                    ],
                },
            )
            .unwrap();

        let snap = store.snapshot("main").unwrap();
        let ref_rgba = composite_roi(&snap, store.pool(), full_rect);
        let psd_bytes = encode_psd_bytes(&snap, store.pool()).unwrap();
        let decoded = decode_psd_bytes(&psd_bytes).unwrap();
        let psd_snap = decoded.snapshot("main").unwrap();
        let psd_lid = psd_snap.node(psd_snap.root_id).unwrap().children[0];
        let psd_layer = psd_snap.node(psd_lid).unwrap();
        assert!(
            (psd_layer.opacity - 0.5).abs() <= 0.02,
            "PSD opacity must be preserved (~0.5), got {}",
            psd_layer.opacity
        );
        let psd_rgba = composite_roi(&psd_snap, decoded.pool(), full_rect);
        let max_diff = ref_rgba
            .iter()
            .zip(psd_rgba.iter())
            .map(|(&a, &b)| i32::from(a).abs_diff(i32::from(b)))
            .max()
            .unwrap_or(0);
        assert!(
            max_diff <= 2,
            "half-opacity fringed layer PSD roundtrip max_diff={max_diff}"
        );
    }

    // Scenario 2: Fringed Group exports via BakedGroup preserving visual fringe & group opacity.
    {
        let mut store = DocumentStore::new(
            64,
            64,
            ColorProfile::LinearRgba16 {
                gamut: ColorGamut::Srgb,
            },
        );
        let gid = store.alloc_node_id();
        let cid = store.alloc_node_id();
        let mut tile = TileBuffer::new_empty();
        let peach = [
            f32_to_u16(srgb_to_linear_f32(1.0)),
            f32_to_u16(srgb_to_linear_f32(0.75)),
            f32_to_u16(srgb_to_linear_f32(0.60)),
            u16::MAX,
        ];
        for y in 16..48 {
            for x in 16..48 {
                tile.set_pixel(x, y, peach);
            }
        }
        let tid = store.pool_mut().insert(tile).unwrap();
        store
            .commit(
                "main",
                "fringed group",
                AuthorKind::Human,
                KernelCommand::Transaction {
                    label: "setup".to_owned(),
                    author: AuthorKind::Human,
                    commands: vec![
                        KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                            id: gid,
                            parent: NodeId(0),
                            index: None,
                            name: "FringedGroup".to_owned(),
                            kind: NodeKind::Group,
                            semantic: SemanticMeta::default(),
                        }),
                        KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                            node_id: gid,
                            patch: NodePropsPatch {
                                opacity: Some(0.85),
                                watercolor_fringe: Some(1.0),
                                watercolor_fringe_radius: Some(6.0),
                                ..Default::default()
                            },
                        }),
                        KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                            id: cid,
                            parent: gid,
                            index: None,
                            name: "Child".to_owned(),
                            kind: NodeKind::Raster,
                            semantic: SemanticMeta::default(),
                        }),
                        KernelCommand::PatchRasterTiles {
                            layer_id: cid,
                            deltas: vec![saier_command::TileDelta {
                                coord: TileCoord { x: 0, y: 0 },
                                before: None,
                                after: Some(tid),
                            }],
                            source_meta: None,
                        },
                    ],
                },
            )
            .unwrap();

        let snap = store.snapshot("main").unwrap();
        let ref_rgba = composite_roi(&snap, store.pool(), full_rect);
        let psd_bytes = encode_psd_bytes(&snap, store.pool()).unwrap();
        let decoded = decode_psd_bytes(&psd_bytes).unwrap();
        let psd_snap = decoded.snapshot("main").unwrap();
        let psd_rgba = composite_roi(&psd_snap, decoded.pool(), full_rect);
        let max_diff = ref_rgba
            .iter()
            .zip(psd_rgba.iter())
            .map(|(&a, &b)| i32::from(a).abs_diff(i32::from(b)))
            .max()
            .unwrap_or(0);
        assert!(
            max_diff <= 2,
            "fringed group PSD roundtrip max_diff={max_diff}"
        );
    }
}

#[test]
fn watercolor_fringe_psd_export_preserves_zero_opacity_group_artwork() {
    use saier_scene::{composite_roi, f32_to_u16, srgb_to_linear_f32, RectU32};

    let mut store = DocumentStore::new(
        64,
        64,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::Srgb,
        },
    );
    let gid = store.alloc_node_id();
    let cid = store.alloc_node_id();
    let mut tile = TileBuffer::new_empty();
    let red = [
        f32_to_u16(srgb_to_linear_f32(0.9)),
        f32_to_u16(srgb_to_linear_f32(0.1)),
        0,
        u16::MAX,
    ];
    for y in 16..48 {
        for x in 16..48 {
            tile.set_pixel(x, y, red);
        }
    }
    let tid = store.pool_mut().insert(tile).unwrap();
    store
        .commit(
            "main",
            "0% fringed group",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "setup".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: gid,
                        parent: NodeId(0),
                        index: None,
                        name: "HiddenGroup".to_owned(),
                        kind: NodeKind::Group,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id: gid,
                        patch: NodePropsPatch {
                            opacity: Some(0.0),
                            watercolor_fringe: Some(1.0),
                            watercolor_fringe_radius: Some(6.0),
                            ..Default::default()
                        },
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: cid,
                        parent: gid,
                        index: None,
                        name: "Child".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::PatchRasterTiles {
                        layer_id: cid,
                        deltas: vec![saier_command::TileDelta {
                            coord: TileCoord { x: 0, y: 0 },
                            before: None,
                            after: Some(tid),
                        }],
                        source_meta: None,
                    },
                ],
            },
        )
        .unwrap();

    let snap = store.snapshot("main").unwrap();
    let psd_bytes = encode_psd_bytes(&snap, store.pool()).unwrap();
    let mut decoded = decode_psd_bytes(&psd_bytes).unwrap();
    let dec_snap = decoded.snapshot("main").unwrap();
    let imported = dec_snap
        .nodes
        .values()
        .find(|n| n.name == "HiddenGroup")
        .expect("baked group layer present in PSD");
    assert!(imported.opacity <= 0.01);
    assert!(
        imported.tiles().is_some_and(|t| !t.is_empty()),
        "zero-opacity baked PSD group should preserve underlying pixel tiles"
    );

    let imported_id = imported.id;
    decoded
        .commit(
            "main",
            "restore opacity",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                node_id: imported_id,
                patch: NodePropsPatch {
                    opacity: Some(1.0),
                    ..Default::default()
                },
            }),
        )
        .unwrap();
    let restored_rgba = composite_roi(
        &decoded.snapshot("main").unwrap(),
        decoded.pool(),
        RectU32::new(0, 0, 64, 64),
    );
    let center_idx = ((32 * 64 + 32) * 4) as usize;
    assert!(
        restored_rgba[center_idx] > 200 && restored_rgba[center_idx + 3] == 255,
        "raising opacity on imported baked group must recover red center pixel, got {:?}",
        &restored_rgba[center_idx..center_idx + 4]
    );
}

#[test]
fn m12_02_inspect_psd_export_warnings_detects_flattened_effect_groups_and_hidden_children() {
    use saier_scene::LayerPaperTexture;

    let mut store = DocumentStore::new(
        64,
        64,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::Srgb,
        },
    );
    let mut tile = TileBuffer::new_empty();
    for y in 16..48 {
        for x in 16..48 {
            tile.set_pixel(x, y, [65_535, 0, 0, 65_535]);
        }
    }
    let tid = store.pool_mut().insert(tile).unwrap();

    let normal_gid = store.alloc_node_id();
    let normal_cid = store.alloc_node_id();
    let fringed_gid = store.alloc_node_id();
    let fringed_vis_cid = store.alloc_node_id();
    let fringed_hidden_cid = store.alloc_node_id();
    let empty_tex_gid = store.alloc_node_id();

    store
        .commit(
            "main",
            "build groups for psd warnings",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "groups".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: normal_gid,
                        parent: NodeId(0),
                        index: None,
                        name: "NormalGroup".to_owned(),
                        kind: NodeKind::Group,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: normal_cid,
                        parent: normal_gid,
                        index: None,
                        name: "NormalChild".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: fringed_gid,
                        parent: NodeId(0),
                        index: None,
                        name: "FringedGroup".to_owned(),
                        kind: NodeKind::Group,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id: fringed_gid,
                        patch: NodePropsPatch {
                            watercolor_fringe: Some(0.8),
                            watercolor_fringe_radius: Some(4.0),
                            ..Default::default()
                        },
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: fringed_vis_cid,
                        parent: fringed_gid,
                        index: None,
                        name: "VisibleChild".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::PatchRasterTiles {
                        layer_id: fringed_vis_cid,
                        deltas: vec![saier_command::TileDelta {
                            coord: TileCoord { x: 0, y: 0 },
                            before: None,
                            after: Some(tid),
                        }],
                        source_meta: None,
                    },
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: fringed_hidden_cid,
                        parent: fringed_gid,
                        index: None,
                        name: "HiddenChild".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id: fringed_hidden_cid,
                        patch: NodePropsPatch {
                            visible: Some(false),
                            ..Default::default()
                        },
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: empty_tex_gid,
                        parent: NodeId(0),
                        index: None,
                        name: "EmptyTexturedGroup".to_owned(),
                        kind: NodeKind::Group,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id: empty_tex_gid,
                        patch: NodePropsPatch {
                            paper_texture: Some(Some(LayerPaperTexture {
                                kind: "watercolor".to_owned(),
                                scale: 1.0,
                                strength: 0.5,
                            })),
                            ..Default::default()
                        },
                    }),
                ],
            },
        )
        .unwrap();

    let snap = store.snapshot("main").unwrap();
    let warnings = inspect_psd_export_warnings(&snap);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].code, "flattened_effect_group");
    assert_eq!(warnings[0].layer_name, "FringedGroup");
    assert_eq!(warnings[0].hidden_child_count, 1);

    let out_psd = std::env::temp_dir().join(format!("saier_psd_warn_{}.psd", std::process::id()));
    let stats = export_psd_to_path(&snap, store.pool(), &out_psd).unwrap();
    let _ = std::fs::remove_file(&out_psd);
    assert_eq!(stats.warnings, warnings);

    // Hiding the effect group itself must not inflate `hidden_child_count` for its visible children:
    // the baked PSD layer renders the children and carries the group's hidden flag.
    store
        .commit(
            "main",
            "hide effect group",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                node_id: fringed_gid,
                patch: NodePropsPatch {
                    visible: Some(false),
                    ..Default::default()
                },
            }),
        )
        .unwrap();
    let hidden_group_snap = store.snapshot("main").unwrap();
    let hidden_group_warnings = inspect_psd_export_warnings(&hidden_group_snap);
    assert_eq!(hidden_group_warnings.len(), 1);
    assert_eq!(hidden_group_warnings[0].hidden_child_count, 1);

    // Removing the only genuinely hidden child drops `hidden_child_count` to 0 even while the group stays hidden.
    store
        .commit(
            "main",
            "remove hidden child",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::DeleteNode {
                node_id: fringed_hidden_cid,
            }),
        )
        .unwrap();
    let vis_only_snap = store.snapshot("main").unwrap();
    let vis_only_warnings = inspect_psd_export_warnings(&vis_only_snap);
    assert_eq!(vis_only_warnings.len(), 1);
    assert_eq!(vis_only_warnings[0].hidden_child_count, 0);
    assert!(!vis_only_warnings[0].message.contains("omitted"));
}

#[test]
fn psd_empty_effect_folder_stays_editable_group() {
    use saier_storage::{decode_psd_bytes, encode_psd_bytes, inspect_psd_export_warnings};

    let mut store = DocumentStore::new(64, 64, ColorProfile::default());
    let empty_gid = store.alloc_node_id();
    store
        .commit(
            "main",
            "add empty fringed group",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "add empty fringed group".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: empty_gid,
                        parent: store.snapshot("main").unwrap().root_id,
                        index: None,
                        name: "TemplateFolder".to_owned(),
                        kind: NodeKind::Group,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id: empty_gid,
                        patch: NodePropsPatch {
                            watercolor_fringe: Some(0.6),
                            ..Default::default()
                        },
                    }),
                ],
            },
        )
        .unwrap();

    let snap = store.snapshot("main").unwrap();
    let warnings = inspect_psd_export_warnings(&snap);
    assert!(
        warnings.is_empty(),
        "empty folder with effects must not warn: {warnings:?}"
    );

    let psd_bytes = encode_psd_bytes(&snap, store.pool()).unwrap();
    let decoded = decode_psd_bytes(&psd_bytes).unwrap();
    let d_snap = decoded.snapshot("main").unwrap();
    let root = d_snap.node(d_snap.root_id).unwrap();
    let folder = root
        .children
        .iter()
        .filter_map(|cid| d_snap.node(*cid))
        .find(|node| node.name == "TemplateFolder")
        .expect("empty effect folder must round-trip as editable PSD group");
    assert!(matches!(folder.content, NodeContent::Group));
}

#[test]
fn m12_04_codex_round10_psd_export_bakes_watercolor_fringe_for_zero_opacity_layer() {
    use saier_scene::{srgb_to_linear_f32, u16_to_f32};
    use saier_storage::{decode_psd_bytes, encode_psd_bytes};

    let mut store = DocumentStore::new(
        64,
        64,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::Srgb,
        },
    );
    let lid = store.alloc_node_id();
    let mut tile = TileBuffer::new_empty();
    let pink = [
        f32_to_u16(srgb_to_linear_f32(0.95)),
        f32_to_u16(srgb_to_linear_f32(0.45)),
        f32_to_u16(srgb_to_linear_f32(0.55)),
        u16::MAX,
    ];
    for y in 16..48 {
        for x in 16..48 {
            tile.set_pixel(x, y, pink);
        }
    }
    let tid = store.pool_mut().insert(tile).unwrap();
    store
        .commit(
            "main",
            "zero-opacity fringed layer",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "setup".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: lid,
                        parent: store.snapshot("main").unwrap().root_id,
                        index: None,
                        name: "ZeroOpacityFringe".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::PatchRasterTiles {
                        layer_id: lid,
                        deltas: vec![saier_command::TileDelta {
                            coord: TileCoord { x: 0, y: 0 },
                            before: None,
                            after: Some(tid),
                        }],
                        source_meta: None,
                    },
                    KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id: lid,
                        patch: NodePropsPatch {
                            opacity: Some(0.0),
                            watercolor_fringe: Some(0.9),
                            watercolor_fringe_radius: Some(6.0),
                            ..Default::default()
                        },
                    }),
                ],
            },
        )
        .unwrap();

    let snap = store.snapshot("main").unwrap();
    let psd_bytes = encode_psd_bytes(&snap, store.pool()).unwrap();
    let decoded = decode_psd_bytes(&psd_bytes).unwrap();
    let psd_snap = decoded.snapshot("main").unwrap();
    let psd_lid = psd_snap.node(psd_snap.root_id).unwrap().children[0];
    let psd_node = psd_snap.node(psd_lid).unwrap();
    assert!(
        psd_node.opacity <= 1e-4,
        "expected PSD layer opacity == 0, got {}",
        psd_node.opacity
    );
    let psd_tile = decoded
        .pool()
        .get(
            *psd_node
                .tiles()
                .unwrap()
                .get(&TileCoord { x: 0, y: 0 })
                .unwrap(),
        )
        .unwrap();
    let interior = psd_tile.get_pixel(32, 32);
    let edge = psd_tile.get_pixel(16, 32);
    assert!(
        u16_to_f32(interior[3]) > 0.9,
        "expected unscaled interior alpha baked at 1.0 even when opacity=0, got {interior:?}"
    );
    assert!(
        u16_to_f32(edge[1]) < u16_to_f32(interior[1]) - 0.1,
        "expected zero-opacity PSD layer to bake watercolor fringe on edge={edge:?} vs interior={interior:?}"
    );
}

#[test]
fn decode_indexed_png_with_and_without_trns() {
    use saier_storage::decode_image_file_to_rgba8;

    let tmp_dir = std::env::temp_dir().join(format!(
        "saier_indexed_png_{}_{}",
        std::process::id(),
        line!()
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    // 1. Indexed PLTE without tRNS -> expands to RGB, converted to RGBA8 with alpha=255.
    let plte_path = tmp_dir.join("palette.png");
    {
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, 2, 1);
            enc.set_color(png::ColorType::Indexed);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_palette(vec![10, 20, 30, 200, 150, 100]);
            let mut writer = enc.write_header().unwrap();
            writer.write_image_data(&[0, 1]).unwrap();
        }
        std::fs::write(&plte_path, bytes).unwrap();
    }
    let (w1, h1, rgba1) = decode_image_file_to_rgba8(&plte_path).unwrap();
    assert_eq!((w1, h1), (2, 1));
    assert_eq!(rgba1, vec![10, 20, 30, 255, 200, 150, 100, 255]);

    // 2. Indexed PLTE with tRNS -> expands to RGBA, preserves per-entry alpha.
    let trns_path = tmp_dir.join("palette_trns.png");
    {
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, 2, 1);
            enc.set_color(png::ColorType::Indexed);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_palette(vec![10, 20, 30, 200, 150, 100]);
            enc.set_trns(vec![0, 128]);
            let mut writer = enc.write_header().unwrap();
            writer.write_image_data(&[0, 1]).unwrap();
        }
        std::fs::write(&trns_path, bytes).unwrap();
    }
    let (w2, h2, rgba2) = decode_image_file_to_rgba8(&trns_path).unwrap();
    assert_eq!((w2, h2), (2, 1));
    assert_eq!(rgba2, vec![10, 20, 30, 0, 200, 150, 100, 128]);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn decode_png_bytes_to_rgba8_bounded_rejects_oversized_compressed_bomb() {
    use saier_storage::{decode_image_file_to_rgba8_bounded, decode_png_bytes_to_rgba8_bounded};

    // Compress a 5000x5000 1-bit PNG into only a few KiB to verify header-level dimension/pixel
    // bounds reject it BEFORE allocating a 100 MB decoded RGBA buffer.
    let mut bomb_png = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bomb_png, 5000, 5000);
        enc.set_color(png::ColorType::Grayscale);
        enc.set_depth(png::BitDepth::One);
        let mut writer = enc.write_header().unwrap();
        let row = vec![0u8; 5000usize.div_ceil(8)];
        let mut sw = writer.stream_writer().unwrap();
        use std::io::Write as _;
        for _ in 0..5000 {
            sw.write_all(&row).unwrap();
        }
        sw.finish().unwrap();
    }
    assert!(bomb_png.len() < 128 * 1024);

    let err = decode_png_bytes_to_rgba8_bounded(&bomb_png, 4096, 4096 * 4096).unwrap_err();
    assert!(
        err.to_string().contains("exceed"),
        "expected dimension budget error, got: {err}"
    );

    let tmp_dir = std::env::temp_dir().join(format!("saier_png_bomb_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let bomb_path = tmp_dir.join("bomb.png");
    std::fs::write(&bomb_path, &bomb_png).unwrap();
    let file_err = decode_image_file_to_rgba8_bounded(&bomb_path, 4096, 4096 * 4096).unwrap_err();
    assert!(file_err.to_string().contains("exceed"));
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round19_vector_assets_dedup_once_and_share_arc() {
    let tmp_dir = std::env::temp_dir().join(format!("saier_round19_vec_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db_path = tmp_dir.join("vector_dedup.saier");

    let mut store = DocumentStore::new(512, 512, ColorProfile::default());
    let vec_id = store.alloc_node_id();
    let root_id = store.snapshot("main").unwrap().root_id;
    store
        .commit(
            "main",
            "add vector layer",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: vec_id,
                parent: root_id,
                index: None,
                name: "Vector Ink".to_owned(),
                kind: NodeKind::Vector,
                semantic: SemanticMeta {
                    role: SemanticRole::LineArt,
                    ..Default::default()
                },
            }),
        )
        .unwrap();

    let tex_alpha = Arc::new(
        (0..128u32 * 128)
            .map(|i| ((i.wrapping_mul(73) ^ (i >> 3)) & 0xFF) as u8)
            .collect::<Vec<u8>>(),
    );
    let tip_alpha = Arc::new(
        (0..32u32 * 32)
            .map(|i| ((i.wrapping_mul(37) + 19) & 0xFF) as u8)
            .collect::<Vec<u8>>(),
    );

    let make_stroke = |id: u64, offset: f32| VectorStroke {
        id,
        brush_preset_id: "pen".to_owned(),
        color: [0.1, 0.1, 0.1, 1.0],
        width: 4.0,
        opacity: Some(1.0),
        style: Some(VectorStrokeStyle {
            hardness: Some(0.85),
            texture_strength: Some(0.45),
            tip: Some(VectorStrokeTip::Bitmap {
                width: 32,
                height: 32,
                alpha: Arc::clone(&tip_alpha),
            }),
            custom_texture: Some(VectorStrokeTexture {
                width: 128,
                height: 128,
                alpha: Arc::clone(&tex_alpha),
            }),
            ..VectorStrokeStyle::default()
        }),
        points: Arc::new(vec![
            VectorPoint {
                x: 10.0 + offset,
                y: 20.0,
                pressure: 0.7,
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
                ..Default::default()
            },
            VectorPoint {
                x: 40.0 + offset,
                y: 50.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
                ..Default::default()
            },
        ]),
    };

    for i in 1..=10u64 {
        store
            .commit(
                "main",
                format!("stroke {i}"),
                AuthorKind::Human,
                KernelCommand::MutateVectorStrokes {
                    layer_id: vec_id,
                    ops: vec![VectorOp::AddStroke(make_stroke(i, i as f32 * 2.0))],
                    tile_deltas: Vec::new(),
                },
            )
            .unwrap();
    }
    // Also exercise ReplaceStroke inside a nested Transaction commit command.
    store
        .commit(
            "main",
            "tx replace",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "Edit stroke".to_owned(),
                author: AuthorKind::Human,
                commands: vec![KernelCommand::MutateVectorStrokes {
                    layer_id: vec_id,
                    ops: vec![VectorOp::ReplaceStroke(make_stroke(1, 3.5))],
                    tile_deltas: Vec::new(),
                }],
            },
        )
        .unwrap();

    {
        let mut db = SaierProjectDb::open(&db_path).unwrap();
        db.save_store(&store).unwrap();
        db.checkpoint_and_close().unwrap();
    }

    // 1. SQLite stores each unique bitmap asset once, bumps format version to v3, and keeps history compact.
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        let meta_raw: String = conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'project_meta'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            meta_raw.contains("\"saier.native.v3\""),
            "saves externalizing vector assets must advertise saier.native.v3, got {meta_raw}"
        );
        let asset_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM vector_assets", [], |r| r.get(0))
            .unwrap();
        assert_eq!(asset_count, 2, "expected 1 paper texture + 1 bitmap tip");
        let history_bytes: i64 = conn
            .query_row(
                "SELECT length(zstd_blob) FROM history WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            history_bytes < 65_536,
            "history blob should deduplicate vector bitmaps, got {history_bytes} bytes"
        );
    }

    // 2. Loading restores every stroke identically across snapshots & commands with shared Arc<Vec<u8>>.
    let loaded = SaierProjectDb::open_readonly(&db_path)
        .unwrap()
        .load_store()
        .unwrap();
    let head = loaded.snapshot("main").unwrap();
    let NodeContent::Vector { strokes, .. } = &head.nodes[&vec_id].content else {
        panic!("expected vector layer");
    };
    assert_eq!(strokes.len(), 10);
    let first_tex = strokes[0]
        .style
        .as_ref()
        .unwrap()
        .custom_texture
        .as_ref()
        .unwrap();
    assert_eq!((first_tex.width, first_tex.height), (128, 128));
    assert_eq!(&*first_tex.alpha, &*tex_alpha);
    let first_tip_alpha = match strokes[0].style.as_ref().unwrap().tip.as_ref().unwrap() {
        VectorStrokeTip::Bitmap {
            alpha,
            width,
            height,
        } => {
            assert_eq!((*width, *height), (32, 32));
            assert_eq!(&**alpha, &*tip_alpha);
            alpha
        }
        other => panic!("unexpected tip: {other:?}"),
    };
    for s in strokes.iter().skip(1) {
        let st = s.style.as_ref().unwrap();
        let tex = st.custom_texture.as_ref().unwrap();
        assert!(
            Arc::ptr_eq(&first_tex.alpha, &tex.alpha),
            "strokes in snapshot must share a single texture Arc allocation"
        );
        if let Some(VectorStrokeTip::Bitmap { alpha, .. }) = &st.tip {
            assert!(
                Arc::ptr_eq(first_tip_alpha, alpha),
                "strokes in snapshot must share a single tip Arc allocation"
            );
        }
    }
    let mut saw_tx_replace = false;
    let mut cur = loaded.branch_heads().get("main").copied();
    while let Some(cid) = cur {
        let node = loaded.commit_node(cid).unwrap();
        if let Some(layer_node) = node.snapshot.nodes.get(&vec_id) {
            if let NodeContent::Vector {
                strokes: snap_strokes,
                ..
            } = &layer_node.content
            {
                for s in snap_strokes.iter() {
                    let st = s.style.as_ref().unwrap();
                    assert!(Arc::ptr_eq(
                        &first_tex.alpha,
                        &st.custom_texture.as_ref().unwrap().alpha
                    ));
                }
            }
        }
        if let KernelCommand::Transaction { commands, .. } = &node.command {
            if let Some(KernelCommand::MutateVectorStrokes { ops, .. }) = commands.first() {
                if let Some(VectorOp::ReplaceStroke(s)) = ops.first() {
                    saw_tx_replace = true;
                    let st = s.style.as_ref().unwrap();
                    assert!(Arc::ptr_eq(
                        &first_tex.alpha,
                        &st.custom_texture.as_ref().unwrap().alpha
                    ));
                }
            }
        }
        cur = node.parent;
    }
    assert!(
        saw_tx_replace,
        "expected nested Transaction ReplaceStroke commit"
    );

    // 3. Re-saving a store without vector assets prunes unreferenced rows from `vector_assets` and returns to v2.
    let clean_store = DocumentStore::new(512, 512, ColorProfile::default());
    {
        let mut db = SaierProjectDb::open(&db_path).unwrap();
        db.save_store(&clean_store).unwrap();
        db.checkpoint_and_close().unwrap();
    }
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        let remaining: i64 = conn
            .query_row("SELECT COUNT(*) FROM vector_assets", [], |r| r.get(0))
            .unwrap();
        assert_eq!(remaining, 0, "unreferenced vector assets must be pruned");
        let clean_meta: String = conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'project_meta'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            clean_meta.contains("\"saier.native.v2\""),
            "saves without externalized vector assets must remain v2-compatible, got {clean_meta}"
        );
        conn.execute(
            "UPDATE meta SET value = replace(value, 'saier.native.v2', 'saier.native.v99') WHERE key = 'project_meta'",
            [],
        )
        .unwrap();
    }
    assert!(
        SaierProjectDb::open_readonly(&db_path)
            .unwrap()
            .load_store()
            .is_err(),
        "unknown future format versions must be rejected"
    );

    // 4. Backwards compatibility: legacy DB without `vector_assets` table & inline texture still loads.
    let legacy_path = tmp_dir.join("legacy_inline_vec.saier");
    {
        let mut db = SaierProjectDb::open(&legacy_path).unwrap();
        db.save_store(&store).unwrap();
        db.checkpoint_and_close().unwrap();
    }
    {
        // Rewrite history with legacy inline custom_texture JSON (no `vector_assets` table).
        let mut legacy_store_db = rusqlite::Connection::open(&legacy_path).unwrap();
        let history_zstd: Vec<u8> = legacy_store_db
            .query_row("SELECT zstd_blob FROM history WHERE id = 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        let decoded_hist = zstd::decode_all(history_zstd.as_slice()).unwrap();
        let decoded_str = std::str::from_utf8(&decoded_hist).unwrap();
        let mut legacy_lines = Vec::new();
        for line in decoded_str.lines() {
            let mut val: serde_json::Value = serde_json::from_str(line).unwrap();
            let inline_patch = |s: &mut serde_json::Value| {
                if let Some(obj) = s.as_object_mut() {
                    if obj.remove("custom_texture_asset").is_some() {
                        let st = obj.entry("style").or_insert_with(|| serde_json::json!({}));
                        st["custom_texture"] = serde_json::json!({
                            "width": 128,
                            "height": 128,
                            "alpha": &*tex_alpha,
                        });
                    }
                    if obj.remove("tip_bitmap_asset").is_some() {
                        let st = obj.entry("style").or_insert_with(|| serde_json::json!({}));
                        st["tip"] = serde_json::json!({
                            "kind": "bitmap",
                            "width": 32,
                            "height": 32,
                            "alpha": &*tip_alpha,
                        });
                    }
                }
            };
            if let Some(nodes) = val
                .get_mut("snapshot")
                .and_then(|s| s.get_mut("nodes"))
                .and_then(|n| n.as_array_mut())
            {
                for n in nodes {
                    if let Some(arr) = n
                        .get_mut("content")
                        .and_then(|c| c.get_mut("Vector"))
                        .and_then(|v| v.get_mut("strokes"))
                        .and_then(|s| s.as_array_mut())
                    {
                        for s in arr {
                            inline_patch(s);
                        }
                    }
                }
            }
            if let Some(cmd) = val.get_mut("command") {
                if let Some(ops) = cmd
                    .get_mut("MutateVectorStrokes")
                    .and_then(|m| m.get_mut("ops"))
                    .and_then(|o| o.as_array_mut())
                {
                    for op in ops {
                        if let Some(s) = op.get_mut("AddStroke") {
                            inline_patch(s);
                        } else if let Some(s) = op.get_mut("ReplaceStroke") {
                            inline_patch(s);
                        }
                    }
                }
                if let Some(cmds) = cmd
                    .get_mut("Transaction")
                    .and_then(|t| t.get_mut("commands"))
                    .and_then(|c| c.as_array_mut())
                {
                    for sub in cmds {
                        if let Some(ops) = sub
                            .get_mut("MutateVectorStrokes")
                            .and_then(|m| m.get_mut("ops"))
                            .and_then(|o| o.as_array_mut())
                        {
                            for op in ops {
                                if let Some(s) = op.get_mut("AddStroke") {
                                    inline_patch(s);
                                } else if let Some(s) = op.get_mut("ReplaceStroke") {
                                    inline_patch(s);
                                }
                            }
                        }
                    }
                }
            }
            legacy_lines.push(val.to_string());
        }
        let reencoded = zstd::encode_all(legacy_lines.join("\n").as_bytes(), 3).unwrap();
        let tx = legacy_store_db.transaction().unwrap();
        tx.execute("DROP TABLE vector_assets", []).unwrap();
        tx.execute(
            "UPDATE history SET zstd_blob = ?1 WHERE id = 1",
            [&reencoded],
        )
        .unwrap();
        tx.commit().unwrap();
    }
    let loaded_legacy = SaierProjectDb::open_readonly(&legacy_path)
        .unwrap()
        .load_store()
        .unwrap();
    let NodeContent::Vector {
        strokes: leg_strokes,
        ..
    } = &loaded_legacy.snapshot("main").unwrap().nodes[&vec_id].content
    else {
        panic!("expected vector layer");
    };
    assert_eq!(leg_strokes.len(), 10);
    let l0 = leg_strokes[0]
        .style
        .as_ref()
        .unwrap()
        .custom_texture
        .as_ref()
        .unwrap();
    let l1 = leg_strokes[1]
        .style
        .as_ref()
        .unwrap()
        .custom_texture
        .as_ref()
        .unwrap();
    assert_eq!(&*l0.alpha, &*tex_alpha);
    assert!(Arc::ptr_eq(&l0.alpha, &l1.alpha));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round19_bounded_decode_rejects_oversized_headers_before_transcode() {
    let tmp_dir = std::env::temp_dir().join(format!("saier_round19_img_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    // 1. Oversized BMP (16384x16384 in a tiny 54-byte file)
    let mut big_bmp = vec![0u8; 54];
    big_bmp[..2].copy_from_slice(b"BM");
    big_bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
    big_bmp[18..22].copy_from_slice(&16384i32.to_le_bytes());
    big_bmp[22..26].copy_from_slice(&16384i32.to_le_bytes());
    let bmp_path = tmp_dir.join("bomb.bmp");
    std::fs::write(&bmp_path, &big_bmp).unwrap();
    let bmp_err = decode_image_file_to_rgba8_bounded(&bmp_path, 4096, 4096 * 4096).unwrap_err();
    assert!(
        matches!(bmp_err, StorageError::InvalidFormat(_)) && bmp_err.to_string().contains("exceed"),
        "expected dimension limit error for oversized BMP, got: {bmp_err}"
    );

    // 2. Oversized JPEG SOF0 (12000x9000 in 23 bytes)
    let big_jpg = vec![
        0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x23, 0x28, 0x2E, 0xE0, 0x03, 0x01, 0x11, 0x00,
        0xFF, 0xD9,
    ];
    let jpg_path = tmp_dir.join("bomb.jpg");
    std::fs::write(&jpg_path, &big_jpg).unwrap();
    let jpg_err = decode_image_file_to_rgba8_bounded(&jpg_path, 4096, 4096 * 4096).unwrap_err();
    assert!(
        matches!(jpg_err, StorageError::InvalidFormat(_)) && jpg_err.to_string().contains("exceed"),
        "expected dimension limit error for oversized JPEG, got: {jpg_err}"
    );

    // 3. Oversized WebP VP8X (5000x3000)
    let mut big_webp = vec![0u8; 30];
    big_webp[0..4].copy_from_slice(b"RIFF");
    big_webp[8..12].copy_from_slice(b"WEBP");
    big_webp[12..16].copy_from_slice(b"VP8X");
    big_webp[24..27].copy_from_slice(&(5000u32 - 1).to_le_bytes()[..3]);
    big_webp[27..30].copy_from_slice(&(3000u32 - 1).to_le_bytes()[..3]);
    let webp_path = tmp_dir.join("bomb.webp");
    std::fs::write(&webp_path, &big_webp).unwrap();
    let webp_err = decode_image_file_to_rgba8_bounded(&webp_path, 4096, 4096 * 4096).unwrap_err();
    assert!(
        matches!(webp_err, StorageError::InvalidFormat(_))
            && webp_err.to_string().contains("exceed"),
        "expected dimension limit error for oversized WebP, got: {webp_err}"
    );

    // 4. Unrecognized binary file under bounded decode refuses transcoding cleanly
    let unknown_path = tmp_dir.join("unknown.webp");
    std::fs::write(&unknown_path, b"not_a_real_image_header").unwrap();
    let unk_err = decode_image_file_to_rgba8_bounded(&unknown_path, 4096, 4096 * 4096).unwrap_err();
    assert!(
        matches!(unk_err, StorageError::InvalidFormat(_)),
        "expected InvalidFormat for unreadable header, got: {unk_err}"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round22_vector_assets_reject_oversized_dims_and_decompression() {
    let tmp_dir =
        std::env::temp_dir().join(format!("saier_round22_vec_bounds_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let build_v3_project = |file: &str| {
        let path = tmp_dir.join(file);
        let mut store = DocumentStore::new(128, 128, ColorProfile::default());
        let vec_id = store.alloc_node_id();
        let root_id = store.snapshot("main").unwrap().root_id;
        store
            .commit(
                "main",
                "add vec",
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                    id: vec_id,
                    parent: root_id,
                    index: None,
                    name: "Vector".to_owned(),
                    kind: NodeKind::Vector,
                    semantic: SemanticMeta::default(),
                }),
            )
            .unwrap();
        let tex_alpha = Arc::new(vec![200u8; 4 * 4]);
        let stroke = VectorStroke {
            id: store.alloc_stroke_id(),
            brush_preset_id: "pen".to_owned(),
            color: [0.0, 0.0, 0.0, 1.0],
            width: 4.0,
            opacity: Some(1.0),
            style: Some(VectorStrokeStyle {
                custom_texture: Some(VectorStrokeTexture {
                    width: 4,
                    height: 4,
                    alpha: tex_alpha,
                }),
                ..VectorStrokeStyle::default()
            }),
            points: Arc::new(vec![
                VectorPoint {
                    x: 10.0,
                    y: 10.0,
                    pressure: 1.0,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    corner: false,
                    ..Default::default()
                },
                VectorPoint {
                    x: 30.0,
                    y: 10.0,
                    pressure: 1.0,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    corner: false,
                    ..Default::default()
                },
            ]),
        };
        store
            .commit(
                "main",
                "add stroke",
                AuthorKind::Human,
                KernelCommand::MutateVectorStrokes {
                    layer_id: vec_id,
                    ops: vec![VectorOp::AddStroke(stroke)],
                    tile_deltas: Vec::new(),
                },
            )
            .unwrap();
        let mut db = SaierProjectDb::open(&path).unwrap();
        db.save_store(&store).unwrap();
        db.checkpoint_and_close().unwrap();
        path
    };

    // 1. Oversized decompressed zstd payload relative to declared 4x4 dims fails cleanly.
    let bomb_path = build_v3_project("zstd_bomb.saier");
    {
        let conn = rusqlite::Connection::open(&bomb_path).unwrap();
        let over_zstd = zstd::encode_all(&vec![0u8; 256 * 1024][..], 3).unwrap();
        conn.execute("UPDATE vector_assets SET zstd_alpha = ?1", [&over_zstd])
            .unwrap();
    }
    let bomb_err = SaierProjectDb::open_readonly(&bomb_path)
        .unwrap()
        .load_store()
        .unwrap_err();
    assert!(
        matches!(bomb_err, StorageError::CorruptData(_)),
        "expected CorruptData on oversized vector asset payload, got {bomb_err:?}"
    );

    // 2. Invalid / huge declared vector asset dimensions are rejected before decompression.
    let dim_path = build_v3_project("dim_overflow.saier");
    {
        let conn = rusqlite::Connection::open(&dim_path).unwrap();
        conn.execute(
            "UPDATE vector_assets SET width = 100000, height = 100000",
            [],
        )
        .unwrap();
    }
    let dim_err = SaierProjectDb::open_readonly(&dim_path)
        .unwrap()
        .load_store()
        .unwrap_err();
    assert!(
        matches!(dim_err, StorageError::CorruptData(_)),
        "expected CorruptData on invalid vector asset dimensions, got {dim_err:?}"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m12_05_codex_round24_save_store_rejects_oversized_or_mismatched_vector_assets() {
    let tmp_dir =
        std::env::temp_dir().join(format!("saier_round24_save_bounds_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let db_path = tmp_dir.join("project.saier");

    let add_textured_stroke = |width: u32, height: u32, alpha: Vec<u8>| {
        let mut store = DocumentStore::new(128, 128, ColorProfile::default());
        let vec_id = store.alloc_node_id();
        let root_id = store.snapshot("main").unwrap().root_id;
        store
            .commit(
                "main",
                "add vec",
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                    id: vec_id,
                    parent: root_id,
                    index: None,
                    name: "Vector".to_owned(),
                    kind: NodeKind::Vector,
                    semantic: SemanticMeta::default(),
                }),
            )
            .unwrap();
        let stroke = VectorStroke {
            id: store.alloc_stroke_id(),
            brush_preset_id: "pen".to_owned(),
            color: [0.0, 0.0, 0.0, 1.0],
            width: 4.0,
            opacity: Some(1.0),
            style: Some(VectorStrokeStyle {
                custom_texture: Some(VectorStrokeTexture {
                    width,
                    height,
                    alpha: Arc::new(alpha),
                }),
                ..VectorStrokeStyle::default()
            }),
            points: Arc::new(vec![
                VectorPoint {
                    x: 10.0,
                    y: 10.0,
                    pressure: 1.0,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    corner: false,
                    ..Default::default()
                },
                VectorPoint {
                    x: 30.0,
                    y: 10.0,
                    pressure: 1.0,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    corner: false,
                    ..Default::default()
                },
            ]),
        };
        store
            .commit(
                "main",
                "add stroke",
                AuthorKind::Human,
                KernelCommand::MutateVectorStrokes {
                    layer_id: vec_id,
                    ops: vec![VectorOp::AddStroke(stroke)],
                    tile_deltas: Vec::new(),
                },
            )
            .unwrap();
        store
    };

    // Baseline valid save succeeds.
    let valid_store = add_textured_stroke(4, 4, vec![200u8; 16]);
    {
        let mut db = SaierProjectDb::open(&db_path).unwrap();
        db.save_store(&valid_store).unwrap();
        db.checkpoint_and_close().unwrap();
    }

    // 1. Oversized vector texture dimension (> 4096) fails before committing or creating an unreadable file.
    let over_dim_store = add_textured_stroke(5000, 1, vec![128u8; 5000]);
    {
        let mut db = SaierProjectDb::open(&db_path).unwrap();
        let err = db.save_store(&over_dim_store).unwrap_err();
        assert!(
            matches!(err, StorageError::InvalidFormat(_)),
            "expected InvalidFormat for 5000x1 vector asset, got {err:?}"
        );
    }

    // 2. Byte-length mismatch is rejected before compression/persistence.
    let mismatch_store = add_textured_stroke(4, 4, vec![128u8; 8]);
    {
        let mut db = SaierProjectDb::open(&db_path).unwrap();
        let err = db.save_store(&mismatch_store).unwrap_err();
        assert!(
            matches!(err, StorageError::InvalidFormat(_)),
            "expected InvalidFormat for byte-length mismatch, got {err:?}"
        );
    }

    // Baseline file remains intact and readable after rejected saves.
    let reloaded = SaierProjectDb::open_readonly(&db_path)
        .unwrap()
        .load_store()
        .unwrap();
    let root = reloaded.snapshot("main").unwrap();
    assert_eq!(root.nodes.len(), 2);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

mod psd_interop {
    use super::*;
    use saier_scene::{SceneNode, TILE_SIZE};
    use std::io::Write;

    fn apply(store: &mut DocumentStore, op: TreeOp) {
        store
            .commit(
                "main",
                "PSD fixture",
                AuthorKind::Human,
                KernelCommand::MutateSceneTree(op),
            )
            .unwrap();
    }

    fn add(store: &mut DocumentStore, parent: NodeId, kind: NodeKind) -> NodeId {
        let id = store.alloc_node_id();
        apply(
            store,
            TreeOp::CreateNode {
                id,
                parent,
                index: None,
                name: "fixture".into(),
                kind,
                semantic: SemanticMeta::default(),
            },
        );
        id
    }

    fn export(store: &DocumentStore) -> Vec<u8> {
        encode_psd_bytes(&store.snapshot("main").unwrap(), store.pool()).unwrap()
    }

    fn first(store: &DocumentStore) -> Arc<SceneNode> {
        let snap = store.snapshot("main").unwrap();
        snap.node(snap.node(snap.root_id).unwrap().children[0])
            .unwrap()
            .clone()
    }

    fn word(b: &[u8], offset: usize) -> u32 {
        u32::from_be_bytes(b[offset..offset + 4].try_into().unwrap())
    }

    fn rect(b: &[u8], offset: usize) -> [u32; 4] {
        std::array::from_fn(|i| word(b, offset + 4 * i))
    }

    fn count_offset(b: &[u8]) -> usize {
        let resources = 30 + word(b, 26) as usize;
        resources + 4 + word(b, resources) as usize + 8
    }

    // Offsets into exported PSD v1 records, independent of the production decoder.
    struct Record {
        start: usize,
        blend: usize,
        extra: usize,
        end: usize,
    }

    impl Record {
        fn at(b: &[u8], start: usize) -> Self {
            let channels = u16::from_be_bytes(b[start + 16..start + 18].try_into().unwrap());
            let sig = start + 18 + 6 * usize::from(channels);
            assert_eq!(&b[sig..sig + 4], b"8BIM");
            let extra = sig + 16;
            Self {
                start,
                blend: sig + 4,
                extra,
                end: extra + word(b, extra - 4) as usize,
            }
        }

        fn tag(&self, b: &[u8], key: &[u8; 8]) -> Option<usize> {
            b[self.extra..self.end]
                .windows(8)
                .position(|w| w == key)
                .map(|i| self.extra + i)
        }
    }

    #[test]
    fn m12_06_group_blends_and_photoshop_section_overrides() {
        for (mode, key) in [
            (BlendMode::PassThrough, b"pass"),
            (BlendMode::Normal, b"norm"),
            (BlendMode::Multiply, b"mul "),
            (BlendMode::AddGlow, b"lddg"),
        ] {
            let mut store = DocumentStore::new(4, 4, ColorProfile::default());
            let node_id = add(&mut store, NodeId(0), NodeKind::Group);
            apply(
                &mut store,
                TreeOp::SetNodeProps {
                    node_id,
                    patch: NodePropsPatch {
                        blend_mode: Some(mode),
                        ..Default::default()
                    },
                },
            );
            let b = export(&store);
            let count = count_offset(&b);
            let divider = Record::at(&b, count + 2);
            let d = divider.tag(&b, b"8BIMlsct").unwrap();
            assert_eq!((word(&b, d + 8), word(&b, d + 12)), (4, 3));
            let group = Record::at(&b, divider.end);
            let t = group.tag(&b, b"8BIMlsct").unwrap();
            assert_eq!((word(&b, t + 8), word(&b, t + 12)), (12, 1));
            assert_eq!(&b[t + 16..t + 20], b"8BIM");
            assert_eq!(&b[t + 20..t + 24], key);
            assert_eq!(&b[group.blend..group.blend + 4], key);
            assert_eq!(first(&decode_psd_bytes(&b).unwrap()).blend_mode, mode);
            for tag in [b"8BIMlsct", b"8B64lsdk"] {
                for extended in [false, true] {
                    let mut ps = b.clone();
                    ps[group.blend..group.blend + 4].copy_from_slice(b"norm");
                    ps[t..t + 8].copy_from_slice(tag);
                    if extended {
                        ps[t + 15] = 2; // closed folder, CS5 subtype follows the blend key
                        ps.splice(t + 24..t + 24, [0; 4]);
                        for pos in [count - 8, count - 4, group.extra - 4, t + 8] {
                            ps[pos..pos + 4].copy_from_slice(&(word(&b, pos) + 4).to_be_bytes());
                        }
                    }
                    assert_eq!(first(&decode_psd_bytes(&ps).unwrap()).blend_mode, mode);
                    ps[t + 16..t + 20].copy_from_slice(b"junk");
                    assert_eq!(
                        first(&decode_psd_bytes(&ps).unwrap()).blend_mode,
                        BlendMode::Normal
                    );
                }
            }
        }
    }

    #[test]
    fn m12_06_lspf_protection_bits_on_groups_and_layers() {
        for group in [false, true] {
            for (alpha, locked, expected) in [
                (false, false, 0),
                (true, false, 1),
                (false, true, 0x8000_0006),
                (true, true, 0x8000_0007),
            ] {
                let mut store = DocumentStore::new(4, 4, ColorProfile::default());
                let node_id = add(
                    &mut store,
                    NodeId(0),
                    if group {
                        NodeKind::Group
                    } else {
                        NodeKind::Raster
                    },
                );
                apply(
                    &mut store,
                    TreeOp::SetNodeProps {
                        node_id,
                        patch: NodePropsPatch {
                            lock_alpha: Some(alpha),
                            locked: Some(locked),
                            ..Default::default()
                        },
                    },
                );
                let mut b = export(&store);
                let mut rec = Record::at(&b, count_offset(&b) + 2);
                if group {
                    rec = Record::at(&b, rec.end);
                }
                let flags = rec.blend + 6;
                assert_eq!(b[flags] & 1, u8::from(alpha));
                let tag = rec.tag(&b, b"8BIMlspf");
                assert_eq!(tag.is_some(), expected != 0);
                let node = first(&decode_psd_bytes(&b).unwrap());
                assert_eq!((node.lock_alpha, node.locked), (alpha, locked));
                if let Some(t) = tag {
                    assert_eq!((word(&b, t + 8), word(&b, t + 12)), (4, expected));
                    b[t..t + 4].copy_from_slice(b"8B64");
                    b[flags] = 0;
                    for bit in [1u32, 2, 4, 0x8000_0000] {
                        b[t + 12..t + 16].copy_from_slice(&bit.to_be_bytes());
                        let node = first(&decode_psd_bytes(&b).unwrap());
                        assert_eq!((node.lock_alpha, node.locked), (bit == 1, bit != 1));
                    }
                    b[flags] = 1;
                    b[t + 12..t + 16].fill(0);
                    assert!(first(&decode_psd_bytes(&b).unwrap()).lock_alpha);
                }
            }
        }
    }

    fn set_mask(store: &mut DocumentStore, node_id: NodeId, tiles: Vec<(TileCoord, TileBuffer)>) {
        let init = tiles
            .into_iter()
            .filter_map(|(coord, tile)| store.pool_mut().insert(tile).map(|tid| (coord, tid)))
            .collect();
        apply(
            store,
            TreeOp::SetLayerMask {
                node_id,
                enabled: true,
                clear_mask: false,
                init_fill_tiles: Some(init),
            },
        );
    }

    #[test]
    fn m12_06_tight_and_uniform_masks_inversion_and_shared_tiles() {
        let side = TILE_SIZE + 23;
        for white in [false, true] {
            for patch in [false, true] {
                let mut store = DocumentStore::new(side, side, ColorProfile::default());
                let id = add(
                    &mut store,
                    NodeId(0),
                    if patch {
                        NodeKind::Raster
                    } else {
                        NodeKind::Group
                    },
                );
                let mut tiles = Vec::new();
                for ty in 0..2 {
                    for tx in 0..2 {
                        let mut tile = TileBuffer::new_empty();
                        if white {
                            tile.as_pixels_mut().fill([65535; 4]);
                        }
                        if patch && tx == 0 && ty == 0 {
                            for y in 7..16 {
                                for x in 11..31 {
                                    tile.set_pixel(x, y, [if white { 0 } else { 65535 }; 4]);
                                }
                            }
                        }
                        tiles.push((TileCoord { x: tx, y: ty }, tile));
                    }
                }
                set_mask(&mut store, id, tiles);
                let mut b = export(&store);
                let mut rec = Record::at(&b, count_offset(&b) + 2);
                if !patch {
                    rec = Record::at(&b, rec.end);
                }
                let mask = rec.extra + 4;
                assert_eq!(word(&b, rec.extra), 20);
                assert_eq!(rect(&b, mask), if patch { [7, 11, 16, 31] } else { [0; 4] });
                assert_eq!(b[mask + 16], if white { 255 } else { 0 });
                if !patch {
                    assert_eq!(word(&b, rec.start + 20 + 4 * 6), 2);
                    // Divider and group each have four empty ARGB channels.
                    assert_eq!(&b[rec.end + 16..rec.end + 18], &[0, 0]);
                }
                for invert in [false, true] {
                    b[mask + 17] = if invert { 4 } else { 0 };
                    let decoded = decode_psd_bytes(&b).unwrap();
                    let node = first(&decoded);
                    let tiles = node.mask_tiles.as_ref().unwrap();
                    assert!(node.mask_enabled);
                    if white ^ invert {
                        assert_eq!(tiles.len(), 4);
                        let shared = tiles[&TileCoord { x: 1, y: 1 }];
                        assert_eq!(tiles[&TileCoord { x: 1, y: 0 }], shared);
                        assert_eq!(tiles[&TileCoord { x: 0, y: 1 }], shared);
                        if !patch {
                            assert!(tiles.values().all(|&id| id == shared));
                        }
                    }
                    for ty in 0..2 {
                        for tx in 0..2 {
                            let tile = tiles
                                .get(&TileCoord { x: tx, y: ty })
                                .map(|&tid| decoded.pool().get(tid).unwrap());
                            for y in 0..TILE_SIZE.min(side - ty as u32 * TILE_SIZE) {
                                for x in 0..TILE_SIZE.min(side - tx as u32 * TILE_SIZE) {
                                    let inside = patch
                                        && tx == 0
                                        && ty == 0
                                        && (7..16).contains(&y)
                                        && (11..31).contains(&x);
                                    let expected = if white ^ invert ^ inside { 65535 } else { 0 };
                                    assert_eq!(
                                        tile.as_ref().map_or([0; 4], |t| t.get_pixel(x, y)),
                                        [expected; 4]
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn paint_patch(store: &mut DocumentStore, layer_id: NodeId, coord: TileCoord) {
        let mut tile = TileBuffer::new_empty();
        for y in 9..25 {
            for x in 7..27 {
                tile.set_pixel(x, y, [65535, 0, 0, 65535]);
            }
        }
        let after = store.pool_mut().insert(tile);
        store
            .commit(
                "main",
                "paint",
                AuthorKind::Human,
                KernelCommand::PatchRasterTiles {
                    layer_id,
                    deltas: vec![saier_command::TileDelta {
                        coord,
                        before: None,
                        after,
                    }],
                    source_meta: None,
                },
            )
            .unwrap();
    }

    #[test]
    fn m12_06_signed_layer_count_empty_and_tight_layer_bounds() {
        let mut store = DocumentStore::new(
            600,
            600,
            ColorProfile::LinearRgba16 {
                gamut: ColorGamut::Srgb,
            },
        );
        let empty = export(&store);
        let c = count_offset(&empty);
        assert_eq!(&empty[c..c + 2], &[0, 0]);
        let layer = add(&mut store, NodeId(0), NodeKind::Raster);
        let blank = export(&store);
        let rec = Record::at(&blank, c + 2);
        assert_eq!(rect(&blank, rec.start), [0; 4]);
        assert_eq!(&blank[rec.end..rec.end + 8], &[0; 8]);
        for ch in 0..4 {
            assert_eq!(word(&blank, rec.start + 20 + 6 * ch), 2);
        }
        assert!(first(&decode_psd_bytes(&blank).unwrap())
            .tiles()
            .unwrap()
            .is_empty());
        let coord = TileCoord { x: 1, y: 1 };
        paint_patch(&mut store, layer, coord);
        let mut b = export(&store);
        assert_eq!(&b[c..c + 2], &(-1i16).to_be_bytes());
        assert_eq!(rect(&b, c + 2), [265, 263, 281, 283]);
        for count in [-1i16, 1] {
            b[c..c + 2].copy_from_slice(&count.to_be_bytes());
            let decoded = decode_psd_bytes(&b).unwrap();
            let node = first(&decoded);
            let tiles = node.tiles().unwrap();
            assert_eq!(tiles.len(), 1);
            assert!(tiles.contains_key(&coord));
            // Compare at PSD's 8-bit precision after the embedded ICC transform.
            let rgba = |doc: &DocumentStore| {
                saier_scene::composite_roi_encoded_for_gamut(
                    &doc.snapshot("main").unwrap(),
                    doc.pool(),
                    saier_scene::RectU32::new(0, 0, 600, 600),
                    ColorGamut::Srgb,
                )
            };
            assert!(rgba(&decoded) == rgba(&store));
        }
    }

    #[test]
    fn m12_06_baked_group_bounds_and_lock() {
        let mut store = DocumentStore::new(600, 600, ColorProfile::default());
        let group = add(&mut store, NodeId(0), NodeKind::Group);
        let layer = add(&mut store, group, NodeKind::Raster);
        paint_patch(&mut store, layer, TileCoord { x: 1, y: 1 });
        apply(
            &mut store,
            TreeOp::SetNodeProps {
                node_id: group,
                patch: NodePropsPatch {
                    watercolor_fringe: Some(0.7),
                    watercolor_fringe_radius: Some(4.5),
                    locked: Some(true),
                    ..Default::default()
                },
            },
        );
        let b = export(&store);
        assert_eq!(rect(&b, count_offset(&b) + 2), [265, 263, 281, 283]);
        let node = first(&decode_psd_bytes(&b).unwrap());
        assert!(node.locked && !node.lock_alpha && node.tiles().is_some());
    }

    // Independent 3x2 RGB fixture. Each row starts with a new predictor seed.
    const PLANES: [[u8; 6]; 5] = [
        [255, 0, 255, 0, 255, 0],
        [0, 255, 255, 0, 0, 255],
        [0, 0, 255, 255, 255, 0],
        [255, 128, 67, 254, 200, 19],
        [0, 240, 75, 255, 5, 90],
    ];

    fn zip_fixture(comp: u16, layered: bool, damage: &str) -> Vec<u8> {
        let encode = |mut bytes: Vec<u8>, damage: &str| {
            if comp == 3 {
                for row in bytes.chunks_mut(3) {
                    for i in (1..row.len()).rev() {
                        row[i] = row[i].wrapping_sub(row[i - 1]);
                    }
                }
            }
            match damage {
                "oversize" => bytes.resize(65536, 0),
                "short" => {
                    bytes.pop();
                }
                _ => {}
            }
            let mut z = flate2::write::ZlibEncoder::new(
                comp.to_be_bytes().to_vec(),
                flate2::Compression::fast(),
            );
            z.write_all(&bytes).unwrap();
            let mut blob = z.finish().unwrap();
            match damage {
                "corrupt" => *blob.last_mut().unwrap() ^= 1,
                "truncated" => {
                    blob.pop();
                }
                _ => {}
            }
            blob
        };
        let mut b = b"8BPS".to_vec();
        b.extend(1u16.to_be_bytes());
        b.extend([0; 6]);
        b.extend(4u16.to_be_bytes());
        b.extend(2u32.to_be_bytes());
        b.extend(3u32.to_be_bytes());
        b.extend(8u16.to_be_bytes());
        b.extend(3u16.to_be_bytes());
        b.extend([0; 8]);
        if layered {
            let mut info = (-1i16).to_be_bytes().to_vec();
            let bounds = [0u32, 0, 2, 3].map(u32::to_be_bytes).concat();
            info.extend(&bounds);
            info.extend(5u16.to_be_bytes());
            let mut data = Vec::new();
            for (id, plane) in [0i16, 1, 2, -1, -2].into_iter().zip(PLANES) {
                let blob = encode(plane.to_vec(), if id == -2 { damage } else { "" });
                info.extend(id.to_be_bytes());
                info.extend((blob.len() as u32).to_be_bytes());
                data.extend(blob);
            }
            info.extend(b"8BIMnorm");
            info.extend([255, 0, 0, 0]);
            info.extend(32u32.to_be_bytes());
            info.extend(20u32.to_be_bytes());
            info.extend(bounds);
            info.extend([0; 12]); // mask flags/padding, ranges and Pascal name
            info.extend(data);
            if !info.len().is_multiple_of(2) {
                info.push(0);
            }
            b.extend((info.len() as u32 + 8).to_be_bytes());
            b.extend((info.len() as u32).to_be_bytes());
            b.extend(info);
            b.extend([0; 4]);
            b.extend([0; 26]); // raw merged image
        } else {
            b.extend([0; 4]);
            b.extend(encode(PLANES[..4].concat(), damage));
        }
        b
    }

    fn set_canvas(bytes: &mut [u8], width: u32, height: u32) {
        bytes[14..18].copy_from_slice(&height.to_be_bytes());
        bytes[18..22].copy_from_slice(&width.to_be_bytes());
    }

    fn expect_invalid(bytes: &[u8], reason: &str) {
        assert!(
            matches!(decode_psd_bytes(bytes), Err(StorageError::InvalidFormat(msg)) if msg.contains(reason))
        );
    }

    #[test]
    fn m12_06_channel_and_composite_budgets_precede_decompression() {
        for comp in 0u16..=3 {
            let mut layer = zip_fixture(2, true, "");
            let record = Record::at(&layer, count_offset(&layer) + 2);
            layer[record.start + 8..record.start + 16]
                .copy_from_slice(&[12000u32, 12000].map(u32::to_be_bytes).concat());
            layer[record.end..record.end + 2].copy_from_slice(&comp.to_be_bytes());
            expect_invalid(&layer, "channel exceeds byte budget");

            let mut flat = zip_fixture(2, false, "");
            flat[38..40].copy_from_slice(&comp.to_be_bytes());
            set_canvas(&mut flat, 12000, 12000);
            expect_invalid(&flat, "channel exceeds byte budget");
            // Each 100 MB plane fits individually, but six exceed 512 MiB.
            set_canvas(&mut flat, 10000, 10000);
            flat[12..14].copy_from_slice(&6u16.to_be_bytes());
            expect_invalid(&flat, "decoded byte budget");
        }
    }

    #[test]
    fn m12_06_canvas_limits_and_cumulative_default_white_mask_budget() {
        for (w, h) in [(30001, 1), (1, 30001)] {
            let mut b = zip_fixture(2, true, "");
            set_canvas(&mut b, w, h);
            expect_invalid(&b, "dimensions");
            let store = DocumentStore::new(w, h, ColorProfile::default());
            assert!(matches!(
                encode_psd_bytes(&store.snapshot("main").unwrap(), store.pool()),
                Err(StorageError::InvalidFormat(_))
            ));
        }

        let mut b = zip_fixture(2, true, "");
        set_canvas(&mut b, 30000, 30000);
        let c = count_offset(&b);
        let rec = Record::at(&b, c + 2);
        b[rec.extra + 20] = 255;
        let record = b[rec.start..rec.end].to_vec();
        let data_len: usize = (0..5).map(|i| word(&record, 20 + 6 * i) as usize).sum();
        let data = b[rec.end..rec.end + data_len].to_vec();
        // 18 * 118² entries exceed the limit even though each mask is only 3x2.
        b.truncate(c);
        b.extend(18i16.to_be_bytes());
        b.extend(record.repeat(18));
        b.extend(data.repeat(18));
        let len = u32::try_from(b.len() - c).unwrap();
        b[c - 8..c - 4].copy_from_slice(&(len + 8).to_be_bytes());
        b[c - 4..c].copy_from_slice(&len.to_be_bytes());
        b.extend([0; 4]);
        expect_invalid(&b, "mask tile entry budget");
    }

    #[test]
    fn m12_06_skips_real_mask_and_spot_channels_but_checks_lengths() {
        for id in [-3i16, 3] {
            let mut b = zip_fixture(2, true, "");
            let c = count_offset(&b);
            let rec = Record::at(&b, c + 2);
            let mut z = flate2::write::ZlibEncoder::new(
                2u16.to_be_bytes().to_vec(),
                flate2::Compression::fast(),
            );
            z.write_all(&[42; 100]).unwrap();
            let blob = z.finish().unwrap();
            let len = u32::try_from(blob.len()).unwrap();
            // Put the differently sized ZIP channel before RGB and the regular -2 mask.
            b.splice(rec.end..rec.end, blob);
            let pos = rec.start + 18;
            b[pos - 2..pos].copy_from_slice(&6u16.to_be_bytes());
            b.splice(
                pos..pos,
                id.to_be_bytes().into_iter().chain(len.to_be_bytes()),
            );
            for offset in [c - 8, c - 4] {
                let size = word(&b, offset) + 6 + len;
                b[offset..offset + 4].copy_from_slice(&size.to_be_bytes());
            }
            let store = decode_psd_bytes(&b).unwrap();
            let node = first(&store);
            let mask = store
                .pool()
                .get(node.mask_tiles.as_ref().unwrap()[&TileCoord { x: 0, y: 0 }])
                .unwrap();
            assert_eq!(mask.get_pixel(1, 0), [240 * 257; 4]);
            b[pos + 2..pos + 6].copy_from_slice(&u32::MAX.to_be_bytes());
            expect_invalid(&b, "truncated PSD layer channel");
        }
    }

    #[test]
    fn m12_06_relative_mask_uses_layer_origin_and_checks_overflow() {
        let mut b = zip_fixture(3, true, "");
        set_canvas(&mut b, 300, 100);
        let rec = Record::at(&b, count_offset(&b) + 2);
        b[rec.start..rec.start + 16]
            .copy_from_slice(&[10i32, 260, 12, 263].map(i32::to_be_bytes).concat());
        b[rec.extra + 21] = 1;
        let store = decode_psd_bytes(&b).unwrap();
        let node = first(&store);
        let tiles = node.mask_tiles.as_ref().unwrap();
        assert_eq!(tiles.len(), 1);
        let mask = store.pool().get(tiles[&TileCoord { x: 1, y: 0 }]).unwrap();
        assert_eq!(mask.get_pixel(5, 10), [240 * 257; 4]);
        b[rec.extra + 8..rec.extra + 12].copy_from_slice(&i32::MAX.to_be_bytes());
        expect_invalid(&b, "mask coordinate overflow");
    }

    #[test]
    fn m12_06_saved_selection_is_not_composite_transparency() {
        let mut b = zip_fixture(2, false, "");
        b[30..34].copy_from_slice(&16u32.to_be_bytes());
        b.splice(34..34, *b"8BIM\x04\x1d\0\0\0\0\0\x04\0\0\0\x09");
        let store = decode_psd_bytes(&b).unwrap();
        let node = first(&store);
        let tile = store
            .pool()
            .get(node.tiles().unwrap()[&TileCoord { x: 0, y: 0 }])
            .unwrap();
        assert_eq!(tile.get_pixel(1, 0), [0, 65535, 0, 65535]);
    }

    #[test]
    fn m12_06_transformed_leaf_exports_tight_document_bounds_at_unit_opacity() {
        let mut store = DocumentStore::new(320, 64, ColorProfile::default());
        let id = add(&mut store, NodeId(0), NodeKind::Raster);
        paint_patch(&mut store, id, TileCoord { x: 0, y: 0 });
        apply(
            &mut store,
            TreeOp::SetNodeProps {
                node_id: id,
                patch: NodePropsPatch {
                    transform: Some(saier_scene::Affine2D([1., 0., 0., 1., 256., 11.])),
                    opacity: Some(0.5),
                    ..Default::default()
                },
            },
        );
        let b = export(&store);
        assert_eq!(rect(&b, count_offset(&b) + 2), [20, 263, 36, 283]);
        let decoded = decode_psd_bytes(&b).unwrap();
        let node = first(&decoded);
        assert!((node.opacity - 128. / 255.).abs() < 1e-6);
        let tiles = node.tiles().unwrap();
        assert_eq!(tiles.len(), 1);
        let tile = decoded
            .pool()
            .get(tiles[&TileCoord { x: 1, y: 0 }])
            .unwrap();
        assert_eq!(tile.get_pixel(7, 20)[3], 65535);
        assert_eq!(tile.get_pixel(6, 20)[3], 0);
    }

    #[test]
    fn m12_06_export_binary_lengths_and_count_limits() {
        let mut store = DocumentStore::new(30000, 1, ColorProfile::default());
        let id = add(&mut store, NodeId(0), NodeKind::Raster);
        let mut snap = store.snapshot("main").unwrap();
        let nodes = Arc::make_mut(&mut snap.nodes);
        Arc::make_mut(nodes.get_mut(&id).unwrap()).name = "雲".repeat(40000);
        let b = encode_psd_bytes(&snap, store.pool()).unwrap();
        let c = count_offset(&b);
        let rec = Record::at(&b, c + 2);
        assert!(word(&b, rec.extra - 4) > u32::from(u16::MAX));
        assert_eq!(
            first(&decode_psd_bytes(&b).unwrap()).name,
            "雲".repeat(40000)
        );
        let merged = c - 4 + word(&b, c - 8) as usize;
        let counts: usize = b[merged + 2..merged + 10]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| usize::from(u16::from_be_bytes([pair[0], pair[1]])))
            .sum();
        assert_eq!(merged + 10 + counts, b.len());

        // Repeat references to exercise the signed count limit without allocating 32768 layers.
        let root = Arc::make_mut(&mut snap.nodes)
            .get_mut(&snap.root_id)
            .unwrap();
        Arc::make_mut(root).children = vec![id; i16::MAX as usize + 1];
        assert!(
            matches!(encode_psd_bytes(&snap,store.pool()),Err(StorageError::InvalidFormat(msg)) if msg.contains("too many layers"))
        );
    }

    #[test]
    fn m12_06_zip_and_prediction_layer_mask_and_composite() {
        for comp in [2, 3] {
            for layered in [false, true] {
                let store = decode_psd_bytes(&zip_fixture(comp, layered, "")).unwrap();
                let node = first(&store);
                let origin = TileCoord { x: 0, y: 0 };
                let tile = store.pool().get(node.tiles().unwrap()[&origin]).unwrap();
                for i in 0..6 {
                    let (x, y) = ((i % 3) as u32, (i / 3) as u32);
                    let alpha = u16::from(PLANES[3][i]) * 257;
                    let expected = std::array::from_fn(|ch| {
                        if ch == 3 || PLANES[ch][i] == 255 {
                            alpha
                        } else {
                            0
                        }
                    });
                    assert_eq!(tile.get_pixel(x, y), expected);
                    if layered {
                        let mask = store
                            .pool()
                            .get(node.mask_tiles.as_ref().unwrap()[&origin])
                            .unwrap();
                        assert_eq!(mask.get_pixel(x, y), [u16::from(PLANES[4][i]) * 257; 4]);
                    }
                }
            }
        }
    }

    #[test]
    fn m12_06_zip_rejects_bad_streams_and_wrong_inflated_sizes() {
        for comp in [2, 3] {
            for layered in [false, true] {
                for damage in ["oversize", "short", "truncated", "corrupt"] {
                    let result = decode_psd_bytes(&zip_fixture(comp, layered, damage));
                    assert!(
                        matches!(result, Err(StorageError::InvalidFormat(_))),
                        "{comp} layered={layered} {damage}"
                    );
                }
            }
        }
    }
}

#[test]
fn autosave_metadata_and_frame_prefix_round_trip() {
    use saier_storage::{AutosaveMetadata, StoredTimelapseFrame};
    let mut db = SaierProjectDb::open(":memory:").unwrap();
    assert_eq!(db.load_autosave_meta().unwrap(), None);
    let meta = AutosaveMetadata {
        title: "画稿".into(),
        original_path: Some("a.saier".into()),
        original_canonical_path: None,
        original_file_fingerprint: Some((123, 456)),
        canvas_width: 96,
        canvas_height: 72,
        saved_at_unix_secs: 100,
        pid: 7,
        tab_id: 9,
    };
    db.save_autosave_meta(&meta).unwrap();
    assert_eq!(db.load_autosave_meta().unwrap(), Some(meta));
    let mut frames = vec![StoredTimelapseFrame {
        seq: 1,
        commit_id: CommitId(1),
        author: "human".into(),
        width: 8,
        height: 8,
        png_bytes: vec![1],
    }];
    db.sync_timelapse_frames_incremental(&frames).unwrap();
    frames.push(StoredTimelapseFrame {
        seq: 2,
        commit_id: CommitId(2),
        png_bytes: vec![2],
        ..frames[0].clone()
    });
    frames[0].png_bytes = vec![9];
    db.sync_timelapse_frames_incremental(&frames).unwrap();
    let saved = db.load_timelapse_frames().unwrap();
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[0].png_bytes, vec![9]);
    frames[1].author = "agent".into();
    db.sync_timelapse_frames_incremental(&frames).unwrap();
    let edited = db.load_timelapse_frames().unwrap();
    assert_eq!(edited[0].seq, saved[0].seq);
    assert_eq!(edited[1].author, "agent");
    assert_eq!(saved[1].commit_id, CommitId(2));
    db.sync_timelapse_frames_incremental(&frames[..1]).unwrap();
    let saved = db.load_timelapse_frames().unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].png_bytes, vec![9]);
    frames[0].width = 4;
    db.sync_timelapse_frames_incremental(&frames).unwrap();
    assert_eq!(db.load_timelapse_frames().unwrap()[0].width, 4);
}

#[test]
fn staged_project_dir_into_path_transfers_ownership_and_enforces_private_mode() {
    let dir = saier_storage::StagedProjectDir::create().unwrap();
    let db_path = dir.db_path();
    std::fs::write(&db_path, b"payload").unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }

    let transferred = dir.into_path();
    assert!(transferred.is_dir());
    assert!(db_path.is_file());
    let _ = std::fs::remove_dir_all(&transferred);
}

#[test]
fn load_store_bounded_rejects_oversized_canvas_tile_budget_and_zstd_bomb() {
    use saier_storage::ProjectLoadLimits;

    let tmp_dir = std::env::temp_dir().join(format!(
        "saier-bounded-load-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let project_path = tmp_dir.join("bounded.saier");

    let mut store = DocumentStore::new(
        512,
        512,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::Srgb,
        },
    );
    let layer_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "add layer",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: layer_id,
                parent: NodeId(0),
                index: None,
                name: "Layer".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();
    paint_dot(&mut store, layer_id, 50.0, 50.0, [1.0, 0.0, 0.0, 1.0]);

    let mut db = SaierProjectDb::open(&project_path).unwrap();
    db.save_store(&store).unwrap();
    db.checkpoint_and_close().unwrap();

    let ro = SaierProjectDb::open_readonly(&project_path).unwrap();

    // 1. Valid within generous limits
    assert!(ro
        .load_store_bounded(&ProjectLoadLimits::cloud_default(1024))
        .is_ok());

    // 2. Reject canvas dimension exceeding limit
    let mut small_dim = ProjectLoadLimits::cloud_default(1024);
    small_dim.max_canvas_dim = 256;
    assert!(ro.load_store_bounded(&small_dim).is_err());

    // 3. Reject decoded tile memory budget
    let mut tight_mem = ProjectLoadLimits::cloud_default(1024);
    tight_mem.max_total_decoded_bytes = 1024;
    assert!(ro.load_store_bounded(&tight_mem).is_err());
    drop(ro);

    // 4. Reject compressed zstd bomb exceeding tile buffer size
    let oversized_zeros = vec![0u8; 600 * 1024];
    let compressed_bomb = zstd::bulk::compress(&oversized_zeros, 3).unwrap();
    let conn = rusqlite::Connection::open(&project_path).unwrap();
    conn.execute("UPDATE tiles SET zstd_pixels = ?1", [compressed_bomb])
        .unwrap();
    drop(conn);

    let bomb_ro = SaierProjectDb::open_readonly(&project_path).unwrap();
    assert!(bomb_ro
        .load_store_bounded(&ProjectLoadLimits::cloud_default(1024))
        .is_err());
    drop(bomb_ro);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn staged_project_dir_cleanup_removes_only_stale_dirs() {
    use saier_storage::StagedProjectDir;

    let root = std::env::temp_dir().join(format!("saier-stage-sweep-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let stale = root.join("stage-old");
    let non_stage = root.join("unrelated-dir");
    std::fs::create_dir_all(&stale).unwrap();
    std::fs::create_dir_all(&non_stage).unwrap();

    std::thread::sleep(std::time::Duration::from_millis(25));
    let removed =
        StagedProjectDir::cleanup_stale_in_root(&root, std::time::Duration::from_millis(10));
    assert_eq!(removed, 1);
    assert!(!stale.exists());
    assert!(non_stage.exists());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn print_template_persists_round_trip_and_never_affects_png_export() {
    use saier_scene::{builtin_print_templates, composite_roi, RectU32};
    use saier_storage::encode_rgba8_to_png_with_dpi;

    let tmp_dir = std::env::temp_dir().join(format!("saier-print-tpl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let project_path = tmp_dir.join("badge.saier");

    let preset = builtin_print_templates()
        .iter()
        .find(|p| p.spec.id == "badge_58_circle")
        .unwrap();

    let mut store = DocumentStore::new(128, 128, ColorProfile::default());
    let snap_before = store.snapshot("main").unwrap();
    let rgba_before = composite_roi(&snap_before, store.pool(), RectU32::new(0, 0, 128, 128));

    store
        .commit(
            "main",
            "Attach badge template",
            AuthorKind::Human,
            KernelCommand::SetPrintTemplate {
                template: Some(preset.spec.clone()),
            },
        )
        .unwrap();

    let snap_after = store.snapshot("main").unwrap();
    let rgba_after = composite_roi(&snap_after, store.pool(), RectU32::new(0, 0, 128, 128));
    assert_eq!(
        rgba_before, rgba_after,
        "print template must never alter composited pixels"
    );

    let png_before =
        encode_rgba8_to_png_with_dpi(&rgba_before, 128, 128, false, false, 350.0).unwrap();
    let png_after =
        encode_rgba8_to_png_with_dpi(&rgba_after, 128, 128, false, false, 350.0).unwrap();
    assert_eq!(
        png_before, png_after,
        "PNG export must ignore display-only print guides"
    );

    let mut db = SaierProjectDb::open(&project_path).unwrap();
    db.save_store(&store).unwrap();
    drop(db);

    let db_reopen = SaierProjectDb::open_readonly(&project_path).unwrap();
    let restored = db_reopen.load_store().unwrap();
    assert_eq!(
        restored
            .snapshot("main")
            .unwrap()
            .print_template
            .as_ref()
            .map(|t| t.id.as_str()),
        Some("badge_58_circle")
    );
    drop(db_reopen);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
