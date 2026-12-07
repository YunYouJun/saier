use std::io::Cursor;
use std::sync::Arc;

use saier_brush::{BrushDab, StrokePoint};
use saier_command::{
    AuthorKind, DocumentStore, KernelCommand, LiveStrokeSession, NodeKind, TreeOp,
};
use saier_scene::{ColorProfile, NodeId, SemanticMeta};
use saier_storage::encode_rgba8_to_jpeg;
use saier_timelapse::{
    encode_jpeg_frames_to_mov, TimelapseConfig, TimelapseRecorder, TrajectoryRecorder,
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
