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
