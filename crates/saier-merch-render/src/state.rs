//! Shared stage view state, uniform types, and motion/haptic events for `saier-merch-render`.

use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};

use saier_merch_core::artwork::PrintArtworkTransform;
use saier_merch_core::die_cut::DieCutContourResult;
use saier_merch_core::motion::{rest_pose, star_drop, MotionAction, MotionPose};
use saier_merch_core::project::{
    MerchFinish, MerchFoil, MerchPalette, MotionPreferences, PosterScene, PosterSettings,
    ShowcaseStyling,
};
use saier_merch_core::shaker::{ShakerSim, SHAKER_BEAD_SLOTS};
use saier_merch_core::template::{
    is_die_cut_sticker, PrintGuideRole, PrintTemplateShape, PrintTemplateSpec,
};

/// Active visual view mode in the native merch stage.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StageViewMode {
    #[default]
    Flat,
    Showcase,
    Mockup3d,
    Booth,
    Compare,
    Motion,
}

impl StageViewMode {
    #[must_use]
    pub const fn as_u32(self) -> u32 {
        match self {
            Self::Flat => 0,
            Self::Showcase => 1,
            Self::Mockup3d => 2,
            Self::Booth => 3,
            Self::Compare => 4,
            Self::Motion => 5,
        }
    }
}

/// Physical reference object for `StageViewMode::Compare`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CompareReference {
    #[default]
    Coin2019,
    Coin1999,
    BankCard,
}

impl CompareReference {
    /// Physical `[width_mm, height_mm, thickness_mm]` dimensions matching `apps/merch/src/references.ts`.
    #[must_use]
    pub const fn dimensions_mm(self) -> [f64; 3] {
        match self {
            Self::Coin2019 => [22.25, 22.25, 1.84],
            Self::Coin1999 => [25.0, 25.0, 1.85],
            Self::BankCard => [85.60, 53.98, 0.76],
        }
    }

    #[must_use]
    pub const fn as_u32(self) -> u32 {
        match self {
            Self::Coin2019 => 0,
            Self::Coin1999 => 1,
            Self::BankCard => 2,
        }
    }
}

/// Camera tilt preset for `StageViewMode::Compare`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CompareAngle {
    Front,
    #[default]
    Tilted,
    Side,
}

impl CompareAngle {
    /// Tilt angle in degrees (0° = front, 60° = tilted, 90° = side edge).
    #[must_use]
    pub const fn tilt_deg(self) -> f32 {
        match self {
            Self::Front => 0.0,
            Self::Tilted => 60.0,
            Self::Side => 90.0,
        }
    }
}

/// Light/dark studio appearance theme.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StageTheme {
    #[default]
    Light,
    Dark,
}

/// Complete rendering parameters pushed from the controller into the `wgpu` stage.
#[derive(Clone, Debug)]
pub struct MerchStageParams {
    pub spec: PrintTemplateSpec,
    pub transform: PrintArtworkTransform,
    pub hidden_guides: Vec<PrintGuideRole>,
    pub die_cut_enabled: bool,
    pub contour: Option<DieCutContourResult>,
    pub thickness_mm: f64,
    pub styling: ShowcaseStyling,
    pub poster: PosterSettings,
    pub motion: MotionPreferences,
    pub motion_pose: MotionPose,
    pub view_mode: StageViewMode,
    pub compare_ref: CompareReference,
    pub compare_angle: CompareAngle,
    pub compare_tilt_deg: f32,
    pub theme: StageTheme,
    pub camera_yaw: f32,
    pub camera_pitch: f32,
    pub zoom: f32,
    pub stage_time_secs: f32,
    pub soft_proof: bool,
    pub has_artwork: bool,
    pub artwork_size: [u32; 2],
    pub has_foil_mask: bool,
    pub has_text_overlay: bool,
    pub text_overlay_size: [u32; 2],
    /// Packed crystal heart shaker beads (`[cx, cy, rot_rad, radius + kind + color * 10]`).
    pub shaker_beads: [[f32; 4]; SHAKER_BEAD_SLOTS],
    /// Decaying shaker bead impact intensity `0.0..=1.0`.
    pub shaker_impact: f32,
}

impl MerchStageParams {
    #[must_use]
    pub fn new(spec: PrintTemplateSpec) -> Self {
        let thickness_mm = if is_die_cut_sticker(&spec) { 0.32 } else { 3.0 };
        Self {
            spec,
            transform: PrintArtworkTransform::default(),
            hidden_guides: Vec::new(),
            die_cut_enabled: true,
            contour: None,
            thickness_mm,
            styling: ShowcaseStyling::default(),
            poster: PosterSettings::default(),
            motion: MotionPreferences::default(),
            motion_pose: rest_pose(),
            view_mode: StageViewMode::Flat,
            compare_ref: CompareReference::Coin2019,
            compare_angle: CompareAngle::Tilted,
            compare_tilt_deg: CompareAngle::Tilted.tilt_deg(),
            theme: StageTheme::Light,
            camera_yaw: -0.45,
            camera_pitch: 0.18,
            zoom: 1.0,
            stage_time_secs: 0.0,
            soft_proof: false,
            has_artwork: false,
            artwork_size: [1, 1],
            has_foil_mask: false,
            has_text_overlay: false,
            text_overlay_size: [1, 1],
            shaker_beads: ShakerSim::new().pack_beads(),
            shaker_impact: 0.0,
        }
    }
}

/// Per-frame motion and haptic event snapshot returned to native hosts.
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct MerchFrameEvents {
    pub pose_amount: f64,
    pub pose_velocity: f64,
    pub star_x: f64,
    pub star_touching: bool,
    pub star_impact_triggered: bool,
    pub peel_delta: f64,
}

impl MerchFrameEvents {
    #[must_use]
    pub fn from_pose(pose: &MotionPose, prev_touching: bool, prev_amount: f64) -> Self {
        let drop = star_drop(pose);
        Self {
            pose_amount: pose.amount,
            pose_velocity: pose.velocity,
            star_x: drop.x,
            star_touching: drop.touching,
            star_impact_triggered: drop.touching && !prev_touching,
            peel_delta: (pose.amount - prev_amount).abs(),
        }
    }
}

/// 16-byte-aligned GPU uniform buffer shared with `shader.wgsl`.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct StageUniforms {
    /// `[viewport_w, viewport_h, sheet_aspect (w/h), art_aspect (w/h)]`
    pub viewport_sheet: [f32; 4],
    /// `[offset_x, offset_y, scale, rotation_rad]`
    pub art_transform: [f32; 4],
    /// `[view_mode, is_dark, finish, foil]` (all encoded as f32 ints)
    pub mode_flags: [f32; 4],
    /// `[yaw_rad, pitch_rad, zoom, gloss_0_1]`
    pub camera_craft: [f32; 4],
    /// `[shadow, ring, cutout, soft_proof]`
    pub toggles: [f32; 4],
    /// `[shape, bleed_x_norm, bleed_y_norm, corner_norm]`
    pub shape_params: [f32; 4],
    /// `[safe_x_norm, safe_top_norm, safe_bottom_norm, spine_norm]`
    pub safe_params: [f32; 4],
    /// `[punch_cx, punch_cy, punch_r_norm, has_punch]`
    pub punch_params: [f32; 4],
    /// `[slot_w_norm, slot_h_norm, has_slot, thickness_ratio]`
    pub slot_params: [f32; 4],
    /// `[poster_scene (0=card,1=bag), poster_palette (0=sakura,1=sky,2=oat), show_guides, show_trim_mask]`
    pub poster_params: [f32; 4],
    /// `[mask_opacity, trim_w_mm, trim_h_mm, thickness_mm]`
    pub dim_params: [f32; 4],
    /// `[ref_w_mm, ref_h_mm, ref_thick_mm, compare_ref_kind]`
    pub ref_params: [f32; 4],
    /// `[compare_tilt_rad, motion_action, motion_amount, motion_velocity]`
    pub motion_a: [f32; 4],
    /// `[motion_angle, motion_side, motion_time, star_x_norm]`
    pub motion_b: [f32; 4],
    /// `[has_artwork, has_foil_mask, has_text_overlay, has_contour_mask]`
    pub tex_flags: [f32; 4],
    /// `[star_touching, text_aspect (w/h), hide_bleed_trim_safe_mask, trim_only_flag]`
    pub extra: [f32; 4],
    /// `[output_is_srgb, category_id (0=badge,1=book,2=acrylic,3=paper), is_clear_card, cut (0=trim,1=die,2=vinyl)]`
    pub style_extra: [f32; 4],
    /// Crystal heart shaker beads: `[cx, cy, rot_rad, radius + kind * 1 + color * 10]` in the
    /// Y-down heart frame (see `saier_merch_core::shaker`). Slots `14..16` are zeroed.
    pub shaker_beads: [[f32; 4]; SHAKER_BEAD_SLOTS],
}

impl StageUniforms {
    #[must_use]
    pub fn from_params(params: &MerchStageParams, viewport_w: f32, viewport_h: f32) -> Self {
        Self::from_params_with_srgb(params, viewport_w, viewport_h, true)
    }

    #[must_use]
    pub fn from_params_with_srgb(
        params: &MerchStageParams,
        viewport_w: f32,
        viewport_h: f32,
        output_is_srgb: bool,
    ) -> Self {
        use saier_merch_core::template::{
            print_template_total_height_mm, print_template_total_width_mm, PrintTemplateCategory,
        };

        let s = &params.spec;
        let total_w = print_template_total_width_mm(s).max(1.0);
        let total_h = print_template_total_height_mm(s).max(1.0);
        let sheet_aspect = (total_w / total_h) as f32;
        let art_aspect =
            params.artwork_size[0].max(1) as f32 / params.artwork_size[1].max(1) as f32;
        let text_aspect =
            params.text_overlay_size[0].max(1) as f32 / params.text_overlay_size[1].max(1) as f32;

        let finish_id = match params.styling.finish {
            MerchFinish::Gloss => 0.0,
            MerchFinish::Matte => 1.0,
            MerchFinish::Holo => 2.0,
        };
        let foil_id = match params.styling.foil {
            MerchFoil::None => 0.0,
            MerchFoil::Gold => 1.0,
            MerchFoil::Silver => 2.0,
            MerchFoil::Rose => 3.0,
        };
        let shape_id = match s.shape {
            PrintTemplateShape::Rect => 0.0,
            PrintTemplateShape::RoundedRect => 1.0,
            PrintTemplateShape::Circle => 2.0,
            PrintTemplateShape::Heart => 3.0,
        };
        let poster_scene = match params.poster.scene {
            PosterScene::Card => 0.0,
            PosterScene::Bag => 1.0,
        };
        let poster_palette = match params.poster.palette {
            MerchPalette::Sakura => 0.0,
            MerchPalette::Sky => 1.0,
            MerchPalette::Oat => 2.0,
        };
        let motion_action = match params.motion.action {
            MotionAction::Peel => 0.0,
            MotionAction::Open => 1.0,
            MotionAction::Tear => 2.0,
            MotionAction::Swing => 3.0,
            MotionAction::Shaker => 4.0,
        };

        let (punch_cy, punch_r, has_punch) = match s.punch_hole_mm {
            Some(h) => (
                ((s.bleed_mm + h.offset_top_mm) / total_h) as f32,
                (h.diameter_mm * 0.5 / total_w.min(total_h)) as f32,
                1.0,
            ),
            None => (0.0, 0.0, 0.0),
        };
        let (slot_w, slot_h, has_slot) = match s.standee_slot_mm {
            Some(slot) => (
                (slot.width_mm / total_w) as f32,
                (slot.height_mm / total_h) as f32,
                1.0,
            ),
            None => (0.0, 0.0, 0.0),
        };

        let spine_norm = s
            .spine_width_mm
            .filter(|v| *v > 0.0)
            .map_or(0.0, |v| (v / total_w) as f32);
        let trim_w_mm =
            s.spine_width_mm
                .filter(|v| *v > 0.0)
                .map_or(s.trim_width_mm, |sp| s.trim_width_mm * 2.0 + sp) as f32;
        let trim_h_mm = s.trim_height_mm as f32;

        let ref_dims = params.compare_ref.dimensions_mm();
        let drop = star_drop(&params.motion_pose);

        let yaw_rad = match params.view_mode {
            StageViewMode::Showcase | StageViewMode::Booth => {
                (params.styling.yaw as f32).to_radians()
            }
            _ => params.camera_yaw,
        };

        // Pack guide visibility bitmask (bit0=bleed, bit1=trim, bit2=safe, bit3=fold, bit4=punch, bit5=slot).
        let mut hidden_mask = 0u32;
        for role in &params.hidden_guides {
            let bit = match role {
                PrintGuideRole::Bleed => 1 << 0,
                PrintGuideRole::Trim => 1 << 1,
                PrintGuideRole::Safe => 1 << 2,
                PrintGuideRole::Fold => 1 << 3,
                PrintGuideRole::Punch => 1 << 4,
                PrintGuideRole::Slot => 1 << 5,
            };
            hidden_mask |= bit;
        }

        let thick_ratio = (params.thickness_mm / total_w.min(total_h)).clamp(0.002, 0.25) as f32;

        let category_id = match s.category {
            PrintTemplateCategory::Badge => 0.0,
            PrintTemplateCategory::Book => 1.0,
            PrintTemplateCategory::Acrylic => 2.0,
            PrintTemplateCategory::Paper => 3.0,
        };
        let is_clear_card = if s.id == "paper_clear_card" { 1.0 } else { 0.0 };
        let cut = if params.die_cut_enabled && params.contour.is_some() {
            if is_die_cut_sticker(s) {
                2.0
            } else {
                1.0
            }
        } else {
            0.0
        };

        Self {
            viewport_sheet: [
                viewport_w.max(1.0),
                viewport_h.max(1.0),
                sheet_aspect,
                art_aspect,
            ],
            art_transform: [
                params.transform.offset_x as f32,
                params.transform.offset_y as f32,
                params.transform.scale as f32,
                (params.transform.rotation as f32).to_radians(),
            ],
            mode_flags: [
                params.view_mode.as_u32() as f32,
                if params.theme == StageTheme::Dark {
                    1.0
                } else {
                    0.0
                },
                finish_id,
                foil_id,
            ],
            camera_craft: [
                yaw_rad,
                params.camera_pitch,
                match params.view_mode {
                    StageViewMode::Compare | StageViewMode::Motion => 1.0,
                    _ => params.zoom.clamp(0.25, 4.0),
                },
                (params.styling.gloss as f32 / 100.0).clamp(0.0, 1.0),
            ],
            toggles: [
                if params.styling.shadow { 1.0 } else { 0.0 },
                if params.styling.ring { 1.0 } else { 0.0 },
                if params.motion.cutout { 1.0 } else { 0.0 },
                if params.soft_proof { 1.0 } else { 0.0 },
            ],
            shape_params: [
                shape_id,
                (s.bleed_mm / total_w) as f32,
                (s.bleed_mm / total_h) as f32,
                (s.corner_radius_mm / total_w.min(total_h)) as f32,
            ],
            safe_params: [
                (s.safe_margin_mm / total_w) as f32,
                (s.safe_margin_mm / total_h) as f32,
                (s.safe_margin_bottom_mm.unwrap_or(s.safe_margin_mm) / total_h) as f32,
                spine_norm,
            ],
            punch_params: [0.5, punch_cy, punch_r, has_punch],
            slot_params: [slot_w, slot_h, has_slot, thick_ratio],
            poster_params: [
                poster_scene,
                poster_palette,
                if s.visible { 1.0 } else { 0.0 },
                if s.show_trim_mask { 1.0 } else { 0.0 },
            ],
            dim_params: [
                s.mask_opacity as f32,
                trim_w_mm,
                trim_h_mm,
                params.thickness_mm as f32,
            ],
            ref_params: [
                ref_dims[0] as f32,
                ref_dims[1] as f32,
                ref_dims[2] as f32,
                params.compare_ref.as_u32() as f32,
            ],
            motion_a: [
                params.compare_tilt_deg.clamp(0.0, 90.0).to_radians(),
                motion_action,
                params.motion_pose.amount as f32,
                params.motion_pose.velocity as f32,
            ],
            motion_b: [
                params.motion_pose.angle as f32,
                params.motion_pose.side as f32,
                params.motion_pose.time as f32,
                if params.motion.action == MotionAction::Shaker {
                    params.shaker_impact.clamp(0.0, 1.0)
                } else {
                    (drop.x / 100.0) as f32
                },
            ],
            tex_flags: [
                if params.has_artwork { 1.0 } else { 0.0 },
                if params.has_foil_mask { 1.0 } else { 0.0 },
                if params.has_text_overlay { 1.0 } else { 0.0 },
                if params.contour.is_some() { 1.0 } else { 0.0 },
            ],
            extra: [
                if drop.touching { 1.0 } else { 0.0 },
                text_aspect,
                hidden_mask as f32,
                if s.transparent_background { 1.0 } else { 0.0 },
            ],
            style_extra: [
                if output_is_srgb { 1.0 } else { 0.0 },
                category_id,
                is_clear_card,
                cut,
            ],
            shaker_beads: params.shaker_beads,
        }
    }
}

/// 16-byte-aligned GPU uniform buffer shared with `mockup3d.wgsl`.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct Mockup3dUniforms {
    /// Column-major 3×3 rotation matrix (xyz used, w = 0).
    pub rot_col0: [f32; 4],
    pub rot_col1: [f32; 4],
    pub rot_col2: [f32; 4],
    /// `[frame_x, frame_y, frame_z, floor_slope]`
    pub frame_slope: [f32; 4],
    /// `[shadow_cx, shadow_cy, shadow_rx, shadow_ry]`
    pub shadow: [f32; 4],
    /// `[0.0, punch_y, punch_radius, print_mode_id]`
    pub punch_print: [f32; 4],
    /// `[offset_x, offset_y, scale, rotation_rad]`
    pub art_transform: [f32; 4],
    /// `[sheet_aspect, art_aspect, bleed_x_norm, bleed_y_norm]`
    pub sheet_bleed: [f32; 4],
    /// `[finish_id, foil_id, gloss_0_1, soft_proof]`
    pub craft_flags: [f32; 4],
    /// `[is_dark, is_stand, output_is_srgb, acrylic_glare]`
    pub scene_flags: [f32; 4],
    /// `[has_artwork, has_foil_mask, is_badge_ring, show_shadow]`
    pub tex_flags: [f32; 4],
    /// `[time_sec, is_heart, 0.0, 0.0]`
    pub time_extra: [f32; 4],
}

impl Mockup3dUniforms {
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn from_params(
        params: &MerchStageParams,
        rot: [[f32; 4]; 3],
        frame_slope: [f32; 4],
        shadow: [f32; 4],
        is_stand: bool,
        punch_y: f32,
        punch_radius: f32,
        is_badge_ring: bool,
        is_heart: bool,
        output_is_srgb: bool,
    ) -> Self {
        use saier_merch_core::template::{
            print_template_total_height_mm, print_template_total_width_mm,
        };

        let s = &params.spec;
        let total_w = print_template_total_width_mm(s).max(1.0);
        let total_h = print_template_total_height_mm(s).max(1.0);
        let sheet_aspect = (total_w / total_h) as f32;
        let art_aspect =
            params.artwork_size[0].max(1) as f32 / params.artwork_size[1].max(1) as f32;
        let bleed_x = (s.bleed_mm / total_w) as f32;
        let bleed_y = (s.bleed_mm / total_h) as f32;

        // Map MerchFinish + MerchFoil onto Web's PBR finishes (0=gloss, 1=foil, 2=glitter/matte, 3=holo)
        // while keeping `foil_id` independent for silver/rose/gold tinting.
        let finish_id = match params.styling.finish {
            MerchFinish::Gloss => 0.0,
            MerchFinish::Matte => 1.0,
            MerchFinish::Holo => 2.0,
        };
        let foil_id = match params.styling.foil {
            MerchFoil::None => 0.0,
            MerchFoil::Gold => 1.0,
            MerchFoil::Silver => 2.0,
            MerchFoil::Rose => 3.0,
        };

        Self {
            rot_col0: rot[0],
            rot_col1: rot[1],
            rot_col2: rot[2],
            frame_slope,
            shadow,
            punch_print: [0.0, punch_y, punch_radius, 0.0],
            art_transform: [
                params.transform.offset_x as f32,
                params.transform.offset_y as f32,
                params.transform.scale as f32,
                (params.transform.rotation as f32).to_radians(),
            ],
            sheet_bleed: [sheet_aspect, art_aspect, bleed_x, bleed_y],
            craft_flags: [
                finish_id,
                foil_id,
                (params.styling.gloss as f32 / 100.0).clamp(0.0, 1.0),
                if params.soft_proof { 1.0 } else { 0.0 },
            ],
            scene_flags: [
                if params.theme == StageTheme::Dark {
                    1.0
                } else {
                    0.0
                },
                if is_stand { 1.0 } else { 0.0 },
                if output_is_srgb { 1.0 } else { 0.0 },
                1.0, // acrylic_glare
            ],
            tex_flags: [
                if params.has_artwork { 1.0 } else { 0.0 },
                if params.has_foil_mask { 1.0 } else { 0.0 },
                if is_badge_ring { 1.0 } else { 0.0 },
                if params.styling.shadow { 1.0 } else { 0.0 },
            ],
            time_extra: [
                params.stage_time_secs,
                if is_heart { 1.0 } else { 0.0 },
                0.0,
                0.0,
            ],
        }
    }
}
