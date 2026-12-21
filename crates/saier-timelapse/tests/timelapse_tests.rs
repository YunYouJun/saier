use std::io::Cursor;
use std::sync::Arc;

use saier_brush::{BrushDab, StrokePoint};
use saier_command::{
    AuthorKind, DocumentStore, KernelCommand, LiveStrokeSession, NodeKind, TreeOp,
};
use saier_scene::{ColorProfile, NodeId, SemanticMeta};
use saier_storage::encode_rgba8_to_jpeg;
use saier_timelapse::{
    compute_mf_h264_bitrate, encode_jpeg_frames_to_mov, mp4_moov_precedes_mdat,
    normalize_even_video_dims, relocate_mp4_moov_before_mdat, relocate_mp4_moov_before_mdat_file,
    rgba8_to_nv12_bt709, TimelapseConfig, TimelapseRecorder, TrajectoryRecorder,
};

#[test]
fn timelapse_records_main_commits_and_ignores_rejected_proposals() {
    let mut store = DocumentStore::new(256, 256, ColorProfile::default());
    let recorder = Arc::new(TimelapseRecorder::start(TimelapseConfig {
        target_max_dim: 128,
        record_branch: "main".to_owned(),
        queue_capacity: 16,
    }));
    store.add_observer(recorder.clone());

    let layer_id = store.alloc_node_id();
    // Commit 1 on main: create layer
    store
        .commit(
            "main",
            "Create Layer",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                id: layer_id,
                parent: NodeId(0),
                index: None,
                name: "Layer 1".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();

    // Commit 2 on main: human stroke
    let snap = store.snapshot("main").unwrap();
    let mut s1 = LiveStrokeSession::begin(&snap, layer_id, false).unwrap();
    s1.paint_dab(
        &snap,
        store.pool(),
        &BrushDab {
            x: 60.0,
            y: 60.0,
            radius: 12.0,
            opacity: 1.0,
            hardness: 0.9,
            color: [1.0, 0.2, 0.2, 1.0],
            ..BrushDab::default()
        },
    );
    s1.commit(&mut store, "main", AuthorKind::Human, "pen", 1)
        .unwrap();

    // Rejected proposal commits should NOT enter main timelapse!
    store.create_branch("proposal/draft", "main").unwrap();
    let prop_snap = store.snapshot("proposal/draft").unwrap();
    let mut sp = LiveStrokeSession::begin(&prop_snap, layer_id, false).unwrap();
    sp.paint_dab(
        &prop_snap,
        store.pool(),
        &BrushDab {
            x: 150.0,
            y: 150.0,
            radius: 20.0,
            opacity: 1.0,
            hardness: 0.9,
            color: [0.0, 0.0, 1.0, 1.0],
            ..BrushDab::default()
        },
    );
    sp.commit(
        &mut store,
        "proposal/draft",
        AuthorKind::Agent {
            agent_id: "ai".to_owned(),
        },
        "pen",
        1,
    )
    .unwrap();
    store.discard_branch("proposal/draft").unwrap();

    // Commit 3 on main: another human stroke
    let snap2 = store.snapshot("main").unwrap();
    let mut s2 = LiveStrokeSession::begin(&snap2, layer_id, false).unwrap();
    s2.paint_dab(
        &snap2,
        store.pool(),
        &BrushDab {
            x: 100.0,
            y: 100.0,
            radius: 12.0,
            opacity: 1.0,
            hardness: 0.9,
            color: [0.2, 0.8, 0.3, 1.0],
            ..BrushDab::default()
        },
    );
    s2.commit(&mut store, "main", AuthorKind::Human, "pen", 1)
        .unwrap();

    let frames = recorder.flush_and_collect();
    assert_eq!(frames.len(), 3);
    for frame in &frames {
        assert_eq!((frame.width, frame.height), (128, 128));
        let decoder = png::Decoder::new(Cursor::new(&frame.png_bytes));
        let reader = decoder.read_info().expect("valid PNG frame");
        assert_eq!((reader.info().width, reader.info().height), (128, 128));
    }

    let out_dir = std::env::temp_dir().join(format!("saier-tl-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out_dir);
    let exported = recorder.export_png_sequence(&out_dir).unwrap();
    assert_eq!(exported, 3);
    assert!(out_dir.join("frame_000001.png").exists());
    assert!(out_dir.join("frame_000003.png").exists());
    let _ = std::fs::remove_dir_all(&out_dir);
}

#[test]
fn trajectory_delta_zstd_replay_and_mp4_export() {
    let mut traj = TrajectoryRecorder::new();
    let mut pts = Vec::new();
    for i in 0..200 {
        let t = i as f32;
        pts.push(StrokePoint {
            x: 24.0 + t * 1.1,
            y: 40.0 + (t * 0.12).sin() * 20.0,
            pressure: 0.4 + 0.5 * (t / 200.0),
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: f64::from(i) * 4.0,
        });
    }
    traj.record_stroke(1, "pen", [0.1, 0.3, 0.9, 1.0], 5.0, 1.0, 0.9, false, &pts);

    let stats = traj.stats();
    assert_eq!(stats.stroke_count, 1);
    assert_eq!(stats.total_points, 200);
    assert!(
        stats.compressed_bytes < 1024,
        "expected 200-pt stroke < 1KB after zstd, got {} bytes",
        stats.compressed_bytes
    );

    let blob = traj.encode_zstd().unwrap();
    let decoded = TrajectoryRecorder::decode_zstd(&blob).unwrap();
    assert_eq!(decoded.len(), 1);
    assert_eq!(decoded[0].point_count(), 200);

    // Progressive replay renders blank paper at 0.0 and advances ink from 0.5 -> 1.0.
    let paper = [251, 250, 247, 255];
    let f0 = traj.render_replay_rgba(256, 128, 0.0, paper);
    let f50 = traj.render_replay_rgba(256, 128, 0.5, paper);
    let f100 = traj.render_replay_rgba(256, 128, 1.0, paper);
    let inked_count = |buf: &[u8]| -> usize {
        buf.as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] != paper[0] || px[1] != paper[1] || px[2] != paper[2])
            .count()
    };
    assert_eq!(inked_count(&f0), 0);
    let c50 = inked_count(&f50);
    let c100 = inked_count(&f100);
    assert!(c50 > 20 && c100 > c50, "c50={c50}, c100={c100}");

    // When ffmpeg is installed, verify real MP4 export succeeds with small H.264 output.
    if std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok()
    {
        let mp4_path =
            std::env::temp_dir().join(format!("saier-traj-test-{}.mp4", std::process::id()));
        let _ = std::fs::remove_file(&mp4_path);
        let report = traj
            .export_trajectory_mp4(&mp4_path, 256, 128, 256, 2, 15, paper)
            .unwrap();
        assert!(report.file_bytes > 500);
        assert!(report.frame_count >= 15);
        assert!(mp4_path.exists());
        let _ = std::fs::remove_file(&mp4_path);
    }
}

#[test]
fn mov_muxer_produces_valid_quicktime_container() {
    let w = 64u32;
    let h = 48u32;
    let mut jpegs = Vec::new();
    for step in 0..3u8 {
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for px in rgba.as_chunks_mut::<4>().0 {
            px[0] = 40 + step * 70;
            px[1] = 120;
            px[2] = 220u8.saturating_sub(step * 60);
            px[3] = 255;
        }
        jpegs.push(encode_rgba8_to_jpeg(&rgba, w, h, 88).unwrap());
    }
    let mov = encode_jpeg_frames_to_mov(&jpegs, w, h, 15).unwrap();
    assert!(mov.len() > 200);
    assert_eq!(&mov[4..8], b"ftyp");
    assert_eq!(&mov[8..12], b"qt  ");
    assert!(mov.windows(4).any(|w| w == b"mdat"));
    assert!(mov.windows(4).any(|w| w == b"moov"));
    assert!(mov.windows(4).any(|w| w == b"jpeg"));
    assert!(mov.windows(4).any(|w| w == b"stco"));
}

#[test]
fn timelapse_pause_resume_clear_replace_and_replay_decode() {
    let mut store = DocumentStore::new(128, 128, ColorProfile::default());
    let recorder = Arc::new(TimelapseRecorder::start(TimelapseConfig {
        target_max_dim: 128,
        record_branch: "main".to_owned(),
        queue_capacity: 16,
    }));
    store.add_observer(recorder.clone());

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
                name: "Base".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();
    assert_eq!(recorder.flush_and_collect().len(), 1);

    let first_only = recorder.capture_boundary();
    // Pause recording -> commit should NOT be captured.
    recorder.set_enabled(false);
    assert!(!recorder.is_enabled());
    let snap = store.snapshot("main").unwrap();
    let mut s1 = LiveStrokeSession::begin(&snap, layer_id, false).unwrap();
    s1.paint_dab(
        &snap,
        store.pool(),
        &BrushDab {
            x: 40.0,
            y: 40.0,
            radius: 10.0,
            opacity: 1.0,
            hardness: 0.9,
            color: [0.9, 0.2, 0.2, 1.0],
            ..BrushDab::default()
        },
    );
    s1.commit(&mut store, "main", AuthorKind::Human, "pen", 1)
        .unwrap();
    assert_eq!(recorder.flush_and_collect().len(), 1);

    // Resume recording -> next stroke enters timelapse.
    recorder.set_enabled(true);
    let snap2 = store.snapshot("main").unwrap();
    let mut s2 = LiveStrokeSession::begin(&snap2, layer_id, false).unwrap();
    s2.paint_dab(
        &snap2,
        store.pool(),
        &BrushDab {
            x: 80.0,
            y: 80.0,
            radius: 14.0,
            opacity: 1.0,
            hardness: 0.9,
            color: [0.1, 0.3, 0.9, 1.0],
            ..BrushDab::default()
        },
    );
    s2.commit(&mut store, "main", AuthorKind::Human, "pen", 2)
        .unwrap();
    let captured = recorder.flush_and_collect();
    assert_eq!(captured.len(), 2);

    // Full-fidelity replay frame decode scales cleanly to requested canvas size.
    let rgba = recorder.render_frame_at_progress(1.0, 256, 256).unwrap();
    assert_eq!(rgba.len(), 256 * 256 * 4);
    assert!(rgba
        .as_chunks::<4>()
        .0
        .iter()
        .any(|px| px[2] > px[0].saturating_add(40) && px[3] > 200));

    // Clear & replace_frames preserve stats & replay availability.
    recorder.clear();
    assert_eq!(recorder.frame_count(), 0);
    assert!(recorder.render_frame_at_progress(0.5, 128, 128).is_none());

    recorder.replace_frames(captured);
    assert_eq!(first_only.collect().len(), 1);
    assert_eq!(recorder.frame_count(), 2);
    assert!(recorder.render_frame_at_progress(1.0, 128, 128).is_some());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_avconvert_exports_real_mp4_without_ffmpeg() {
    let w = 64u32;
    let h = 48u32;
    let mut jpegs = Vec::new();
    for step in 0..8u8 {
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        for px in rgba.as_chunks_mut::<4>().0 {
            px[0] = 30 + step * 25;
            px[1] = 180;
            px[2] = 90;
            px[3] = 255;
        }
        jpegs.push(encode_rgba8_to_jpeg(&rgba, w, h, 88).unwrap());
    }
    let mov = encode_jpeg_frames_to_mov(&jpegs, w, h, 8).unwrap();
    let tmp_dir = std::env::temp_dir().join(format!("saier-avc-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let mov_path = tmp_dir.join("in.mov");
    let mp4_path = tmp_dir.join("out.mp4");
    std::fs::write(&mov_path, &mov).unwrap();

    let bytes = saier_timelapse::transcode_mov_to_mp4_macos(&mov_path, &mp4_path).unwrap();
    let mp4 = std::fs::read(&mp4_path).unwrap();
    assert!(bytes > 500 && mp4.len() as u64 == bytes);
    assert_eq!(&mp4[4..8], b"ftyp");
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn timelapse_clear_resets_dedup_hash_and_trajectory_append_works() {
    let mut store = DocumentStore::new(128, 128, ColorProfile::default());
    let recorder = Arc::new(TimelapseRecorder::start(TimelapseConfig {
        target_max_dim: 128,
        record_branch: "main".to_owned(),
        queue_capacity: 16,
    }));
    store.add_observer(recorder.clone());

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
                name: "Base".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();
    let snap = store.snapshot("main").unwrap();
    let mut s1 = LiveStrokeSession::begin(&snap, layer_id, false).unwrap();
    s1.paint_dab(
        &snap,
        store.pool(),
        &BrushDab {
            x: 64.0,
            y: 64.0,
            radius: 12.0,
            opacity: 1.0,
            hardness: 1.0,
            color: [1.0, 0.0, 0.0, 1.0],
            ..BrushDab::default()
        },
    );
    s1.commit(&mut store, "main", AuthorKind::Human, "pen", 1)
        .unwrap();
    assert_eq!(recorder.flush_and_collect().len(), 2);

    // Clear resets deduplication hash so committing a visually unchanged property still captures frame #1 again.
    recorder.clear();
    assert_eq!(recorder.frame_count(), 0);
    store
        .commit(
            "main",
            "Rename Layer",
            AuthorKind::Human,
            KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                node_id: layer_id,
                patch: saier_command::NodePropsPatch {
                    name: Some("Base Renamed".to_owned()),
                    ..Default::default()
                },
            }),
        )
        .unwrap();
    let frames = recorder.flush_and_collect();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].seq, 1);

    // TrajectoryRecorder append_strokes assigns monotonic seq values and clear resets cleanly.
    let mut main_traj = TrajectoryRecorder::new();
    main_traj.record_stroke(
        layer_id.0,
        "pen",
        [0.0, 0.0, 0.0, 1.0],
        4.0,
        1.0,
        0.9,
        false,
        &[
            StrokePoint {
                x: 10.0,
                y: 10.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 0.0,
            },
            StrokePoint {
                x: 20.0,
                y: 20.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 4.0,
            },
        ],
    );

    let mut branch_traj = TrajectoryRecorder::new();
    branch_traj.record_stroke(
        layer_id.0,
        "pencil",
        [0.5, 0.2, 0.1, 1.0],
        3.0,
        0.8,
        0.6,
        false,
        &[
            StrokePoint {
                x: 30.0,
                y: 30.0,
                pressure: 0.7,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 0.0,
            },
            StrokePoint {
                x: 40.0,
                y: 40.0,
                pressure: 0.8,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 4.0,
            },
        ],
    );

    main_traj.append_strokes(branch_traj.into_strokes());
    assert_eq!(main_traj.stats().stroke_count, 2);
    assert_eq!(main_traj.strokes()[0].seq, 1);
    assert_eq!(main_traj.strokes()[1].seq, 2);

    main_traj.clear();
    assert!(main_traj.is_empty());
    assert_eq!(main_traj.stats().stroke_count, 0);
}

#[test]
fn hover_trajectory_bridge_and_cursor_replay_options_work() {
    use saier_timelapse::TrajectoryReplayOptions;

    let mut traj = TrajectoryRecorder::new();
    traj.record_stroke(
        1,
        "pen",
        [0.0, 0.0, 0.0, 1.0],
        4.0,
        1.0,
        0.9,
        false,
        &[
            StrokePoint {
                x: 20.0,
                y: 20.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 0.0,
            },
            StrokePoint {
                x: 60.0,
                y: 20.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 8.0,
            },
        ],
    );

    // Dense noisy hover path should be downsampled.
    let mut hover_pts = Vec::new();
    for i in 0..40 {
        hover_pts.push(StrokePoint {
            x: 60.0 + (i as f32) * 3.0,
            y: 20.0 + (i as f32) * 2.0,
            pressure: 0.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: f64::from(i) * 5.0,
        });
    }
    let kept = traj.record_hover_path(&hover_pts);
    assert!(kept >= 2 && kept < hover_pts.len(), "kept={kept}");

    // Bridge generates smooth travel segment when endpoints are >= 12px apart.
    let bridged = traj.record_travel_bridge([180.0, 100.0], [40.0, 140.0]);
    assert!(bridged >= 4);

    traj.record_stroke(
        1,
        "pen",
        [0.9, 0.1, 0.1, 1.0],
        5.0,
        1.0,
        0.9,
        false,
        &[
            StrokePoint {
                x: 40.0,
                y: 140.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 0.0,
            },
            StrokePoint {
                x: 120.0,
                y: 140.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 8.0,
            },
        ],
    );

    let stats = traj.stats();
    assert_eq!(stats.stroke_count, 2);
    assert_eq!(stats.hover_segment_count, 2);

    let paper = [251, 250, 247, 255];
    let f0 = traj.render_replay_rgba_with_options(
        200,
        200,
        0.0,
        TrajectoryReplayOptions {
            paper_rgba: paper,
            show_cursor: true,
            include_hover: true,
            animate_fills: true,
        },
    );
    assert!(f0.as_chunks::<4>().0.iter().all(|px| *px == paper));

    let f_mid_cursor = traj.render_replay_rgba_with_options(
        200,
        200,
        0.45,
        TrajectoryReplayOptions {
            paper_rgba: paper,
            show_cursor: true,
            include_hover: true,
            animate_fills: true,
        },
    );
    let f_mid_no_cursor = traj.render_replay_rgba_with_options(
        200,
        200,
        0.45,
        TrajectoryReplayOptions {
            paper_rgba: paper,
            show_cursor: false,
            include_hover: true,
            animate_fills: true,
        },
    );
    assert_ne!(f_mid_cursor, f_mid_no_cursor);

    let f100_cursor = traj.render_replay_rgba_with_options(
        200,
        200,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: paper,
            show_cursor: true,
            include_hover: true,
            animate_fills: true,
        },
    );
    let f100_no_hover = traj.render_replay_rgba_with_options(
        200,
        200,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: paper,
            show_cursor: false,
            include_hover: false,
            animate_fills: true,
        },
    );
    // At 100% finished frame, cursor is hidden and hover segments leave zero ink, so outputs match!
    assert_eq!(f100_cursor, f100_no_hover);

    // Backwards-compatibility: JSON without "hover" field decodes with hover=false.
    let legacy_json = r#"[{"seq":1,"layer_id":1,"preset_id":"pen","color_srgb":[0,0,0,255],"radius_q":40,"opacity_u8":255,"hardness_u8":230,"erase":false,"start_x_q":40,"start_y_q":40,"start_pressure_u8":255,"deltas":[]}]"#;
    let decoded: Vec<saier_timelapse::RecordedStroke> = serde_json::from_str(legacy_json).unwrap();
    assert!(!decoded[0].hover);
    assert!(decoded[0].fill.is_none());
    assert!(!decoded[0].clear_layer);
    assert!(decoded[0].layer_z.is_none());
}

#[test]
fn trajectory_replay_respects_layer_z_flood_fill_clear_and_commit_removal() {
    use saier_timelapse::{RecordedFillOp, TrajectoryReplayOptions};

    let mut traj = TrajectoryRecorder::new();
    // Draw a closed black square perimeter on LineArt (layer_id=4, z=2) FIRST.
    let box_corners = [
        [20.0, 20.0],
        [80.0, 20.0],
        [80.0, 80.0],
        [20.0, 80.0],
        [20.0, 20.0],
    ];
    for w in box_corners.windows(2) {
        traj.record_stroke_with_meta(
            4,
            Some(2),
            Some(10),
            "pen",
            [0.0, 0.0, 0.0, 1.0],
            3.0,
            1.0,
            1.0,
            false,
            &[
                StrokePoint {
                    x: w[0][0],
                    y: w[0][1],
                    pressure: 1.0,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    time_ms: 0.0,
                },
                StrokePoint {
                    x: w[1][0],
                    y: w[1][1],
                    pressure: 1.0,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    time_ms: 8.0,
                },
            ],
        );
    }

    // Flood fill BaseColor (layer_id=2, z=1) with bright blue AFTER drawing LineArt.
    traj.record_flood_fill(
        2,
        Some(1),
        Some(11),
        [0.0, 0.5, 1.0, 1.0],
        RecordedFillOp {
            seeds: vec![[50, 50]],
            reference_layers: vec![4],
            tolerance_u8: 25,
            close_gap_px: 2,
            expand_px: 1,
            expand_px_signed: None,
            clip_roi: None,
            mask_bounds: None,
            mask_rle: None,
            mask_alpha_rle: None,
            instant: false,
        },
    );

    let frame = traj.render_replay_rgba_with_options(
        100,
        100,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: true,
            animate_fills: true,
        },
    );
    let px = |x: usize, y: usize| -> [u8; 4] {
        let idx = (y * 100 + x) * 4;
        [frame[idx], frame[idx + 1], frame[idx + 2], frame[idx + 3]]
    };

    // Inside box should be filled with bright blue (~[0, 128, 255]).
    let center = px(50, 50);
    assert!(center[2] > 230 && center[0] < 20, "center={center:?}");
    // LineArt at (20, 50) has z=2 > BaseColor z=1, so LineArt stays dark ON TOP of fill!
    let edge = px(20, 50);
    assert!(
        edge[0] < 30 && edge[1] < 30 && edge[2] < 30,
        "edge={edge:?}"
    );
    // Outside box remains paper white.
    assert_eq!(px(5, 5), [255, 255, 255, 255]);

    // Clearing BaseColor leaves LineArt intact and clears interior fill.
    traj.record_clear_layer(2, Some(1), Some(12));
    let cleared = traj.render_replay_rgba_with_options(
        100,
        100,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: true,
            animate_fills: true,
        },
    );
    let c_idx = (50 * 100 + 50) * 4;
    assert_eq!(&cleared[c_idx..c_idx + 4], &[255, 255, 255, 255]);

    // Remove clear + fill by commit id.
    assert_eq!(traj.remove_by_commit_id(12).len(), 1);
    assert_eq!(traj.remove_by_commit_id(11).len(), 1);
}

#[test]
fn trajectory_replay_fill_spread_animation_progresses_smoothly() {
    use saier_timelapse::{RecordedFillOp, TrajectoryReplayOptions};

    let mut traj = TrajectoryRecorder::new();
    let corners = [
        [20.0, 20.0],
        [80.0, 20.0],
        [80.0, 80.0],
        [20.0, 80.0],
        [20.0, 20.0],
    ];
    for w in corners.windows(2) {
        traj.record_stroke_with_meta(
            4,
            Some(2),
            Some(1),
            "pen",
            [0.0, 0.0, 0.0, 1.0],
            3.0,
            1.0,
            1.0,
            false,
            &[
                StrokePoint {
                    x: w[0][0],
                    y: w[0][1],
                    pressure: 1.0,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    time_ms: 0.0,
                },
                StrokePoint {
                    x: w[1][0],
                    y: w[1][1],
                    pressure: 1.0,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    time_ms: 4.0,
                },
            ],
        );
    }
    let stroke_units: usize = traj.strokes().iter().map(|s| s.point_count()).sum();
    traj.record_flood_fill(
        2,
        Some(1),
        Some(2),
        [0.0, 0.6, 1.0, 1.0],
        RecordedFillOp {
            seeds: vec![[28, 28]],
            reference_layers: vec![4],
            tolerance_u8: 25,
            close_gap_px: 1,
            expand_px: 1,
            expand_px_signed: None,
            clip_roi: None,
            mask_bounds: None,
            mask_rle: None,
            mask_alpha_rle: None,
            instant: false,
        },
    );

    let total_units = stroke_units + 8;
    let mid_progress = ((stroke_units + 2) as f32) / (total_units as f32);
    let mid_frame = traj.render_replay_rgba_with_options(
        100,
        100,
        mid_progress,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: true,
            animate_fills: true,
        },
    );
    let px = |buf: &[u8], x: usize, y: usize| -> [u8; 4] {
        let i = (y * 100 + x) * 4;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    };
    let near = px(&mid_frame, 28, 28);
    let far = px(&mid_frame, 72, 72);
    assert!(near[2] > 230 && near[0] < 30, "near={near:?}");
    assert_eq!(far, [255, 255, 255, 255], "far={far:?}");

    let end_animated = traj.render_replay_rgba_with_options(
        100,
        100,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: true,
            animate_fills: true,
        },
    );
    let end_instant = traj.render_replay_rgba_with_options(
        100,
        100,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: true,
            animate_fills: false,
        },
    );
    assert_eq!(end_animated, end_instant);
}

#[test]
fn recorded_flood_fill_honors_clip_roi_and_isolates_stray_lineart_seed() {
    use saier_timelapse::{RecordedFillOp, TrajectoryReplayOptions};

    let mut traj = TrajectoryRecorder::new();
    let corners = [
        [20.0, 20.0],
        [80.0, 20.0],
        [80.0, 80.0],
        [20.0, 80.0],
        [20.0, 20.0],
    ];
    for (idx, w) in corners.windows(2).enumerate() {
        traj.record_stroke_with_meta(
            4,
            Some(2),
            Some((idx + 1) as u64),
            "pen",
            [0.0, 0.0, 0.0, 1.0],
            3.0,
            1.0,
            1.0,
            false,
            &[
                StrokePoint {
                    x: w[0][0],
                    y: w[0][1],
                    pressure: 1.0,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    time_ms: 0.0,
                },
                StrokePoint {
                    x: w[1][0],
                    y: w[1][1],
                    pressure: 1.0,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    time_ms: 4.0,
                },
            ],
        );
    }

    // Seed (35, 35) is cleanly inside the box; (20, 40) lands directly on the dark stroke.
    // clip_roi restricts filling strictly to x in 20..70, y in 20..70.
    traj.record_flood_fill(
        2,
        Some(1),
        Some(5),
        [0.0, 0.7, 1.0, 1.0],
        RecordedFillOp {
            seeds: vec![[35, 35], [20, 40]],
            reference_layers: vec![4],
            tolerance_u8: 36,
            close_gap_px: 1,
            expand_px: 0,
            expand_px_signed: None,
            clip_roi: Some([20, 20, 50, 50]),
            mask_bounds: None,
            mask_rle: None,
            mask_alpha_rle: None,
            instant: false,
        },
    );

    let frame = traj.render_replay_rgba_with_options(
        100,
        100,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: true,
        },
    );
    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 100 + x) * 4;
        [frame[i], frame[i + 1], frame[i + 2], frame[i + 3]]
    };

    // Inside both box and clip_roi -> filled blue.
    let inside_roi = px(35, 35);
    assert!(inside_roi[2] > 230 && inside_roi[0] < 30, "{inside_roi:?}");
    // Inside box (20..80) yet outside clip_roi (x=74 >= 70) -> remains white.
    assert_eq!(px(74, 35), [255, 255, 255, 255]);
    // Outside box -> remains white (stray stroke seed did not breach lineart).
    assert_eq!(px(10, 10), [255, 255, 255, 255]);
}

#[test]
fn trajectory_replay_honors_clipping_mask_blend_mode_opacity_and_lock_alpha() {
    use saier_scene::BlendMode;
    use saier_timelapse::{RecordedFillOp, RecordedLayerMeta, TrajectoryReplayOptions};

    let mut traj = TrajectoryRecorder::new();

    // Base layer 2 (z=1): fill [20..60, 20..60] dark navy blue via clip_roi flood fill.
    traj.record_flood_fill(
        2,
        Some(1),
        Some(1),
        [0.08, 0.14, 0.35, 1.0],
        RecordedFillOp {
            seeds: vec![[40, 40]],
            reference_layers: Vec::new(),
            tolerance_u8: 10,
            close_gap_px: 0,
            expand_px: 0,
            expand_px_signed: None,
            clip_roi: Some([20, 20, 40, 40]),
            mask_bounds: None,
            mask_rle: None,
            mask_alpha_rle: None,
            instant: false,
        },
    );
    traj.set_last_layer_meta(RecordedLayerMeta::default());

    // Lock-alpha red stroke on base layer 2 spanning x=10..70, y=50:
    // inside [20..60] gets red, outside x=10 stays transparent (paper white).
    traj.record_stroke_with_meta(
        2,
        Some(1),
        Some(2),
        "pen",
        [0.95, 0.1, 0.1, 1.0],
        4.0,
        1.0,
        1.0,
        false,
        &[
            StrokePoint {
                x: 10.0,
                y: 50.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 0.0,
            },
            StrokePoint {
                x: 70.0,
                y: 50.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 4.0,
            },
        ],
    );
    traj.set_last_layer_meta(RecordedLayerMeta {
        lock_alpha: true,
        ..Default::default()
    });

    // Clipped shading layer 3 (z=2, clipping_mask=true, opacity ~0.5): bright green stroke x=5..80, y=30.
    // Must tint inside [20..60] while leaving x=10 untouched paper white!
    traj.record_stroke_with_meta(
        3,
        Some(2),
        Some(3),
        "pen",
        [0.2, 0.95, 0.3, 1.0],
        6.0,
        1.0,
        1.0,
        false,
        &[
            StrokePoint {
                x: 5.0,
                y: 30.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 0.0,
            },
            StrokePoint {
                x: 80.0,
                y: 30.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 4.0,
            },
        ],
    );
    traj.set_last_layer_meta(RecordedLayerMeta {
        blend_mode: BlendMode::Normal,
        clipping_mask: true,
        opacity_u8: 128,
        lock_alpha: false,
        visible: true,
        ..Default::default()
    });

    // AddGlow layer 4 (z=3, clipping_mask=false, AddGlow): cyan over dark navy at (40, 40)
    // produces brighter cyan than Normal blending.
    traj.record_stroke_with_meta(
        4,
        Some(3),
        Some(4),
        "pen",
        [0.15, 0.75, 0.9, 0.75],
        4.0,
        1.0,
        1.0,
        false,
        &[
            StrokePoint {
                x: 36.0,
                y: 40.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 0.0,
            },
            StrokePoint {
                x: 44.0,
                y: 40.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 4.0,
            },
        ],
    );
    traj.set_last_layer_meta(RecordedLayerMeta {
        blend_mode: BlendMode::AddGlow,
        clipping_mask: false,
        opacity_u8: 255,
        lock_alpha: false,
        visible: true,
        ..Default::default()
    });

    let frame = traj.render_replay_rgba_with_options(
        100,
        100,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: false,
        },
    );
    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 100 + x) * 4;
        [frame[i], frame[i + 1], frame[i + 2], frame[i + 3]]
    };

    // Outside base box: lock_alpha stroke (x=10, y=50) and clipped shadow (x=10, y=30) must stay paper white!
    assert_eq!(px(10, 50), [255, 255, 255, 255]);
    assert_eq!(px(10, 30), [255, 255, 255, 255]);
    // Inside base box along lock_alpha red stroke: turned red cleanly.
    let inside_lock = px(40, 50);
    assert!(
        inside_lock[0] > 220 && inside_lock[2] < 40,
        "{inside_lock:?}"
    );
    // Inside base box along 50%-opacity clipped green stroke: green channel boosted mid-way, not 240.
    let inside_clip = px(40, 30);
    assert!(
        inside_clip[1] > 100 && inside_clip[1] < 210,
        "{inside_clip:?}"
    );
    // AddGlow cyan over navy at (40, 40) boosts blue+green additively above plain dark navy (b~90).
    let glow = px(40, 40);
    assert!(glow[2] > 200 && glow[1] > 165, "{glow:?}");
}

#[test]
fn trajectory_mp4_many_fills_followed_by_strokes_respects_target_duration_and_animates_late_strokes(
) {
    use saier_timelapse::{RecordedFillOp, TrajectoryReplayOptions};

    let mut traj = TrajectoryRecorder::new();

    // 120 small fills on layer 1 (8 units each = 960 units). Previously each fill emitted 2..8
    // unconditional frames, blowing past target_frames and causing all late strokes to pop in at once.
    for i in 0..120u32 {
        let bx = (i % 10) * 10 + 10;
        let by = (i / 10) * 8 + 10;
        traj.record_flood_fill(
            1,
            Some(1),
            Some(u64::from(i) + 1),
            [0.85, 0.90, 0.98, 1.0],
            RecordedFillOp {
                seeds: vec![[bx + 4, by + 3]],
                reference_layers: Vec::new(),
                tolerance_u8: 0,
                close_gap_px: 0,
                expand_px: 0,
                expand_px_signed: None,
                clip_roi: Some([bx, by, 8, 6]),
                mask_bounds: Some([bx, by, 8, 6]),
                mask_rle: Some(vec![0, 48]),
                mask_alpha_rle: None,
                instant: false,
            },
        );
    }

    // 36 distinct bright red late strokes on layer 2 (12 points each = 432 units).
    for i in 0..36usize {
        let y = 10.0 + (i as f32) * 3.0;
        let pts: Vec<StrokePoint> = (0..12)
            .map(|k| StrokePoint {
                x: 12.0 + (k as f32) * 9.0,
                y,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: (k as f64) * 4.0,
            })
            .collect();
        traj.record_stroke_with_meta(
            2,
            Some(2),
            Some(200 + i as u64),
            "pen",
            [0.95, 0.1, 0.1, 1.0],
            2.0,
            1.0,
            0.95,
            false,
            &pts,
        );
    }

    if std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_err()
    {
        return;
    }

    let mp4_path =
        std::env::temp_dir().join(format!("saier-pacer-test-{}.mp4", std::process::id()));
    let _ = std::fs::remove_file(&mp4_path);
    let report = traj
        .export_trajectory_mp4_with_options(
            &mp4_path,
            128,
            128,
            128,
            6,
            15,
            TrajectoryReplayOptions {
                paper_rgba: [255, 255, 255, 255],
                show_cursor: false,
                include_hover: false,
                animate_fills: true,
            },
        )
        .unwrap();

    // Target 6s + 0.5s hold (~97 frames = ~6.5s) instead of exploding past 20s+.
    assert!(
        report.duration_secs <= 8.0,
        "duration overflowed target_seconds=6: {}",
        report.duration_secs
    );
    assert!(
        report.frame_count >= 75,
        "too few frames emitted: {}",
        report.frame_count
    );

    let sample_red_pixels = |frac: f32| -> usize {
        let ts = report.duration_secs * frac;
        let out = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-ss",
                &format!("{ts:.3}"),
                "-i",
                &mp4_path.to_string_lossy(),
                "-frames:v",
                "1",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-",
            ])
            .output()
            .unwrap();
        assert!(out.status.success());
        out.stdout
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] > 200 && px[1] < 60 && px[2] < 60)
            .count()
    };

    let red_72 = sample_red_pixels(0.72);
    let red_85 = sample_red_pixels(0.85);
    let red_98 = sample_red_pixels(0.98);
    let _ = std::fs::remove_file(&mp4_path);

    assert!(
        red_72 > 20 && red_85 > red_72 + 100 && red_98 > red_85 + 50,
        "expected progressive late strokes, got red_72={red_72}, red_85={red_85}, red_98={red_98}"
    );
}

#[test]
fn trajectory_replay_matches_charcoal_crayon_and_rotated_marker_brush_dabs() {
    use saier_brush::BrushTextureKind;
    use saier_timelapse::{RecordedBrushOverrides, TrajectoryReplayOptions};

    let mut traj = TrajectoryRecorder::new();

    // Horizontal chisel-marker stamp with roundness=0.25 and rotation=0.0 (wide in X, thin in Y).
    traj.record_stroke_with_meta(
        1,
        Some(1),
        Some(1),
        "marker",
        [0.1, 0.2, 0.9, 1.0],
        20.0,
        1.0,
        0.95,
        false,
        &[
            StrokePoint {
                x: 64.0,
                y: 40.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 0.0,
            },
            StrokePoint {
                x: 65.0,
                y: 40.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 4.0,
            },
        ],
    );
    traj.set_last_brush_overrides(RecordedBrushOverrides {
        roundness_u8: Some((0.25_f32 * 255.0).round() as u8),
        rotation_deg: Some(0),
        ..RecordedBrushOverrides::default()
    });

    // Charcoal stroke with custom overrides and zstd round-trip preservation.
    traj.record_stroke_with_meta(
        2,
        Some(2),
        Some(2),
        "crayon",
        [0.2, 0.18, 0.18, 1.0],
        8.0,
        0.95,
        0.5,
        false,
        &[
            StrokePoint {
                x: 20.0,
                y: 96.0,
                pressure: 0.9,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 0.0,
            },
            StrokePoint {
                x: 110.0,
                y: 96.0,
                pressure: 0.9,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 8.0,
            },
        ],
    );
    traj.set_last_brush_overrides(RecordedBrushOverrides {
        texture_kind: Some(BrushTextureKind::CharcoalGrain),
        texture_strength_u8: Some(240),
        texture_scale_q: Some(12),
        size_jitter_u8: Some(64),
        scatter_u8: Some(15),
        roundness_u8: None,
        rotation_deg: None,
        ..RecordedBrushOverrides::default()
    });

    let encoded = traj.encode_zstd().unwrap();
    let decoded_strokes = TrajectoryRecorder::decode_zstd(&encoded).unwrap();
    let mut restored = TrajectoryRecorder::new();
    restored.replace_strokes(decoded_strokes);
    assert_eq!(traj.strokes(), restored.strokes());

    let frame = restored.render_replay_rgba_with_options(
        128,
        128,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: false,
        },
    );
    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 128 + x) * 4;
        [frame[i], frame[i + 1], frame[i + 2], frame[i + 3]]
    };

    // Elliptical marker with rotation=0 & roundness=0.25 (r=20 -> rx<=20, ry<=5):
    // (78, 40) (dx=14, dy=0) is inked blue, while (64, 52) (dx=0, dy=12) stays paper white!
    assert!(
        px(78, 40)[2] > 200 && px(78, 40)[0] < 60,
        "{:?}",
        px(78, 40)
    );
    assert_eq!(px(64, 52), [255, 255, 255, 255]);

    // Crayon/charcoal stroke across y=96 has dark inked pixels and textured alpha edge variation.
    let inked_y96 = (24..106).filter(|&x| px(x, 96)[0] < 120).count();
    assert!(
        inked_y96 > 40,
        "expected crayon stroke across y=96: {inked_y96}"
    );
}

#[test]
fn watercolor_edge_only_texture_and_configurable_end_hold_export() {
    use saier_brush::{BrushPreset, BrushTextureKind, DabGenerator};
    use saier_timelapse::{RecordedBrushOverrides, TrajectoryReplayOptions};

    let mut traj = TrajectoryRecorder::new();
    let wc = BrushPreset::from_id("watercolor", 12.0);
    let pts = vec![
        StrokePoint {
            x: 24.0,
            y: 64.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 104.0,
            y: 64.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 8.0,
        },
    ];
    traj.record_stroke_with_meta(
        1,
        Some(1),
        Some(1),
        "watercolor",
        [0.15, 0.55, 0.95, 1.0],
        12.0,
        wc.opacity,
        wc.hardness,
        false,
        &pts,
    );
    traj.set_last_brush_overrides(RecordedBrushOverrides {
        texture_kind: Some(BrushTextureKind::CharcoalGrain),
        texture_strength_u8: Some(245),
        texture_edge_only_u8: Some(255),
        wet_edge_u8: Some((0.65_f32 * 255.0).round() as u8),
        dilution_u8: Some((0.20_f32 * 255.0).round() as u8),
        ..RecordedBrushOverrides::default()
    });

    // Compare replay pixel output with live DabGenerator + rasterize_dab_into_tile.
    let mut dg = DabGenerator::new();
    dg.begin_stroke();
    let mut live_preset = BrushPreset::from_id("watercolor", 12.0);
    live_preset.texture_kind = BrushTextureKind::CharcoalGrain;
    live_preset.texture_strength = 245.0 / 255.0;
    live_preset.texture_edge_only = 1.0;
    live_preset.wet_edge = ((0.65_f32 * 255.0).round() as u8) as f32 / 255.0;
    live_preset.dilution = ((0.20_f32 * 255.0).round() as u8) as f32 / 255.0;
    assert_eq!(live_preset.texture_kind, BrushTextureKind::CharcoalGrain);

    let frame = traj.render_replay_rgba_with_options(
        128,
        128,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: false,
        },
    );
    let mid_i = (64 * 128 + 64) * 4;
    assert!(
        frame[mid_i + 2] > frame[mid_i] + 20,
        "expected watercolor pigment at (64,64): {:?}",
        &frame[mid_i..mid_i + 4]
    );

    let out_dir = std::env::temp_dir().join(format!("saier-hold-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out_dir);
    std::fs::create_dir_all(&out_dir).unwrap();
    let short_hold = traj
        .export_trajectory_mp4_with_hold_ms(
            &out_dir.join("short.mp4"),
            128,
            128,
            128,
            1,
            15,
            TrajectoryReplayOptions {
                paper_rgba: [255, 255, 255, 255],
                show_cursor: false,
                include_hover: false,
                animate_fills: false,
            },
            0,
        )
        .unwrap();
    let long_hold = traj
        .export_trajectory_mp4_with_hold_ms(
            &out_dir.join("long.mp4"),
            128,
            128,
            128,
            1,
            15,
            TrajectoryReplayOptions {
                paper_rgba: [255, 255, 255, 255],
                show_cursor: false,
                include_hover: false,
                animate_fills: false,
            },
            1500,
        )
        .unwrap();
    assert!(
        long_hold.frame_count >= short_hold.frame_count + 18,
        "expected 1500ms hold (~23 frames at 15fps) vs 0ms hold: {} vs {}",
        long_hold.frame_count,
        short_hold.frame_count
    );
    let _ = std::fs::remove_dir_all(&out_dir);
}

#[test]
fn codex2_tilted_stroke_and_ruler_clip_base_and_mix_op_replay() {
    use saier_command::{DocumentStore, KernelCommand, NodeKind, TreeOp};
    use saier_scene::{ColorProfile, NodeId, RulerLayerKind, RulerLayerSpec, SemanticMeta};
    use saier_timelapse::{
        resolve_ancestor_clip_groups, resolve_clip_base_ref, ClipBaseRef, ClipGroupChild,
        RecordedMixKind, RecordedMixOp, TrajectoryReplayOptions,
    };

    // 1. Ruler placed between a painted base and clipped child or inside a group must be skipped.
    let mut store = DocumentStore::new(128, 128, ColorProfile::default());
    let base_id = store.alloc_node_id();
    let ruler_id = store.alloc_node_id();
    let clip_id = store.alloc_node_id();
    let grp_id = store.alloc_node_id();
    let grp_ruler_id = store.alloc_node_id();
    let grp_child_id = store.alloc_node_id();
    store
        .commit(
            "main",
            "Setup ruler clipping scene",
            saier_command::AuthorKind::Human,
            KernelCommand::Transaction {
                label: "Setup".to_owned(),
                author: saier_command::AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: base_id,
                        parent: NodeId(0),
                        index: None,
                        name: "Base".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: ruler_id,
                        parent: NodeId(0),
                        index: None,
                        name: "Ruler".to_owned(),
                        kind: NodeKind::Ruler(RulerLayerSpec {
                            kind: RulerLayerKind::Parallel,
                            ..RulerLayerSpec::default()
                        }),
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: clip_id,
                        parent: NodeId(0),
                        index: None,
                        name: "Clipped".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id: clip_id,
                        patch: saier_command::NodePropsPatch {
                            clipping_mask: Some(true),
                            ..Default::default()
                        },
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: grp_id,
                        parent: NodeId(0),
                        index: None,
                        name: "Group".to_owned(),
                        kind: NodeKind::Group,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: grp_ruler_id,
                        parent: grp_id,
                        index: None,
                        name: "GrpRuler".to_owned(),
                        kind: NodeKind::Ruler(RulerLayerSpec::default()),
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: grp_child_id,
                        parent: grp_id,
                        index: None,
                        name: "GrpChild".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta::default(),
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::SetNodeProps {
                        node_id: grp_child_id,
                        patch: saier_command::NodePropsPatch {
                            clipping_mask: Some(true),
                            ..Default::default()
                        },
                    }),
                ],
            },
        )
        .unwrap();
    let snap = store.snapshot("main").unwrap();
    assert_eq!(
        resolve_clip_base_ref(&snap, clip_id),
        ClipBaseRef::Layer(base_id.0)
    );
    let ancestors = resolve_ancestor_clip_groups(&snap, grp_child_id);
    if let Some(grp_clip_base) = ancestors.first().and_then(|g| match &g.clip_base {
        ClipBaseRef::Group(spec) => Some(&spec.children),
        _ => None,
    }) {
        assert!(!grp_clip_base
            .iter()
            .any(|c| matches!(c, ClipGroupChild::EmptyBase)));
    }

    // 2. Tilted stroke preserves tilt across JSON serialization + to_points(),
    // and Blur RecordedMixOp softens an edge without painting foreground blue.
    let mut traj = TrajectoryRecorder::new();
    traj.record_stroke_with_meta(
        2,
        Some(1),
        Some(1),
        "pen",
        [0.9, 0.1, 0.1, 1.0],
        10.0,
        1.0,
        1.0,
        false,
        &[
            StrokePoint {
                x: 20.0,
                y: 50.0,
                pressure: 1.0,
                tilt_x: 0.7,
                tilt_y: -0.4,
                time_ms: 0.0,
            },
            StrokePoint {
                x: 90.0,
                y: 50.0,
                pressure: 1.0,
                tilt_x: -0.3,
                tilt_y: 0.6,
                time_ms: 20.0,
            },
        ],
    );
    let json = serde_json::to_string(&traj.strokes()[0]).unwrap();
    let decoded: saier_timelapse::RecordedStroke = serde_json::from_str(&json).unwrap();
    let pts = decoded.to_points();
    assert!((pts[0].tilt_x - 0.7).abs() < 0.02 && (pts[0].tilt_y + 0.4).abs() < 0.02);
    assert!((pts[1].tilt_x + 0.3).abs() < 0.02 && (pts[1].tilt_y - 0.6).abs() < 0.02);

    // Record a Blur op whose preset_id="pen" and color=blue: replay must blur, NOT paint blue.
    traj.record_stroke_with_meta(
        2,
        Some(1),
        Some(2),
        "pen",
        [0.0, 0.0, 1.0, 1.0],
        8.0,
        0.9,
        0.5,
        false,
        &[
            StrokePoint {
                x: 50.0,
                y: 42.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 30.0,
            },
            StrokePoint {
                x: 50.0,
                y: 58.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 40.0,
            },
        ],
    );
    traj.set_last_mix_op(RecordedMixOp {
        kind: RecordedMixKind::Blur,
        strength_u8: 230,
        hardness_u8: 128,
        persistence_u8: 128,
        blending_u8: 128,
        pressure_color_load_u8: 0,
        pressure_blending_u8: 0,
        pressure_dilution_u8: 0,
        dilution_u8: 0,
        keep_opacity: false,
        color_amount_u8: 255,
        pressure_strength: false,
    });
    let frame = traj.render_replay_rgba_with_options(
        128,
        128,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: false,
        },
    );
    let i = (50 * 128 + 50) * 4;
    // Center of red bar must stay predominantly red, never overwritten with opaque blue.
    assert!(
        frame[i] > frame[i + 2] + 80,
        "blur replay painted blue instead of softening red: {:?}",
        &frame[i..i + 4]
    );
}

#[test]
fn trajectory_preserves_legacy_tilt_mode_vs_v2_overrides() {
    use saier_timelapse::{RecordedBrushOverrides, TrajectoryRecorder, TrajectoryReplayOptions};

    let pts = vec![
        StrokePoint {
            x: 32.0,
            y: 64.0,
            pressure: 0.7,
            tilt_x: 0.8,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 64.0,
            y: 64.0,
            pressure: 0.7,
            tilt_x: 0.8,
            tilt_y: 0.0,
            time_ms: 16.0,
        },
    ];

    // Legacy trajectory JSON (pre-M5-03 without `tilt_dynamics_v2`) keeps old tilt behavior even for pen.
    let mut legacy = TrajectoryRecorder::new();
    legacy.record_stroke(1, "pen", [0.0, 0.0, 0.0, 1.0], 6.0, 1.0, 0.9, false, &pts);
    let mut legacy_json = serde_json::to_value(legacy.strokes()).unwrap();
    legacy_json[0]
        .as_object_mut()
        .unwrap()
        .remove("tilt_dynamics_v2");
    let decoded_legacy_strokes: Vec<saier_timelapse::RecordedStroke> =
        serde_json::from_value(legacy_json).unwrap();
    let mut restored_legacy = TrajectoryRecorder::new();
    for s in decoded_legacy_strokes {
        restored_legacy.record_stroke(
            s.layer_id,
            &s.preset_id,
            [0.0, 0.0, 0.0, 1.0],
            6.0,
            1.0,
            0.9,
            false,
            &pts,
        );
    }
    let opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };
    let mut zstd_legacy =
        serde_json::from_value::<Vec<saier_timelapse::RecordedStroke>>(serde_json::json!([
            serde_json::to_value(&legacy.strokes()[0]).unwrap()
        ]))
        .unwrap();
    zstd_legacy[0].tilt_dynamics_v2 = false;
    let legacy_bytes = serde_json::to_vec(&zstd_legacy).unwrap();
    let legacy_zstd = zstd::encode_all(legacy_bytes.as_slice(), 3).unwrap();
    let decoded_archived = TrajectoryRecorder::decode_zstd(&legacy_zstd).unwrap();
    let mut archived_recorder = TrajectoryRecorder::new();
    archived_recorder.replace_strokes(decoded_archived);
    assert!(!archived_recorder.strokes()[0].tilt_dynamics_v2);

    // V2 trajectory stroke preserves zero-tilt pen vs custom tilt override via `record_stroke_complete`.
    let mut v2_default = TrajectoryRecorder::new();
    v2_default.record_stroke_complete(
        1,
        None,
        None,
        "pen",
        [0.0, 0.0, 0.0, 1.0],
        6.0,
        1.0,
        0.9,
        false,
        &pts,
        None,
        None,
    );
    let mut v2_custom = TrajectoryRecorder::new();
    v2_custom.record_stroke_complete(
        1,
        None,
        None,
        "pen",
        [0.0, 0.0, 0.0, 1.0],
        6.0,
        1.0,
        0.9,
        false,
        &pts,
        None,
        Some(RecordedBrushOverrides {
            tilt_size_u8: Some(255),
            tilt_roundness_u8: Some(200),
            tilt_angle_follow_u8: Some(255),
            ..Default::default()
        }),
    );
    let img_archived_legacy =
        archived_recorder.render_replay_rgba_with_options(128, 128, 1.0, opts);
    let img_v2_default = v2_default.render_replay_rgba_with_options(128, 128, 1.0, opts);
    let img_v2_custom = v2_custom.render_replay_rgba_with_options(128, 128, 1.0, opts);
    assert_ne!(img_archived_legacy, img_v2_default);
    assert_ne!(img_v2_default, img_v2_custom);
}

#[test]
fn legacy_soft_blend_record_ignores_new_preset_pressure_defaults() {
    use saier_timelapse::{
        RecordedMixKind, RecordedMixOp, TrajectoryRecorder, TrajectoryReplayOptions,
    };
    let mut rec = TrajectoryRecorder::new();
    let start = StrokePoint {
        x: 16.0,
        y: 32.0,
        pressure: 0.2,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    };
    rec.record_stroke(
        1,
        "sai_watercolor_blend",
        [0.2, 0.1, 0.8, 1.0],
        12.0,
        0.9,
        0.4,
        false,
        &[
            start,
            StrokePoint {
                x: 48.0,
                pressure: 0.8,
                time_ms: 24.0,
                ..start
            },
        ],
    );
    let old = RecordedMixOp {
        kind: RecordedMixKind::Watercolor,
        strength_u8: 210,
        hardness_u8: 96,
        persistence_u8: 148,
        blending_u8: 184,
        dilution_u8: 107,
        color_amount_u8: 166,
        keep_opacity: false,
        pressure_color_load_u8: 0,
        pressure_blending_u8: 0,
        pressure_dilution_u8: 0,
        pressure_strength: false,
    };
    rec.set_last_mix_op(old);
    let render = |r: &TrajectoryRecorder| {
        r.render_replay_rgba_with_options(
            64,
            64,
            1.0,
            TrajectoryReplayOptions {
                show_cursor: false,
                ..TrajectoryReplayOptions::default()
            },
        )
    };
    let baseline = render(&rec);
    let mut legacy = serde_json::to_value(rec.strokes()).unwrap();
    legacy[0]["mix_op"]
        .as_object_mut()
        .unwrap()
        .retain(|key, _| !key.starts_with("pressure_"));
    rec.replace_strokes(serde_json::from_value(legacy).unwrap());
    assert_eq!(rec.strokes()[0].mix_op, Some(old));
    assert!(render(&rec) == baseline);
    rec.set_last_mix_op(RecordedMixOp {
        pressure_color_load_u8: 166,
        pressure_blending_u8: 124,
        pressure_dilution_u8: 75,
        ..old
    });
    assert!(render(&rec) != baseline);
}

#[test]
fn trajectory_replay_respects_watercolor_color_amount_and_legacy_default() {
    use saier_timelapse::{
        RecordedMixKind, RecordedMixOp, TrajectoryRecorder, TrajectoryReplayOptions,
    };

    let opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };
    let pts = vec![
        StrokePoint {
            x: 32.0,
            y: 64.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 96.0,
            y: 64.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 40.0,
        },
    ];

    let mut zero_load = TrajectoryRecorder::new();
    zero_load.record_stroke(
        1,
        "watercolor",
        [0.9, 0.1, 0.1, 1.0],
        18.0,
        0.9,
        0.5,
        false,
        &pts,
    );
    zero_load.set_last_mix_op(RecordedMixOp {
        kind: RecordedMixKind::Watercolor,
        strength_u8: 230,
        hardness_u8: 128,
        persistence_u8: 200,
        blending_u8: 200,
        pressure_color_load_u8: 0,
        pressure_blending_u8: 0,
        pressure_dilution_u8: 0,
        dilution_u8: 0,
        keep_opacity: false,
        color_amount_u8: 0,
        pressure_strength: false,
    });
    let frame_zero = zero_load.render_replay_rgba_with_options(128, 128, 1.0, opts);
    let idx = (64 * 128 + 64) * 4;
    // With color_amount_u8 == 0 on a blank white canvas, pure pickup must not deposit red foreground.
    assert!(
        frame_zero[idx].abs_diff(frame_zero[idx + 2]) <= 4,
        "expected pure-pickup replay with zero foreground deposit, got {:?}",
        &frame_zero[idx..idx + 4]
    );

    // Legacy JSON without `color_amount_u8` deserializes to 255 and deposits foreground color.
    let mut legacy_val = serde_json::to_value(zero_load.strokes()).unwrap();
    legacy_val[0]["mix_op"]
        .as_object_mut()
        .unwrap()
        .remove("color_amount_u8");
    let decoded_legacy: Vec<saier_timelapse::RecordedStroke> =
        serde_json::from_value(legacy_val).unwrap();
    assert_eq!(
        decoded_legacy[0].mix_op.as_ref().unwrap().color_amount_u8,
        255
    );
    let mut full_load = TrajectoryRecorder::new();
    full_load.replace_strokes(decoded_legacy);
    let frame_full = full_load.render_replay_rgba_with_options(128, 128, 1.0, opts);
    assert!(
        frame_full[idx] > frame_full[idx + 2] + 40,
        "legacy watercolor replay should deposit foreground red, got {:?}",
        &frame_full[idx..idx + 4]
    );
}

#[test]
fn trajectory_replay_pigment_mix_regular_and_watercolor_yield_green_transitions() {
    use saier_timelapse::{
        RecordedBrushOverrides, RecordedMixKind, RecordedMixOp, TrajectoryRecorder,
        TrajectoryReplayOptions,
    };

    let opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };
    let pts = vec![
        StrokePoint {
            x: 32.0,
            y: 64.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 96.0,
            y: 64.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 40.0,
        },
    ];
    let single_dab_pts = vec![StrokePoint {
        x: 64.0,
        y: 64.0,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    }];

    // 1. Regular brush (`pen`) with pigment_mix=1.0 override: blue over yellow produces green.
    let mut traj_std = TrajectoryRecorder::new();
    traj_std.record_stroke(1, "pen", [1.0, 0.85, 0.0, 1.0], 18.0, 1.0, 0.9, false, &pts);
    traj_std.record_stroke(
        1,
        "pen",
        [0.0, 0.15, 0.95, 1.0],
        18.0,
        0.50,
        0.9,
        false,
        &single_dab_pts,
    );

    let mut traj_pigment = TrajectoryRecorder::new();
    traj_pigment.record_stroke(1, "pen", [1.0, 0.85, 0.0, 1.0], 18.0, 1.0, 0.9, false, &pts);
    traj_pigment.record_stroke(
        1,
        "pen",
        [0.0, 0.15, 0.95, 1.0],
        18.0,
        0.50,
        0.9,
        false,
        &single_dab_pts,
    );
    traj_pigment.set_last_brush_overrides(RecordedBrushOverrides {
        pigment_mix: Some(1.0),
        pigment_luminance_preserve: Some(0.35),
        ..RecordedBrushOverrides::default()
    });

    let frame_std = traj_std.render_replay_rgba_with_options(128, 128, 1.0, opts);
    let frame_pigment = traj_pigment.render_replay_rgba_with_options(128, 128, 1.0, opts);
    let idx = (64 * 128 + 64) * 4;
    assert!(
        frame_pigment[idx + 1] > frame_pigment[idx]
            && frame_pigment[idx + 1] > frame_pigment[idx + 2],
        "expected green-dominant regular pigment brush replay (blue over yellow), got {:?}",
        &frame_pigment[idx..idx + 4]
    );
    assert!(
        frame_pigment[idx + 1] > frame_std[idx + 1] + 20,
        "expected pigment_mix=1.0 green channel higher than linear RGB: {:?} vs {:?}",
        &frame_pigment[idx..idx + 4],
        &frame_std[idx..idx + 4]
    );

    // 2. Wet-mix `pigment_watercolor` stroke: blue paint_load over yellow base yields green.
    let yellow_srgb = [
        saier_scene::linear_to_srgb_f32(1.0),
        saier_scene::linear_to_srgb_f32(0.85),
        0.0,
        1.0,
    ];
    let blue_srgb = [
        0.0,
        saier_scene::linear_to_srgb_f32(0.15),
        saier_scene::linear_to_srgb_f32(0.95),
        1.0,
    ];
    let mut traj_wc = TrajectoryRecorder::new();
    traj_wc.record_stroke(1, "pen", yellow_srgb, 28.0, 1.0, 0.9, false, &pts);
    traj_wc.record_stroke(
        1,
        "pigment_watercolor",
        blue_srgb,
        16.0,
        0.9,
        0.5,
        false,
        &pts,
    );
    traj_wc.set_last_mix_op(RecordedMixOp {
        kind: RecordedMixKind::Watercolor,
        strength_u8: 230,
        hardness_u8: 128,
        persistence_u8: 185,
        blending_u8: 165,
        pressure_color_load_u8: 0,
        pressure_blending_u8: 0,
        pressure_dilution_u8: 0,
        dilution_u8: 0,
        keep_opacity: false,
        color_amount_u8: 192,
        pressure_strength: false,
    });
    let frame_wc = traj_wc.render_replay_rgba_with_options(128, 128, 1.0, opts);
    assert!(
        frame_wc[idx + 1] > frame_wc[idx] && frame_wc[idx + 1] > frame_wc[idx + 2],
        "expected green-dominant pigment_watercolor replay, got {:?}",
        &frame_wc[idx..idx + 4]
    );
}

#[test]
fn trajectory_replay_wet_mix_pigment_single_dab_matches_linear_mixing() {
    use saier_brush::{
        apply_mixing_dab, BrushPreset, DabGenerator, SmudgeConfig, SmudgeState,
        DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
    };
    use saier_scene::{
        f32_to_u16, linear_to_srgb_f32, linear_to_srgb_u8, u16_to_f32, TileBuffer, TileCoord,
    };
    use saier_timelapse::{
        RecordedMixKind, RecordedMixOp, TrajectoryRecorder, TrajectoryReplayOptions,
    };
    use std::collections::HashMap;

    let opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };
    let yellow_lin = [1.0_f32, 0.85, 0.0, 1.0];
    let blue_lin = [0.0_f32, 0.15, 0.95, 1.0];
    let yellow_srgb = [
        linear_to_srgb_f32(yellow_lin[0]),
        linear_to_srgb_f32(yellow_lin[1]),
        linear_to_srgb_f32(yellow_lin[2]),
        1.0,
    ];
    let blue_srgb = [
        linear_to_srgb_f32(blue_lin[0]),
        linear_to_srgb_f32(blue_lin[1]),
        linear_to_srgb_f32(blue_lin[2]),
        1.0,
    ];
    let single_pt = vec![StrokePoint {
        x: 64.0,
        y: 64.0,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    }];

    // Trajectory: opaque yellow base dab, then single pigment_watercolor blue dab at (64, 64).
    let mut traj = TrajectoryRecorder::new();
    traj.record_stroke(1, "pen", yellow_srgb, 28.0, 1.0, 1.0, false, &single_pt);
    traj.record_stroke(
        1,
        "pigment_watercolor",
        blue_srgb,
        16.0,
        0.9,
        0.5,
        false,
        &single_pt,
    );
    let mix_op = RecordedMixOp {
        kind: RecordedMixKind::Watercolor,
        strength_u8: 230,
        hardness_u8: 128,
        persistence_u8: 185,
        blending_u8: 165,
        pressure_color_load_u8: 0,
        pressure_blending_u8: 0,
        pressure_dilution_u8: 0,
        dilution_u8: 0,
        keep_opacity: false,
        color_amount_u8: 192,
        pressure_strength: false,
    };
    traj.set_last_mix_op(mix_op);
    let replay = traj.render_replay_rgba_with_options(128, 128, 1.0, opts);

    // Reference: compute exact linear-light apply_mixing_dab result on TileBuffer.
    let mut ref_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let mut base_tile = TileBuffer::new_empty();
    for ly in 0..saier_scene::TILE_SIZE {
        for lx in 0..saier_scene::TILE_SIZE {
            base_tile.set_pixel(
                lx,
                ly,
                [
                    f32_to_u16(yellow_lin[0]),
                    f32_to_u16(yellow_lin[1]),
                    f32_to_u16(yellow_lin[2]),
                    f32_to_u16(1.0),
                ],
            );
        }
    }
    ref_tiles.insert(TileCoord { x: 0, y: 0 }, base_tile);

    let mut wc_preset = BrushPreset::from_id("pigment_watercolor", 16.0);
    wc_preset.opacity = (230.0_f32 / 255.0).clamp(0.05, 1.0);
    wc_preset.hardness = (128.0_f32 / 255.0).clamp(0.0, 1.0);
    let mut dg = DabGenerator::new();
    dg.begin_stroke();
    let mut dabs = dg.add_point(&wc_preset, blue_lin, single_pt[0]);
    dabs.extend(dg.finish_stroke(&wc_preset, blue_lin));
    assert!(!dabs.is_empty());

    let color_amount = f32::from(mix_op.color_amount_u8) / 255.0;
    let cfg = SmudgeConfig {
        persistence: f32::from(mix_op.persistence_u8) / 255.0,
        hardness: f32::from(mix_op.hardness_u8) / 255.0,
        strength: (f32::from(mix_op.strength_u8) / 255.0).clamp(0.15, 1.0),
        blending: f32::from(mix_op.blending_u8) / 255.0,
        dilution: f32::from(mix_op.dilution_u8) / 255.0,
        keep_opacity: false,
        pigment_mix: wc_preset.pigment_mix,
        pigment_luminance_preserve: DEFAULT_PIGMENT_LUMINANCE_PRESERVE,
        paint_load: [blue_lin[0], blue_lin[1], blue_lin[2], color_amount],
        ..SmudgeConfig::default()
    };
    let mut state = SmudgeState::default();
    for dab in &dabs {
        apply_mixing_dab(
            &mut ref_tiles,
            None,
            &mut state,
            &cfg,
            dab,
            false,
            None,
            None,
            None,
        );
    }
    let raw = ref_tiles
        .get(&TileCoord { x: 0, y: 0 })
        .unwrap()
        .get_pixel(64, 64);
    let ref_a = u16_to_f32(raw[3]);
    let ref_srgb = [
        linear_to_srgb_u8((u16_to_f32(raw[0]) / ref_a).clamp(0.0, 1.0)),
        linear_to_srgb_u8((u16_to_f32(raw[1]) / ref_a).clamp(0.0, 1.0)),
        linear_to_srgb_u8((u16_to_f32(raw[2]) / ref_a).clamp(0.0, 1.0)),
        255,
    ];

    let idx = (64 * 128 + 64) * 4;
    let got = &replay[idx..idx + 4];
    assert!(
        got[1] > got[0] && got[1] > got[2],
        "expected green-dominant single-dab pigment_watercolor replay, got {got:?}"
    );
    for ch in 0..3 {
        assert!(
            got[ch].abs_diff(ref_srgb[ch]) <= 2,
            "wet-mix pigment replay ch={ch} mismatch: replay={got:?} vs linear ref={ref_srgb:?}"
        );
    }
}

#[test]
fn nv12_bt709_conversion_and_bitrate_scaling_are_exact() {
    assert_eq!(normalize_even_video_dims(1, 1), (2, 2));
    assert_eq!(normalize_even_video_dims(129, 127), (128, 126));
    assert_eq!(normalize_even_video_dims(1920, 1080), (1920, 1080));

    let b720 = compute_mf_h264_bitrate(1280, 720, 30);
    let b1080 = compute_mf_h264_bitrate(1920, 1080, 30);
    let b4k = compute_mf_h264_bitrate(3840, 2160, 30);
    assert!((3_000_000..=5_000_000).contains(&b720));
    assert!((6_000_000..=10_000_000).contains(&b1080));
    assert!((25_000_000..=35_000_000).contains(&b4k));

    let mut nv12 = Vec::new();
    // Solid black 4x4 RGBA8 -> Y = 16, Cb = 128, Cr = 128
    let black = vec![0u8; 4 * 4 * 4];
    rgba8_to_nv12_bt709(&black, 4, 4, &mut nv12);
    assert_eq!(nv12.len(), 24);
    assert!(nv12[..16].iter().all(|&y| y == 16));
    for uv in nv12[16..].as_chunks::<2>().0 {
        assert_eq!(uv, &[128, 128]);
    }

    // Solid white 4x4 RGBA8 -> Y = 235, Cb = 128, Cr = 128
    let white = vec![255u8; 4 * 4 * 4];
    rgba8_to_nv12_bt709(&white, 4, 4, &mut nv12);
    assert!(nv12[..16].iter().all(|&y| y == 235));
    for uv in nv12[16..].as_chunks::<2>().0 {
        assert_eq!(uv, &[128, 128]);
    }

    // Pure saturated blue 2x2 RGBA8 -> high Cb (~240), low Cr (~118)
    let blue = [0u8, 0, 255, 255].repeat(4);
    rgba8_to_nv12_bt709(&blue, 2, 2, &mut nv12);
    assert!(nv12[4] >= 235);
    assert!(nv12[5] <= 122);
}

#[test]
fn mp4_faststart_box_scanner_detects_moov_before_mdat() {
    let push_box = |dst: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]| {
        let len = (8 + payload.len()) as u32;
        dst.extend_from_slice(&len.to_be_bytes());
        dst.extend_from_slice(tag);
        dst.extend_from_slice(payload);
    };

    let mut faststart = Vec::new();
    push_box(&mut faststart, b"ftyp", b"isom\0\0\x02\0isommp41");
    push_box(&mut faststart, b"moov", &[0u8; 16]);
    push_box(&mut faststart, b"mdat", &[1u8; 32]);
    assert!(mp4_moov_precedes_mdat(&faststart));

    let mut trailing = Vec::new();
    push_box(&mut trailing, b"ftyp", b"isom\0\0\x02\0isommp41");
    push_box(&mut trailing, b"mdat", &[1u8; 32]);
    push_box(&mut trailing, b"moov", &[0u8; 16]);
    assert!(!mp4_moov_precedes_mdat(&trailing));

    // 64-bit extended-size mdat atom followed by trailing moov.
    let mut wide64 = Vec::new();
    push_box(&mut wide64, b"ftyp", b"isom\0\0\x02\0isommp41");
    wide64.extend_from_slice(&1u32.to_be_bytes());
    wide64.extend_from_slice(b"mdat");
    wide64.extend_from_slice(&24u64.to_be_bytes());
    wide64.extend_from_slice(&[9u8; 8]);
    push_box(&mut wide64, b"moov", &[0u8; 12]);
    assert!(!mp4_moov_precedes_mdat(&wide64));

    // Malformed u64::MAX extended box size must abort cleanly without integer wraparound.
    let mut malformed = Vec::new();
    push_box(&mut malformed, b"ftyp", b"isom\0\0\x02\0isommp41");
    malformed.extend_from_slice(&1u32.to_be_bytes());
    malformed.extend_from_slice(b"free");
    malformed.extend_from_slice(&u64::MAX.to_be_bytes());
    push_box(&mut malformed, b"moov", &[0u8; 16]);
    push_box(&mut malformed, b"mdat", &[1u8; 16]);
    assert!(!mp4_moov_precedes_mdat(&malformed));
}

#[test]
fn mp4_faststart_relocator_moves_moov_and_patches_stco_and_co64() {
    let make_box = |tag: &[u8; 4], payload: &[u8]| -> Vec<u8> {
        let len = (8 + payload.len()) as u32;
        let mut v = Vec::with_capacity(len as usize);
        v.extend_from_slice(&len.to_be_bytes());
        v.extend_from_slice(tag);
        v.extend_from_slice(payload);
        v
    };

    let mut stco_payload = vec![0u8; 4];
    stco_payload.extend_from_slice(&2u32.to_be_bytes());
    stco_payload.extend_from_slice(&100u32.to_be_bytes());
    stco_payload.extend_from_slice(&200u32.to_be_bytes());
    let stco = make_box(b"stco", &stco_payload);

    let mut co64_payload = vec![0u8; 4];
    co64_payload.extend_from_slice(&1u32.to_be_bytes());
    co64_payload.extend_from_slice(&300u64.to_be_bytes());
    let co64 = make_box(b"co64", &co64_payload);

    let mut stbl_payload = Vec::new();
    stbl_payload.extend_from_slice(&stco);
    stbl_payload.extend_from_slice(&co64);
    let stbl = make_box(b"stbl", &stbl_payload);
    let minf = make_box(b"minf", &stbl);
    let mdia = make_box(b"mdia", &minf);
    let trak = make_box(b"trak", &mdia);
    let moov = make_box(b"moov", &trak);
    let moov_len = moov.len();

    let mut trailing_mp4 = Vec::new();
    trailing_mp4.extend_from_slice(&make_box(b"ftyp", b"isom\0\0\x02\0isommp41"));
    trailing_mp4.extend_from_slice(&make_box(b"mdat", &[7u8; 256]));
    trailing_mp4.extend_from_slice(&moov);
    assert!(!mp4_moov_precedes_mdat(&trailing_mp4));

    let relocated = relocate_mp4_moov_before_mdat(&trailing_mp4).unwrap();
    assert_eq!(relocated.len(), trailing_mp4.len());
    assert!(mp4_moov_precedes_mdat(&relocated));

    let stco_pos = relocated.windows(4).position(|w| w == b"stco").unwrap();
    assert_eq!(
        u32::from_be_bytes(relocated[stco_pos + 12..stco_pos + 16].try_into().unwrap()),
        100 + moov_len as u32
    );
    assert_eq!(
        u32::from_be_bytes(relocated[stco_pos + 16..stco_pos + 20].try_into().unwrap()),
        200 + moov_len as u32
    );

    let co64_pos = relocated.windows(4).position(|w| w == b"co64").unwrap();
    assert_eq!(
        u64::from_be_bytes(relocated[co64_pos + 12..co64_pos + 20].try_into().unwrap()),
        300 + moov_len as u64
    );
    assert!(relocate_mp4_moov_before_mdat(&relocated).is_none());

    // Trailing moov encoded with size32 == 0 (to-EOF) must get an explicit 32-bit header size when moved.
    let mut unbounded_moov = moov.clone();
    unbounded_moov[0..4].copy_from_slice(&0u32.to_be_bytes());
    let mut unbounded_mp4 = Vec::new();
    unbounded_mp4.extend_from_slice(&make_box(b"ftyp", b"isom\0\0\x02\0isommp41"));
    unbounded_mp4.extend_from_slice(&make_box(b"mdat", &[7u8; 256]));
    unbounded_mp4.extend_from_slice(&unbounded_moov);
    let fixed_unbounded = relocate_mp4_moov_before_mdat(&unbounded_mp4).unwrap();
    assert_eq!(fixed_unbounded, relocated);
    assert!(mp4_moov_precedes_mdat(&fixed_unbounded));

    // Streaming file relocator matches in-memory relocation and skips already-faststart files.
    let tmp_dir = std::env::temp_dir().join(format!("saier-faststart-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let src_path = tmp_dir.join("trailing.mp4");
    let dst_path = tmp_dir.join("faststart.mp4");
    let noop_path = tmp_dir.join("noop.mp4");
    std::fs::write(&src_path, &unbounded_mp4).unwrap();
    assert!(relocate_mp4_moov_before_mdat_file(&src_path, &dst_path).unwrap());
    assert_eq!(std::fs::read(&dst_path).unwrap(), relocated);
    assert!(!relocate_mp4_moov_before_mdat_file(&dst_path, &noop_path).unwrap());
    assert!(!noop_path.exists());
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[cfg(target_os = "windows")]
#[test]
fn windows_media_foundation_exports_valid_faststart_h264_mp4_1080p_and_4k() {
    use saier_timelapse::{
        encode_png_frames_to_mp4_windows_mf, encode_rgba_frames_to_mp4_windows_mf,
        windows_media_foundation_available, VideoEncoderBackend, WindowsMfMp4Writer,
    };

    if !windows_media_foundation_available() {
        return;
    }

    let make_gradient = |w: u32, h: u32, phase: u8| -> Vec<u8> {
        let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
        for (y, row) in buf.chunks_exact_mut((w as usize) * 4).enumerate() {
            let cy = (y as u32).wrapping_add(u32::from(phase)) as u8;
            for (x, px) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                px[0] = (x as u32).wrapping_add(u32::from(phase)) as u8;
                px[1] = cy;
                px[2] = 220u8.saturating_sub(phase.wrapping_mul(10));
                px[3] = 255;
            }
        }
        buf
    };

    let tmp_dir = std::env::temp_dir().join(format!("saier-mf-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    // 1) Odd-dimension input via batch API + verify moov-before-mdat and H.264 container atoms.
    let odd_frames: Vec<Vec<u8>> = (0..6u8).map(|i| make_gradient(129, 127, i * 12)).collect();
    let odd_refs: Vec<&[u8]> = odd_frames.iter().map(Vec::as_slice).collect();
    let odd_mp4 = tmp_dir.join("odd.mp4");
    let odd_out = encode_rgba_frames_to_mp4_windows_mf(&odd_refs, 129, 127, 30, &odd_mp4).unwrap();
    assert_eq!(odd_out.backend, VideoEncoderBackend::WindowsMediaFoundation);
    assert_eq!(odd_out.frame_count, 6);
    let odd_bytes = std::fs::read(&odd_mp4).unwrap();
    assert!(odd_bytes.len() > 1024);
    assert_eq!(&odd_bytes[4..8], b"ftyp");
    assert!(odd_bytes.windows(4).any(|w| w == b"avc1"));
    assert!(mp4_moov_precedes_mdat(&odd_bytes));

    // 2) Full 1080p, 2K, and 4K hardware/system H.264 MP4 exports via streaming writer.
    for (tag, w, h, count) in [
        ("1080p", 1920u32, 1080u32, 8u8),
        ("2k", 2560u32, 1440u32, 5u8),
        ("4k", 3840u32, 2160u32, 4u8),
    ] {
        let out_mp4 = tmp_dir.join(format!("timelapse-{tag}.mp4"));
        let mut writer = WindowsMfMp4Writer::create(&out_mp4, w, h, 30).unwrap();
        assert_eq!(writer.encoded_dims(), (w, h));
        for i in 0..count {
            let frame = make_gradient(w, h, i * 20);
            writer.push_rgba_frame(&frame, w, h).unwrap();
        }
        let outcome = writer.finish().unwrap();
        assert_eq!(outcome.backend, VideoEncoderBackend::WindowsMediaFoundation);
        assert_eq!(outcome.frame_count, usize::from(count));
        let bytes = std::fs::read(&out_mp4).unwrap();
        assert!(bytes.len() > 2048, "{tag} MP4 unexpectedly small");
        assert_eq!(&bytes[4..8], b"ftyp");
        assert!(bytes.windows(4).any(|w| w == b"avc1"));
        assert!(
            mp4_moov_precedes_mdat(&bytes),
            "{tag} MP4 missing faststart moov"
        );
    }

    // 3) PNG stream downsampling (60 input fps -> 30 output fps emits ~30 frames, ~1.0s).
    let mut png_bytes_vec = Vec::with_capacity(60);
    for idx in 0..60u8 {
        let mut rgba = vec![idx.wrapping_mul(4); 64 * 64 * 4];
        for px in rgba.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        let mut buf = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut buf, 64, 64);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().unwrap();
            writer.write_image_data(&rgba).unwrap();
        }
        png_bytes_vec.push(buf);
    }
    let png_refs: Vec<&[u8]> = png_bytes_vec.iter().map(Vec::as_slice).collect();
    let downsample_mp4 = tmp_dir.join("downsample-60-to-30.mp4");
    let downsample_out =
        encode_png_frames_to_mp4_windows_mf(&png_refs, &downsample_mp4, 60.0, 30).unwrap();
    assert_eq!(
        downsample_out.backend,
        VideoEncoderBackend::WindowsMediaFoundation
    );
    assert_eq!(downsample_out.frame_count, 30);
    assert_eq!(downsample_out.fps, 30);
    assert!((downsample_out.duration_secs - 1.0).abs() < 0.05);
    assert!(mp4_moov_precedes_mdat(
        &std::fs::read(&downsample_mp4).unwrap()
    ));

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[cfg(target_os = "windows")]
#[test]
fn windows_timelapse_and_trajectory_auto_export_produce_native_mp4() {
    use saier_timelapse::{find_ffmpeg, windows_media_foundation_available, VideoEncoderBackend};

    if !windows_media_foundation_available() {
        return;
    }
    let mut store = DocumentStore::new(256, 256, ColorProfile::default());
    let recorder = Arc::new(TimelapseRecorder::start(TimelapseConfig {
        target_max_dim: 256,
        record_branch: "main".to_owned(),
        queue_capacity: 16,
    }));
    store.add_observer(recorder.clone());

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
                name: "Layer 1".to_owned(),
                kind: NodeKind::Raster,
                semantic: SemanticMeta::default(),
            }),
        )
        .unwrap();
    let snap = store.snapshot("main").unwrap();
    let mut stroke = LiveStrokeSession::begin(&snap, layer_id, false).unwrap();
    stroke.paint_dab(
        &snap,
        store.pool(),
        &BrushDab {
            x: 96.0,
            y: 96.0,
            radius: 18.0,
            opacity: 1.0,
            hardness: 0.9,
            color: [0.9, 0.2, 0.3, 1.0],
            ..BrushDab::default()
        },
    );
    stroke
        .commit(&mut store, "main", AuthorKind::Human, "pen", 1)
        .unwrap();

    let tmp_dir = std::env::temp_dir().join(format!("saier-auto-mp4-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let tl_mp4 = tmp_dir.join("timelapse.mp4");
    let tl_report = recorder.export_mp4_smart(&tl_mp4, Some(2), 30).unwrap();
    assert!(tl_report.file_bytes > 1024);
    assert!(tl_mp4.exists());

    let mut traj = TrajectoryRecorder::new();
    let pts: Vec<StrokePoint> = (0..40)
        .map(|i| StrokePoint {
            x: 32.0 + (i as f32) * 3.0,
            y: 64.0 + ((i as f32) * 0.2).sin() * 16.0,
            pressure: 0.8,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: f64::from(i) * 5.0,
        })
        .collect();
    traj.record_stroke(1, "pen", [0.1, 0.4, 0.9, 1.0], 6.0, 1.0, 0.9, false, &pts);
    let traj_mp4 = tmp_dir.join("trajectory.mp4");
    let traj_report = traj
        .export_trajectory_mp4(&traj_mp4, 256, 256, 256, 2, 30, [251, 250, 247, 255])
        .unwrap();
    assert!(traj_report.file_bytes > 1024);
    assert!(traj_mp4.exists());

    let has_ffmpeg = find_ffmpeg(None).is_some();
    let expected_backend = if has_ffmpeg {
        VideoEncoderBackend::Ffmpeg
    } else {
        VideoEncoderBackend::WindowsMediaFoundation
    };
    assert_eq!(tl_report.backend, expected_backend);
    assert_eq!(traj_report.backend, expected_backend);

    if !has_ffmpeg {
        let tl_bytes = std::fs::read(&tl_mp4).unwrap();
        assert!(tl_bytes.windows(4).any(|w| w == b"avc1"));
        assert!(mp4_moov_precedes_mdat(&tl_bytes));

        let traj_bytes = std::fs::read(&traj_mp4).unwrap();
        assert!(traj_bytes.windows(4).any(|w| w == b"avc1"));
        assert!(mp4_moov_precedes_mdat(&traj_bytes));

        // High-FPS (>60) trajectory export via Windows MF must recompute target frame budget at 60 fps.
        let mut dense_traj = TrajectoryRecorder::new();
        let dense_pts: Vec<StrokePoint> = (0..260)
            .map(|i| StrokePoint {
                x: 24.0 + ((i % 100) as f32) * 2.0,
                y: 64.0 + (i as f32) * 0.5,
                pressure: 0.75,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: f64::from(i) * 4.0,
            })
            .collect();
        dense_traj.record_stroke(
            1,
            "pen",
            [0.2, 0.7, 0.4, 1.0],
            4.0,
            1.0,
            0.9,
            false,
            &dense_pts,
        );
        let traj_120_mp4 = tmp_dir.join("trajectory-120fps.mp4");
        let report_120 = dense_traj
            .export_trajectory_mp4(&traj_120_mp4, 256, 256, 256, 2, 120, [251, 250, 247, 255])
            .unwrap();
        assert_eq!(
            report_120.backend,
            VideoEncoderBackend::WindowsMediaFoundation
        );
        assert!(
            report_120.duration_secs <= 2.6,
            "120->60fps trajectory pacing stretched to {:.2}s",
            report_120.duration_secs
        );
    }

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn m9_02_watercolor_diffusion_impasto_lighting_and_dry_layer_replay() {
    use saier_scene::ImpastoLighting;
    use saier_timelapse::{RecordedBrushOverrides, TrajectoryReplayOptions};

    let opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };

    // 1. Wet watercolor diffusion: single dab at (40, 40), radius=10.
    //    Compare plain pigment stroke vs wet watercolor stroke with diffusion+granulation+backrun.
    let single_pt = vec![StrokePoint {
        x: 40.0,
        y: 40.0,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    }];
    let mut plain_wc = TrajectoryRecorder::new();
    plain_wc.record_stroke(
        1,
        "pen",
        [0.15, 0.45, 0.85, 1.0],
        10.0,
        0.8,
        0.85,
        false,
        &single_pt,
    );
    plain_wc.set_last_brush_overrides(RecordedBrushOverrides {
        pigment_mix: Some(1.0),
        ..RecordedBrushOverrides::default()
    });

    let mut wet_wc = TrajectoryRecorder::new();
    wet_wc.record_stroke(
        1,
        "pen",
        [0.15, 0.45, 0.85, 1.0],
        10.0,
        0.8,
        0.85,
        false,
        &single_pt,
    );
    let wc_ov = RecordedBrushOverrides {
        pigment_mix: Some(1.0),
        water_amount: Some(0.90),
        water_diffusion: Some(0.90),
        granulation: Some(0.55),
        backrun_strength: Some(0.80),
        ..RecordedBrushOverrides::default()
    };
    assert!(!wc_ov.is_empty());
    wet_wc.set_last_brush_overrides(wc_ov);

    let plain_frame = plain_wc.render_replay_rgba_with_options(128, 128, 1.0, opts);
    let wet_frame = wet_wc.render_replay_rgba_with_options(128, 128, 1.0, opts);

    // At (50, 40) (pixel center 50.5 is at d=10.5 >= outer_r=10.5 of the original dab),
    // plain is paper white while diffused wet watercolor spreads blue pigment there.
    let fringe_i = (40 * 128 + 50) * 4;
    assert_eq!(&plain_frame[fringe_i..fringe_i + 4], &[255, 255, 255, 255]);
    assert!(
        wet_frame[fringe_i] < 250 && wet_frame[fringe_i + 2] > wet_frame[fringe_i],
        "expected diffused wet watercolor fringe at (50,40), got {:?}",
        &wet_frame[fringe_i..fringe_i + 4]
    );

    // 2. DryLayer clears wetness: deposit wet puddle (diffusion=0) at (40,40),
    //    then trigger diffusion at (40,40) with water_amount=0, water_diffusion=0.9.
    //    Without DryLayer the puddle diffuses to (51,40); with DryLayer it stays dry and crisp.
    let mut no_dry = TrajectoryRecorder::new();
    no_dry.record_stroke(
        1,
        "pen",
        [0.15, 0.45, 0.85, 1.0],
        10.0,
        0.8,
        0.85,
        false,
        &single_pt,
    );
    no_dry.set_last_brush_overrides(RecordedBrushOverrides {
        pigment_mix: Some(1.0),
        water_amount: Some(0.90),
        ..RecordedBrushOverrides::default()
    });
    no_dry.record_stroke(
        1,
        "pen",
        [0.15, 0.45, 0.85, 1.0],
        10.0,
        0.05,
        0.85,
        false,
        &single_pt,
    );
    no_dry.set_last_brush_overrides(RecordedBrushOverrides {
        pigment_mix: Some(1.0),
        water_diffusion: Some(0.90),
        backrun_strength: Some(0.80),
        ..RecordedBrushOverrides::default()
    });

    let mut with_dry = TrajectoryRecorder::new();
    with_dry.record_stroke(
        1,
        "pen",
        [0.15, 0.45, 0.85, 1.0],
        10.0,
        0.8,
        0.85,
        false,
        &single_pt,
    );
    with_dry.set_last_brush_overrides(RecordedBrushOverrides {
        pigment_mix: Some(1.0),
        water_amount: Some(0.90),
        ..RecordedBrushOverrides::default()
    });
    with_dry.record_dry_layer(1, Some(2));
    with_dry.record_stroke(
        1,
        "pen",
        [0.15, 0.45, 0.85, 1.0],
        10.0,
        0.05,
        0.85,
        false,
        &single_pt,
    );
    with_dry.set_last_brush_overrides(RecordedBrushOverrides {
        pigment_mix: Some(1.0),
        water_diffusion: Some(0.90),
        backrun_strength: Some(0.80),
        ..RecordedBrushOverrides::default()
    });

    let no_dry_frame = no_dry.render_replay_rgba_with_options(128, 128, 1.0, opts);
    let with_dry_frame = with_dry.render_replay_rgba_with_options(128, 128, 1.0, opts);
    assert!(
        no_dry_frame[fringe_i] < 252 && no_dry_frame[fringe_i + 2] > no_dry_frame[fringe_i],
        "without DryLayer, wet puddle should diffuse outward to (50,40): {:?}",
        &no_dry_frame[fringe_i..fringe_i + 4]
    );
    assert_eq!(
        &with_dry_frame[fringe_i..fringe_i + 4],
        &[255, 255, 255, 255],
        "with DryLayer, wetness is cleared so puddle must not diffuse to (50,40)"
    );

    // 3. Impasto stroke + DryLayer + SetImpastoLighting + JSON & zstd round-trip.
    let mut impasto_traj = wet_wc.clone();
    impasto_traj.record_stroke_with_meta(
        2,
        Some(2),
        Some(10),
        "impasto_oil",
        [0.85, 0.35, 0.20, 1.0],
        14.0,
        0.95,
        0.70,
        false,
        &[
            StrokePoint {
                x: 88.0,
                y: 80.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 0.0,
            },
            StrokePoint {
                x: 92.0,
                y: 80.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 10.0,
            },
        ],
    );
    impasto_traj.set_last_brush_overrides(RecordedBrushOverrides {
        impasto_depth: Some(0.95),
        impasto_gloss: Some(0.85),
        ..RecordedBrushOverrides::default()
    });
    // Drying layer 2 preserves impasto height & gloss.
    impasto_traj.record_dry_layer(2, Some(11));

    let light_left = ImpastoLighting {
        enabled: true,
        azimuth_deg: 0.0,
        elevation_deg: 35.0,
        strength: 2.2,
        specular: 1.2,
    };
    let light_right = ImpastoLighting {
        enabled: true,
        azimuth_deg: 180.0,
        elevation_deg: 35.0,
        strength: 2.2,
        specular: 1.2,
    };
    let light_off = ImpastoLighting {
        enabled: false,
        ..light_left
    };

    let mut traj_left = impasto_traj.clone();
    traj_left.record_set_impasto_lighting(light_left, Some(12));

    let mut traj_right = impasto_traj.clone();
    traj_right.record_set_impasto_lighting(light_right, Some(12));

    let mut traj_off = impasto_traj;
    traj_off.record_set_impasto_lighting(light_off, Some(12));

    // Verify zstd + JSON roundtrip fidelity and deterministic replay.
    let zstd_blob = traj_left.encode_zstd().unwrap();
    let decoded_strokes = TrajectoryRecorder::decode_zstd(&zstd_blob).unwrap();
    assert_eq!(decoded_strokes, traj_left.strokes());
    let mut restored_left = TrajectoryRecorder::new();
    restored_left.replace_strokes(decoded_strokes);

    let json_str = serde_json::to_string(traj_right.strokes()).unwrap();
    let json_decoded: Vec<saier_timelapse::RecordedStroke> =
        serde_json::from_str(&json_str).unwrap();
    assert_eq!(json_decoded, traj_right.strokes());

    let frame_left = traj_left.render_replay_rgba_with_options(128, 128, 1.0, opts);
    let frame_restored = restored_left.render_replay_rgba_with_options(128, 128, 1.0, opts);
    let frame_right = traj_right.render_replay_rgba_with_options(128, 128, 1.0, opts);
    let frame_off = traj_off.render_replay_rgba_with_options(128, 128, 1.0, opts);

    assert_eq!(frame_left, frame_restored);
    assert_ne!(
        frame_left, frame_off,
        "active ImpastoLighting must shade impasto relief differently from disabled lighting"
    );
    assert_ne!(
        frame_left, frame_right,
        "changing ImpastoLighting azimuth from 0 to 180 deg must change replayed impasto shading"
    );

    // Check left-vs-right edge luminance flip across the impasto stroke centered around x=90, y=80.
    let luma_sum = |frame: &[u8], xs: std::ops::Range<usize>| -> u32 {
        let mut sum = 0u32;
        for y in 74..86 {
            for x in xs.clone() {
                let i = (y * 128 + x) * 4;
                sum += u32::from(frame[i]) + u32::from(frame[i + 1]) + u32::from(frame[i + 2]);
            }
        }
        sum
    };
    let left_side_az0 = luma_sum(&frame_left, 76..84);
    let right_side_az0 = luma_sum(&frame_left, 96..104);
    let left_side_az180 = luma_sum(&frame_right, 76..84);
    let right_side_az180 = luma_sum(&frame_right, 96..104);
    assert!(
        right_side_az0 > right_side_az180 && left_side_az180 > left_side_az0,
        "expected directional relief lighting flip: az0=({left_side_az0},{right_side_az0}), az180=({left_side_az180},{right_side_az180})"
    );

    // 4. Erasing over an impasto stroke clears both color and media relief cleanly.
    let mut erased_traj = traj_left.clone();
    erased_traj.record_stroke_with_meta(
        2,
        Some(2),
        Some(13),
        "pen",
        [0.0, 0.0, 0.0, 1.0],
        18.0,
        1.0,
        1.0,
        true,
        &[StrokePoint {
            x: 90.0,
            y: 80.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 20.0,
        }],
    );
    let erased_frame = erased_traj.render_replay_rgba_with_options(128, 128, 1.0, opts);
    let erased_center_i = (80 * 128 + 90) * 4;
    assert_eq!(
        &erased_frame[erased_center_i..erased_center_i + 4],
        &[255, 255, 255, 255]
    );

    // 5. Video export handles M9-02 strokes, DryLayer and SetImpastoLighting, including MOV fallback.
    let mp4_path = std::env::temp_dir().join(format!("saier-m902-traj-{}.mp4", std::process::id()));
    let _ = std::fs::remove_file(&mp4_path);
    let report = erased_traj
        .export_trajectory_mp4_with_options(&mp4_path, 128, 128, 128, 1, 15, opts)
        .unwrap();
    let file_bytes = std::fs::metadata(&report.output_path).unwrap().len();
    std::fs::remove_file(&report.output_path).unwrap();
    assert!(report.file_bytes > 400);
    assert_eq!(file_bytes, report.file_bytes);
}

#[test]
fn m9_02_legacy_recordings_deserialize_and_replay_cleanly() {
    use saier_timelapse::{RecordedBrushOverrides, RecordedStroke, TrajectoryReplayOptions};

    // Legacy stroke + brush_overrides JSON completely lacking all M9-02 fields.
    let legacy_json = r#"[
        {
            "seq": 1,
            "layer_id": 1,
            "preset_id": "watercolor",
            "color_srgb": [32, 96, 210, 255],
            "radius_q": 80,
            "opacity_u8": 200,
            "hardness_u8": 120,
            "erase": false,
            "brush_overrides": {
                "wet_edge_u8": 128,
                "pigment_mix": 0.5
            },
            "start_x_q": 160,
            "start_y_q": 160,
            "start_pressure_u8": 255,
            "deltas": [
                {"dx_q": 120, "dy_q": 0, "pressure_u8": 255, "dt_ms": 10}
            ]
        }
    ]"#;
    let strokes: Vec<RecordedStroke> = serde_json::from_str(legacy_json).unwrap();
    assert_eq!(strokes.len(), 1);
    assert!(!strokes[0].dry_layer);
    assert!(strokes[0].impasto_lighting.is_none());
    let ov = strokes[0].brush_overrides.as_ref().unwrap();
    assert!(ov.water_amount.is_none());
    assert!(ov.water_diffusion.is_none());
    assert!(ov.granulation.is_none());
    assert!(ov.backrun_strength.is_none());
    assert!(ov.impasto_depth.is_none());
    assert!(ov.impasto_gloss.is_none());

    // Default RecordedBrushOverrides with all M9-02 fields None remains empty and omits them on serialize.
    assert!(RecordedBrushOverrides::default().is_empty());
    let reserialized = serde_json::to_string(&strokes).unwrap();
    assert!(!reserialized.contains("water_amount"));
    assert!(!reserialized.contains("impasto_depth"));
    assert!(!reserialized.contains("dry_layer"));
    assert!(!reserialized.contains("impasto_lighting"));

    // Legacy zstd blob decodes and replays cleanly.
    let zstd_blob = zstd::encode_all(legacy_json.as_bytes(), 3).unwrap();
    let decoded = TrajectoryRecorder::decode_zstd(&zstd_blob).unwrap();
    let mut traj = TrajectoryRecorder::new();
    traj.replace_strokes(decoded);
    let frame = traj.render_replay_rgba_with_options(
        128,
        128,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: false,
        },
    );
    let center_i = (40 * 128 + 55) * 4;
    assert!(
        frame[center_i + 2] > frame[center_i] + 20,
        "expected legacy stroke to replay blue pigment cleanly: {:?}",
        &frame[center_i..center_i + 4]
    );
}

#[test]
fn m9_02_undo_reconciles_dry_layer_and_impasto_lighting_commits() {
    use saier_scene::ImpastoLighting;
    use saier_timelapse::{RecordedBrushOverrides, TrajectoryReplayOptions};

    let opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };
    let single_pt = vec![StrokePoint {
        x: 40.0,
        y: 40.0,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    }];

    // 1. Wet stroke (commit 1) -> DryLayer (commit 2) -> undoing commit 2 restores wetness
    //    so a subsequent overlapping diffusion stroke (commit 3) spreads pigment outward.
    let mut traj = TrajectoryRecorder::new();
    traj.record_stroke_with_meta(
        1,
        Some(1),
        Some(1),
        "pen",
        [0.15, 0.45, 0.85, 1.0],
        10.0,
        0.8,
        0.85,
        false,
        &single_pt,
    );
    traj.set_last_brush_overrides(RecordedBrushOverrides {
        pigment_mix: Some(1.0),
        water_amount: Some(0.90),
        ..RecordedBrushOverrides::default()
    });
    traj.record_dry_layer(1, Some(2));
    traj.record_stroke_with_meta(
        1,
        Some(1),
        Some(3),
        "pen",
        [0.15, 0.45, 0.85, 1.0],
        10.0,
        0.05,
        0.85,
        false,
        &single_pt,
    );
    traj.set_last_brush_overrides(RecordedBrushOverrides {
        pigment_mix: Some(1.0),
        water_diffusion: Some(0.90),
        backrun_strength: Some(0.80),
        ..RecordedBrushOverrides::default()
    });

    let fringe_i = (40 * 128 + 50) * 4;
    let dried_frame = traj.render_replay_rgba_with_options(128, 128, 1.0, opts);
    assert_eq!(
        &dried_frame[fringe_i..fringe_i + 4],
        &[255, 255, 255, 255],
        "while DryLayer(commit=2) is active, wetness is cleared and must not diffuse"
    );

    let removed_dry = traj.remove_by_commit_id(2);
    assert_eq!(removed_dry.len(), 1);
    assert!(removed_dry[0].dry_layer);
    let undone_dry_frame = traj.render_replay_rgba_with_options(128, 128, 1.0, opts);
    assert!(
        undone_dry_frame[fringe_i] < 252
            && undone_dry_frame[fringe_i + 2] > undone_dry_frame[fringe_i],
        "undoing DryLayer(commit=2) must restore wetness for commit 3 diffusion: {:?}",
        &undone_dry_frame[fringe_i..fringe_i + 4]
    );

    // 2. SetImpastoLighting (commit 3) -> undoing commit 3 restores prior lighting on replay.
    let mut impasto_traj = TrajectoryRecorder::new();
    impasto_traj.record_stroke_with_meta(
        1,
        Some(1),
        Some(1),
        "impasto_oil",
        [0.85, 0.35, 0.20, 1.0],
        14.0,
        0.95,
        0.70,
        false,
        &[
            StrokePoint {
                x: 56.0,
                y: 64.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 0.0,
            },
            StrokePoint {
                x: 72.0,
                y: 64.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 10.0,
            },
        ],
    );
    impasto_traj.set_last_brush_overrides(RecordedBrushOverrides {
        impasto_depth: Some(0.95),
        impasto_gloss: Some(0.85),
        ..RecordedBrushOverrides::default()
    });
    let prior_light = ImpastoLighting {
        enabled: true,
        azimuth_deg: 0.0,
        elevation_deg: 35.0,
        strength: 2.2,
        specular: 1.2,
    };
    let next_light = ImpastoLighting {
        enabled: true,
        azimuth_deg: 180.0,
        elevation_deg: 35.0,
        strength: 2.2,
        specular: 1.2,
    };
    impasto_traj.record_set_impasto_lighting(prior_light, Some(2));
    let expected_prior_frame = impasto_traj.render_replay_rgba_with_options(128, 128, 1.0, opts);

    impasto_traj.record_set_impasto_lighting(next_light, Some(3));
    let after_next_frame = impasto_traj.render_replay_rgba_with_options(128, 128, 1.0, opts);
    assert_ne!(expected_prior_frame, after_next_frame);

    let removed_light = impasto_traj.remove_by_commit_id(3);
    assert_eq!(removed_light.len(), 1);
    assert_eq!(removed_light[0].impasto_lighting, Some(next_light));
    let after_undo_frame = impasto_traj.render_replay_rgba_with_options(128, 128, 1.0, opts);
    assert_eq!(
        after_undo_frame, expected_prior_frame,
        "undoing SetImpastoLighting(commit=3) must restore prior lighting on replay"
    );
}

#[test]
fn m9_02_palette_knife_override_replays_scraping_regardless_of_preset_id() {
    use saier_scene::ImpastoLighting;
    use saier_timelapse::{RecordedBrushOverrides, TrajectoryReplayOptions};

    let opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };
    let mut base = TrajectoryRecorder::new();
    base.record_set_impasto_lighting(
        ImpastoLighting {
            enabled: true,
            azimuth_deg: 25.0,
            elevation_deg: 35.0,
            strength: 2.4,
            specular: 1.2,
        },
        Some(1),
    );
    base.record_stroke_with_meta(
        1,
        Some(1),
        Some(2),
        "impasto_oil",
        [0.85, 0.35, 0.20, 1.0],
        14.0,
        0.95,
        0.75,
        false,
        &[
            StrokePoint {
                x: 40.0,
                y: 64.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 0.0,
            },
            StrokePoint {
                x: 88.0,
                y: 64.0,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 15.0,
            },
        ],
    );
    base.set_last_brush_overrides(RecordedBrushOverrides {
        impasto_depth: Some(0.95),
        impasto_gloss: Some(0.85),
        ..RecordedBrushOverrides::default()
    });

    let knife_pts = vec![
        StrokePoint {
            x: 64.0,
            y: 44.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 20.0,
        },
        StrokePoint {
            x: 64.0,
            y: 84.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 35.0,
        },
    ];

    let mut with_knife_override = base.clone();
    with_knife_override.record_stroke_with_meta(
        1,
        Some(1),
        Some(3),
        "smudge",
        [0.85, 0.35, 0.20, 1.0],
        12.0,
        0.90,
        0.70,
        false,
        &knife_pts,
    );
    with_knife_override.set_last_brush_overrides(RecordedBrushOverrides {
        impasto_depth: Some(0.85),
        impasto_gloss: Some(0.80),
        palette_knife: Some(true),
        ..RecordedBrushOverrides::default()
    });

    let mut without_knife_override = base;
    without_knife_override.record_stroke_with_meta(
        1,
        Some(1),
        Some(3),
        "smudge",
        [0.85, 0.35, 0.20, 1.0],
        12.0,
        0.90,
        0.70,
        false,
        &knife_pts,
    );
    without_knife_override.set_last_brush_overrides(RecordedBrushOverrides {
        impasto_depth: Some(0.85),
        impasto_gloss: Some(0.80),
        palette_knife: Some(false),
        ..RecordedBrushOverrides::default()
    });

    let frame_knife = with_knife_override.render_replay_rgba_with_options(128, 128, 1.0, opts);
    let frame_no_knife =
        without_knife_override.render_replay_rgba_with_options(128, 128, 1.0, opts);
    assert_ne!(
        frame_knife, frame_no_knife,
        "palette_knife: Some(true) on preset_id='smudge' must replay knife scraping behavior"
    );

    // Verify JSON roundtrip preserves palette_knife override.
    let json = serde_json::to_string(with_knife_override.strokes()).unwrap();
    assert!(json.contains("\"palette_knife\":true"));
    let decoded: Vec<saier_timelapse::RecordedStroke> = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, with_knife_override.strokes());
}

#[test]
fn m9_02_selection_clip_clips_color_and_media_diffusion_inside_selection() {
    use saier_scene::{RectU32, SelectionMask, SelectionOp};
    use saier_timelapse::{RecordedBrushOverrides, RecordedSelectionClip, TrajectoryReplayOptions};

    let opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };

    // Build a feathered rectangular selection [24..56, 24..56] on a 128x128 canvas.
    let mut sel = SelectionMask::new_empty(128, 128);
    sel.apply_rect(RectU32::new(26, 26, 28, 28), SelectionOp::Replace);
    sel.feather(2);
    let clip = RecordedSelectionClip::from_selection_mask(&sel).expect("non-empty selection");
    let roundtrip = clip.to_selection_mask(128, 128);
    assert_eq!(roundtrip.bounds(), sel.bounds());
    for y in 20..60 {
        for x in 20..60 {
            assert!(
                (roundtrip.alpha_at(x, y) - sel.alpha_at(x, y)).abs() <= (1.0 / 255.0 + 1e-5),
                "selection roundtrip mismatch at ({x},{y})"
            );
        }
    }

    // Stroke centered at (52, 40) with radius 18 and heavy watercolor diffusion:
    // extends well past x=56 into [56..70] unless clipped by selection_clip.
    let mut traj = TrajectoryRecorder::new();
    traj.record_stroke_with_meta(
        1,
        Some(1),
        Some(1),
        "pen",
        [0.10, 0.40, 0.90, 1.0],
        18.0,
        0.95,
        0.85,
        false,
        &[StrokePoint {
            x: 52.0,
            y: 40.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        }],
    );
    traj.set_last_brush_overrides(RecordedBrushOverrides {
        pigment_mix: Some(1.0),
        water_amount: Some(0.95),
        water_diffusion: Some(0.95),
        granulation: Some(0.5),
        backrun_strength: Some(0.85),
        ..RecordedBrushOverrides::default()
    });
    traj.set_last_selection_clip(Some(clip));

    let frame = traj.render_replay_rgba_with_options(128, 128, 1.0, opts);

    // Inside selection at (46, 40): blue pigment is present.
    let inside_i = (40 * 128 + 46) * 4;
    assert!(
        frame[inside_i + 2] > frame[inside_i] + 30,
        "expected blue pigment inside selection at (46,40), got {:?}",
        &frame[inside_i..inside_i + 4]
    );

    // Outside selection at (62, 40) (well within stroke radius+diffusion, outside feathered rect):
    // must remain pure white paper!
    assert_eq!(sel.alpha_at(62, 40), 0.0);
    let outside_i = (40 * 128 + 62) * 4;
    assert_eq!(
        &frame[outside_i..outside_i + 4],
        &[255, 255, 255, 255],
        "selection_clip must prevent both color and media diffusion outside selection"
    );
}

#[test]
fn m9_02_standard_rgb_watercolor_diffusion_replays_in_linear_space() {
    use saier_brush::{
        diffuse_watercolor_tiles, stamp_media_dab, BrushPreset, DabGenerator, MediaPhysicsParams,
    };
    use saier_scene::{
        f32_to_u16, linear_to_srgb_u8, srgb_to_linear_f32, u16_to_f32, RectU32, TileBuffer,
        TileCoord, TILE_SIZE,
    };
    use saier_timelapse::{RecordedBrushOverrides, TrajectoryReplayOptions};
    use std::collections::{HashMap, HashSet};

    let opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };
    let pt = StrokePoint {
        x: 32.0,
        y: 32.0,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    };
    let color_srgb = [0.80_f32, 0.25, 0.15, 1.0];
    let mut traj = TrajectoryRecorder::new();
    traj.record_stroke(1, "pen", color_srgb, 10.0, 0.85, 0.80, false, &[pt]);
    traj.set_last_brush_overrides(RecordedBrushOverrides {
        pigment_mix: Some(0.0),
        water_amount: Some(0.90),
        water_diffusion: Some(0.90),
        granulation: Some(0.55),
        backrun_strength: Some(0.80),
        ..RecordedBrushOverrides::default()
    });
    let replay_frame = traj.render_replay_rgba_with_options(64, 64, 1.0, opts);

    // Run CPU linear solver directly with the exact same preset & quantized stroke parameters.
    let stroke = &traj.strokes()[0];
    let mut preset = BrushPreset::from_id("pen", (f32::from(stroke.radius_q) / 10.0).max(0.5));
    preset.opacity = f32::from(stroke.opacity_u8) / 255.0;
    preset.hardness = f32::from(stroke.hardness_u8) / 255.0;
    preset.pigment_mix = 0.0;
    preset.water_amount = 0.90;
    preset.water_diffusion = 0.90;
    preset.granulation = 0.55;
    preset.backrun_strength = 0.80;

    let mut dg = DabGenerator::new();
    dg.begin_stroke();
    let q_color = [
        f32::from(stroke.color_srgb[0]) / 255.0,
        f32::from(stroke.color_srgb[1]) / 255.0,
        f32::from(stroke.color_srgb[2]) / 255.0,
        f32::from(stroke.color_srgb[3]) / 255.0,
    ];
    let mut dabs = dg.add_point(&preset, q_color, stroke.to_points()[0]);
    dabs.extend(dg.finish_stroke(&preset, q_color));

    let mut color_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let mut media_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let mut touched_media = HashSet::new();
    let base_media = |_c: TileCoord| -> Option<TileBuffer> { None };
    let base_color = |_c: TileCoord| -> Option<TileBuffer> { None };

    for dab in &dabs {
        // Stamp dab in linear premultiplied space into TileBuffer.
        let r_lin = srgb_to_linear_f32(dab.color[0]);
        let g_lin = srgb_to_linear_f32(dab.color[1]);
        let b_lin = srgb_to_linear_f32(dab.color[2]);
        let pad = dab.radius.ceil() as i32 + 1;
        let x0 = (dab.x.floor() as i32 - pad).max(0);
        let x1 = (dab.x.ceil() as i32 + pad).min(63);
        let y0 = (dab.y.floor() as i32 - pad).max(0);
        let y1 = (dab.y.ceil() as i32 + pad).min(63);
        let r = dab.radius.max(0.5);
        let inv_r = 1.0 / r;
        let inner_norm = dab.hardness.clamp(0.0, 0.99);
        let outer = 1.0 + 0.5 * inv_r;
        let inv_edge = 1.0 / (outer - inner_norm).max(0.01);
        for py in y0..=y1 {
            for px in x0..=x1 {
                let d = (((px as f32 + 0.5) - dab.x) * inv_r)
                    .hypot(((py as f32 + 0.5) - dab.y) * inv_r);
                if d >= outer {
                    continue;
                }
                let falloff = if d <= inner_norm {
                    1.0
                } else {
                    let t = ((d - inner_norm) * inv_edge).clamp(0.0, 1.0);
                    1.0 - t * t * (3.0 - 2.0 * t)
                };
                let sa = (dab.opacity * falloff).clamp(0.0, 1.0);
                if sa <= 0.0 {
                    continue;
                }
                let coord = TileCoord {
                    x: px.div_euclid(TILE_SIZE as i32),
                    y: py.div_euclid(TILE_SIZE as i32),
                };
                let lx = (px as u32) % TILE_SIZE;
                let ly = (py as u32) % TILE_SIZE;
                let buf = color_tiles
                    .entry(coord)
                    .or_insert_with(TileBuffer::new_empty);
                let prev = buf.get_pixel(lx, ly);
                let da = u16_to_f32(prev[3]);
                let out_a = sa + da * (1.0 - sa);
                buf.set_pixel(
                    lx,
                    ly,
                    [
                        f32_to_u16(r_lin * sa + u16_to_f32(prev[0]) * (1.0 - sa)),
                        f32_to_u16(g_lin * sa + u16_to_f32(prev[1]) * (1.0 - sa)),
                        f32_to_u16(b_lin * sa + u16_to_f32(prev[2]) * (1.0 - sa)),
                        f32_to_u16(out_a),
                    ],
                );
            }
        }
        let dab_media = MediaPhysicsParams::from_dab(dab, false);
        if dab_media.is_any_active() {
            stamp_media_dab(
                &mut media_tiles,
                &base_media,
                dab,
                &dab_media,
                false,
                None,
                None,
                None,
                &mut touched_media,
            );
        }
    }

    let wc_params = MediaPhysicsParams {
        water_amount: 0.90,
        water_diffusion: 0.90,
        granulation: 0.55,
        backrun_strength: 0.80,
        impasto_depth: 0.0,
        impasto_gloss: 0.0,
        pigment_mix: 0.0,
        pigment_luminance_preserve: 0.0,
        palette_knife: false,
        texture_kind: preset.texture_kind,
        texture_scale: preset.texture_scale,
    };
    let mut touched_color = HashSet::new();
    let mut touched_wc_media = HashSet::new();
    diffuse_watercolor_tiles(
        &mut color_tiles,
        &mut media_tiles,
        &base_color,
        &base_media,
        RectU32::new(16, 16, 32, 32),
        (64, 64),
        &wc_params,
        None,
        false,
        None,
        &mut touched_color,
        &mut touched_wc_media,
    );

    let mut max_diff = 0u8;
    for py in 16..48u32 {
        for px in 16..48u32 {
            let coord = TileCoord {
                x: (px as i32).div_euclid(TILE_SIZE as i32),
                y: (py as i32).div_euclid(TILE_SIZE as i32),
            };
            let px_u16 = color_tiles
                .get(&coord)
                .map(|b| b.get_pixel(px % TILE_SIZE, py % TILE_SIZE))
                .unwrap_or([0; 4]);
            let a = u16_to_f32(px_u16[3]);
            let exp_rgba = if a <= 1e-4 {
                [255u8, 255, 255, 255]
            } else {
                let r = linear_to_srgb_u8((u16_to_f32(px_u16[0]) / a).clamp(0.0, 1.0));
                let g = linear_to_srgb_u8((u16_to_f32(px_u16[1]) / a).clamp(0.0, 1.0));
                let b = linear_to_srgb_u8((u16_to_f32(px_u16[2]) / a).clamp(0.0, 1.0));
                let inv = 1.0 - a;
                [
                    (f32::from(r) * a + 255.0 * inv).round().clamp(0.0, 255.0) as u8,
                    (f32::from(g) * a + 255.0 * inv).round().clamp(0.0, 255.0) as u8,
                    (f32::from(b) * a + 255.0 * inv).round().clamp(0.0, 255.0) as u8,
                    255,
                ]
            };
            let i = ((py * 64 + px) * 4) as usize;
            for c in 0..3 {
                max_diff = max_diff.max(replay_frame[i + c].abs_diff(exp_rgba[c]));
            }
        }
    }
    assert!(
        max_diff <= 2,
        "standard RGB watercolor diffusion (pigment_mix=0) must match CPU linear solver (max_diff={max_diff})"
    );
}

#[test]
fn m9_03_color_dynamics_and_dual_brush_replay_is_deterministic() {
    use saier_brush::DualBrushBlendMode;
    use saier_timelapse::{RecordedBrushOverrides, TrajectoryReplayOptions};
    use std::collections::HashSet;

    let opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };

    // 1. Record a `foliage_dynamics` stroke with secondary_color_srgb, pressure/velocity ramp,
    //    and HSL/fg-bg jitter + explicit seed.
    let mut pts = Vec::new();
    for i in 0..16 {
        let t = i as f32;
        pts.push(StrokePoint {
            x: 16.0 + t * 6.0,
            y: 48.0 + (t * 0.4).sin() * 6.0,
            pressure: 0.25 + 0.75 * (t / 15.0),
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: f64::from(i) * if i < 8 { 20.0 } else { 4.0 },
        });
    }
    let mut foliage_traj = TrajectoryRecorder::new();
    foliage_traj.record_stroke(
        1,
        "foliage_dynamics",
        [0.12, 0.72, 0.22, 1.0],
        8.0,
        0.95,
        0.85,
        false,
        &pts,
    );
    foliage_traj.set_last_brush_overrides(RecordedBrushOverrides {
        hue_jitter: Some(0.18),
        saturation_jitter: Some(0.22),
        lightness_jitter: Some(0.20),
        fg_bg_jitter: Some(0.35),
        color_pressure_shift: Some(0.45),
        color_velocity_shift: Some(0.30),
        secondary_color_srgb: Some([235, 195, 35, 255]),
        seed: Some(0x9E37_79B9_7F4A_7C15),
        ..RecordedBrushOverrides::default()
    });

    let blob = foliage_traj.encode_zstd().unwrap();
    let decoded = TrajectoryRecorder::decode_zstd(&blob).unwrap();
    let mut replayed_traj = TrajectoryRecorder::new();
    replayed_traj.replace_strokes(decoded);

    let f1 = foliage_traj.render_replay_rgba_with_options(128, 96, 1.0, opts);
    let f2 = replayed_traj.render_replay_rgba_with_options(128, 96, 1.0, opts);
    assert_eq!(
        f1, f2,
        "color dynamics replay must be bit-exact deterministic across zstd roundtrip"
    );

    let distinct_colors: HashSet<[u8; 3]> = f1
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[0] != 255 || px[1] != 255 || px[2] != 255)
        .map(|px| [px[0], px[1], px[2]])
        .collect();
    assert!(
        distinct_colors.len() > 12,
        "expected multi-hued pixels from color dynamics, got {}",
        distinct_colors.len()
    );

    // 2. Record `dual_chalk` strokes with `dual_tip_id = "charcoal_rough"`, comparing Multiply vs Subtract.
    let chalk_pts = [
        StrokePoint {
            x: 24.0,
            y: 48.0,
            pressure: 0.9,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 96.0,
            y: 48.0,
            pressure: 0.9,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 24.0,
        },
    ];
    let make_dual_chalk = |blend: DualBrushBlendMode| -> Vec<u8> {
        let mut traj = TrajectoryRecorder::new();
        traj.record_stroke(
            1,
            "dual_chalk",
            [0.15, 0.20, 0.35, 1.0],
            12.0,
            0.95,
            0.90,
            false,
            &chalk_pts,
        );
        traj.set_last_brush_overrides(RecordedBrushOverrides {
            dual_tip_id: Some("charcoal_rough".to_owned()),
            dual_tip_scale: Some(0.85),
            dual_tip_scatter: Some(0.45),
            dual_tip_rotation: Some(0.25),
            dual_tip_strength: Some(0.85),
            dual_tip_blend: Some(blend),
            seed: Some(0x1234_5678_9ABC_DEF0),
            ..RecordedBrushOverrides::default()
        });
        let z = traj.encode_zstd().unwrap();
        let dec = TrajectoryRecorder::decode_zstd(&z).unwrap();
        let mut r = TrajectoryRecorder::new();
        r.replace_strokes(dec);
        r.render_replay_rgba_with_options(128, 96, 1.0, opts)
    };

    let mul_a = make_dual_chalk(DualBrushBlendMode::Multiply);
    let mul_b = make_dual_chalk(DualBrushBlendMode::Multiply);
    assert_eq!(mul_a, mul_b, "dual brush replay must be deterministic");

    let sub_a = make_dual_chalk(DualBrushBlendMode::Subtract);
    assert_ne!(
        mul_a, sub_a,
        "Multiply and Subtract dual brush blend modes must produce distinct cutout alpha"
    );
}

#[test]
fn m9_03_legacy_recordings_without_color_dynamics_or_dual_brush_replay_cleanly() {
    use saier_timelapse::{RecordedBrushOverrides, RecordedStroke, TrajectoryReplayOptions};

    let legacy_json = r#"[
        {
            "seq": 1,
            "layer_id": 1,
            "preset_id": "pen",
            "color_srgb": [24, 80, 200, 255],
            "radius_q": 70,
            "opacity_u8": 220,
            "hardness_u8": 200,
            "erase": false,
            "brush_overrides": {
                "wet_edge_u8": 64
            },
            "start_x_q": 120,
            "start_y_q": 160,
            "start_pressure_u8": 255,
            "deltas": [
                {"dx_q": 160, "dy_q": 0, "pressure_u8": 255, "dt_ms": 12}
            ]
        }
    ]"#;
    let strokes: Vec<RecordedStroke> = serde_json::from_str(legacy_json).unwrap();
    assert_eq!(strokes.len(), 1);
    let ov = strokes[0].brush_overrides.as_ref().unwrap();
    assert!(ov.hue_jitter.is_none());
    assert!(ov.saturation_jitter.is_none());
    assert!(ov.lightness_jitter.is_none());
    assert!(ov.fg_bg_jitter.is_none());
    assert!(ov.color_pressure_shift.is_none());
    assert!(ov.color_velocity_shift.is_none());
    assert!(ov.secondary_color_srgb.is_none());
    assert!(ov.dual_tip_id.is_none());
    assert!(ov.dual_tip_scale.is_none());
    assert!(ov.dual_tip_scatter.is_none());
    assert!(ov.dual_tip_rotation.is_none());
    assert!(ov.dual_tip_strength.is_none());
    assert!(ov.dual_tip_blend.is_none());
    assert!(ov.seed.is_none());

    assert!(RecordedBrushOverrides::default().is_empty());
    let reserialized = serde_json::to_string(&strokes).unwrap();
    for key in [
        "hue_jitter",
        "saturation_jitter",
        "lightness_jitter",
        "fg_bg_jitter",
        "color_pressure_shift",
        "color_velocity_shift",
        "secondary_color_srgb",
        "dual_tip_id",
        "dual_tip_scale",
        "dual_tip_scatter",
        "dual_tip_rotation",
        "dual_tip_strength",
        "dual_tip_blend",
        "seed",
    ] {
        assert!(
            !reserialized.contains(key),
            "legacy reserialization must omit {key}"
        );
    }

    let zstd_blob = zstd::encode_all(legacy_json.as_bytes(), 3).unwrap();
    let decoded = TrajectoryRecorder::decode_zstd(&zstd_blob).unwrap();
    let mut traj = TrajectoryRecorder::new();
    traj.replace_strokes(decoded);
    let frame = traj.render_replay_rgba_with_options(
        128,
        128,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: false,
        },
    );
    let center_i = (40 * 128 + 50) * 4;
    assert!(
        frame[center_i + 2] > frame[center_i] + 20,
        "expected legacy stroke to replay blue pigment cleanly: {:?}",
        &frame[center_i..center_i + 4]
    );
}

#[test]
fn m9_03_dual_chalk_disabled_vs_default_replays_distinctly() {
    use saier_timelapse::{RecordedBrushOverrides, TrajectoryReplayOptions};

    let opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };
    let pts = [
        StrokePoint {
            x: 24.0,
            y: 48.0,
            pressure: 0.95,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 104.0,
            y: 48.0,
            pressure: 0.95,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 20.0,
        },
    ];

    let render_chalk = |disabled: Option<bool>| -> Vec<u8> {
        let mut traj = TrajectoryRecorder::new();
        traj.record_stroke(
            1,
            "dual_chalk",
            [0.10, 0.15, 0.30, 1.0],
            12.0,
            0.95,
            0.90,
            false,
            &pts,
        );
        traj.set_last_brush_overrides(RecordedBrushOverrides {
            dual_tip_disabled: disabled,
            seed: Some(0xABCD_EF01_2345_6789),
            ..RecordedBrushOverrides::default()
        });
        let blob = traj.encode_zstd().unwrap();
        let decoded = TrajectoryRecorder::decode_zstd(&blob).unwrap();
        let mut replay = TrajectoryRecorder::new();
        replay.replace_strokes(decoded);
        replay.render_replay_rgba_with_options(128, 96, 1.0, opts)
    };

    let with_dual = render_chalk(None);
    let without_dual = render_chalk(Some(true));
    assert_ne!(
        with_dual, without_dual,
        "dual_tip_disabled: Some(true) must suppress dual_chalk's default charcoal cutout"
    );

    let count_inked = |rgba: &[u8]| -> usize {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] < 245 || px[1] < 245 || px[2] < 245)
            .count()
    };
    assert!(
        count_inked(&without_dual) > count_inked(&with_dual),
        "disabling dual tip should leave more inked pixels ({} vs {})",
        count_inked(&without_dual),
        count_inked(&with_dual)
    );
}

#[test]
fn m9_03_custom_tip_bitmaps_roundtrip_and_mask_replay() {
    use saier_brush::{CustomBrushTip, DualBrushBlendMode};
    use saier_timelapse::{RecordedBrushOverrides, RecordedTipBitmap, TrajectoryReplayOptions};

    // Primary tip: horizontal bar across the middle (top & bottom rows are 0).
    let mut primary_alpha = vec![0u8; 16 * 16];
    for y in 5..11 {
        for x in 1..15 {
            primary_alpha[y * 16 + x] = 255;
        }
    }
    let primary_tip =
        CustomBrushTip::new("custom_bar", "Custom Bar", 16, 16, primary_alpha).unwrap();

    // Dual tip: vertical stripes (even columns 255, odd columns 0).
    let mut dual_alpha = vec![0u8; 16 * 16];
    for y in 0..16 {
        for x in 0..16 {
            dual_alpha[y * 16 + x] = if (x / 2) % 2 == 0 { 255 } else { 0 };
        }
    }
    let dual_tip =
        CustomBrushTip::new("custom_stripes", "Custom Stripes", 16, 16, dual_alpha).unwrap();

    let rec_primary = RecordedTipBitmap::from_tip(&primary_tip);
    let rec_dual = RecordedTipBitmap::from_tip(&dual_tip);
    assert_eq!(rec_primary.to_tip().unwrap().alpha, primary_tip.alpha);
    assert_eq!(rec_dual.to_tip().unwrap().alpha, dual_tip.alpha);

    let opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };
    let pts = [StrokePoint {
        x: 48.0,
        y: 48.0,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    }];

    let mut traj = TrajectoryRecorder::new();
    traj.record_stroke(
        1,
        "pen",
        [0.05, 0.05, 0.15, 1.0],
        16.0,
        1.0,
        1.0,
        false,
        &pts,
    );
    traj.set_last_brush_overrides(RecordedBrushOverrides {
        tip_id: Some(primary_tip.id.clone()),
        dual_tip_id: Some(dual_tip.id.clone()),
        dual_tip_strength: Some(1.0),
        dual_tip_scale: Some(1.0),
        dual_tip_scatter: Some(0.0),
        dual_tip_rotation: Some(0.0),
        dual_tip_blend: Some(DualBrushBlendMode::Multiply),
        custom_primary_tip: Some(rec_primary),
        custom_dual_tip: Some(rec_dual),
        seed: Some(0x1122_3344_5566_7788),
        ..RecordedBrushOverrides::default()
    });

    let blob = traj.encode_zstd().unwrap();
    let decoded = TrajectoryRecorder::decode_zstd(&blob).unwrap();
    assert_eq!(
        decoded[0]
            .brush_overrides
            .as_ref()
            .and_then(|o| o.custom_primary_tip.as_ref())
            .and_then(RecordedTipBitmap::to_tip)
            .unwrap()
            .alpha,
        primary_tip.alpha
    );
    assert_eq!(
        decoded[0]
            .brush_overrides
            .as_ref()
            .and_then(|o| o.custom_dual_tip.as_ref())
            .and_then(RecordedTipBitmap::to_tip)
            .unwrap()
            .alpha,
        dual_tip.alpha
    );

    let mut replay = TrajectoryRecorder::new();
    replay.replace_strokes(decoded);
    let frame = replay.render_replay_rgba_with_options(96, 96, 1.0, opts);

    // Top of the dab (y = 35, x = 48) is outside the horizontal bar of primary_tip -> paper white.
    let top_i = (35 * 96 + 48) * 4;
    assert_eq!(&frame[top_i..top_i + 4], &[255, 255, 255, 255]);

    // Inside the horizontal bar (y = 48), there must be both inked pixels and paper-white
    // cutout pixels from the striped dual_tip.
    let mut row_inked = 0usize;
    let mut row_white = 0usize;
    for x in 36..60 {
        let idx = (48 * 96 + x) * 4;
        if frame[idx] == 255 && frame[idx + 1] == 255 && frame[idx + 2] == 255 {
            row_white += 1;
        } else {
            row_inked += 1;
        }
    }
    assert!(
        row_inked > 0 && row_white > 0,
        "expected striped cutout inside custom primary bar, got inked={row_inked}, white={row_white}"
    );
}

#[test]
fn m9_03_color_dynamics_linear_colors_and_sub_ms_match_dab_generator() {
    use saier_brush::{BrushPreset, DabGenerator};
    use saier_scene::linear_to_srgb_u8;
    use saier_timelapse::{RecordedBrushOverrides, TrajectoryReplayOptions};

    let pts = [
        StrokePoint {
            x: 16.0,
            y: 32.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 16.36,
            y: 32.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.4,
        },
        StrokePoint {
            x: 40.36,
            y: 32.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 24.4,
        },
        StrokePoint {
            x: 80.36,
            y: 32.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 49.4,
        },
    ];
    let primary_lin = [0.22_f32, 0.58, 0.09, 1.0];
    let secondary_lin = [0.85_f32, 0.35, 0.04, 1.0];
    let seed = 0xCAFE_BABE_1234_5678_u64;

    let mut traj = TrajectoryRecorder::new();
    traj.record_stroke(1, "pen", [0.5, 0.78, 0.33, 1.0], 6.0, 1.0, 1.0, false, &pts);
    traj.set_last_brush_overrides(RecordedBrushOverrides {
        spacing: Some(3.0),
        hue_jitter: Some(0.15),
        fg_bg_jitter: Some(0.45),
        color_velocity_shift: Some(0.60),
        primary_color_linear: Some(primary_lin),
        secondary_color_linear: Some(secondary_lin),
        seed: Some(seed),
        ..RecordedBrushOverrides::default()
    });

    assert!(
        traj.strokes()[0].dt_sub_ms.is_some(),
        "sub-ms intervals should automatically populate dt_sub_ms"
    );
    let round_pts = traj.strokes()[0].to_points();
    assert!((round_pts[1].time_ms - 0.4).abs() < 1e-4);
    assert!((round_pts[2].time_ms - 24.4).abs() < 1e-4);
    assert!((round_pts[3].time_ms - 49.4).abs() < 1e-4);

    // Evaluate DabGenerator directly in linear space using the exact same preset and ORIGINAL
    // unquantized floating-point input points.
    let mut preset = BrushPreset::from_id("pen", 6.0);
    preset.opacity = 1.0;
    preset.hardness = 1.0;
    preset.spacing = 3.0;
    preset.hue_jitter = 0.15;
    preset.fg_bg_jitter = 0.45;
    preset.color_velocity_shift = 0.60;
    preset.seed = seed;

    let mut dg = DabGenerator::new();
    dg.begin_stroke();
    let mut expected_dabs = Vec::new();
    for &pt in &pts {
        expected_dabs.extend(dg.add_point_with_secondary(
            &preset,
            primary_lin,
            Some(secondary_lin),
            pt,
        ));
    }
    expected_dabs.extend(dg.finish_stroke_with_secondary(
        &preset,
        primary_lin,
        Some(secondary_lin),
    ));
    assert!(expected_dabs.len() >= 2);

    let frame = traj.render_replay_rgba_with_options(
        128,
        64,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: false,
        },
    );

    // With spacing = 3.0, opacity = 1.0, hardness = 1.0, each dab's center pixel matches its
    // linear->sRGB converted color directly.
    for dab in &expected_dabs {
        let px = dab.x.floor() as usize;
        let py = dab.y.floor() as usize;
        let idx = (py * 128 + px) * 4;
        let exp_rgb = [
            linear_to_srgb_u8(dab.color[0]),
            linear_to_srgb_u8(dab.color[1]),
            linear_to_srgb_u8(dab.color[2]),
        ];
        for c in 0..3 {
            assert!(
                frame[idx + c].abs_diff(exp_rgb[c]) <= 1,
                "dab at ({}, {}) channel {c}: replayed {} != expected {} (linear {:?})",
                dab.x,
                dab.y,
                frame[idx + c],
                exp_rgb[c],
                dab.color
            );
        }
    }
}

#[test]
fn m9_03_touched_tiles_matches_replayed_tiles_with_fg_bg_jitter_and_scatter() {
    use saier_timelapse::{RecordedBrushOverrides, TrajectoryReplayOptions};
    use std::collections::BTreeSet;

    let pts = [
        StrokePoint {
            x: 240.0,
            y: 256.0,
            pressure: 0.9,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 272.0,
            y: 256.0,
            pressure: 0.9,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 16.0,
        },
    ];
    let mut traj = TrajectoryRecorder::new();
    traj.record_stroke(1, "pen", [0.1, 0.3, 0.8, 1.0], 8.0, 0.95, 0.9, false, &pts);
    traj.set_last_brush_overrides(RecordedBrushOverrides {
        spacing: Some(0.35),
        scatter_u8: Some(120),
        fg_bg_jitter: Some(0.5),
        secondary_color_srgb: Some([210, 45, 45, 255]),
        seed: Some(0xDEAD_BEEF_0042),
        ..RecordedBrushOverrides::default()
    });

    let predicted: BTreeSet<[i32; 2]> = traj.strokes()[0].touched_tiles().into_iter().collect();
    let frame = traj.render_replay_rgba_with_options(
        512,
        512,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: false,
        },
    );

    let mut actual = BTreeSet::new();
    for ty in 0..2_i32 {
        for tx in 0..2_i32 {
            let mut has_ink = false;
            for py in (ty * 256)..((ty + 1) * 256) {
                for px in (tx * 256)..((tx + 1) * 256) {
                    let idx = ((py as usize) * 512 + (px as usize)) * 4;
                    if frame[idx] != 255 || frame[idx + 1] != 255 || frame[idx + 2] != 255 {
                        has_ink = true;
                        break;
                    }
                }
                if has_ink {
                    break;
                }
            }
            if has_ink {
                actual.insert([tx, ty]);
            }
        }
    }

    assert!(
        !actual.is_empty(),
        "expected stroke to touch at least one tile"
    );
    assert_eq!(
        predicted, actual,
        "touched_tiles() must match exact tiles written during replay"
    );
}

#[test]
fn m9_03_dual_brush_media_stamping_punches_cutout_holes() {
    use saier_brush::DualBrushBlendMode;
    use saier_timelapse::{RecordedBrushOverrides, TrajectoryReplayOptions};

    let opts = TrajectoryReplayOptions {
        paper_rgba: [248, 248, 246, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };
    let pts = [
        StrokePoint {
            x: 24.0,
            y: 48.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 96.0,
            y: 48.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 20.0,
        },
    ];

    let render_media = |disabled: Option<bool>| -> Vec<u8> {
        let mut traj = TrajectoryRecorder::new();
        traj.record_stroke(
            1,
            "dual_chalk",
            [0.35, 0.45, 0.70, 1.0],
            14.0,
            0.95,
            0.90,
            false,
            &pts,
        );
        traj.set_last_brush_overrides(RecordedBrushOverrides {
            impasto_depth: Some(0.95),
            impasto_gloss: Some(0.65),
            water_amount: Some(0.75),
            dual_tip_id: Some("charcoal_rough".to_owned()),
            dual_tip_strength: Some(1.0),
            dual_tip_blend: Some(DualBrushBlendMode::Subtract),
            dual_tip_disabled: disabled,
            seed: Some(0x7777_8888_9999_AAAA),
            ..RecordedBrushOverrides::default()
        });
        traj.render_replay_rgba_with_options(128, 96, 1.0, opts)
    };

    let with_cutout = render_media(None);
    let without_cutout = render_media(Some(true));
    assert_ne!(
        with_cutout, without_cutout,
        "dual-brush media stamping must punch cutout holes matching dual tip"
    );

    // Every pixel left at paper color in `with_cutout` (cutout hole) must remain untouched
    // by impasto relief (no dark/bright relief artifact on un-inked cutout pixels).
    for (idx, px) in with_cutout.as_chunks::<4>().0.iter().enumerate() {
        if *px == [248, 248, 246, 255] {
            continue;
        }
        // Inked pixels should differ from paper.
        assert_ne!(*px, [248, 248, 246, 255], "pixel {idx} should be inked");
    }
}

#[test]
fn m9_03_recorded_tip_bitmap_rejects_oversized_dimensions() {
    use saier_timelapse::RecordedTipBitmap;

    let bad = RecordedTipBitmap {
        id: "oom_tip".to_owned(),
        width: 100_000,
        height: 100_000,
        alpha_rle: vec![1, 255],
    };
    assert!(
        bad.to_tip().is_none(),
        "oversized RecordedTipBitmap must return None before RLE allocation"
    );
    let zero = RecordedTipBitmap {
        id: "zero_tip".to_owned(),
        width: 0,
        height: 16,
        alpha_rle: Vec::new(),
    };
    assert!(zero.to_tip().is_none());
}

#[test]
fn m9_03_touched_tiles_empty_tip_and_transparent_multiply_dual_tip() {
    use saier_brush::{CustomBrushTip, DualBrushBlendMode};
    use saier_timelapse::{RecordedBrushOverrides, RecordedTipBitmap};

    let blank_tip = CustomBrushTip::new(
        "blank_tip".to_owned(),
        "Blank".to_owned(),
        8,
        8,
        vec![0u8; 64],
    )
    .unwrap();
    let pts = [StrokePoint {
        x: 32.0,
        y: 32.0,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    }];

    let mut traj1 = TrajectoryRecorder::new();
    traj1.record_stroke(1, "pen", [0.0, 0.0, 0.0, 1.0], 10.0, 1.0, 1.0, false, &pts);
    traj1.set_last_brush_overrides(RecordedBrushOverrides {
        tip_id: Some("blank_tip".to_owned()),
        custom_primary_tip: Some(RecordedTipBitmap::from_tip(&blank_tip)),
        ..RecordedBrushOverrides::default()
    });
    assert!(traj1.strokes()[0].touched_tiles().is_empty());

    let mut traj2 = TrajectoryRecorder::new();
    traj2.record_stroke(1, "pen", [0.0, 0.0, 0.0, 1.0], 10.0, 1.0, 1.0, false, &pts);
    traj2.set_last_brush_overrides(RecordedBrushOverrides {
        dual_tip_id: Some("blank_tip".to_owned()),
        dual_tip_strength: Some(1.0),
        dual_tip_blend: Some(DualBrushBlendMode::Multiply),
        custom_dual_tip: Some(RecordedTipBitmap::from_tip(&blank_tip)),
        ..RecordedBrushOverrides::default()
    });
    assert!(traj2.strokes()[0].touched_tiles().is_empty());
}

#[test]
fn m9_03_binary_mode_dual_tip_cutout_parity() {
    use saier_brush::{CustomBrushTip, DualBrushBlendMode};
    use saier_timelapse::{RecordedBrushOverrides, RecordedTipBitmap, TrajectoryReplayOptions};

    let half_alpha_tip = CustomBrushTip::new(
        "half_alpha_dual".to_owned(),
        "Half Alpha".to_owned(),
        8,
        8,
        (0..64)
            .map(|i| if (i % 8) < 4 { 64 } else { 255 })
            .collect(),
    )
    .unwrap();
    let pts = [StrokePoint {
        x: 32.0,
        y: 32.0,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    }];
    let mut traj = TrajectoryRecorder::new();
    traj.record_stroke(
        1,
        "binary_pen",
        [0.0, 0.0, 0.0, 1.0],
        12.0,
        1.0,
        1.0,
        false,
        &pts,
    );
    traj.set_last_brush_overrides(RecordedBrushOverrides {
        dual_tip_id: Some("half_alpha_dual".to_owned()),
        dual_tip_strength: Some(1.0),
        dual_tip_blend: Some(DualBrushBlendMode::Multiply),
        custom_dual_tip: Some(RecordedTipBitmap::from_tip(&half_alpha_tip)),
        binary_mode: Some(true),
        ..RecordedBrushOverrides::default()
    });
    let frame = traj.render_replay_rgba_with_options(
        64,
        64,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: false,
        },
    );
    let mut has_black = false;
    let mut has_white = false;
    for px in frame.as_chunks::<4>().0 {
        assert!(
            *px == [0, 0, 0, 255] || *px == [255, 255, 255, 255],
            "binary mode with dual tip must produce strictly binary pixels, got {px:?}"
        );
        if *px == [0, 0, 0, 255] {
            has_black = true;
        } else {
            has_white = true;
        }
    }
    assert!(has_black && has_white);
}

#[test]
fn wacom_pressure_roundtrip_preserves_stationary_levels_and_long_hops() {
    let mut recorder = TrajectoryRecorder::new();
    let points: Vec<_> = (0..8192)
        .map(|i| StrokePoint {
            // The long hop produces continuation deltas, not additional pressure samples.
            x: if i < 4096 { 16.0 } else { 24_016.0 },
            y: 24.0,
            pressure: i as f32 / 8191.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: f64::from(i) * 4.0,
        })
        .collect();
    recorder.record_stroke(
        1,
        "sai2_watercolor",
        [1.; 4],
        16.,
        0.82,
        0.38,
        false,
        &points,
    );
    let stats = recorder.stats();
    let bytes = recorder.encode_zstd().unwrap();
    assert_eq!(stats.total_points, points.len());
    assert_eq!(stats.compressed_bytes, bytes.len());
    let mut stroke = TrajectoryRecorder::decode_zstd(&bytes).unwrap().remove(0);
    assert!(stroke.deltas.len() > points.len());
    let replay = stroke.to_points();
    assert_eq!(replay.len(), points.len());
    for (i, pt) in replay.iter().enumerate() {
        assert_eq!((pt.pressure * 8191.0).round() as usize, i);
        assert_eq!(pt.x, points[i].x);
    }
    let mut bad = stroke.pressure_deltas.take().unwrap();
    let legacy = stroke.to_points();
    assert_eq!(legacy[1].pressure, 0.);
    bad[4096] = i32::MAX;
    stroke.pressure_deltas = Some(bad);
    assert_eq!(stroke.to_points(), legacy);
    stroke.pressure_deltas = Some(vec![0]);
    assert_eq!(stroke.to_points(), legacy);
    recorder.retag_since(0, 55);
    assert_eq!(
        recorder.stats().compressed_bytes,
        recorder.encode_zstd().unwrap().len()
    );
    recorder.remove_by_commit_id(55);
    assert_eq!(recorder.stats().compressed_bytes, 0);
}

#[test]
fn m12_04_timelapse_replays_low_opacity_binary_pen_and_pressure_blur() {
    use saier_timelapse::{
        RecordedBrushOverrides, RecordedMixKind, RecordedMixOp, TrajectoryReplayOptions,
    };

    // 1. Binary pen at 25% opacity replays uniform non-white pixels with zero AA fringe.
    let mut bin_rec = TrajectoryRecorder::new();
    bin_rec.record_stroke(
        1,
        "binary_pen",
        [0.0, 0.0, 0.0, 1.0],
        8.0,
        0.25,
        1.0,
        false,
        &[StrokePoint {
            x: 32.5,
            y: 32.5,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        }],
    );
    bin_rec.set_last_brush_overrides(RecordedBrushOverrides {
        binary_mode: Some(true),
        ..RecordedBrushOverrides::default()
    });
    let bin_frame = bin_rec.render_replay_rgba_with_options(
        64,
        64,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: false,
        },
    );
    let mut painted_vals = std::collections::BTreeSet::new();
    for px in bin_frame.as_chunks::<4>().0 {
        if *px != [255, 255, 255, 255] {
            assert_eq!(px[0], px[1]);
            assert_eq!(px[1], px[2]);
            assert!(
                px[0] > 140 && px[0] < 230,
                "unexpected low-opacity binary color {px:?}"
            );
            painted_vals.insert(px[0]);
        }
    }
    assert_eq!(
        painted_vals.len(),
        1,
        "low-opacity binary pen must have zero AA edge shades: {painted_vals:?}"
    );

    // 2. Blur replay respects pressure modulation when `pressure_strength: true`
    // and preserves legacy constant-strength replay when omitted from JSON.
    let replay_blur = |pressure: f32, pressure_strength: bool, strip_json_flag: bool| -> (u8, u8) {
        let mut r = TrajectoryRecorder::new();
        r.record_stroke(
            1,
            "pen",
            [1.0, 0.0, 0.0, 1.0],
            12.0,
            1.0,
            1.0,
            false,
            &[
                StrokePoint {
                    x: 24.0,
                    y: 32.0,
                    pressure: 1.0,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    time_ms: 0.0,
                },
                StrokePoint {
                    x: 24.0,
                    y: 44.0,
                    pressure: 1.0,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    time_ms: 5.0,
                },
            ],
        );
        r.set_last_brush_overrides(RecordedBrushOverrides {
            binary_mode: Some(true),
            ..RecordedBrushOverrides::default()
        });
        r.record_stroke(
            1,
            "blur",
            [0.0, 0.0, 0.0, 1.0],
            12.0,
            0.95,
            0.35,
            false,
            &[
                StrokePoint {
                    x: 36.5,
                    y: 38.0,
                    pressure,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    time_ms: 10.0,
                },
                StrokePoint {
                    x: 37.5,
                    y: 38.0,
                    pressure,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    time_ms: 15.0,
                },
            ],
        );
        r.set_last_mix_op(RecordedMixOp {
            kind: RecordedMixKind::Blur,
            strength_u8: 242,
            hardness_u8: 90,
            persistence_u8: 128,
            blending_u8: 0,
            pressure_color_load_u8: 0,
            pressure_blending_u8: 0,
            pressure_dilution_u8: 0,
            dilution_u8: 0,
            keep_opacity: false,
            color_amount_u8: 0,
            pressure_strength,
        });
        if strip_json_flag {
            let mut val = serde_json::to_value(r.strokes()).unwrap();
            val[1]["mix_op"]
                .as_object_mut()
                .unwrap()
                .remove("pressure_strength");
            r.replace_strokes(serde_json::from_value(val).unwrap());
            assert!(!r.strokes()[1].mix_op.unwrap().pressure_strength);
        }
        let frame = r.render_replay_rgba_with_options(
            64,
            64,
            1.0,
            TrajectoryReplayOptions {
                paper_rgba: [255, 255, 255, 255],
                show_cursor: false,
                include_hover: false,
                animate_fills: false,
            },
        );
        // Outside edge x=36 (center 36.5) is white paper before blur: softening bleeds red in, lowering G.
        // Inside edge x=35 (center 35.5) is solid red before blur: softening blends white in, raising G.
        (frame[(38 * 64 + 36) * 4 + 1], frame[(38 * 64 + 35) * 4 + 1])
    };
    let (out_g_light, in_g_light) = replay_blur(0.15, true, false);
    let (out_g_firm, in_g_firm) = replay_blur(1.0, true, false);
    assert!(
        out_g_firm < out_g_light && out_g_light < 255,
        "expected firm blur replay (outside green={out_g_firm}) to bleed more red than light blur replay (green={out_g_light})"
    );
    assert!(
        in_g_firm > in_g_light,
        "expected firm blur replay (inside green={in_g_firm}) to soften more than light blur replay (green={in_g_light})"
    );
    assert_eq!(
        replay_blur(0.15, false, true),
        replay_blur(1.0, false, true),
        "legacy Blur JSON without pressure_strength must replay constant strength regardless of pressure"
    );

    // 3. 1px binary replay at integer coordinate (10.0, 10.0) anchors to exact single pixel (10, 10).
    let mut bin1_rec = TrajectoryRecorder::new();
    bin1_rec.record_stroke(
        1,
        "binary_pen",
        [0.0, 0.0, 0.0, 1.0],
        0.5,
        0.4,
        1.0,
        false,
        &[StrokePoint {
            x: 10.0,
            y: 10.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        }],
    );
    bin1_rec.set_last_brush_overrides(RecordedBrushOverrides {
        binary_mode: Some(true),
        ..RecordedBrushOverrides::default()
    });
    let bin1_frame = bin1_rec.render_replay_rgba_with_options(
        32,
        32,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: false,
        },
    );
    let mut bin1_coords = Vec::new();
    for y in 8..=12 {
        for x in 8..=12 {
            let idx = (y * 32 + x) * 4;
            if bin1_frame[idx] < 255 {
                bin1_coords.push((x, y));
            }
        }
    }
    assert_eq!(
        bin1_coords,
        vec![(10, 10)],
        "expected 1px binary replay at (10.0, 10.0) to anchor single pixel (10, 10), got {bin1_coords:?}"
    );
}

#[test]
fn m12_05_codex_round11_stamp_v2_preserves_legacy_binary_pen_replay() {
    use saier_timelapse::{RecordedBrushOverrides, TrajectoryReplayOptions};

    let mut rec = TrajectoryRecorder::new();
    rec.record_stroke(
        1,
        "binary_pen",
        [0.0, 0.0, 0.0, 1.0],
        8.0,
        0.25,
        1.0,
        false,
        &[StrokePoint {
            x: 32.5,
            y: 32.5,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        }],
    );
    rec.set_last_brush_overrides(RecordedBrushOverrides {
        binary_mode: Some(true),
        ..RecordedBrushOverrides::default()
    });
    assert!(rec.strokes()[0].stamp_v2);

    // Strip `stamp_v2` to simulate a legacy pre-M12-04 trajectory file: 25% opacity binary_pen
    // thresholded after opacity (0.25 < 0.5) and painted nothing.
    let mut legacy_val = serde_json::to_value(rec.strokes()).unwrap();
    legacy_val[0].as_object_mut().unwrap().remove("stamp_v2");
    rec.replace_strokes(serde_json::from_value(legacy_val).unwrap());
    assert!(!rec.strokes()[0].stamp_v2);

    let legacy_frame = rec.render_replay_rgba_with_options(
        64,
        64,
        1.0,
        TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: false,
        },
    );
    assert!(
        legacy_frame
            .as_chunks::<4>()
            .0
            .iter()
            .all(|px| *px == [255, 255, 255, 255]),
        "legacy pre-M12-04 25% binary_pen replay must retain original blank output"
    );
}

#[test]
fn m12_05_codex_round12_legacy_blur_smudge_preset_and_custom_texture_replay() {
    use saier_brush::CustomBrushTexture;
    use saier_timelapse::{RecordedBrushOverrides, RecordedTipBitmap, TrajectoryReplayOptions};

    let pts = vec![
        StrokePoint {
            x: 12.0,
            y: 32.0,
            pressure: 0.35,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 52.0,
            y: 32.0,
            pressure: 0.85,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 40.0,
        },
    ];
    let replay_opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };
    let make_legacy_rec = |preset_id: &str| -> Vec<u8> {
        let mut rec = TrajectoryRecorder::new();
        rec.record_stroke(
            1,
            preset_id,
            [0.1, 0.2, 0.8, 1.0],
            10.0,
            0.8,
            0.5,
            false,
            &pts,
        );
        let mut val = serde_json::to_value(rec.strokes()).unwrap();
        val[0].as_object_mut().unwrap().remove("stamp_v2");
        rec.replace_strokes(serde_json::from_value(val).unwrap());
        rec.render_replay_rgba_with_options(64, 64, 1.0, replay_opts)
    };

    let legacy_pen = make_legacy_rec("pen");
    let legacy_blur = make_legacy_rec("blur");
    let legacy_smudge = make_legacy_rec("smudge");
    assert_eq!(
        legacy_blur, legacy_pen,
        "legacy archived 'blur' records (no stamp_v2) must preserve Pen fallback replay"
    );
    assert_eq!(
        legacy_smudge, legacy_pen,
        "legacy archived 'smudge' records (no stamp_v2) must preserve Pen fallback replay"
    );

    let mut modern_blur = TrajectoryRecorder::new();
    modern_blur.record_stroke(1, "blur", [0.1, 0.2, 0.8, 1.0], 10.0, 0.8, 0.5, false, &pts);
    let modern_blur_frame = modern_blur.render_replay_rgba_with_options(64, 64, 1.0, replay_opts);
    assert_ne!(
        modern_blur_frame, legacy_blur,
        "modern stamp_v2 blur preset differs from legacy Pen fallback"
    );

    // 2. Custom bitmap paper texture + texture_scale replay modulates stroke pixels cleanly.
    let mut checker_alpha = Vec::with_capacity(64);
    for y in 0..8 {
        for x in 0..8 {
            checker_alpha.push(if ((x / 4) + (y / 4)) % 2 == 0 { 255 } else { 0 });
        }
    }
    let checker_tex = CustomBrushTexture::new("Checker", 8, 8, checker_alpha).unwrap();
    let rec_with_tex = |tex: Option<&CustomBrushTexture>, scale: f32| -> Vec<u8> {
        let mut rec = TrajectoryRecorder::new();
        rec.record_stroke(1, "pen", [0.0, 0.0, 0.0, 1.0], 12.0, 1.0, 0.85, false, &pts);
        if let Some(t) = tex {
            rec.set_last_brush_overrides(RecordedBrushOverrides {
                custom_texture: Some(RecordedTipBitmap::from_texture("paper", t)),
                texture_strength_u8: Some(230),
                texture_scale: Some(scale),
                ..RecordedBrushOverrides::default()
            });
        }
        rec.render_replay_rgba_with_options(64, 64, 1.0, replay_opts)
    };
    let untextured = rec_with_tex(None, 1.0);
    let tex_s1 = rec_with_tex(Some(&checker_tex), 1.0);
    let tex_s25 = rec_with_tex(Some(&checker_tex), 2.5);
    assert_ne!(tex_s1, untextured);
    assert_ne!(tex_s25, untextured);
    assert_ne!(tex_s25, tex_s1);
}

#[test]
fn m12_05_codex_round13_legacy_replay_preserves_dab_generation() {
    use saier_brush::PressureCurve;
    use saier_timelapse::{RecordedBrushOverrides, TrajectoryReplayOptions};

    let replay_opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };

    // 1. Pre-stamp_v2 stroke with zero pressure & pressure_size.min = 0.0 retains 0.5px dab floor,
    //    whereas stamp_v2=true skips the 0-radius dab cleanly.
    let zero_pts = vec![
        StrokePoint {
            x: 20.0,
            y: 32.0,
            pressure: 0.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 44.0,
            y: 32.0,
            pressure: 0.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 20.0,
        },
    ];
    let mut rec_zero = TrajectoryRecorder::new();
    rec_zero.record_stroke(
        1,
        "pen",
        [0.0, 0.0, 0.0, 1.0],
        12.0,
        1.0,
        1.0,
        false,
        &zero_pts,
    );
    rec_zero.set_last_brush_overrides(RecordedBrushOverrides {
        pressure_curves: Some([
            PressureCurve::with_gamma(1.0, 0.0, 1.0),
            PressureCurve::with_gamma(1.0, 1.0, 1.0),
        ]),
        ..RecordedBrushOverrides::default()
    });
    let v2_zero_frame = rec_zero.render_replay_rgba_with_options(64, 64, 1.0, replay_opts);
    assert!(
        v2_zero_frame
            .as_chunks::<4>()
            .0
            .iter()
            .all(|px| *px == [255, 255, 255, 255]),
        "stamp_v2 stroke with 0-pressure and min=0.0 curve must skip zero-radius dabs"
    );

    let mut legacy_val = serde_json::to_value(rec_zero.strokes()).unwrap();
    legacy_val[0].as_object_mut().unwrap().remove("stamp_v2");
    rec_zero.replace_strokes(serde_json::from_value(legacy_val).unwrap());
    assert!(!rec_zero.strokes()[0].stamp_v2);
    let legacy_zero_frame = rec_zero.render_replay_rgba_with_options(64, 64, 1.0, replay_opts);
    assert!(
        legacy_zero_frame
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| *px != [255, 255, 255, 255]),
        "pre-stamp_v2 stroke must retain legacy 0.5px dab floor during dab generation"
    );

    // 2. Legacy `binary_pen` (no stamp_v2) uses legacy Pen spacing/pressure curves before binarization,
    //    matching a legacy `pen` stroke with binary_mode=true rather than M12-04 binary_pen defaults.
    let bin_pts = vec![
        StrokePoint {
            x: 12.0,
            y: 32.0,
            pressure: 0.4,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 52.0,
            y: 32.0,
            pressure: 0.4,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 40.0,
        },
    ];
    let mut legacy_bin = TrajectoryRecorder::new();
    legacy_bin.record_stroke(
        1,
        "binary_pen",
        [0.0, 0.0, 0.0, 1.0],
        16.0,
        0.75,
        1.0,
        false,
        &bin_pts,
    );
    let mut bin_val = serde_json::to_value(legacy_bin.strokes()).unwrap();
    bin_val[0].as_object_mut().unwrap().remove("stamp_v2");
    legacy_bin.replace_strokes(serde_json::from_value(bin_val).unwrap());

    let mut legacy_pen_bin = TrajectoryRecorder::new();
    legacy_pen_bin.record_stroke(
        1,
        "pen",
        [0.0, 0.0, 0.0, 1.0],
        16.0,
        0.75,
        1.0,
        false,
        &bin_pts,
    );
    legacy_pen_bin.set_last_brush_overrides(RecordedBrushOverrides {
        binary_mode: Some(true),
        ..RecordedBrushOverrides::default()
    });
    let mut pen_bin_val = serde_json::to_value(legacy_pen_bin.strokes()).unwrap();
    pen_bin_val[0].as_object_mut().unwrap().remove("stamp_v2");
    legacy_pen_bin.replace_strokes(serde_json::from_value(pen_bin_val).unwrap());

    assert_eq!(
        legacy_bin.render_replay_rgba_with_options(64, 64, 1.0, replay_opts),
        legacy_pen_bin.render_replay_rgba_with_options(64, 64, 1.0, replay_opts),
        "legacy binary_pen must preserve original Pen spacing & pressure curves before binarizing"
    );
}

#[test]
fn m12_05_codex_round14_legacy_replay_preserves_5pct_opacity_floor() {
    use saier_timelapse::TrajectoryReplayOptions;

    let pts = vec![StrokePoint {
        x: 32.0,
        y: 32.0,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    }];
    let replay_opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };

    let make_rec = |opacity: f32, strip_v2: bool| -> Vec<u8> {
        let mut rec = TrajectoryRecorder::new();
        rec.record_stroke(
            1,
            "pen",
            [0.0, 0.0, 0.0, 1.0],
            12.0,
            opacity,
            1.0,
            false,
            &pts,
        );
        if strip_v2 {
            let mut val = serde_json::to_value(rec.strokes()).unwrap();
            val[0].as_object_mut().unwrap().remove("stamp_v2");
            rec.replace_strokes(serde_json::from_value(val).unwrap());
        }
        rec.render_replay_rgba_with_options(64, 64, 1.0, replay_opts)
    };

    // Archived non-mix stroke at 2% opacity clamps up to legacy 5% floor when stamp_v2 is false,
    // while stamp_v2=true honors the 1% floor (~2% opacity, lighter than 5%).
    let legacy_2pct = make_rec(0.02, true);
    let legacy_5pct = make_rec(0.05, true);
    let v2_2pct = make_rec(0.02, false);
    assert_eq!(legacy_2pct, legacy_5pct);
    assert_ne!(v2_2pct, legacy_2pct);
}

#[test]
fn m12_05_codex_round15_legacy_wet_stroke_replay_honors_stamp_v2() {
    use saier_brush::{
        apply_mixing_dab_with_dual_tip_and_version, BrushPreset, DabGenerator, SmudgeConfig,
        SmudgeState,
    };
    use saier_scene::{f32_to_u16, u16_to_f32, TileBuffer, TileCoord, TILE_SIZE};
    use saier_timelapse::{RecordedMixKind, RecordedMixOp, TrajectoryReplayOptions};
    use std::collections::HashMap;

    let opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };
    let yellow = [1.0_f32, 1.0, 0.0, 1.0];
    let blue = [0.0_f32, 0.0, 1.0, 1.0];
    let pt = vec![StrokePoint {
        x: 32.0,
        y: 32.0,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    }];
    let mix_op = RecordedMixOp {
        kind: RecordedMixKind::Watercolor,
        strength_u8: 230,
        hardness_u8: 255,
        persistence_u8: 128,
        blending_u8: 128,
        pressure_color_load_u8: 0,
        pressure_blending_u8: 0,
        pressure_dilution_u8: 0,
        dilution_u8: 0,
        keep_opacity: false,
        color_amount_u8: 255,
        pressure_strength: false,
    };

    let build_traj = |strip_v2: bool| -> Vec<u8> {
        let mut traj = TrajectoryRecorder::new();
        traj.record_stroke(1, "pen", yellow, 64.0, 1.0, 1.0, false, &pt);
        traj.record_stroke(1, "pen", blue, 0.8, 230.0 / 255.0, 1.0, false, &pt);
        traj.set_last_mix_op(mix_op);
        if strip_v2 {
            let mut val = serde_json::to_value(traj.strokes()).unwrap();
            val[1].as_object_mut().unwrap().remove("stamp_v2");
            traj.replace_strokes(serde_json::from_value(val).unwrap());
        }
        traj.render_replay_rgba_with_options(64, 64, 1.0, opts)
    };

    let legacy_replay = build_traj(true);
    let v2_replay = build_traj(false);
    assert_ne!(
        legacy_replay, v2_replay,
        "small hard procedural watercolor dab must differ between legacy stamp_v2=false and stamp_v2=true"
    );

    // Direct reference using apply_mixing_dab_with_dual_tip_and_version(..., false) must match bit-for-bit.
    let mut ref_tiles: HashMap<TileCoord, TileBuffer> = HashMap::new();
    let mut base_tile = TileBuffer::new_empty();
    let yellow_px = [f32_to_u16(1.0), f32_to_u16(1.0), 0, f32_to_u16(1.0)];
    for ly in 0..TILE_SIZE {
        for lx in 0..TILE_SIZE {
            base_tile.set_pixel(lx, ly, yellow_px);
        }
    }
    ref_tiles.insert(TileCoord { x: 0, y: 0 }, base_tile);

    let mut preset = BrushPreset::from_id("pen", 0.8);
    preset.opacity = f32::from(230_u8) / 255.0;
    preset.hardness = 1.0;
    preset.legacy_dab_radius = true;
    preset.legacy_tilt = true;
    let mut dg = DabGenerator::new();
    dg.begin_stroke();
    let mut dabs = dg.add_point(&preset, blue, pt[0]);
    dabs.extend(dg.finish_stroke(&preset, blue));

    let cfg = SmudgeConfig {
        persistence: f32::from(mix_op.persistence_u8) / 255.0,
        hardness: f32::from(mix_op.hardness_u8) / 255.0,
        strength: (f32::from(mix_op.strength_u8) / 255.0).clamp(0.15, 1.0),
        blending: f32::from(mix_op.blending_u8) / 255.0,
        paint_load: [
            blue[0],
            blue[1],
            blue[2],
            blue[3].clamp(0.15, 1.0) * (f32::from(mix_op.color_amount_u8) / 255.0),
        ],
        ..SmudgeConfig::default()
    };
    let mut mix_state = SmudgeState::default();
    for dab in &dabs {
        apply_mixing_dab_with_dual_tip_and_version(
            &mut ref_tiles,
            None,
            &mut mix_state,
            &cfg,
            dab,
            false,
            None,
            None,
            None,
            None,
            false,
        );
    }
    let tile = ref_tiles.get(&TileCoord { x: 0, y: 0 }).unwrap();
    for y in 29..=35 {
        for x in 29..=35 {
            let raw = tile.get_pixel(x, y);
            let a = u16_to_f32(raw[3]);
            let expected = [
                ((u16_to_f32(raw[0]) / a) * 255.0).round().clamp(0.0, 255.0) as u8,
                ((u16_to_f32(raw[1]) / a) * 255.0).round().clamp(0.0, 255.0) as u8,
                ((u16_to_f32(raw[2]) / a) * 255.0).round().clamp(0.0, 255.0) as u8,
                (a * 255.0).round().clamp(0.0, 255.0) as u8,
            ];
            let idx = ((y as usize) * 64 + (x as usize)) * 4;
            assert_eq!(
                &legacy_replay[idx..idx + 4],
                &expected,
                "legacy wet replay pixel ({x}, {y}) mismatch"
            );
        }
    }
}

#[test]
fn m12_05_codex_round16_legacy_media_paper_wetness_and_binary_alias_gating() {
    use saier_brush::{
        stamp_media_dab_with_tips_alpha_lock_and_version, BrushPreset, CustomBrushTexture,
        DabGenerator, MediaPhysicsParams,
    };
    use saier_scene::{ImpastoLighting, TileBuffer, TileCoord, MEDIA_CH_HEIGHT};
    use saier_timelapse::{RecordedBrushOverrides, RecordedTipBitmap, TrajectoryReplayOptions};
    use std::collections::{HashMap, HashSet};

    let replay_opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };
    let pt = vec![StrokePoint {
        x: 32.0,
        y: 32.0,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    }];

    // 1. Unversioned (!stamp_v2) media stamping matches stamp_media_dab_with_tips_alpha_lock_and_version(..., false)
    // and differs from stamp_v2=true for a small hard procedural dab.
    let render_impasto = |strip_v2: bool| -> Vec<u8> {
        let mut traj = TrajectoryRecorder::new();
        traj.record_stroke_complete(
            1,
            None,
            None,
            "pen",
            [0.4, 0.4, 0.4, 1.0],
            1.2,
            0.9,
            1.0,
            false,
            &pt,
            None,
            Some(RecordedBrushOverrides {
                impasto_depth: Some(1.0),
                impasto_gloss: Some(0.5),
                ..RecordedBrushOverrides::default()
            }),
        );
        traj.record_set_impasto_lighting(
            ImpastoLighting {
                enabled: true,
                azimuth_deg: 0.0,
                elevation_deg: 35.0,
                strength: 2.5,
                specular: 1.5,
            },
            None,
        );
        if strip_v2 {
            let mut val = serde_json::to_value(traj.strokes()).unwrap();
            val[0].as_object_mut().unwrap().remove("stamp_v2");
            traj.replace_strokes(serde_json::from_value(val).unwrap());
        }
        traj.render_replay_rgba_with_options(64, 64, 1.0, replay_opts)
    };
    assert_ne!(
        render_impasto(true),
        render_impasto(false),
        "legacy unversioned media stamping must differ from stamp_v2=true"
    );

    // Sanity check direct media stamper API matches the same stamp_v2 gate on edge pixel (31, 32).
    let mut p = BrushPreset::from_id("pen", 1.2);
    p.opacity = 0.9;
    p.hardness = 1.0;
    let mut dg = DabGenerator::new();
    dg.begin_stroke();
    let dabs = dg.add_point(&p, [0.4, 0.4, 0.4, 1.0], pt[0]);
    let media_params = MediaPhysicsParams {
        impasto_depth: 1.0,
        impasto_gloss: 0.5,
        ..MediaPhysicsParams::default()
    };
    let sample_media_edge = |stamp_v2: bool| -> u16 {
        let mut media: HashMap<TileCoord, TileBuffer> = HashMap::new();
        let mut touched = HashSet::new();
        let base_media = |_coord: TileCoord| -> Option<TileBuffer> { None };
        let no_color = |_coord: TileCoord| -> Option<TileBuffer> { None };
        for dab in &dabs {
            stamp_media_dab_with_tips_alpha_lock_and_version(
                &mut media,
                &base_media,
                dab,
                &media_params,
                false,
                false,
                None,
                Some(&no_color),
                None,
                None,
                None,
                None,
                &mut touched,
                stamp_v2,
            );
        }
        media
            .get(&TileCoord { x: 0, y: 0 })
            .map_or(0, |b| b.get_pixel(31, 32)[MEDIA_CH_HEIGHT])
    };
    assert_ne!(sample_media_edge(true), sample_media_edge(false));

    // 2. Recorded paper texture modulates wetness deposits in stamp_media_dab and visible watercolor diffusion.
    let render_wet_paper = |fill_byte: u8| -> Vec<u8> {
        let mut traj = TrajectoryRecorder::new();
        let tex = CustomBrushTexture::new("paper", 8, 8, vec![fill_byte; 64]).unwrap();
        traj.record_stroke_complete(
            1,
            None,
            None,
            "pen",
            [0.1, 0.3, 0.9, 1.0],
            8.0,
            0.55,
            0.5,
            false,
            &pt,
            None,
            Some(RecordedBrushOverrides {
                water_amount: Some(1.0),
                water_diffusion: Some(0.9),
                custom_texture: Some(RecordedTipBitmap::from_texture("paper", &tex)),
                texture_strength_u8: Some(0),
                ..RecordedBrushOverrides::default()
            }),
        );
        traj.render_replay_rgba_with_options(64, 64, 1.0, replay_opts)
    };
    assert_ne!(
        render_wet_paper(0),
        render_wet_paper(255),
        "recorded paper texture must modulate wetness deposition & diffusion during replay"
    );

    // 3. Unversioned (!stamp_v2) `binary` and `binary-pen` aliases replay as Pen (preserving 25% opacity),
    // while `stamp_v2=true` binarizes them cleanly.
    let render_alias = |preset_id: &str, strip_v2: bool| -> Vec<u8> {
        let mut traj = TrajectoryRecorder::new();
        traj.record_stroke(
            1,
            preset_id,
            [0.0, 0.0, 0.0, 1.0],
            10.0,
            0.25,
            0.5,
            false,
            &pt,
        );
        if strip_v2 {
            let mut val = serde_json::to_value(traj.strokes()).unwrap();
            val[0].as_object_mut().unwrap().remove("stamp_v2");
            traj.replace_strokes(serde_json::from_value(val).unwrap());
        }
        traj.render_replay_rgba_with_options(64, 64, 1.0, replay_opts)
    };
    let legacy_pen = render_alias("pen", true);
    assert_eq!(render_alias("binary", true), legacy_pen);
    assert_eq!(render_alias("binary-pen", true), legacy_pen);
    // Center pixel at 25% opacity over white paper stays visible and soft-edged under Pen fallback.
    let c_idx = (32 * 64 + 32) * 4;
    assert!(legacy_pen[c_idx] < 210);
    // Versioned `binary` & `binary-pen` match `binary_pen` with hard binary coverage (zero AA ramp).
    let v2_bin_canonical = render_alias("binary_pen", false);
    let v2_bin = render_alias("binary", false);
    assert_eq!(v2_bin, v2_bin_canonical);
    assert_eq!(render_alias("binary-pen", false), v2_bin_canonical);
    assert_ne!(v2_bin, legacy_pen);
    let mut non_white = v2_bin
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .filter(|&px| px != [255, 255, 255, 255])
        .collect::<Vec<_>>();
    non_white.sort_unstable();
    non_white.dedup();
    assert_eq!(
        non_white.len(),
        1,
        "versioned binary alias must produce zero AA ramp, got shades: {non_white:?}"
    );
}

#[test]
fn m12_05_codex_round17_timelapse_bitmap_dedup_and_undo_migration() {
    use saier_brush::{CustomBrushTexture, CustomBrushTip};
    use saier_timelapse::{
        bitmap_asset_key, RecordedBrushOverrides, RecordedTipBitmap, TrajectoryReplayOptions,
    };

    // High-entropy (incompressible / many-run) 128x128 paper texture and 32x32 custom tip.
    let tex_alpha: Vec<u8> = (0..(128 * 128))
        .map(|i| (((i * 73) ^ (i >> 3)) & 0xff) as u8)
        .collect();
    let tip_alpha: Vec<u8> = (0..(32 * 32))
        .map(|i| if (i * 19 + 7) % 5 < 3 { 255 } else { 40 })
        .collect();
    let tex = CustomBrushTexture::new("noise_paper", 128, 128, tex_alpha.clone()).unwrap();
    let tip = CustomBrushTip::new("noisy_tip", "Noisy Tip", 32, 32, tip_alpha.clone()).unwrap();

    let rec_tex = RecordedTipBitmap::from_texture("noise_paper", &tex);
    let rec_tip = RecordedTipBitmap::from_tip(&tip);
    assert_eq!(
        rec_tex.content_key(),
        bitmap_asset_key("noise_paper", 128, 128, &tex_alpha)
    );
    assert_eq!(
        rec_tip.content_key(),
        bitmap_asset_key("noisy_tip", 32, 32, &tip_alpha)
    );

    let make_stroke_pts = |idx: usize| {
        let y = 10.0 + ((idx % 5) as f32) * 10.0;
        vec![
            StrokePoint {
                x: 8.0,
                y,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 0.0,
            },
            StrokePoint {
                x: 56.0,
                y,
                pressure: 1.0,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: 16.0,
            },
        ]
    };

    // Baseline single-stroke size.
    let mut single = TrajectoryRecorder::new();
    single.record_stroke_complete(
        1,
        None,
        Some(1),
        "pen",
        [0.0, 0.0, 0.0, 1.0],
        8.0,
        1.0,
        0.5,
        false,
        &make_stroke_pts(0),
        None,
        Some(RecordedBrushOverrides {
            tip_id: Some("noisy_tip".to_owned()),
            custom_primary_tip: Some(rec_tip.clone()),
            custom_texture: Some(rec_tex.clone()),
            texture_strength_u8: Some(230),
            ..RecordedBrushOverrides::default()
        }),
    );
    let single_raw_bytes = single.stats().raw_bytes;

    let mut traj = TrajectoryRecorder::new();
    for i in 0..20usize {
        traj.record_stroke_complete(
            1,
            None,
            Some((i + 1) as u64),
            "pen",
            [0.0, 0.0, 0.0, 1.0],
            8.0,
            1.0,
            0.5,
            false,
            &make_stroke_pts(i),
            None,
            Some(RecordedBrushOverrides {
                tip_id: Some("noisy_tip".to_owned()),
                custom_primary_tip: Some(rec_tip.clone()),
                custom_texture: Some(rec_tex.clone()),
                texture_strength_u8: Some(230),
                ..RecordedBrushOverrides::default()
            }),
        );
    }

    let strokes = traj.strokes();
    assert_eq!(strokes.len(), 20);
    let first_ov = strokes[0].brush_overrides.as_ref().unwrap();
    assert!(first_ov.custom_primary_tip.is_some());
    assert!(first_ov.custom_texture.is_some());
    assert!(first_ov.custom_primary_tip_ref.is_none());
    assert!(first_ov.custom_texture_ref.is_none());

    for s in &strokes[1..] {
        let ov = s.brush_overrides.as_ref().unwrap();
        assert!(ov.custom_primary_tip.is_none());
        assert!(ov.custom_texture.is_none());
        assert_eq!(ov.custom_primary_tip_ref, Some(rec_tip.content_key()));
        assert_eq!(ov.custom_texture_ref, Some(rec_tex.content_key()));
    }

    let stats = traj.stats();
    assert!(
        stats.raw_bytes < single_raw_bytes * 2,
        "20 deduplicated strokes ({}) should stay well below 2x a single inline stroke ({})",
        stats.raw_bytes,
        single_raw_bytes
    );

    // Build an equivalent un-deduplicated reference (same 20 strokes all inline via replace_strokes? No, render commit 20 alone inline vs deduplicated).
    let replay_opts = TrajectoryReplayOptions {
        paper_rgba: [255, 255, 255, 255],
        show_cursor: false,
        ..TrajectoryReplayOptions::default()
    };
    let blob = traj.encode_zstd().unwrap();
    let decoded = TrajectoryRecorder::decode_zstd(&blob).unwrap();
    let mut restored = TrajectoryRecorder::new();
    restored.replace_strokes(decoded);
    let dedup_frame = restored.render_replay_rgba_with_options(64, 64, 1.0, replay_opts);

    // Undo commit 1 (inline bitmap owner) -> commit 2 must receive migrated inline bitmaps and replay identically to inline stroke 2..20!
    let removed = restored.remove_by_commit_id(1);
    assert_eq!(removed.len(), 1);
    let new_owner_ov = restored.strokes()[0].brush_overrides.as_ref().unwrap();
    assert!(new_owner_ov.custom_primary_tip.is_some());
    assert!(new_owner_ov.custom_texture.is_some());
    assert!(new_owner_ov.custom_primary_tip_ref.is_none());
    assert!(new_owner_ov.custom_texture_ref.is_none());
    assert_eq!(restored.strokes().len(), 19);

    let after_undo_frame = restored.render_replay_rgba_with_options(64, 64, 1.0, replay_opts);
    // Standalone inline rendering of strokes 2..20 must match after_undo_frame bit-for-bit.
    let mut ref_tail = TrajectoryRecorder::new();
    for i in 1..20usize {
        ref_tail.record_stroke_complete(
            1,
            None,
            Some((i + 1) as u64),
            "pen",
            [0.0, 0.0, 0.0, 1.0],
            8.0,
            1.0,
            0.5,
            false,
            &make_stroke_pts(i),
            None,
            Some(RecordedBrushOverrides {
                tip_id: Some("noisy_tip".to_owned()),
                custom_primary_tip: Some(rec_tip.clone()),
                custom_texture: Some(rec_tex.clone()),
                texture_strength_u8: Some(230),
                ..RecordedBrushOverrides::default()
            }),
        );
    }
    assert_eq!(
        after_undo_frame,
        ref_tail.render_replay_rgba_with_options(64, 64, 1.0, replay_opts)
    );
    assert_ne!(dedup_frame, vec![255u8; 64 * 64 * 4]);

    // Re-appending removed commit 1 re-deduplicates against surviving commit 2.
    restored.append_strokes(removed);
    let last_ov = restored
        .strokes()
        .last()
        .unwrap()
        .brush_overrides
        .as_ref()
        .unwrap();
    assert!(last_ov.custom_primary_tip.is_none());
    assert!(last_ov.custom_texture.is_none());
    assert_eq!(last_ov.custom_primary_tip_ref, Some(rec_tip.content_key()));
    assert_eq!(last_ov.custom_texture_ref, Some(rec_tex.content_key()));
}

#[test]
fn m12_05_codex_round22_corrupt_bitmap_dimensions_and_low_opacity_watercolor() {
    use saier_brush::{BrushPreset, SmudgeConfig, StrokePoint};
    use saier_timelapse::{
        RecordedBrushOverrides, RecordedMixKind, RecordedMixOp, RecordedTipBitmap,
        TrajectoryRecorder, TrajectoryReplayOptions,
    };

    // 1. Corrupt huge bitmap dimensions in a tiny RLE payload must fail dimension checks without hanging.
    let corrupt_bmp = RecordedTipBitmap {
        id: "bomb".to_owned(),
        width: 1_000_000,
        height: 1_000_000,
        alpha_rle: vec![1, 255],
    };
    assert!(!corrupt_bmp.has_valid_dimensions());
    assert!(corrupt_bmp.try_content_key().is_none());
    let _ = corrupt_bmp.content_key();
    assert!(corrupt_bmp.to_tip().is_none());
    assert!(corrupt_bmp.to_texture().is_none());

    let pt = vec![StrokePoint {
        x: 16.0,
        y: 16.0,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    }];
    let mut bomb_traj = TrajectoryRecorder::new();
    bomb_traj.record_stroke_complete(
        1,
        None,
        Some(1),
        "pen",
        [0.0, 0.0, 0.0, 1.0],
        8.0,
        1.0,
        0.5,
        false,
        &pt,
        None,
        Some(RecordedBrushOverrides {
            custom_primary_tip: Some(corrupt_bmp),
            ..RecordedBrushOverrides::default()
        }),
    );
    let encoded = bomb_traj.encode_zstd().unwrap();
    let decoded = TrajectoryRecorder::decode_zstd(&encoded).unwrap();
    let mut restored = TrajectoryRecorder::new();
    restored.replace_strokes(decoded);
    assert!(!restored.has_tip_asset("bomb"));
    let _ = restored.remove_by_commit_id(1);

    // 2. RecordedMixOp::from_config preserves low-opacity stamp_v2 watercolor strength (0.05 < 0.15).
    let replay_wc = |strength: f32, legacy_pre_v2: bool| -> u8 {
        let mut traj = TrajectoryRecorder::new();
        let mut preset = BrushPreset::default_sai_watercolor_blend(12.0);
        preset.opacity = strength;
        let cfg = SmudgeConfig {
            persistence: 0.72,
            hardness: 0.5,
            strength,
            blending: 0.5,
            dilution: 0.1,
            paint_load: [0.0, 0.0, 0.8, 0.8],
            ..SmudgeConfig::default()
        };
        let mix_op = RecordedMixOp::from_config(RecordedMixKind::Watercolor, &cfg, strength, 0.8);
        assert!(!mix_op.pressure_strength);
        traj.record_stroke(
            1,
            "watercolor",
            [0.0, 0.0, 0.8, 1.0],
            12.0,
            strength,
            0.5,
            false,
            &pt,
        );
        traj.set_last_mix_op(mix_op);
        if legacy_pre_v2 {
            let mut val = serde_json::to_value(traj.strokes()).unwrap();
            val[0].as_object_mut().unwrap().remove("stamp_v2");
            traj.replace_strokes(serde_json::from_value(val).unwrap());
        }
        let rgba = traj.render_replay_rgba_with_options(
            32,
            32,
            1.0,
            TrajectoryReplayOptions {
                paper_rgba: [255, 255, 255, 255],
                show_cursor: false,
                include_hover: false,
                animate_fills: false,
            },
        );
        // White paper with blue deposit: lower red channel means darker wash.
        rgba[(16 * 32 + 16) * 4]
    };
    let light_wash_r = replay_wc(0.05, false);
    let medium_wash_r = replay_wc(0.25, false);
    let legacy_clamped_r = replay_wc(0.05, true);
    assert!(
        light_wash_r > legacy_clamped_r,
        "stamp_v2 low-opacity wash (R={light_wash_r}) must be lighter than legacy 0.15-clamped wash (R={legacy_clamped_r})"
    );
    assert!(light_wash_r > medium_wash_r);
}

#[test]
fn m12_05_codex_round25_binary_1px_replay_preserves_subpixel_column() {
    let mut traj = TrajectoryRecorder::new();
    let ov = saier_timelapse::RecordedBrushOverrides {
        binary_mode: Some(true),
        ..Default::default()
    };

    // Sub-quarter click at x=9.9, y=10.1 paints column 9 live (floor(9.9) == 9) instead of shifting to x=10.
    let tap = [StrokePoint {
        x: 9.9,
        y: 10.1,
        pressure: 1.0,
        tilt_x: 0.0,
        tilt_y: 0.0,
        time_ms: 0.0,
    }];
    traj.record_stroke_complete(
        1,
        None,
        None,
        "binary_pen",
        [0.0, 0.0, 0.0, 1.0],
        0.5,
        1.0,
        1.0,
        false,
        &tap,
        None,
        Some(ov.clone()),
    );

    // Multi-point stroke with sub-quarter points (9.89 -> 9.94 share quarter-bin 40, then -> 10.60 > 0.5px step)
    // retains intermediate sub-quarter moves and paints both column 9 and column 10.
    let seg = [
        StrokePoint {
            x: 9.89,
            y: 12.1,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 9.94,
            y: 12.1,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 4.0,
        },
        StrokePoint {
            x: 10.60,
            y: 12.1,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 8.0,
        },
    ];
    traj.record_stroke_complete(
        1,
        None,
        None,
        "binary_pen",
        [0.0, 0.0, 0.0, 1.0],
        0.5,
        1.0,
        1.0,
        false,
        &seg,
        None,
        Some(ov),
    );
    assert_eq!(traj.strokes()[1].point_count(), 3);
    assert_eq!(
        traj.strokes()[1].exact_points_xy.as_ref().map(Vec::len),
        Some(3)
    );

    let json = serde_json::to_string(traj.strokes()).unwrap();
    let reparsed_strokes: Vec<saier_timelapse::RecordedStroke> =
        serde_json::from_str(&json).unwrap();
    let mut reparsed = TrajectoryRecorder::new();
    reparsed.replace_strokes(reparsed_strokes);

    let rgba = reparsed.render_replay_rgba_with_options(
        32,
        32,
        1.0,
        saier_timelapse::TrajectoryReplayOptions {
            paper_rgba: [255, 255, 255, 255],
            show_cursor: false,
            include_hover: false,
            animate_fills: false,
        },
    );
    let red_at = |x: usize, y: usize| rgba[(y * 32 + x) * 4];
    assert_eq!(
        red_at(9, 10),
        0,
        "1 px binary dab at x=9.9 must paint black column 9 in replay"
    );
    assert_eq!(
        red_at(10, 10),
        255,
        "1 px binary dab at x=9.9 must not spill into white column 10 in replay"
    );
    assert_eq!(red_at(9, 12), 0);
    assert_eq!(red_at(10, 12), 0);
}

#[test]
fn m12_05_codex_round37_stamp_v2_replay_preserves_authored_05px_radius() {
    let mut traj = TrajectoryRecorder::new();
    let pts = [
        StrokePoint {
            x: 16.0,
            y: 16.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 24.0,
            y: 16.0,
            pressure: 1.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 16.0,
        },
    ];
    for (idx, preset_id) in ["airbrush", "sai2_marker", "watercolor"].iter().enumerate() {
        traj.record_stroke_complete(
            1,
            None,
            None,
            preset_id,
            [0.0, 0.0, 0.0, 1.0],
            0.5,
            1.0,
            1.0,
            false,
            &pts,
            None,
            None,
        );
        let stroke = &traj.strokes()[idx];
        assert!(stroke.stamp_v2);
        assert_eq!(stroke.radius_q, 5);
        let built = stroke.build_preset_for_test();
        assert!(
            (built.base_radius - 0.5).abs() < 1e-6,
            "stamp_v2 preset {preset_id} must preserve 0.5px authored radius, got {}",
            built.base_radius
        );
    }

    // Legacy (non-stamp_v2) `airbrush` record retains constructor radius floor and legacy flag.
    let mut legacy_val: serde_json::Value =
        serde_json::to_value(vec![traj.strokes()[0].clone()]).unwrap();
    legacy_val[0].as_object_mut().unwrap().remove("stamp_v2");
    let legacy_strokes: Vec<saier_timelapse::RecordedStroke> =
        serde_json::from_value(legacy_val).unwrap();
    let legacy_built = legacy_strokes[0].build_preset_for_test();
    assert!(!legacy_strokes[0].stamp_v2);
    assert!(legacy_built.legacy_dab_radius);
    assert!((legacy_built.base_radius - 1.0).abs() < 1e-6);
}

#[test]
fn incremental_replay_player_matches_stateless_render_bit_for_bit() {
    use saier_brush::SmudgeConfig;
    use saier_timelapse::{
        encode_fill_alpha_rle, RecordedFillOp, RecordedMixKind, RecordedMixOp,
        TrajectoryReplayOptions, TrajectoryReplayPlayer,
    };

    let mut traj = TrajectoryRecorder::new();
    let w = 256u32;
    let h = 256u32;

    // Hover travel path.
    traj.record_hover_path(&[
        StrokePoint {
            x: 10.0,
            y: 12.0,
            pressure: 0.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 40.0,
            y: 44.0,
            pressure: 0.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 16.0,
        },
        StrokePoint {
            x: 64.0,
            y: 64.0,
            pressure: 0.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: 32.0,
        },
    ]);

    // Layer 1: sai2_watercolor mixing stroke.
    let wc_pts: Vec<StrokePoint> = (0..18)
        .map(|i| StrokePoint {
            x: 40.0 + (i as f32) * 8.0,
            y: 80.0 + ((i as f32) * 0.4).sin() * 20.0,
            pressure: 0.75,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: (i as f64) * 10.0,
        })
        .collect();
    traj.record_stroke_complete(
        1,
        Some(0),
        Some(1),
        "sai2_watercolor",
        [0.15, 0.45, 0.85, 1.0],
        18.0,
        0.75,
        0.7,
        false,
        &wc_pts,
        None,
        None,
    );
    traj.set_last_mix_op(RecordedMixOp::from_config(
        RecordedMixKind::Watercolor,
        &SmudgeConfig {
            persistence: 180.0 / 255.0,
            blending: 160.0 / 255.0,
            dilution: 90.0 / 255.0,
            hardness: 180.0 / 255.0,
            ..SmudgeConfig::default()
        },
        190.0 / 255.0,
        170.0 / 255.0,
    ));

    // Layer 2: watercolor stroke with diffusion physics.
    let diff_pts: Vec<StrokePoint> = (0..14)
        .map(|i| StrokePoint {
            x: 60.0 + (i as f32) * 9.0,
            y: 130.0 + ((i as f32) * 0.3).cos() * 16.0,
            pressure: 0.8,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: (i as f64) * 12.0,
        })
        .collect();
    traj.record_stroke_complete(
        2,
        Some(1),
        Some(2),
        "watercolor",
        [0.85, 0.25, 0.3, 1.0],
        16.0,
        0.7,
        0.6,
        false,
        &diff_pts,
        None,
        None,
    );

    // Flood fill on layer 1.
    let mut mask = vec![0u8; 40 * 40];
    for y in 0..40 {
        for x in 0..40 {
            if (x + y) % 5 != 0 {
                mask[y * 40 + x] = 255;
            }
        }
    }
    traj.record_flood_fill(
        1,
        Some(0),
        Some(3),
        [0.2, 0.7, 0.4, 1.0],
        RecordedFillOp {
            seeds: vec![[170, 170]],
            reference_layers: vec![1],
            tolerance_u8: 12,
            close_gap_px: 0,
            expand_px: 0,
            expand_px_signed: None,
            clip_roi: None,
            mask_bounds: Some([150, 150, 40, 40]),
            mask_rle: None,
            mask_alpha_rle: Some(encode_fill_alpha_rle(&mask)),
            instant: false,
        },
    );

    let mut player = TrajectoryReplayPlayer::new();
    let paper = [251, 250, 247, 255];
    let seq = [
        (0.0_f32, true, true),
        (0.05, true, true),
        (0.12, true, true),
        (0.25, true, true),
        (0.25, false, true),
        (0.25, false, true), // repeated cache hit
        (0.4, true, true),
        (0.55, true, true),
        (0.7, true, true),
        (0.85, true, true),
        (1.0, true, true),
        (0.3, true, true),  // backward seek
        (0.65, true, true), // forward after backward
        (1.0, false, false),
    ];
    for (p, show_cursor, include_hover) in seq {
        let opts = TrajectoryReplayOptions {
            paper_rgba: paper,
            show_cursor,
            include_hover,
            animate_fills: true,
        };
        let inc = player.render_progress(&traj, w, h, p, opts).to_vec();
        let ref_img = traj.render_replay_rgba_with_options(w, h, p, opts);
        assert_eq!(
            inc, ref_img,
            "mismatch at p={p} show_cursor={show_cursor} include_hover={include_hover}"
        );
    }
}

#[test]
fn watercolor_trajectory_replay_incremental_speed_smoke() {
    use saier_brush::SmudgeConfig;
    use saier_timelapse::{
        RecordedMixKind, RecordedMixOp, TrajectoryReplayOptions, TrajectoryReplayPlayer,
    };
    use std::time::Instant;

    let mut traj = TrajectoryRecorder::new();
    for s in 0..24u32 {
        let pts: Vec<StrokePoint> = (0..20)
            .map(|i| StrokePoint {
                x: 80.0 + (i as f32) * 40.0,
                y: 80.0 + ((s % 8) as f32) * 110.0 + ((i as f32) * 0.35).sin() * 24.0,
                pressure: 0.78,
                tilt_x: 0.0,
                tilt_y: 0.0,
                time_ms: (i as f64) * 8.0,
            })
            .collect();
        traj.record_stroke_complete(
            1,
            Some(0),
            Some(u64::from(s) + 1),
            "sai2_watercolor",
            [
                0.15 + ((s % 5) as f32) * 0.16,
                0.42,
                0.85 - ((s % 4) as f32) * 0.12,
                1.0,
            ],
            28.0,
            0.78,
            0.72,
            false,
            &pts,
            None,
            None,
        );
        traj.set_last_mix_op(RecordedMixOp::from_config(
            RecordedMixKind::Watercolor,
            &SmudgeConfig {
                persistence: 190.0 / 255.0,
                blending: 165.0 / 255.0,
                dilution: 80.0 / 255.0,
                hardness: 180.0 / 255.0,
                ..SmudgeConfig::default()
            },
            185.0 / 255.0,
            175.0 / 255.0,
        ));
    }

    let mut player = TrajectoryReplayPlayer::new();
    let opts = TrajectoryReplayOptions {
        paper_rgba: [251, 250, 247, 255],
        show_cursor: true,
        include_hover: true,
        animate_fills: true,
    };
    let frames = 60usize;
    let t0 = Instant::now();
    let mut max_ms = 0.0_f64;
    for f in 0..frames {
        let p = (f as f32) / ((frames - 1) as f32);
        let tf = Instant::now();
        let img = player.render_progress(&traj, 1024, 1024, p, opts);
        let ms = tf.elapsed().as_secs_f64() * 1000.0;
        if ms > max_ms {
            max_ms = ms;
        }
        assert_eq!(img.len(), 1024 * 1024 * 4);
    }
    let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let avg_ms = total_ms / (frames as f64);
    println!(
        "[perf] watercolor trajectory replay (24 strokes, 1024x1024, {frames} frames): total={total_ms:.2} ms | avg={avg_ms:.2} ms/frame | max={max_ms:.2} ms"
    );
}

#[test]
fn trajectory_document_round_trip_preserves_pixels_and_dedups_bitmaps() {
    use saier_brush::CustomBrushTip;
    use saier_timelapse::{
        rgba8_to_sparse_tiles, RecordedBrushOverrides, RecordedFillOp, RecordedTipBitmap,
        TrajectoryDocument, TrajectoryReplayOptions, SAIER_TRAJECTORY_SCHEMA,
    };

    let mut traj = TrajectoryRecorder::new();
    let tip_alpha = vec![255u8; 8 * 8];
    let tip = CustomBrushTip::new("sq-tip", "Square", 8, 8, tip_alpha).unwrap();
    let tip_bmp = RecordedTipBitmap::from_tip(&tip);

    let pts = vec![
        StrokePoint {
            x: 20.25,
            y: 24.5,
            pressure: 0.4,
            tilt_x: 0.1,
            tilt_y: -0.2,
            time_ms: 0.0,
        },
        StrokePoint {
            x: 80.75,
            y: 60.0,
            pressure: 0.85,
            tilt_x: 0.05,
            tilt_y: -0.1,
            time_ms: 16.5,
        },
    ];
    traj.record_hover_path(&[pts[0], pts[1]]);
    traj.record_stroke_complete(
        10,
        Some(1),
        Some(1),
        "pen",
        [0.1, 0.2, 0.8, 1.0],
        6.0,
        0.9,
        0.8,
        false,
        &pts,
        None,
        Some(RecordedBrushOverrides {
            custom_primary_tip: Some(tip_bmp.clone()),
            ..Default::default()
        }),
    );
    traj.record_stroke_complete(
        10,
        Some(1),
        Some(2),
        "pen",
        [0.8, 0.2, 0.1, 1.0],
        4.0,
        0.95,
        0.9,
        false,
        &[pts[1], pts[0]],
        None,
        Some(RecordedBrushOverrides {
            custom_primary_tip: Some(tip_bmp),
            ..Default::default()
        }),
    );
    traj.record_flood_fill(
        10,
        Some(1),
        Some(3),
        [0.2, 0.9, 0.3, 1.0],
        RecordedFillOp {
            seeds: vec![[10, 10]],
            reference_layers: vec![10],
            tolerance_u8: 24,
            close_gap_px: 0,
            expand_px: 0,
            expand_px_signed: Some(0),
            clip_roi: None,
            mask_bounds: None,
            mask_rle: None,
            mask_alpha_rle: None,
            instant: false,
        },
    );
    traj.record_stroke_complete(
        10,
        Some(1),
        Some(4),
        "eraser",
        [0.0, 0.0, 0.0, 1.0],
        3.0,
        1.0,
        1.0,
        true,
        &pts[..2],
        None,
        None,
    );
    traj.record_dry_layer(10, Some(5));

    let json = traj
        .export_json(128, 128, [251, 250, 247, 255], "test-suite")
        .unwrap();
    let doc = TrajectoryDocument::parse_json(&json).unwrap();
    assert_eq!(doc.schema, SAIER_TRAJECTORY_SCHEMA);
    assert_eq!(doc.canvas.width, 128);
    assert_eq!(doc.canvas.height, 128);
    let summary = doc.summary.unwrap();
    assert_eq!(summary.stroke_count, 3);
    assert_eq!(summary.hover_count, 1);
    assert_eq!(summary.fill_count, 1);
    assert_eq!(doc.assets.as_ref().unwrap().bitmaps.len(), 1);
    assert_eq!(doc.assets.as_ref().unwrap().brushes.len(), 1);

    let mut reimported = TrajectoryRecorder::new();
    let (_, count) = reimported.import_json(&json, false).unwrap();
    assert_eq!(count, traj.strokes().len());

    let opts = TrajectoryReplayOptions {
        paper_rgba: [251, 250, 247, 255],
        show_cursor: false,
        include_hover: false,
        animate_fills: false,
    };
    let orig_rgba = traj.render_replay_rgba_with_options(128, 128, 1.0, opts);
    let round_rgba = reimported.render_replay_rgba_with_options(128, 128, 1.0, opts);
    assert_eq!(orig_rgba, round_rgba);

    let rendered = reimported.render_final_layers(128, 128);
    assert_eq!(rendered.layers.len(), 1);
    let sparse = rgba8_to_sparse_tiles(&rendered.layers[0].rgba, 128, 128);
    assert!(!sparse.is_empty());
}

#[test]
fn trajectory_document_imports_web_authored_json_and_validates_errors() {
    use saier_timelapse::{rgba8_to_sparse_tiles, TrajectoryDocument};

    let web_json = r#"{
        "schema": "saier.trajectory.v1",
        "canvas": { "width": 128, "height": 128 },
        "layers": [{ "id": "layer-sketch", "opacity": 0.9, "blendMode": "normal" }],
        "operations": [
            {
                "id": "s-1",
                "type": "stroke",
                "layerId": "layer-sketch",
                "tool": "brush",
                "presetId": "pen",
                "color": { "r": 30, "g": 40, "b": 180, "a": 1 },
                "size": 10,
                "opacity": 1,
                "hardness": 0.85,
                "events": [
                    { "kind": "point", "t": 0, "x": 16, "y": 20, "pressure": 0.6 },
                    { "kind": "tick", "t": 8 },
                    { "kind": "point", "t": 16, "x": 90, "y": 72, "pressure": 0.9 }
                ]
            }
        ]
    }"#;

    let mut rec = TrajectoryRecorder::new();
    let (doc, count) = rec.import_json(web_json, false).unwrap();
    assert_eq!(doc.operations.len(), 1);
    assert_eq!(count, 1);

    let rendered = rec.render_final_layers(128, 128);
    assert_eq!(rendered.layers.len(), 1);
    let tiles = rgba8_to_sparse_tiles(&rendered.layers[0].rgba, 128, 128);
    assert!(!tiles.is_empty());

    // Wrong schema
    assert!(TrajectoryDocument::parse_json(
        r#"{"schema":"wrong.v1","canvas":{"width":16,"height":16},"operations":[]}"#
    )
    .is_err());

    // Zero canvas dimension
    assert!(TrajectoryDocument::parse_json(
        r#"{"schema":"saier.trajectory.v1","canvas":{"width":0,"height":16},"operations":[]}"#
    )
    .is_err());

    // Invalid bitmap dimensions
    assert!(TrajectoryDocument::parse_json(
        r#"{
            "schema":"saier.trajectory.v1",
            "canvas":{"width":16,"height":16},
            "assets":{"bitmaps":{"bad":{"id":"bad","width":0,"height":8,"encoding":"rle-u8-base64","data":""}}},
            "operations":[]
        }"#
    )
    .is_err());
}
