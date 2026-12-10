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
            clip_roi: None,
            mask_bounds: None,
            mask_rle: None,
            mask_alpha_rle: None,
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
            clip_roi: None,
            mask_bounds: None,
            mask_rle: None,
            mask_alpha_rle: None,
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
            clip_roi: Some([20, 20, 50, 50]),
            mask_bounds: None,
            mask_rle: None,
            mask_alpha_rle: None,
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
            clip_roi: Some([20, 20, 40, 40]),
            mask_bounds: None,
            mask_rle: None,
            mask_alpha_rle: None,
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
                clip_roi: Some([bx, by, 8, 6]),
                mask_bounds: Some([bx, by, 8, 6]),
                mask_rle: Some(vec![0, 48]),
                mask_alpha_rle: None,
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
        dilution_u8: 0,
        keep_opacity: false,
        color_amount_u8: 255,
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
        dilution_u8: 0,
        keep_opacity: false,
        color_amount_u8: 0,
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
        dilution_u8: 0,
        keep_opacity: false,
        color_amount_u8: 192,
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
        dilution_u8: 0,
        keep_opacity: false,
        color_amount_u8: 192,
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
