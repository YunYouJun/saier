#![cfg_attr(
    all(target_os = "windows", feature = "desktop", not(debug_assertions)),
    windows_subsystem = "windows"
)]

#[cfg(feature = "desktop")]
mod desktop;
#[cfg(feature = "desktop")]
mod desktop_chrome;
#[cfg(feature = "desktop")]
mod desktop_cursor;
#[cfg(feature = "desktop")]
mod macos_menu;
#[cfg(feature = "desktop")]
mod ui_color_wheel;
#[cfg(feature = "desktop")]
mod ui_egui;
#[cfg(feature = "desktop")]
mod ui_icons;
#[cfg(feature = "desktop")]
mod ui_kit;
#[cfg(feature = "desktop")]
mod ui_menu;
#[cfg(feature = "desktop")]
mod ui_welcome;
#[cfg(all(target_os = "windows", feature = "desktop"))]
mod windows_tablet;

use std::collections::HashMap;
use std::io::{BufReader, BufWriter};
use std::sync::Arc;

use serde::Serialize;

use saier_brush::{
    apply_smudge_dab, BrushDab, BrushPreset, DabGenerator, SmudgeConfig, SmudgeState, StrokePoint,
};
use saier_command::{
    AuthorKind, DocumentStore, KernelCommand, LiveStrokeSession, NodeKind, TreeOp,
};
use saier_gpu::{GpuConfig, GpuEngine};
use saier_mcp::{serve_stdio_with_version, McpToolRouter, ProjectIoAction, ProjectIoParams};
use saier_scene::{
    ColorGamut, ColorProfile, NodeId, SemanticMeta, SemanticRole, TileBuffer, TileCoord,
};
use saier_storage::SaierProjectDb;
use saier_timelapse::{TimelapseConfig, TimelapseRecorder};

#[derive(Serialize)]
struct SelfCheckReport {
    canvas_size: (u32, u32),
    gpu_backend: String,
    gpu_adapter: String,
    gpu_compute_verified: bool,
    initial_live_tiles: usize,
    after_proposal_layers: usize,
    after_undo_layers: usize,
    timelapse_frames_recorded: usize,
    timelapse_dropped_frames: usize,
    storage_written_tiles: usize,
    storage_incremental_skipped_tiles: usize,
    capture_hash: u64,
    status: &'static str,
}

#[cfg(all(target_os = "windows", feature = "desktop", not(debug_assertions)))]
#[link(name = "kernel32")]
extern "system" {
    fn AttachConsole(dw_process_id: u32) -> i32;
}

fn attach_parent_console_if_needed() {
    #[cfg(all(target_os = "windows", feature = "desktop", not(debug_assertions)))]
    unsafe {
        let _ = AttachConsole(u32::MAX);
    }
}

fn main() {
    saier_studio::diagnostics::install_panic_hook();
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let in_macos_bundle = std::env::current_exe()
        .ok()
        .is_some_and(|p| saier_studio::is_macos_app_bundle_exe(&p));
    let default_to_desktop = in_macos_bundle || cfg!(target_os = "windows");
    let mode =
        saier_studio::resolve_launch_mode(&raw_args, default_to_desktop, cfg!(feature = "desktop"));
    let initial_file = saier_studio::extract_initial_open_file(&raw_args);

    match mode.as_str() {
        "self-check" => {
            attach_parent_console_if_needed();
            run_self_check();
        }
        "mcp-stdio" => run_mcp_stdio(&raw_args),
        "bridge-serve" => {
            attach_parent_console_if_needed();
            run_bridge_serve();
        }
        "desktop" => run_desktop(initial_file),
        "export-icon" => {
            attach_parent_console_if_needed();
            let out_path = raw_args
                .iter()
                .filter(|a| !a.starts_with("-psn_"))
                .nth(1)
                .map_or("saier-app-icon-1024.png", String::as_str);
            run_export_icon(std::path::Path::new(out_path));
        }
        other => {
            attach_parent_console_if_needed();
            eprintln!(
                "Unknown mode '{other}'. Usage: saier-studio [self-check | mcp-stdio | bridge-serve | desktop | export-icon <path>]"
            );
            std::process::exit(2);
        }
    }
}

fn run_bridge_serve() {
    use std::io::Write;
    let mut ctrl = saier_studio::controller::StudioController::new();
    let port = saier_studio::bridge::configured_bridge_port();
    match ctrl.start_bridge(port) {
        Ok(bound) => {
            ctrl.refresh_bridge_export_cache();
            println!("{{\"ready\":true,\"port\":{bound}}}");
            let _ = std::io::stdout().flush();
            loop {
                let _ = ctrl.poll_bridge();
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
        }
        Err(err) => {
            eprintln!("Failed to start Blender bridge server: {err}");
            std::process::exit(1);
        }
    }
}

fn run_mcp_stdio(raw_args: &[String]) {
    let opts = match saier_studio::McpStdioOptions::parse(raw_args) {
        Ok(o) => o,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(2);
        }
    };

    let loaded_existing = opts.project_path.as_ref().is_some_and(|p| p.is_file());
    let mut router = if let Some(ref project_path) = opts.project_path {
        if loaded_existing {
            let store = DocumentStore::new(
                opts.width,
                opts.height,
                ColorProfile::LinearRgba16 {
                    gamut: ColorGamut::DisplayP3,
                },
            );
            let mut router = McpToolRouter::new(store);
            if opts.timelapse_enabled {
                router.attach_timelapse(TimelapseConfig {
                    target_max_dim: opts.timelapse_max_dim,
                    record_branch: "main".to_owned(),
                    queue_capacity: 64,
                });
            }
            if let Err(err) = router.project_io(ProjectIoParams {
                action: ProjectIoAction::Load,
                path: project_path.to_string_lossy().into_owned(),
            }) {
                eprintln!(
                    "Failed to load MCP project '{}': {err}",
                    project_path.display()
                );
                std::process::exit(1);
            }
            router
        } else {
            init_fresh_mcp_router(&opts)
        }
    } else {
        init_fresh_mcp_router(&opts)
    };
    if opts.autosave {
        if let Some(ref project_path) = opts.project_path {
            if let Err(err) = router.bind_autosave_target(project_path, loaded_existing) {
                eprintln!(
                    "Failed to bind MCP autosave project '{}': {err}",
                    project_path.display()
                );
                std::process::exit(1);
            }
        }
    }
    router.set_trajectory_enabled(opts.trajectory_enabled);
    router.set_hover_trajectory_enabled(opts.hover_trajectory_enabled);

    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    if let Err(err) = serve_stdio_with_version(
        &mut router,
        saier_studio::app_version(),
        BufReader::new(stdin.lock()),
        BufWriter::new(stdout.lock()),
    ) {
        eprintln!("MCP stdio server error: {err}");
        std::process::exit(1);
    }

    if opts.autosave {
        if let Some(ref project_path) = opts.project_path {
            if let Err(err) = router.autosave_project_if_changed(project_path, loaded_existing) {
                eprintln!(
                    "Failed to autosave MCP project '{}': {err}",
                    project_path.display()
                );
                std::process::exit(1);
            }
        }
    }
}

fn init_fresh_mcp_router(opts: &saier_studio::McpStdioOptions) -> McpToolRouter {
    let mut store = DocumentStore::new(
        opts.width,
        opts.height,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::DisplayP3,
        },
    );
    let timelapse = opts.timelapse_enabled.then(|| {
        let tl = Arc::new(TimelapseRecorder::start(TimelapseConfig {
            target_max_dim: opts.timelapse_max_dim,
            record_branch: "main".to_owned(),
            queue_capacity: 64,
        }));
        store.add_observer(tl.clone());
        tl
    });
    let base_id = store.alloc_node_id();
    let _ = store.commit(
        "main",
        "Create default raster layer",
        AuthorKind::Human,
        KernelCommand::MutateSceneTree(TreeOp::CreateNode {
            id: base_id,
            parent: NodeId(0),
            index: None,
            name: "Layer 1".to_owned(),
            kind: NodeKind::Raster,
            semantic: SemanticMeta {
                role: SemanticRole::BaseColor,
                ..Default::default()
            },
        }),
    );

    let router = McpToolRouter::new(store);
    if let Some(tl) = timelapse {
        router.with_timelapse(tl)
    } else {
        router
    }
}

#[cfg(feature = "desktop")]
fn run_desktop(initial_file: Option<std::path::PathBuf>) {
    if let Err(err) = desktop::run(initial_file) {
        eprintln!("Saier Studio desktop exited with error: {err}");
        std::process::exit(1);
    }
}

#[cfg(not(feature = "desktop"))]
fn run_desktop(_initial_file: Option<std::path::PathBuf>) {
    eprintln!("Desktop UI requires the 'desktop' feature. Run:\n  pnpm studio:desktop");
    std::process::exit(1);
}

#[cfg(feature = "desktop")]
fn run_export_icon(path: &std::path::Path) {
    if let Err(err) = ui_icons::write_yunhui_bundle_icon_png(path) {
        eprintln!("Failed to export icon to {}: {err}", path.display());
        std::process::exit(1);
    }
}

#[cfg(not(feature = "desktop"))]
fn run_export_icon(_path: &std::path::Path) {
    eprintln!("Exporting the desktop icon requires the 'desktop' feature.");
    std::process::exit(1);
}

fn run_self_check() {
    let gpu_cfg = GpuConfig::default();

    let (gpu_backend, gpu_adapter, gpu_compute_verified) = match GpuEngine::new_headless(gpu_cfg) {
        Ok(engine) => {
            let empty = TileBuffer::new_empty();
            let dab = BrushDab {
                x: 64.0,
                y: 64.0,
                radius: 16.0,
                opacity: 1.0,
                hardness: 0.85,
                color: [0.9, 0.2, 0.3, 1.0],
                ..BrushDab::default()
            };
            let ok = engine
                .dispatch_brush_dabs_on_tile(&empty, TileCoord { x: 0, y: 0 }, &[dab], false, false)
                .map(|tile| !tile.is_empty())
                .unwrap_or(false);
            (engine.backend_name, engine.adapter_name, ok)
        }
        Err(_) => ("unavailable".to_owned(), "none".to_owned(), false),
    };

    let mut store = DocumentStore::new(
        8192,
        8192,
        ColorProfile::LinearRgba16 {
            gamut: ColorGamut::DisplayP3,
        },
    );

    let timelapse = Arc::new(TimelapseRecorder::start(TimelapseConfig {
        target_max_dim: 512,
        record_branch: "main".to_owned(),
        queue_capacity: 32,
    }));
    store.add_observer(timelapse.clone());

    let line_layer = store.alloc_node_id();
    let base_layer = store.alloc_node_id();
    store
        .commit(
            "main",
            "Create LineArt + BaseColor",
            AuthorKind::Human,
            KernelCommand::Transaction {
                label: "Setup initial layers".to_owned(),
                author: AuthorKind::Human,
                commands: vec![
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: base_layer,
                        parent: NodeId(0),
                        index: None,
                        name: "BaseColor".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta {
                            role: SemanticRole::BaseColor,
                            ..Default::default()
                        },
                    }),
                    KernelCommand::MutateSceneTree(TreeOp::CreateNode {
                        id: line_layer,
                        parent: NodeId(0),
                        index: None,
                        name: "LineArt".to_owned(),
                        kind: NodeKind::Raster,
                        semantic: SemanticMeta {
                            role: SemanticRole::LineArt,
                            ..Default::default()
                        },
                    }),
                ],
            },
        )
        .expect("create initial layers");

    // 1. Live human stroke on BaseColor.
    let snap = store.snapshot("main").expect("main snapshot");
    let mut session = LiveStrokeSession::begin(&snap, base_layer, false).expect("begin stroke");
    let preset = BrushPreset::default_pen(14.0);
    let mut dab_gen = DabGenerator::new();
    dab_gen.begin_stroke();
    for step in 0..8 {
        let pt = StrokePoint {
            x: 120.0 + (step as f32) * 18.0,
            y: 160.0 + (step as f32) * 8.0,
            pressure: 0.75,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: (step as f64) * 4.0,
        };
        for dab in dab_gen.add_point(&preset, [0.9, 0.2, 0.3, 1.0], pt) {
            session.paint_dab(&snap, store.pool(), &dab);
        }
    }
    for dab in dab_gen.finish_stroke(&preset, [0.9, 0.2, 0.3, 1.0]) {
        session.paint_dab(&snap, store.pool(), &dab);
    }
    session
        .commit(&mut store, "main", AuthorKind::Human, "pen", 8)
        .expect("commit human stroke");

    // 2. CPU sequential smudge sanity check.
    let mut smudge_tiles = HashMap::new();
    let mut smudge_state = SmudgeState::new();
    apply_smudge_dab(
        &mut smudge_tiles,
        &mut smudge_state,
        &SmudgeConfig::default(),
        140.0,
        168.0,
        10.0,
        false,
    );

    let initial_live_tiles = store.pool().len();

    // 3. AI MCP proposal workflow.
    let mut router = McpToolRouter::new(store);
    router
        .dispatch(
            "proposal_begin",
            serde_json::json!({
                "proposal_id": "boot-check",
                "title": "Add shadow vector stroke"
            }),
        )
        .expect("proposal_begin");

    let created = router
        .dispatch(
            "layer_mutate",
            serde_json::json!({
                "branch": "proposal/boot-check",
                "action": "create",
                "name": "Shadow",
                "kind": "vector",
                "semantic_role": "Shadow",
                "blend_mode": "Multiply",
                "clipping_mask": true
            }),
        )
        .expect("layer_mutate create");

    let shadow_id = created["node_id"].as_u64().expect("node_id u64");
    router
        .dispatch(
            "vector_draw_strokes",
            serde_json::json!({
                "branch": "proposal/boot-check",
                "layer_id": shadow_id,
                "brush_preset": "pen",
                "radius": 6.0,
                "color": [0.2, 0.1, 0.4, 0.8],
                "keypoints": [[130.0, 165.0], [180.0, 185.0], [230.0, 200.0]]
            }),
        )
        .expect("vector_draw_strokes");

    let capture = router
        .dispatch(
            "canvas_capture_view",
            serde_json::json!({
                "branch": "proposal/boot-check",
                "roi": { "x": 100, "y": 140, "width": 160, "height": 120 },
                "grid_step_px": 32,
                "draw_bounds_overlay": true,
                "include_png_base64": true
            }),
        )
        .expect("canvas_capture_view");

    router
        .dispatch(
            "proposal_commit",
            serde_json::json!({
                "proposal_id": "boot-check",
                "strategy": "FailOnConflict"
            }),
        )
        .expect("proposal_commit");

    let after_proposal_layers = router
        .store()
        .snapshot("main")
        .expect("main snapshot")
        .nodes
        .len();

    // 4. Incremental SQLite + zstd persistence round-trip.
    let db_path =
        std::env::temp_dir().join(format!("saier-selfcheck-{}.saier", std::process::id()));
    let _ = std::fs::remove_file(&db_path);
    let mut db = SaierProjectDb::open(&db_path).expect("open saier db");
    let first_save = db.save_store(router.store()).expect("initial save");
    let second_save = db.save_store(router.store()).expect("incremental save");
    let reloaded = db.load_store().expect("reload store");
    assert_eq!(
        reloaded.snapshot("main").unwrap().nodes.len(),
        after_proposal_layers
    );
    let _ = std::fs::remove_file(&db_path);

    // 5. Single-step undo on main.
    router.store_mut().undo("main").expect("single-step undo");
    let after_undo_layers = router
        .store()
        .snapshot("main")
        .expect("main snapshot")
        .nodes
        .len();

    let tl_stats = timelapse.stats();

    let report = SelfCheckReport {
        canvas_size: (8192, 8192),
        gpu_backend,
        gpu_adapter,
        gpu_compute_verified,
        initial_live_tiles,
        after_proposal_layers,
        after_undo_layers,
        timelapse_frames_recorded: tl_stats.recorded_frames,
        timelapse_dropped_frames: tl_stats.dropped_frames,
        storage_written_tiles: first_save.written_tiles,
        storage_incremental_skipped_tiles: second_save.skipped_existing_tiles,
        capture_hash: capture["content_hash"].as_u64().unwrap_or(0),
        status: "ok",
    };

    println!(
        "{}",
        serde_json::to_string_pretty(&report).expect("serialize report")
    );
}
