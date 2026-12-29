//! Safe Rust controller backing the thin C-ABI in `lib.rs`.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::io::Cursor;

use serde::{Deserialize, Serialize};

use saier_merch_core::artwork::{
    fit_print_artwork, print_template_pixel_size, FitMode, PrintArtworkTransform,
};
use saier_merch_core::audio::{cue_crossing, synthesize_soundtrack_pcm, AudioCue};
use saier_merch_core::delivery::{delivery_filename, BleedFillMode, DeliveryKind};
use saier_merch_core::die_cut::{
    extract_die_cut_contour, print_template_die_cut_options, DieCutContourResult, DieCutTarget,
};
use saier_merch_core::export::{
    export_guide_svg, export_print_bundle_zip, export_sheet_png_with_bleed,
    render_artwork_sample_rgba, render_guides_overlay_rgba, render_sheet_rgba_with_bleed,
    render_white_ink_sheet_rgba, ExportKind,
};
use saier_merch_core::motion::{
    perform_motion, rest_pose, swing, MotionAction, MotionDirection, MotionPose,
    MOTION_DURATION_SECS,
};
use saier_merch_core::pdf::export_print_pdf;
use saier_merch_core::png_meta::encode_rgba_png_with_dpi;
use saier_merch_core::preflight::{
    preflight_print_with_bleed_fill, PreflightContour, PrintPreflight, PrintPreflightInput,
    PrintSheetSample,
};
use saier_merch_core::project::{
    MerchAssetRefs, MerchDesignSnapshot, MerchProject, MerchProjectAssets, MerchProjectManifest,
    MerchUndoStack, MotionPreferences, PosterSettings, ShowcaseStyling, DEFAULT_UNDO_LIMIT,
    MERCH_PROJECT_SCHEMA,
};
use saier_merch_core::psd::{export_layered_psd, PsdLayer};
use saier_merch_core::shaker::{simulate_shaker_at_time, ShakerSim};
use saier_merch_core::template::{
    builtin_print_templates, effective_cut_policy, find_builtin_template, is_die_cut_sticker,
    sanitize_print_template_spec, spec_allows_alpha_die_cut, PrintCutMode, PrintGuideRole,
    PrintTemplateCategory, PrintTemplateSpec,
};
use saier_merch_core::turntable::{
    sample_turntable_pose, shortest_angle_delta, smootherstep, wrap_angle_rad,
    TurntablePreferences, DEFAULT_HERO_PITCH, DEFAULT_HERO_YAW,
};
use saier_merch_render::{
    rasterize_contour_mask, CompareAngle, CompareReference, MerchFrameEvents, MerchGpuRenderer,
    MerchStageParams, StageTheme, StageViewMode, CONTOUR_MASK_SIZE,
};

/// Nominal physics step applied to the live shaker per pointer scrub event.
const SHAKER_SCRUB_DT: f64 = 1.0 / 120.0;

/// Damped spring pulling a released shaker tilt back to rest (slightly under-damped wobble).
fn shaker_spring_return(pose: &mut MotionPose, elapsed: f64) {
    if !(elapsed.is_finite() && elapsed > 0.0) {
        return;
    }
    let steps = (elapsed * 120.0).ceil() as usize;
    let dt = elapsed / steps as f64;
    for _ in 0..steps {
        pose.velocity -= (42.0 * pose.amount + 5.5 * pose.velocity) * dt;
        pose.amount += pose.velocity * dt;
        if pose.amount.abs() > 1.0 {
            pose.amount = pose.amount.signum();
            pose.velocity *= -0.36;
        }
    }
}

struct RawImage {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    name: String,
    has_transparency: bool,
}

/// Incoming JSON commands accepted by [`MerchController::dispatch_command`].
#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum MerchCommand {
    SelectTemplate {
        id: String,
    },
    UpdateSpec {
        patch: serde_json::Value,
    },
    ResetSpec,
    SetTransform {
        transform: PrintArtworkTransform,
        #[serde(default)]
        live: bool,
    },
    FitArtwork {
        mode: String,
    },
    ToggleGuide {
        role: PrintGuideRole,
    },
    SetDieCut {
        enabled: bool,
    },
    SetBleedFill {
        mode: BleedFillMode,
    },
    Undo,
    Redo,
    SetViewMode {
        mode: StageViewMode,
    },
    SetTheme {
        theme: StageTheme,
    },
    SetThickness {
        mm: f64,
    },
    SetStyling {
        styling: ShowcaseStyling,
    },
    ResetStyling,
    SetPoster {
        poster: PosterSettings,
    },
    SetMotion {
        motion: MotionPreferences,
    },
    SetMotionPlaying {
        playing: bool,
    },
    ResetMotion,
    SetTurntable {
        turntable: TurntablePreferences,
        #[serde(default)]
        autoplay: bool,
    },
    SetTurntablePlaying {
        playing: bool,
    },
    SetCompare {
        reference: CompareReference,
        angle: CompareAngle,
    },
    SetCompareTilt {
        degrees: f32,
    },
    ResetThickness,
    SetSoftProof {
        enabled: bool,
    },
    RunPreflight,
}

/// Serializable state snapshot returned by [`MerchController::state_json`].
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MerchStateSnapshot {
    pub state_revision: u64,
    pub spec: PrintTemplateSpec,
    pub pixel_size: [u32; 2],
    pub transform: PrintArtworkTransform,
    pub hidden_guides: Vec<PrintGuideRole>,
    pub die_cut_enabled: bool,
    pub bleed_fill: BleedFillMode,
    pub can_undo: bool,
    pub can_redo: bool,
    pub has_artwork: bool,
    pub artwork_name: String,
    pub artwork_size: [u32; 2],
    pub artwork_has_transparency: bool,
    pub has_foil_mask: bool,
    pub has_text_overlay: bool,
    pub thickness_mm: f64,
    pub example_thickness: bool,
    pub view_mode: StageViewMode,
    pub theme: StageTheme,
    pub styling: ShowcaseStyling,
    pub poster: PosterSettings,
    pub motion: MotionPreferences,
    pub motion_playing: bool,
    pub motion_pose: MotionPose,
    pub turntable: TurntablePreferences,
    pub turntable_playing: bool,
    pub turntable_phase: f64,
    pub compare_ref: CompareReference,
    pub compare_angle: CompareAngle,
    pub compare_tilt_deg: f32,
    pub soft_proof: bool,
    pub camera_yaw: f32,
    pub camera_pitch: f32,
    pub zoom: f32,
    pub preflight: Option<PrintPreflight>,
}

/// Stateful controller shared across Apple SwiftUI and Windows WinUI 3 hosts.
pub struct MerchController {
    undo: MerchUndoStack,
    gesture_start: Option<MerchDesignSnapshot>,
    thicknesses_mm: BTreeMap<String, f64>,
    styling: ShowcaseStyling,
    poster: PosterSettings,
    motion: MotionPreferences,
    motion_playing: bool,
    motion_dragging: bool,
    last_scrub_instant: Option<std::time::Instant>,
    motion_pose: MotionPose,
    prev_star_touching: bool,
    /// Live crystal heart shaker bead simulation (interactive tick / scrub).
    shaker_sim: ShakerSim,
    /// Latest decaying shaker impact intensity `0.0..=1.0`.
    shaker_impact: f32,
    cached_stage_params: Option<MerchStageParams>,
    turntable: TurntablePreferences,
    turntable_playing: bool,
    turntable_phase: f64,
    turntable_anchor_yaw: f32,
    turntable_anchor_pitch: f32,
    turntable_anchor_zoom: f32,
    turntable_blend_from: (f32, f32, f32),
    turntable_blend_elapsed: f64,
    stage_time_secs: f32,
    view_mode: StageViewMode,
    theme: StageTheme,
    compare_ref: CompareReference,
    compare_angle: CompareAngle,
    compare_tilt_deg: f32,
    soft_proof: bool,
    camera_yaw: f32,
    camera_pitch: f32,
    zoom: f32,
    artwork: Option<RawImage>,
    foil_mask: Option<RawImage>,
    text_overlay: Option<RawImage>,
    text_overlay_size: [u32; 2],
    has_text_overlay: bool,
    cached_sample: Option<Vec<u8>>,
    cached_contour: Option<DieCutContourResult>,
    cached_contour_attempted: bool,
    cached_preflight: Option<PrintPreflight>,
    contour_dirty: bool,
    contour_stale: bool,
    state_revision: u64,
    renderer: Option<MerchGpuRenderer>,
}

impl Default for MerchController {
    fn default() -> Self {
        Self::new()
    }
}

fn default_thickness(spec: &PrintTemplateSpec) -> f64 {
    if is_die_cut_sticker(spec) {
        return 0.32;
    }
    match spec.category {
        PrintTemplateCategory::Badge => 3.0,
        PrintTemplateCategory::Acrylic => 3.0,
        PrintTemplateCategory::Paper => 0.4,
        PrintTemplateCategory::Book => 0.15,
    }
}

fn decode_png_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let buf_size = reader
        .output_buffer_size()
        .ok_or("PNG buffer size unavailable")?;
    let mut buf = vec![0u8; buf_size];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let raw = &buf[..info.buffer_size()];
    let pixel_count = info.width as usize * info.height as usize;
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for rgb in raw.as_chunks::<3>().0 {
                out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for ga in raw.as_chunks::<2>().0 {
                out.extend_from_slice(&[ga[0], ga[0], ga[0], ga[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for &g in raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        other => return Err(format!("Unsupported PNG color type: {other:?}")),
    };
    Ok((info.width, info.height, rgba))
}

impl MerchController {
    #[must_use]
    pub fn new() -> Self {
        let first = builtin_print_templates()
            .into_iter()
            .next()
            .expect("built-in templates must not be empty")
            .spec;
        let initial = MerchDesignSnapshot {
            spec: first,
            transform: PrintArtworkTransform::default(),
            hidden_guides: Vec::new(),
            die_cut_enabled: true,
            bleed_fill: BleedFillMode::None,
            artwork_id: None,
        };
        Self {
            undo: MerchUndoStack::new(initial, DEFAULT_UNDO_LIMIT),
            gesture_start: None,
            thicknesses_mm: BTreeMap::new(),
            styling: ShowcaseStyling::default(),
            poster: PosterSettings::default(),
            motion: MotionPreferences::default(),
            motion_playing: false,
            motion_dragging: false,
            last_scrub_instant: None,
            motion_pose: rest_pose(),
            prev_star_touching: false,
            shaker_sim: ShakerSim::new(),
            shaker_impact: 0.0,
            cached_stage_params: None,
            turntable: TurntablePreferences::default(),
            turntable_playing: false,
            turntable_phase: 0.0,
            turntable_anchor_yaw: DEFAULT_HERO_YAW,
            turntable_anchor_pitch: DEFAULT_HERO_PITCH,
            turntable_anchor_zoom: 1.0,
            turntable_blend_from: (DEFAULT_HERO_YAW, DEFAULT_HERO_PITCH, 1.0),
            turntable_blend_elapsed: 1.0,
            stage_time_secs: 0.0,
            view_mode: StageViewMode::Flat,
            theme: StageTheme::Light,
            compare_ref: CompareReference::Coin2019,
            compare_angle: CompareAngle::Tilted,
            compare_tilt_deg: CompareAngle::Tilted.tilt_deg(),
            soft_proof: false,
            camera_yaw: -0.45,
            camera_pitch: 0.18,
            zoom: 1.0,
            artwork: None,
            foil_mask: None,
            text_overlay: None,
            text_overlay_size: [1, 1],
            has_text_overlay: false,
            cached_sample: None,
            cached_contour: None,
            cached_contour_attempted: false,
            cached_preflight: None,
            contour_dirty: true,
            contour_stale: false,
            state_revision: 1,
            renderer: None,
        }
    }

    #[must_use]
    pub const fn state_revision(&self) -> u64 {
        self.state_revision
    }

    #[must_use]
    pub fn presented_frames(&self) -> u64 {
        self.renderer
            .as_ref()
            .map_or(0, MerchGpuRenderer::presented_frames)
    }

    fn bump_revision(&mut self) {
        self.state_revision = self.state_revision.saturating_add(1);
        self.cached_stage_params = None;
    }

    fn invalidate_geometry_cache(&mut self) {
        self.cached_sample = None;
        self.cached_contour = None;
        self.cached_contour_attempted = false;
        self.cached_preflight = None;
        self.cached_stage_params = None;
        self.contour_dirty = true;
        self.contour_stale = false;
    }

    fn invalidate_transform_cache(&mut self, live: bool) {
        self.cached_sample = None;
        self.cached_preflight = None;
        self.cached_stage_params = None;
        let cur = self.undo.current();
        let uses_die_cut =
            spec_allows_alpha_die_cut(&cur.spec) && cur.die_cut_enabled && self.artwork.is_some();
        if uses_die_cut {
            if live {
                self.contour_stale = true;
            } else {
                self.cached_contour = None;
                self.cached_contour_attempted = false;
                self.contour_dirty = true;
                self.contour_stale = false;
            }
        }
    }

    fn ensure_authoritative_sample_and_contour(&mut self) {
        if self.contour_stale {
            self.cached_contour = None;
            self.cached_contour_attempted = false;
            self.contour_dirty = true;
            self.contour_stale = false;
        }
        self.ensure_sample_and_contour();
    }

    fn active_thickness(&self) -> f64 {
        let cur = self.undo.current();
        self.thicknesses_mm
            .get(&cur.spec.id)
            .copied()
            .unwrap_or_else(|| default_thickness(&cur.spec))
    }

    fn ensure_sample_and_contour(&mut self) {
        let cur = self.undo.current().clone();
        if self.cached_sample.is_none() {
            let sample = match &self.artwork {
                Some(art) => render_artwork_sample_rgba(
                    &cur.spec,
                    &art.rgba,
                    [art.width, art.height],
                    cur.transform,
                    192,
                )
                .ok(),
                None => Some(vec![0u8; 192 * 192 * 4]),
            };
            self.cached_sample = sample;
        }
        if !self.cached_contour_attempted {
            self.cached_contour_attempted = true;
            self.cached_contour = None;
            if spec_allows_alpha_die_cut(&cur.spec) && cur.die_cut_enabled && self.artwork.is_some()
            {
                if let Some(ref sample) = self.cached_sample {
                    let opts = print_template_die_cut_options(&cur.spec, DieCutTarget::Sheet);
                    self.cached_contour = extract_die_cut_contour(sample, 192, 192, &opts);
                }
            }
        }
    }

    fn run_preflight(&mut self) {
        self.ensure_authoritative_sample_and_contour();
        let cur = self.undo.current();
        let Some(ref sample_data) = self.cached_sample else {
            self.cached_preflight = None;
            return;
        };
        let source = match &self.artwork {
            Some(art) => [art.width as f64, art.height as f64],
            None => {
                let px = print_template_pixel_size(&cur.spec);
                [px[0] as f64, px[1] as f64]
            }
        };
        let want_auto =
            spec_allows_alpha_die_cut(&cur.spec) && cur.die_cut_enabled && self.artwork.is_some();
        let contour = if want_auto {
            match &self.cached_contour {
                Some(c) => PreflightContour::Automatic(c),
                None => PreflightContour::Fallback,
            }
        } else {
            PreflightContour::Template
        };
        self.cached_preflight = preflight_print_with_bleed_fill(
            PrintPreflightInput {
                spec: &cur.spec,
                source,
                transform: cur.transform,
                sample: PrintSheetSample {
                    width: 192,
                    height: 192,
                    data: sample_data,
                },
                contour,
            },
            cur.bleed_fill,
        )
        .ok();
    }

    fn sync_contour_mask_to_renderer(&mut self) {
        if !self.contour_dirty {
            return;
        }
        self.ensure_sample_and_contour();
        let spec = self.undo.current().spec.clone();
        let mask = rasterize_contour_mask(&spec, self.cached_contour.as_ref(), CONTOUR_MASK_SIZE);
        if let Some(renderer) = &mut self.renderer {
            renderer.set_contour_mask(CONTOUR_MASK_SIZE, CONTOUR_MASK_SIZE, mask);
        }
        self.contour_dirty = false;
        self.cached_stage_params = None;
    }

    fn build_stage_params(&self) -> MerchStageParams {
        let cur = self.undo.current();
        let art_size = self
            .artwork
            .as_ref()
            .map_or([1, 1], |a| [a.width, a.height]);
        MerchStageParams {
            spec: cur.spec.clone(),
            transform: cur.transform,
            hidden_guides: cur.hidden_guides.clone(),
            die_cut_enabled: cur.die_cut_enabled,
            contour: self.cached_contour.clone(),
            thickness_mm: self.active_thickness(),
            styling: self.styling.clone(),
            poster: self.poster.clone(),
            motion: self.motion.clone(),
            motion_pose: self.motion_pose,
            view_mode: self.view_mode,
            compare_ref: self.compare_ref,
            compare_angle: self.compare_angle,
            compare_tilt_deg: self.compare_tilt_deg,
            theme: self.theme,
            camera_yaw: self.camera_yaw,
            camera_pitch: self.camera_pitch,
            zoom: self.zoom,
            stage_time_secs: self.stage_time_secs,
            soft_proof: self.soft_proof,
            has_artwork: self.artwork.is_some(),
            artwork_size: art_size,
            has_foil_mask: self.foil_mask.is_some(),
            has_text_overlay: self.has_text_overlay,
            text_overlay_size: self.text_overlay_size,
            shaker_beads: self.shaker_sim.pack_beads(),
            shaker_impact: self.shaker_impact,
        }
    }

    fn reset_shaker(&mut self) {
        self.shaker_sim = ShakerSim::new();
        self.shaker_impact = 0.0;
    }

    /// Advance the live shaker beads with the current pose and report clinks as star impacts.
    fn step_shaker(&mut self, dt: f64, events: &mut MerchFrameEvents) -> AudioCue {
        let res = self
            .shaker_sim
            .step(dt, self.motion_pose.amount, self.motion_pose.velocity);
        self.shaker_impact = res.impact_intensity;
        self.prev_star_touching = false;
        events.star_touching = false;
        events.star_impact_triggered = res.clink;
        if res.clink {
            AudioCue::Clink
        } else {
            AudioCue::None
        }
    }

    fn ensure_headless_renderer(&mut self) -> Result<(), String> {
        if self.renderer.is_none() {
            let mut r = MerchGpuRenderer::new_headless().map_err(|e| e.to_string())?;
            if let Some(ref art) = self.artwork {
                r.set_artwork(art.width, art.height, art.rgba.clone());
            }
            if let Some(ref foil) = self.foil_mask {
                r.set_foil_mask(foil.width, foil.height, foil.rgba.clone());
            }
            if let Some(ref text) = self.text_overlay {
                r.set_text_overlay(text.width, text.height, text.rgba.clone());
            }
            self.renderer = Some(r);
            self.contour_dirty = true;
        }
        Ok(())
    }

    /// Attach a `CAMetalLayer` pointer on Apple platforms.
    ///
    /// # Safety
    /// See [`MerchGpuRenderer::new_for_metal_layer`].
    #[cfg(target_vendor = "apple")]
    pub unsafe fn attach_metal_layer(
        &mut self,
        ca_metal_layer: *mut c_void,
        pixel_w: u32,
        pixel_h: u32,
    ) -> bool {
        self.detach_surface();
        let mut r = match MerchGpuRenderer::new_for_metal_layer(ca_metal_layer, pixel_w, pixel_h) {
            Ok(renderer) => renderer,
            Err(e) => {
                eprintln!("[saier-merch] attach_metal_layer failed ({pixel_w}x{pixel_h}): {e}");
                return false;
            }
        };
        if let Some(ref art) = self.artwork {
            r.set_artwork(art.width, art.height, art.rgba.clone());
        }
        if let Some(ref foil) = self.foil_mask {
            r.set_foil_mask(foil.width, foil.height, foil.rgba.clone());
        }
        if let Some(ref text) = self.text_overlay {
            r.set_text_overlay(text.width, text.height, text.rgba.clone());
        }
        self.renderer = Some(r);
        self.contour_dirty = true;
        true
    }

    /// No-op on non-Apple targets; returns `false`.
    ///
    /// # Safety
    /// Matches the Apple signature for callers compiled cross-platform.
    #[cfg(not(target_vendor = "apple"))]
    pub unsafe fn attach_metal_layer(
        &mut self,
        _ca_metal_layer: *mut c_void,
        _pixel_w: u32,
        _pixel_h: u32,
    ) -> bool {
        false
    }

    /// Attach a WinUI 3 `ISwapChainPanelNative` COM pointer on Windows.
    ///
    /// # Safety
    /// See [`MerchGpuRenderer::new_for_swapchain_panel`].
    #[cfg(target_os = "windows")]
    pub unsafe fn attach_swapchain_panel(
        &mut self,
        swapchain_panel: *mut c_void,
        pixel_w: u32,
        pixel_h: u32,
    ) -> bool {
        self.detach_surface();
        let mut r =
            match MerchGpuRenderer::new_for_swapchain_panel(swapchain_panel, pixel_w, pixel_h) {
                Ok(renderer) => renderer,
                Err(e) => {
                    eprintln!(
                        "[saier-merch] attach_swapchain_panel failed ({pixel_w}x{pixel_h}): {e}"
                    );
                    return false;
                }
            };
        if let Some(ref art) = self.artwork {
            r.set_artwork(art.width, art.height, art.rgba.clone());
        }
        if let Some(ref foil) = self.foil_mask {
            r.set_foil_mask(foil.width, foil.height, foil.rgba.clone());
        }
        if let Some(ref text) = self.text_overlay {
            r.set_text_overlay(text.width, text.height, text.rgba.clone());
        }
        self.renderer = Some(r);
        self.contour_dirty = true;
        true
    }

    /// No-op on non-Windows targets; returns `false`.
    ///
    /// # Safety
    /// Matches the Windows signature for callers compiled cross-platform.
    #[cfg(not(target_os = "windows"))]
    pub unsafe fn attach_swapchain_panel(
        &mut self,
        _swapchain_panel: *mut c_void,
        _pixel_w: u32,
        _pixel_h: u32,
    ) -> bool {
        false
    }

    pub fn detach_surface(&mut self) {
        if let Some(ref mut r) = self.renderer {
            r.detach_surface();
        }
        self.renderer = None;
    }

    pub fn resize_viewport(&mut self, pixel_w: u32, pixel_h: u32) {
        if let Some(ref mut r) = self.renderer {
            r.resize(pixel_w, pixel_h);
        }
    }

    pub fn render_frame(&mut self) -> bool {
        if self.renderer.is_none() {
            return false;
        }
        self.sync_contour_mask_to_renderer();
        if let Some(ref mut params) = self.cached_stage_params {
            let cur = self.undo.current();
            params.transform = cur.transform;
            params.view_mode = self.view_mode;
            params.theme = self.theme;
            params.camera_yaw = self.camera_yaw;
            params.camera_pitch = self.camera_pitch;
            params.zoom = self.zoom;
            params.stage_time_secs = self.stage_time_secs;
            params.styling.yaw = self.styling.yaw;
            params.compare_tilt_deg = self.compare_tilt_deg;
            params.compare_angle = self.compare_angle;
            params.motion_pose = self.motion_pose;
            params.shaker_beads = self.shaker_sim.pack_beads();
            params.shaker_impact = self.shaker_impact;
        } else {
            self.cached_stage_params = Some(self.build_stage_params());
        }
        let params = self.cached_stage_params.as_ref().unwrap();
        self.renderer
            .as_mut()
            .is_some_and(|r| r.render_to_surface(params))
    }

    pub fn set_artwork_rgba(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
        name: String,
    ) -> Result<(), String> {
        let needed = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or("Artwork dimensions overflow")?;
        if width == 0 || height == 0 || rgba.len() != needed {
            return Err("Invalid artwork RGBA buffer".to_owned());
        }
        let has_transparency = rgba.iter().skip(3).step_by(4).any(|&a| a < 38);
        let owned = rgba.to_vec();
        if let Some(ref mut r) = self.renderer {
            r.set_artwork(width, height, owned.clone());
        }
        self.artwork = Some(RawImage {
            width,
            height,
            rgba: owned,
            name,
            has_transparency,
        });
        // Importing a new artwork clears old foil mask and starts a fresh undo history.
        self.foil_mask = None;
        if let Some(ref mut r) = self.renderer {
            r.clear_foil_mask();
        }
        let spec = self.undo.current().spec.clone();
        let sheet = print_template_pixel_size(&spec);
        let transform = fit_print_artwork(
            [sheet[0] as f64, sheet[1] as f64],
            [width as f64, height as f64],
            FitMode::Cover,
            0.0,
        )
        .unwrap_or_default();
        self.undo.clear(Some(MerchDesignSnapshot {
            spec,
            transform,
            hidden_guides: self.undo.current().hidden_guides.clone(),
            die_cut_enabled: self.undo.current().die_cut_enabled,
            bleed_fill: self.undo.current().bleed_fill,
            artwork_id: Some("artwork".to_owned()),
        }));
        self.gesture_start = None;
        self.invalidate_geometry_cache();
        self.run_preflight();
        self.bump_revision();
        Ok(())
    }

    pub fn set_foil_mask_rgba(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        let needed = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or("Foil mask overflow")?;
        if width == 0 || height == 0 || rgba.len() != needed {
            return Err("Invalid foil mask RGBA buffer".to_owned());
        }
        let owned = rgba.to_vec();
        if let Some(ref mut r) = self.renderer {
            r.set_foil_mask(width, height, owned.clone());
        }
        self.foil_mask = Some(RawImage {
            width,
            height,
            rgba: owned,
            name: "foil-mask".to_owned(),
            has_transparency: true,
        });
        self.bump_revision();
        Ok(())
    }

    pub fn clear_foil_mask(&mut self) {
        self.foil_mask = None;
        if let Some(ref mut r) = self.renderer {
            r.clear_foil_mask();
        }
        self.bump_revision();
    }

    pub fn set_text_overlay_rgba(
        &mut self,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        let needed = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or("Text overlay overflow")?;
        if width == 0 || height == 0 || rgba.len() != needed {
            return Err("Invalid text overlay RGBA buffer".to_owned());
        }
        let owned = rgba.to_vec();
        if let Some(ref mut r) = self.renderer {
            r.set_text_overlay(width, height, owned.clone());
        }
        self.text_overlay = Some(RawImage {
            width,
            height,
            rgba: owned,
            name: "text-overlay".to_owned(),
            has_transparency: true,
        });
        self.text_overlay_size = [width, height];
        self.has_text_overlay = true;
        self.bump_revision();
        Ok(())
    }

    pub fn clear_text_overlay(&mut self) {
        self.text_overlay = None;
        self.has_text_overlay = false;
        self.text_overlay_size = [1, 1];
        if let Some(ref mut r) = self.renderer {
            r.clear_text_overlay();
        }
        self.bump_revision();
    }

    fn edit_design_live(&mut self, mutate: impl FnOnce(&mut MerchDesignSnapshot)) {
        if self.gesture_start.is_none() {
            self.gesture_start = Some(self.undo.current().clone());
        }
        let mut next = self.undo.current().clone();
        mutate(&mut next);
        self.undo.replace_current(next);
        self.invalidate_transform_cache(true);
        self.bump_revision();
    }

    fn finalize_pending_gesture(&mut self) {
        if let Some(start) = self.gesture_start.take() {
            self.undo.commit_from(start);
            let cur = self.undo.current();
            if spec_allows_alpha_die_cut(&cur.spec) && cur.die_cut_enabled && self.artwork.is_some()
            {
                self.cached_contour = None;
                self.cached_contour_attempted = false;
                self.contour_dirty = true;
                self.contour_stale = false;
            }
            self.run_preflight();
            self.bump_revision();
        }
    }

    pub fn commit_gesture(&mut self) {
        self.finalize_pending_gesture();
    }

    pub fn pan_artwork(&mut self, dx_frac: f64, dy_frac: f64) {
        if !dx_frac.is_finite() || !dy_frac.is_finite() {
            return;
        }
        self.edit_design_live(|s| {
            s.transform.offset_x = (s.transform.offset_x + dx_frac).clamp(-2.0, 2.0);
            s.transform.offset_y = (s.transform.offset_y + dy_frac).clamp(-2.0, 2.0);
        });
    }

    pub fn zoom_artwork(&mut self, factor: f64) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        self.edit_design_live(|s| {
            s.transform.scale = (s.transform.scale * factor).clamp(0.1, 8.0);
        });
    }

    pub fn rotate_artwork(&mut self, delta_deg: f64) {
        if !delta_deg.is_finite() {
            return;
        }
        self.edit_design_live(|s| {
            let mut rot = (s.transform.rotation + delta_deg + 180.0).rem_euclid(360.0) - 180.0;
            if rot <= -180.0 {
                rot = 180.0;
            }
            s.transform.rotation = rot;
        });
    }

    pub fn set_camera(&mut self, yaw_rad: f32, pitch_rad: f32, zoom: f32) {
        if yaw_rad.is_finite() {
            let tau = std::f32::consts::TAU;
            self.camera_yaw =
                (yaw_rad + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI;
        }
        if pitch_rad.is_finite() {
            self.camera_pitch = pitch_rad.clamp(-1.4, 1.4);
        }
        if zoom.is_finite() {
            self.zoom = zoom.clamp(0.25, 4.0);
        }
    }

    pub fn set_styling_yaw(&mut self, yaw_deg: f64) {
        if yaw_deg.is_finite() {
            self.styling.yaw = yaw_deg.clamp(-45.0, 45.0);
        }
    }

    pub fn set_compare_tilt(&mut self, degrees: f32) {
        if degrees.is_finite() {
            let clamped = degrees.clamp(0.0, 90.0);
            self.compare_tilt_deg = clamped;
            self.compare_angle = if clamped < 15.0 {
                CompareAngle::Front
            } else if clamped > 78.0 {
                CompareAngle::Side
            } else {
                CompareAngle::Tilted
            };
        }
    }

    pub fn set_motion_dragging(&mut self, dragging: bool) {
        if !dragging
            && self
                .last_scrub_instant
                .is_some_and(|t| t.elapsed().as_secs_f64() > 0.08)
        {
            self.motion_pose.velocity = 0.0;
        }
        self.motion_dragging = dragging;
        if dragging {
            self.last_scrub_instant = None;
        }
    }

    #[must_use]
    pub fn is_motion_active(&self) -> bool {
        if self.motion_playing || self.motion_dragging {
            return true;
        }
        match self.motion.action {
            MotionAction::Shaker => {
                self.motion_pose.amount.abs() > 0.0015
                    || self.motion_pose.velocity.abs() > 0.005
                    || !self.shaker_sim.is_settled()
            }
            MotionAction::Swing => {
                self.motion_pose.amount.abs() > 0.0015 || self.motion_pose.velocity.abs() > 0.003
            }
            _ => false,
        }
    }

    pub fn motion_scrub(
        &mut self,
        amount: f64,
        angle: f64,
        side: f64,
    ) -> (MerchFrameEvents, AudioCue) {
        self.motion_playing = false;
        let before = self.motion_pose;
        let prev_amount = before.amount;
        if self.motion.action == MotionAction::Shaker {
            let target = if amount.is_finite() {
                amount.clamp(-1.0, 1.0)
            } else {
                before.amount
            };
            let now = std::time::Instant::now();
            let dt = self.last_scrub_instant.map_or(1.0 / 60.0, |prev| {
                now.duration_since(prev)
                    .as_secs_f64()
                    .clamp(1.0 / 240.0, 0.1)
            });
            self.last_scrub_instant = Some(now);
            let inst_vel = ((target - prev_amount) / dt).clamp(-8.0, 8.0);
            self.motion_pose.amount = target;
            self.motion_pose.velocity =
                (self.motion_pose.velocity * 0.40 + inst_vel * 0.60).clamp(-7.5, 7.5);
            if angle.is_finite() {
                self.motion_pose.angle = angle;
            }
            if side.is_finite() && side != 0.0 {
                self.motion_pose.side = side.signum();
            }
            let mut events = MerchFrameEvents::from_pose(&self.motion_pose, false, prev_amount);
            let cue = if self.motion_dragging {
                events.star_touching = false;
                events.star_impact_triggered = false;
                AudioCue::None
            } else {
                self.step_shaker(SHAKER_SCRUB_DT, &mut events)
            };
            return (events, cue);
        }
        self.motion_pose.amount = if self.motion.action == MotionAction::Swing {
            amount.clamp(-1.0, 1.0)
        } else {
            amount.clamp(0.0, 1.0)
        };
        if angle.is_finite() {
            self.motion_pose.angle = angle;
        }
        if side.is_finite() && side != 0.0 {
            self.motion_pose.side = side.signum();
        }
        self.motion_pose.velocity = if self.motion.action == MotionAction::Swing {
            let now = std::time::Instant::now();
            let dt = self.last_scrub_instant.map_or(1.0 / 60.0, |prev| {
                now.duration_since(prev)
                    .as_secs_f64()
                    .clamp(1.0 / 240.0, 0.1)
            });
            self.last_scrub_instant = Some(now);
            let inst_vel = ((self.motion_pose.amount - prev_amount) / dt).clamp(-8.0, 8.0);
            (self.motion_pose.velocity * 0.40 + inst_vel * 0.60).clamp(-7.5, 7.5)
        } else {
            0.0
        };
        let cue = cue_crossing(self.motion.action, &before, &self.motion_pose);
        let events =
            MerchFrameEvents::from_pose(&self.motion_pose, self.prev_star_touching, prev_amount);
        self.prev_star_touching = events.star_touching;
        (events, cue)
    }

    pub fn motion_tick(&mut self, dt_secs: f64) -> (MerchFrameEvents, AudioCue) {
        let before = self.motion_pose;
        let prev_amount = before.amount;
        if self.motion.action == MotionAction::Shaker {
            let valid = dt_secs.is_finite() && dt_secs > 0.0;
            let dt = if valid { dt_secs.min(0.1) } else { 0.0 };
            if valid {
                if self.motion_playing {
                    let next_t = (self.motion_pose.time + dt) % MOTION_DURATION_SECS;
                    let dir = Some(MotionDirection {
                        angle: self.motion_pose.angle,
                        side: self.motion_pose.side,
                    });
                    self.motion_pose = perform_motion(MotionAction::Shaker, next_t, dir);
                } else if self.motion_dragging {
                    // Never fight the user's hand while dragging; gently decay flick velocity.
                    self.motion_pose.velocity *= (-14.0 * dt).exp();
                } else {
                    shaker_spring_return(&mut self.motion_pose, dt);
                }
            }
            let mut events = MerchFrameEvents::from_pose(&self.motion_pose, false, prev_amount);
            let cue = if valid {
                self.step_shaker(dt, &mut events)
            } else {
                events.star_touching = false;
                events.star_impact_triggered = false;
                AudioCue::None
            };
            if valid && !self.motion_playing && !self.motion_dragging && !self.is_motion_active() {
                self.motion_pose.amount = 0.0;
                self.motion_pose.velocity = 0.0;
                events.pose_amount = 0.0;
                events.pose_velocity = 0.0;
            }
            return (events, cue);
        }
        if self.motion_playing && dt_secs.is_finite() && dt_secs > 0.0 {
            let dt = dt_secs.min(0.1);
            if self.motion.action == MotionAction::Swing && self.motion_pose.time <= 0.0 {
                swing(&mut self.motion_pose, dt);
            } else {
                let next_t = (self.motion_pose.time + dt) % MOTION_DURATION_SECS;
                let dir = Some(MotionDirection {
                    angle: self.motion_pose.angle,
                    side: self.motion_pose.side,
                });
                self.motion_pose = perform_motion(self.motion.action, next_t, dir);
            }
        } else if self.motion.action == MotionAction::Swing && dt_secs.is_finite() && dt_secs > 0.0
        {
            let dt = dt_secs.min(0.1);
            if self.motion_dragging {
                self.motion_pose.velocity *= (-12.0 * dt).exp();
            } else {
                swing(&mut self.motion_pose, dt);
                if !self.is_motion_active() {
                    self.motion_pose.amount = 0.0;
                    self.motion_pose.velocity = 0.0;
                }
            }
        }
        let cue = cue_crossing(self.motion.action, &before, &self.motion_pose);
        let events =
            MerchFrameEvents::from_pose(&self.motion_pose, self.prev_star_touching, prev_amount);
        self.prev_star_touching = events.star_touching;
        (events, cue)
    }

    pub fn turntable_tick(&mut self, dt_secs: f64) -> (f32, f32, f32, bool) {
        if !self.turntable_playing || !dt_secs.is_finite() || dt_secs <= 0.0 {
            return (
                self.camera_yaw,
                self.camera_pitch,
                self.zoom,
                self.turntable_playing,
            );
        }
        let dt = dt_secs.min(0.1);
        self.turntable_phase =
            (self.turntable_phase + dt / self.turntable.speed.duration_secs()).rem_euclid(1.0);
        let target = sample_turntable_pose(
            self.turntable.preset,
            self.turntable_phase,
            self.turntable_anchor_yaw,
            self.turntable_anchor_pitch,
            self.turntable_anchor_zoom,
        );
        self.turntable_blend_elapsed = (self.turntable_blend_elapsed + dt).min(1.0);
        let b = smootherstep(self.turntable_blend_elapsed / 0.28) as f32;
        let yaw = if b < 1.0 {
            wrap_angle_rad(
                self.turntable_blend_from.0
                    + shortest_angle_delta(self.turntable_blend_from.0, target.yaw) * b,
            )
        } else {
            target.yaw
        };
        let pitch = self.turntable_blend_from.1 + (target.pitch - self.turntable_blend_from.1) * b;
        let zoom = self.turntable_blend_from.2 + (target.zoom - self.turntable_blend_from.2) * b;
        self.camera_yaw = yaw;
        self.camera_pitch = pitch;
        self.zoom = zoom;
        self.stage_time_secs = target.shimmer_time;
        (yaw, pitch, zoom, true)
    }

    pub fn dispatch_command(&mut self, command_json: &str) -> Result<String, String> {
        let cmd: MerchCommand = serde_json::from_str(command_json).map_err(|e| e.to_string())?;
        match cmd {
            MerchCommand::SelectTemplate { id } => {
                if self.undo.current().spec.id == id {
                    // Re-selecting the active template ID is a no-op so user overrides & undo stay intact.
                    return Ok(self.state_json());
                }
                let spec = find_builtin_template(&id)
                    .ok_or_else(|| format!("Unknown template id: {id}"))?;
                self.finalize_pending_gesture();
                let mut next = self.undo.current().clone();
                if spec.transparent_background
                    || spec.bleed_mm <= 0.0
                    || spec_allows_alpha_die_cut(&spec)
                {
                    next.bleed_fill = BleedFillMode::None;
                }
                if effective_cut_policy(&spec).default_mode == PrintCutMode::Alpha {
                    next.die_cut_enabled = true;
                }
                next.spec = spec;
                self.undo.commit(next);
                self.zoom = 1.0;
                self.invalidate_geometry_cache();
                self.run_preflight();
            }
            MerchCommand::UpdateSpec { patch } => {
                let mut val =
                    serde_json::to_value(&self.undo.current().spec).map_err(|e| e.to_string())?;
                if let (Some(base_obj), Some(patch_obj)) = (val.as_object_mut(), patch.as_object())
                {
                    for (k, v) in patch_obj {
                        base_obj.insert(k.clone(), v.clone());
                    }
                }
                let updated: PrintTemplateSpec =
                    serde_json::from_value(val).map_err(|e| e.to_string())?;
                let sanitized = sanitize_print_template_spec(&updated);
                if sanitized != self.undo.current().spec {
                    self.finalize_pending_gesture();
                    let mut next = self.undo.current().clone();
                    next.spec = sanitized;
                    self.undo.commit(next);
                    self.invalidate_geometry_cache();
                    self.run_preflight();
                }
            }
            MerchCommand::ResetSpec => {
                let cur_id = self.undo.current().spec.id.clone();
                if let Some(preset) = find_builtin_template(&cur_id) {
                    if preset != self.undo.current().spec {
                        self.finalize_pending_gesture();
                        let mut next = self.undo.current().clone();
                        next.spec = preset;
                        self.undo.commit(next);
                        self.invalidate_geometry_cache();
                        self.run_preflight();
                    }
                }
            }
            MerchCommand::SetTransform { transform, live } => {
                if live {
                    if self.gesture_start.is_none() {
                        self.gesture_start = Some(self.undo.current().clone());
                    }
                    if self.undo.current().transform != transform {
                        let mut next = self.undo.current().clone();
                        next.transform = transform;
                        self.undo.replace_current(next);
                    }
                    self.invalidate_transform_cache(true);
                } else {
                    if let Some(start) = self.gesture_start.take() {
                        if self.undo.current().transform != transform {
                            let mut next = self.undo.current().clone();
                            next.transform = transform;
                            self.undo.replace_current(next);
                        }
                        self.undo.commit_from(start);
                    } else if self.undo.current().transform != transform {
                        let mut next = self.undo.current().clone();
                        next.transform = transform;
                        self.undo.commit(next);
                    }
                    self.invalidate_transform_cache(false);
                    self.run_preflight();
                }
            }
            MerchCommand::FitArtwork { mode } => {
                if let Some(ref art) = self.artwork {
                    let cur = self.undo.current();
                    let target_transform = match mode.as_str() {
                        "center" => {
                            let mut t = cur.transform;
                            t.offset_x = 0.0;
                            t.offset_y = 0.0;
                            t
                        }
                        "reset" => PrintArtworkTransform::default(),
                        "contain" | "cover" => {
                            let fit_mode = if mode == "contain" {
                                FitMode::Contain
                            } else {
                                FitMode::Cover
                            };
                            let sheet = print_template_pixel_size(&cur.spec);
                            fit_print_artwork(
                                [sheet[0] as f64, sheet[1] as f64],
                                [art.width as f64, art.height as f64],
                                fit_mode,
                                cur.transform.rotation,
                            )
                            .map_err(|e| e.to_string())?
                        }
                        other => return Err(format!("Unknown fit mode: {other}")),
                    };
                    if target_transform != cur.transform {
                        self.finalize_pending_gesture();
                        let mut next = self.undo.current().clone();
                        next.transform = target_transform;
                        self.undo.commit(next);
                        self.invalidate_geometry_cache();
                        self.run_preflight();
                    }
                }
            }
            MerchCommand::ToggleGuide { role } => {
                self.finalize_pending_gesture();
                let mut next = self.undo.current().clone();
                if let Some(pos) = next.hidden_guides.iter().position(|&r| r == role) {
                    next.hidden_guides.remove(pos);
                } else {
                    next.hidden_guides.push(role);
                }
                self.undo.commit(next);
            }
            MerchCommand::SetDieCut { enabled } => {
                if enabled != self.undo.current().die_cut_enabled {
                    self.finalize_pending_gesture();
                    let mut next = self.undo.current().clone();
                    next.die_cut_enabled = enabled;
                    self.undo.commit(next);
                    self.invalidate_geometry_cache();
                    self.run_preflight();
                }
            }
            MerchCommand::SetBleedFill { mode } => {
                let cur = self.undo.current();
                let effective_mode = if cur.spec.transparent_background
                    || cur.spec.bleed_mm <= 0.0
                    || spec_allows_alpha_die_cut(&cur.spec)
                {
                    BleedFillMode::None
                } else {
                    mode
                };
                if effective_mode != cur.bleed_fill {
                    self.finalize_pending_gesture();
                    let mut next = self.undo.current().clone();
                    next.bleed_fill = effective_mode;
                    self.undo.commit(next);
                    self.run_preflight();
                }
            }
            MerchCommand::Undo => {
                self.finalize_pending_gesture();
                if self.undo.undo().is_some() {
                    self.invalidate_geometry_cache();
                    self.run_preflight();
                }
            }
            MerchCommand::Redo => {
                self.finalize_pending_gesture();
                if self.undo.redo().is_some() {
                    self.invalidate_geometry_cache();
                    self.run_preflight();
                }
            }
            MerchCommand::SetViewMode { mode } => {
                self.view_mode = mode;
                self.motion_dragging = false;
                self.last_scrub_instant = None;
                if mode == StageViewMode::Flat {
                    self.motion_playing = false;
                }
                if mode != StageViewMode::Mockup3d {
                    self.turntable_playing = false;
                }
            }
            MerchCommand::SetTheme { theme } => {
                self.theme = theme;
            }
            MerchCommand::SetThickness { mm } => {
                if mm.is_finite() {
                    let clamped = mm.clamp(0.01, 100.0);
                    let id = self.undo.current().spec.id.clone();
                    self.thicknesses_mm.insert(id, clamped);
                }
            }
            MerchCommand::SetStyling { styling } => {
                self.styling = styling;
            }
            MerchCommand::ResetStyling => {
                self.styling = ShowcaseStyling::default();
            }
            MerchCommand::SetPoster { poster } => {
                self.poster = poster;
            }
            MerchCommand::SetMotion { motion } => {
                let changed_action = motion.action != self.motion.action;
                self.motion = motion;
                if changed_action {
                    self.motion_dragging = false;
                    self.last_scrub_instant = None;
                    self.motion_pose = rest_pose();
                    self.prev_star_touching = false;
                    self.reset_shaker();
                }
            }
            MerchCommand::SetMotionPlaying { playing } => {
                self.motion_playing = playing;
                if playing && self.motion_pose.time >= MOTION_DURATION_SECS - 0.01 {
                    self.motion_pose.time = 0.0;
                }
            }
            MerchCommand::ResetMotion => {
                self.motion_playing = false;
                self.motion_dragging = false;
                self.last_scrub_instant = None;
                self.motion_pose = rest_pose();
                self.prev_star_touching = false;
                self.reset_shaker();
            }
            MerchCommand::SetTurntable {
                turntable,
                autoplay,
            } => {
                let preset_changed = turntable.preset != self.turntable.preset;
                self.turntable = turntable;
                if autoplay || (self.turntable_playing && preset_changed) {
                    self.turntable_anchor_yaw = self.camera_yaw;
                    self.turntable_anchor_pitch = self.camera_pitch;
                    self.turntable_anchor_zoom = self.zoom;
                    self.turntable_blend_from = (self.camera_yaw, self.camera_pitch, self.zoom);
                    self.turntable_blend_elapsed = 0.0;
                    self.turntable_phase = 0.0;
                    self.turntable_playing = true;
                }
            }
            MerchCommand::SetTurntablePlaying { playing } => {
                if playing && !self.turntable_playing {
                    self.turntable_anchor_yaw = self.camera_yaw;
                    self.turntable_anchor_pitch = self.camera_pitch;
                    self.turntable_anchor_zoom = self.zoom;
                    self.turntable_blend_from = (self.camera_yaw, self.camera_pitch, self.zoom);
                    self.turntable_blend_elapsed = 0.0;
                    self.turntable_phase = 0.0;
                    self.turntable_playing = true;
                } else if !playing {
                    self.turntable_playing = false;
                }
            }
            MerchCommand::SetCompare { reference, angle } => {
                self.compare_ref = reference;
                self.compare_angle = angle;
                self.compare_tilt_deg = angle.tilt_deg();
            }
            MerchCommand::SetCompareTilt { degrees } => {
                if degrees.is_finite() {
                    let clamped = degrees.clamp(0.0, 90.0);
                    self.compare_tilt_deg = clamped;
                    self.compare_angle = if clamped < 15.0 {
                        CompareAngle::Front
                    } else if clamped > 78.0 {
                        CompareAngle::Side
                    } else {
                        CompareAngle::Tilted
                    };
                }
            }
            MerchCommand::ResetThickness => {
                let id = self.undo.current().spec.id.clone();
                self.thicknesses_mm.remove(&id);
            }
            MerchCommand::SetSoftProof { enabled } => {
                self.soft_proof = enabled;
            }
            MerchCommand::RunPreflight => {
                self.run_preflight();
            }
        }
        self.bump_revision();
        Ok(self.state_json())
    }

    #[must_use]
    pub fn state_json(&self) -> String {
        let cur = self.undo.current();
        let has_pending_change = self
            .gesture_start
            .as_ref()
            .is_some_and(|start| !start.approx_eq(cur));
        let snap = MerchStateSnapshot {
            state_revision: self.state_revision,
            spec: cur.spec.clone(),
            pixel_size: print_template_pixel_size(&cur.spec),
            transform: cur.transform,
            hidden_guides: cur.hidden_guides.clone(),
            die_cut_enabled: cur.die_cut_enabled,
            bleed_fill: cur.bleed_fill,
            can_undo: self.undo.can_undo() || has_pending_change,
            can_redo: !has_pending_change && self.undo.can_redo(),
            has_artwork: self.artwork.is_some(),
            artwork_name: self
                .artwork
                .as_ref()
                .map_or_else(String::new, |a| a.name.clone()),
            artwork_size: self
                .artwork
                .as_ref()
                .map_or([0, 0], |a| [a.width, a.height]),
            artwork_has_transparency: self.artwork.as_ref().is_some_and(|a| a.has_transparency),
            has_foil_mask: self.foil_mask.is_some(),
            has_text_overlay: self.has_text_overlay,
            thickness_mm: self.active_thickness(),
            example_thickness: !self.thicknesses_mm.contains_key(&cur.spec.id),
            view_mode: self.view_mode,
            theme: self.theme,
            styling: self.styling.clone(),
            poster: self.poster.clone(),
            motion: self.motion.clone(),
            motion_playing: self.motion_playing,
            motion_pose: self.motion_pose,
            turntable: self.turntable,
            turntable_playing: self.turntable_playing,
            turntable_phase: self.turntable_phase,
            compare_ref: self.compare_ref,
            compare_angle: self.compare_angle,
            compare_tilt_deg: self.compare_tilt_deg,
            soft_proof: self.soft_proof,
            camera_yaw: self.camera_yaw,
            camera_pitch: self.camera_pitch,
            zoom: self.zoom,
            preflight: self.cached_preflight.clone(),
        };
        serde_json::to_string(&snap).unwrap_or_else(|_| "{}".to_owned())
    }

    pub fn delivery_filename(&self, kind: DeliveryKind) -> String {
        let stem = self.artwork.as_ref().map_or("saier", |a| a.name.as_str());
        delivery_filename(stem, &self.undo.current().spec, kind)
    }

    pub fn export_sheet_png(&mut self, kind: ExportKind) -> Result<Vec<u8>, String> {
        self.ensure_authoritative_sample_and_contour();
        let cur = self.undo.current();
        let (art_slice, art_size) = match &self.artwork {
            Some(art) => (Some(art.rgba.as_slice()), [art.width, art.height]),
            None => (None, [1, 1]),
        };
        export_sheet_png_with_bleed(
            &cur.spec,
            art_slice,
            art_size,
            cur.transform,
            kind,
            self.cached_contour.as_ref(),
            cur.bleed_fill,
        )
        .map_err(|e| e.to_string())
    }

    pub fn export_print_bundle_zip(&mut self) -> Result<Vec<u8>, String> {
        self.ensure_authoritative_sample_and_contour();
        let cur = self.undo.current();
        let stem = self.artwork.as_ref().map_or("saier", |a| a.name.as_str());
        let (art_slice, art_size, has_transparency) = match &self.artwork {
            Some(art) => (
                Some(art.rgba.as_slice()),
                [art.width, art.height],
                art.has_transparency,
            ),
            None => (None, [1, 1], false),
        };
        export_print_bundle_zip(
            stem,
            &cur.spec,
            art_slice,
            art_size,
            cur.transform,
            self.cached_contour.as_ref(),
            cur.bleed_fill,
            has_transparency,
        )
        .map_err(|e| e.to_string())
    }

    pub fn export_print_pdf(&mut self, cmyk: bool) -> Result<Vec<u8>, String> {
        self.ensure_authoritative_sample_and_contour();
        let cur = self.undo.current();
        let (art_slice, art_size) = match &self.artwork {
            Some(art) => (Some(art.rgba.as_slice()), [art.width, art.height]),
            None => (None, [1, 1]),
        };
        let (w, h, rgba) = render_sheet_rgba_with_bleed(
            &cur.spec,
            art_slice,
            art_size,
            cur.transform,
            ExportKind::Print,
            self.cached_contour.as_ref(),
            cur.bleed_fill,
        )
        .map_err(|e| e.to_string())?;
        export_print_pdf(
            &cur.spec,
            &rgba,
            w,
            h,
            cmyk,
            self.cached_contour.as_ref(),
            None,
        )
        .map_err(|e| e.to_string())
    }

    pub fn export_print_psd(&mut self, cmyk: bool) -> Result<Vec<u8>, String> {
        self.ensure_authoritative_sample_and_contour();
        let cur = self.undo.current();
        let (art_slice, art_size, has_transparency) = match &self.artwork {
            Some(art) => (
                Some(art.rgba.as_slice()),
                [art.width, art.height],
                art.has_transparency,
            ),
            None => (None, [1, 1], false),
        };
        let (w, h, print_rgba) = render_sheet_rgba_with_bleed(
            &cur.spec,
            art_slice,
            art_size,
            cur.transform,
            ExportKind::Print,
            self.cached_contour.as_ref(),
            cur.bleed_fill,
        )
        .map_err(|e| e.to_string())?;

        let white_ink = if cur.spec.category == PrintTemplateCategory::Acrylic && has_transparency {
            art_slice.and_then(|bytes| {
                render_white_ink_sheet_rgba(&cur.spec, bytes, art_size, cur.transform)
                    .ok()
                    .map(|(_, _, mask)| mask)
            })
        } else {
            None
        };
        let (_, _, guides_rgba) =
            render_guides_overlay_rgba(&cur.spec, self.cached_contour.as_ref());

        let mut layers = vec![PsdLayer {
            name: "印刷稿（含出血）",
            rgba: &print_rgba,
            visible: true,
        }];
        if let Some(ref mask) = white_ink {
            layers.push(PsdLayer {
                name: "白墨层（自动生成）",
                rgba: mask,
                visible: true,
            });
        }
        layers.push(PsdLayer {
            name: "刀模与裁切参考",
            rgba: &guides_rgba,
            visible: false,
        });
        export_layered_psd(w, h, cur.spec.dpi, cmyk, &layers, &print_rgba)
            .map_err(|e| e.to_string())
    }

    pub fn export_guide_svg(&mut self) -> String {
        self.ensure_authoritative_sample_and_contour();
        export_guide_svg(&self.undo.current().spec, self.cached_contour.as_ref())
    }

    pub fn render_motion_frame_rgba(
        &mut self,
        time_secs: f64,
        width: u32,
        height: u32,
    ) -> Result<(Vec<u8>, MerchFrameEvents, AudioCue), String> {
        self.ensure_headless_renderer()?;
        self.ensure_authoritative_sample_and_contour();
        self.sync_contour_mask_to_renderer();

        let before = self.motion_pose;
        let dir = Some(MotionDirection {
            angle: before.angle,
            side: before.side,
        });
        let pose = perform_motion(self.motion.action, time_secs.max(0.0), dir);
        let mut cue = cue_crossing(self.motion.action, &before, &pose);
        let mut events = MerchFrameEvents::from_pose(&pose, self.prev_star_touching, before.amount);
        self.prev_star_touching = events.star_touching;

        let mut params = self.build_stage_params();
        params.view_mode = StageViewMode::Motion;
        params.motion_pose = pose;
        if self.motion.action == MotionAction::Shaker {
            // Deterministic export timeline; never mutates the live interactive `shaker_sim`.
            let snap = simulate_shaker_at_time(time_secs);
            params.shaker_beads = snap.beads;
            params.shaker_impact = snap.impact_intensity;
            self.prev_star_touching = false;
            events.star_touching = false;
            events.star_impact_triggered = snap.clink;
            cue = if snap.clink {
                AudioCue::Clink
            } else {
                AudioCue::None
            };
        }

        let rgba = self
            .renderer
            .as_mut()
            .unwrap()
            .render_offscreen_rgba(&params, width, height)
            .map_err(|e| e.to_string())?;
        Ok((rgba, events, cue))
    }

    pub fn render_turntable_frame_rgba(
        &mut self,
        phase: f64,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        self.ensure_headless_renderer()?;
        self.ensure_authoritative_sample_and_contour();
        self.sync_contour_mask_to_renderer();
        let (anchor_yaw, anchor_pitch, anchor_zoom) = if self.turntable_playing {
            (
                self.turntable_anchor_yaw,
                self.turntable_anchor_pitch,
                self.turntable_anchor_zoom,
            )
        } else {
            (self.camera_yaw, self.camera_pitch, self.zoom)
        };
        let pose = sample_turntable_pose(
            self.turntable.preset,
            phase,
            anchor_yaw,
            anchor_pitch,
            anchor_zoom,
        );
        let mut params = self.build_stage_params();
        params.view_mode = StageViewMode::Mockup3d;
        params.camera_yaw = pose.yaw;
        params.camera_pitch = pose.pitch;
        params.zoom = pose.zoom;
        params.stage_time_secs = pose.shimmer_time;
        self.renderer
            .as_mut()
            .unwrap()
            .render_offscreen_rgba(&params, width, height)
            .map_err(|e| e.to_string())
    }

    pub fn export_stage_png(
        &mut self,
        view_mode: StageViewMode,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        self.ensure_headless_renderer()?;
        self.ensure_authoritative_sample_and_contour();
        self.sync_contour_mask_to_renderer();
        let mut params = self.build_stage_params();
        params.view_mode = view_mode;
        let rgba = self
            .renderer
            .as_mut()
            .unwrap()
            .render_offscreen_rgba(&params, width, height)
            .map_err(|e| e.to_string())?;
        let dpi = self.undo.current().spec.dpi;
        encode_rgba_png_with_dpi(&rgba, width, height, dpi).map_err(|e| e.to_string())
    }

    pub fn synthesize_soundtrack_pcm(&self) -> Vec<f32> {
        let dir = Some(MotionDirection {
            angle: self.motion_pose.angle,
            side: self.motion_pose.side,
        });
        synthesize_soundtrack_pcm(self.motion.action, dir)
    }

    pub fn save_project_bytes(&self) -> Result<Vec<u8>, String> {
        let cur = self.undo.current();
        let artwork_png = match &self.artwork {
            Some(art) => Some(
                encode_rgba_png_with_dpi(&art.rgba, art.width, art.height, cur.spec.dpi)
                    .map_err(|e| e.to_string())?,
            ),
            None => None,
        };
        let foil_png = match &self.foil_mask {
            Some(f) => Some(
                encode_rgba_png_with_dpi(&f.rgba, f.width, f.height, cur.spec.dpi)
                    .map_err(|e| e.to_string())?,
            ),
            None => None,
        };
        let project = MerchProject {
            manifest: MerchProjectManifest {
                schema: MERCH_PROJECT_SCHEMA.to_owned(),
                spec: cur.spec.clone(),
                transform: cur.transform,
                hidden_guides: cur.hidden_guides.clone(),
                die_cut_enabled: cur.die_cut_enabled,
                bleed_fill: cur.bleed_fill,
                thicknesses_mm: self.thicknesses_mm.clone(),
                styling: self.styling.clone(),
                poster: self.poster.clone(),
                motion: self.motion.clone(),
                turntable: self.turntable,
                assets: MerchAssetRefs {
                    artwork_path: artwork_png
                        .as_ref()
                        .map(|_| "assets/artwork.png".to_owned()),
                    foil_mask_path: foil_png.as_ref().map(|_| "assets/foil-mask.png".to_owned()),
                    preview_path: None,
                },
            },
            assets: MerchProjectAssets {
                artwork: artwork_png,
                foil_mask: foil_png,
                preview_png: None,
            },
        };
        project.to_zip_bytes().map_err(|e| e.to_string())
    }

    /// Decode PNG bytes and import them as the active artwork (used by MCP & headless callers).
    pub fn import_png_bytes(&mut self, bytes: &[u8], name: String) -> Result<(), String> {
        let (w, h, rgba) = decode_png_rgba(bytes)?;
        self.set_artwork_rgba(&rgba, w, h, name)
    }

    pub fn load_project_bytes(&mut self, bytes: &[u8]) -> Result<(), String> {
        let project = MerchProject::from_zip_bytes(bytes).map_err(|e| e.to_string())?;
        let m = project.manifest;

        let art = match project.assets.artwork {
            Some(png_bytes) => {
                let (w, h, rgba) = decode_png_rgba(&png_bytes)?;
                let has_transparency = rgba.iter().skip(3).step_by(4).any(|&a| a < 38);
                Some(RawImage {
                    width: w,
                    height: h,
                    rgba,
                    name: "artwork.png".to_owned(),
                    has_transparency,
                })
            }
            None => None,
        };
        let foil = match project.assets.foil_mask {
            Some(png_bytes) => {
                let (w, h, rgba) = decode_png_rgba(&png_bytes)?;
                Some(RawImage {
                    width: w,
                    height: h,
                    rgba,
                    name: "foil-mask.png".to_owned(),
                    has_transparency: true,
                })
            }
            None => None,
        };

        if let Some(ref mut r) = self.renderer {
            if let Some(ref a) = art {
                r.set_artwork(a.width, a.height, a.rgba.clone());
            }
            match &foil {
                Some(f) => r.set_foil_mask(f.width, f.height, f.rgba.clone()),
                None => r.clear_foil_mask(),
            }
        }

        self.artwork = art;
        self.foil_mask = foil;
        self.thicknesses_mm = m.thicknesses_mm;
        self.styling = m.styling;
        self.poster = m.poster;
        self.motion = m.motion;
        self.motion_playing = false;
        self.motion_dragging = false;
        self.last_scrub_instant = None;
        self.motion_pose = rest_pose();
        self.prev_star_touching = false;
        self.reset_shaker();
        self.turntable = m.turntable;
        self.turntable_playing = false;
        self.turntable_phase = 0.0;
        self.undo.clear(Some(MerchDesignSnapshot {
            spec: sanitize_print_template_spec(&m.spec),
            transform: m.transform,
            hidden_guides: m.hidden_guides,
            die_cut_enabled: m.die_cut_enabled,
            bleed_fill: m.bleed_fill,
            artwork_id: self.artwork.as_ref().map(|_| "artwork".to_owned()),
        }));
        self.gesture_start = None;
        self.invalidate_geometry_cache();
        self.run_preflight();
        self.bump_revision();
        Ok(())
    }
}
