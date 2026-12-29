use std::f32::consts::PI;
use std::path::PathBuf;

use saier_merch_core::artwork::PrintArtworkTransform;
use saier_merch_core::die_cut::{
    extract_die_cut_contour, print_template_die_cut_options, DieCutTarget,
};
use saier_merch_core::export::render_artwork_sample_rgba;
use saier_merch_core::motion::{perform_motion, MotionAction};
use saier_merch_core::png_meta::encode_rgba_png_with_dpi;
use saier_merch_core::project::{MerchFinish, MerchFoil, MerchPalette, PosterScene};
use saier_merch_core::shaker::simulate_shaker_at_time;
use saier_merch_core::template::find_builtin_template;
use saier_merch_core::turntable::{
    sample_turntable_pose, TurntablePreset, DEFAULT_HERO_PITCH, DEFAULT_HERO_YAW,
};
use saier_merch_render::{
    rasterize_contour_mask, CompareAngle, CompareReference, MerchGpuRenderer, MerchRenderError,
    MerchStageParams, StageTheme, StageViewMode, CONTOUR_MASK_SIZE,
};

fn make_gradient_art(w: u32, h: u32, circular_cutout: bool) -> Vec<u8> {
    let mut art = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let fy = y as f32 / (h - 1).max(1) as f32;
        for x in 0..w {
            let fx = x as f32 / (w - 1).max(1) as f32;
            let dx = fx - 0.5;
            let dy = fy - 0.48;
            let dist = dx.hypot(dy);
            if circular_cutout && dist > 0.36 {
                continue;
            }
            let r = (108.0 * (1.0 - fy) + 245.0 * fy).clamp(0.0, 255.0);
            let g = (176.0 * (1.0 - fy) + 184.0 * fy).clamp(0.0, 255.0);
            let b = (242.0 * (1.0 - fy) + 214.0 * fy).clamp(0.0, 255.0);
            let star =
                if (dx.abs() < 0.03 && dy.abs() < 0.14) || (dy.abs() < 0.03 && dx.abs() < 0.14) {
                    0.75
                } else {
                    0.0
                };
            let off = ((y * w + x) * 4) as usize;
            art[off] = (r * (1.0 - star) + 255.0 * star) as u8;
            art[off + 1] = (g * (1.0 - star) + 248.0 * star) as u8;
            art[off + 2] = (b * (1.0 - star) + 220.0 * star) as u8;
            art[off + 3] = 255;
        }
    }
    art
}

fn save_qa_png(dir: &PathBuf, name: &str, rgba: &[u8], w: u32, h: u32) {
    std::fs::create_dir_all(dir).expect("create QA dir");
    let png = encode_rgba_png_with_dpi(rgba, w, h, 72.0).expect("encode QA PNG");
    std::fs::write(dir.join(name), png).expect("write QA PNG");
}

const OPEN_FRAMES: [(&str, f64); 4] = [
    ("motion_open_000.png", 0.0),
    ("motion_open_035.png", 0.35),
    ("motion_open_075.png", 0.75),
    ("motion_open_100.png", 1.0),
];

fn set_amount(params: &mut MerchStageParams, action: MotionAction, amount: f64) {
    params.motion.action = action;
    params.motion_pose = perform_motion(action, 0.0, None);
    params.motion_pose.amount = amount;
}

fn set_shaker_time(params: &mut MerchStageParams, time: f64) {
    params.motion.action = MotionAction::Shaker;
    params.motion_pose = perform_motion(MotionAction::Shaker, time, None);
    let snap = simulate_shaker_at_time(time);
    params.shaker_beads = snap.beads;
    params.shaker_impact = snap.impact_intensity;
}

fn luma_range(rgba: &[u8]) -> (u8, u8) {
    let mut lo = 255u8;
    let mut hi = 0u8;
    for px in rgba.as_chunks::<4>().0 {
        let l =
            ((u32::from(px[0]) * 54 + u32::from(px[1]) * 183 + u32::from(px[2]) * 19) >> 8) as u8;
        lo = lo.min(l);
        hi = hi.max(l);
    }
    (lo, hi)
}

fn assert_all_distinct(label: &str, frames: &[(f64, Vec<u8>)]) {
    for i in 0..frames.len() {
        for j in (i + 1)..frames.len() {
            let diff = frames[i]
                .1
                .iter()
                .zip(frames[j].1.iter())
                .filter(|(a, b)| a.abs_diff(**b) > 8)
                .count();
            assert!(
                diff > 400,
                "{label} frames at {} and {} barely differ ({diff} channels)",
                frames[i].0,
                frames[j].0
            );
        }
    }
}

// The headless renderer may be unavailable on CI. Always check shader syntax,
// bindings and derivative uniformity, including the specialized fragment entries.
#[test]
fn validates_stage_shaders_without_an_adapter() {
    use wgpu::naga::{
        front::wgsl,
        valid::{Capabilities, ValidationFlags, Validator},
    };
    for source in [
        include_str!("../src/shader.wgsl"),
        include_str!("../src/mockup3d.wgsl"),
    ] {
        let module =
            wgsl::parse_str(source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    }
}

#[test]
fn motion_peel_and_shaker_render_rich_dynamic_frames() {
    let mut renderer = match MerchGpuRenderer::new_headless() {
        Ok(r) => r,
        Err(MerchRenderError::NoAdapter)
            if std::env::var_os("SAIER_MERCH_REQUIRE_GPU").is_none() =>
        {
            return;
        }
        Err(e) => panic!("GPU adapter init failed: {e}"),
    };
    let spec = find_builtin_template("badge_58_circle").unwrap();
    let mut params = MerchStageParams::new(spec.clone());
    params.view_mode = StageViewMode::Motion;
    params.has_artwork = true;
    params.artwork_size = [128, 128];
    renderer.set_artwork(128, 128, make_gradient_art(128, 128, false));
    let mask = rasterize_contour_mask(&spec, None, CONTOUR_MASK_SIZE);
    renderer.set_contour_mask(CONTOUR_MASK_SIZE, CONTOUR_MASK_SIZE, mask);

    let (w, h) = (320u32, 240u32);
    let mut peel = Vec::new();
    for amount in [0.0, 0.35, 0.60, 0.90] {
        set_amount(&mut params, MotionAction::Peel, amount);
        let rgba = renderer.render_offscreen_rgba(&params, w, h).unwrap();
        let (lo, hi) = luma_range(&rgba);
        let center_off = ((h as usize / 2) * w as usize + w as usize / 2) * 4;
        assert!(
            hi - lo > 60,
            "peel amount {amount} lacks contrast ({lo}..{hi}), adapter={:?}, corner00={:?}, center={:?}",
            renderer.adapter_info(),
            &rgba[0..4],
            &rgba[center_off..center_off + 4]
        );
        peel.push((amount, rgba));
    }
    assert_all_distinct("peel", &peel);

    let mut open = Vec::new();
    for (_, amount) in OPEN_FRAMES {
        set_amount(&mut params, MotionAction::Open, amount);
        let rgba = renderer.render_offscreen_rgba(&params, w, h).unwrap();
        let (lo, hi) = luma_range(&rgba);
        assert!(
            hi - lo > 60,
            "open amount {amount} lacks contrast ({lo}..{hi})"
        );
        open.push((amount, rgba));
    }
    assert_all_distinct("open", &open);
    assert_eq!(
        open.last().unwrap().1,
        peel[0].1,
        "the revealed card must match the initial peel frame"
    );

    let mut shaker = Vec::new();
    for t in [0.0, 1.5, 2.8, 4.2] {
        set_shaker_time(&mut params, t);
        let rgba = renderer.render_offscreen_rgba(&params, w, h).unwrap();
        let (lo, hi) = luma_range(&rgba);
        assert!(hi - lo > 60, "shaker t={t} lacks contrast ({lo}..{hi})");
        shaker.push((t, rgba));
    }
    assert_all_distinct("shaker", &shaker);
    for (t, frame) in &shaker {
        for (_, peel_frame) in &peel {
            assert_ne!(
                frame, peel_frame,
                "shaker t={t} must differ from peel frames"
            );
        }
    }
}

#[test]
fn headless_renders_all_six_stage_modes() {
    let mut renderer = match MerchGpuRenderer::new_headless() {
        Ok(renderer) => renderer,
        Err(MerchRenderError::NoAdapter)
            if std::env::var_os("SAIER_MERCH_REQUIRE_GPU").is_none() =>
        {
            return;
        }
        Err(e) => panic!("GPU adapter init failed: {e}"),
    };
    let spec = find_builtin_template("badge_58_circle").unwrap();

    let mut params = MerchStageParams::new(spec.clone());
    params.has_artwork = true;
    params.artwork_size = [64, 64];
    params.motion_pose = perform_motion(params.motion.action, 1.5, None);

    renderer.set_artwork(64, 64, make_gradient_art(64, 64, false));
    let mask = rasterize_contour_mask(&spec, None, CONTOUR_MASK_SIZE);
    renderer.set_contour_mask(CONTOUR_MASK_SIZE, CONTOUR_MASK_SIZE, mask);

    let modes = [
        StageViewMode::Flat,
        StageViewMode::Showcase,
        StageViewMode::Mockup3d,
        StageViewMode::Booth,
        StageViewMode::Compare,
        StageViewMode::Motion,
    ];

    let mut frames = Vec::with_capacity(modes.len());
    for mode in modes {
        params.view_mode = mode;
        let rgba = renderer
            .render_offscreen_rgba(&params, 160, 120)
            .expect("offscreen render must succeed");
        assert_eq!(rgba.len(), 160 * 120 * 4);
        let first = &rgba[0..4];
        assert!(
            rgba.as_chunks::<4>().0.iter().any(|px| px != first),
            "mode {mode:?} rendered a uniform solid frame"
        );
        frames.push((mode, rgba));
    }

    for i in 0..frames.len() {
        for j in (i + 1)..frames.len() {
            assert_ne!(
                frames[i].1, frames[j].1,
                "modes {:?} and {:?} produced identical frames",
                frames[i].0, frames[j].0
            );
        }
    }
}

#[test]
fn flat_mode_preserves_srgb_midgray_without_double_gamma() {
    let mut renderer = match MerchGpuRenderer::new_headless() {
        Ok(renderer) => renderer,
        Err(MerchRenderError::NoAdapter)
            if std::env::var_os("SAIER_MERCH_REQUIRE_GPU").is_none() =>
        {
            return;
        }
        Err(e) => panic!("GPU adapter init failed: {e}"),
    };
    let mut spec = find_builtin_template("paper_postcard").unwrap();
    spec.visible = false;
    spec.show_trim_mask = false;

    let mut params = MerchStageParams::new(spec.clone());
    params.view_mode = StageViewMode::Flat;
    params.has_artwork = true;
    params.artwork_size = [64, 64];

    let mut gray = vec![0u8; 64 * 64 * 4];
    for px in gray.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&[128, 128, 128, 255]);
    }
    renderer.set_artwork(64, 64, gray);
    let mask = rasterize_contour_mask(&spec, None, CONTOUR_MASK_SIZE);
    renderer.set_contour_mask(CONTOUR_MASK_SIZE, CONTOUR_MASK_SIZE, mask);

    let rgba = renderer
        .render_offscreen_rgba(&params, 200, 200)
        .expect("flat midgray render must succeed");
    let center = (100 * 200 + 100) * 4;
    let [r, g, b, _] = [
        rgba[center],
        rgba[center + 1],
        rgba[center + 2],
        rgba[center + 3],
    ];
    for (ch_name, ch) in [("R", r), ("G", g), ("B", b)] {
        assert!(
            (125..=131).contains(&ch),
            "double-gamma regression: expected midgray {ch_name} in 125..=131, got {ch} (rgb=[{r},{g},{b}]), adapter={:?}, corner00={:?}",
            renderer.adapter_info(),
            &rgba[0..4]
        );
    }
}

#[test]
fn compare_mode_renders_distinct_minted_coins_and_bank_card() {
    let mut renderer = match MerchGpuRenderer::new_headless() {
        Ok(renderer) => renderer,
        Err(MerchRenderError::NoAdapter)
            if std::env::var_os("SAIER_MERCH_REQUIRE_GPU").is_none() =>
        {
            return;
        }
        Err(e) => panic!("GPU adapter init failed: {e}"),
    };
    let spec = find_builtin_template("badge_58_circle").unwrap();
    let mut params = MerchStageParams::new(spec.clone());
    params.view_mode = StageViewMode::Compare;
    params.has_artwork = true;
    params.artwork_size = [128, 128];
    renderer.set_artwork(128, 128, make_gradient_art(128, 128, false));
    let mask = rasterize_contour_mask(&spec, None, CONTOUR_MASK_SIZE);
    renderer.set_contour_mask(CONTOUR_MASK_SIZE, CONTOUR_MASK_SIZE, mask);

    params.compare_ref = CompareReference::Coin2019;
    params.compare_angle = CompareAngle::Front;
    params.compare_tilt_deg = 0.0;
    let coin19_front = renderer.render_offscreen_rgba(&params, 480, 320).unwrap();

    params.compare_angle = CompareAngle::Tilted;
    params.compare_tilt_deg = 60.0;
    let coin19_tilted = renderer.render_offscreen_rgba(&params, 480, 320).unwrap();

    params.compare_angle = CompareAngle::Side;
    params.compare_tilt_deg = 90.0;
    let coin19_side = renderer.render_offscreen_rgba(&params, 480, 320).unwrap();

    params.compare_ref = CompareReference::Coin1999;
    params.compare_angle = CompareAngle::Front;
    params.compare_tilt_deg = 0.0;
    let coin99_front = renderer.render_offscreen_rgba(&params, 480, 320).unwrap();

    params.compare_ref = CompareReference::BankCard;
    params.compare_angle = CompareAngle::Front;
    params.compare_tilt_deg = 0.0;
    let card_front = renderer.render_offscreen_rgba(&params, 480, 320).unwrap();

    assert_ne!(
        coin19_front, coin99_front,
        "2019 and 1999 coins must differ"
    );
    assert_ne!(coin19_front, card_front, "coin and bank card must differ");
    assert_ne!(
        coin19_front, coin19_tilted,
        "front and tilted views must differ"
    );
    assert_ne!(
        coin19_tilted, coin19_side,
        "tilted and side views must differ"
    );

    // Verify high relief detail contrast inside the right-hand coin region.
    let mut min_l = 255u8;
    let mut max_l = 0u8;
    for y in 120..220 {
        for x in 320..420 {
            let off = (y * 480 + x) * 4;
            let l = coin19_front[off];
            min_l = min_l.min(l);
            max_l = max_l.max(l);
        }
    }
    assert!(
        max_l.saturating_sub(min_l) > 60,
        "expected visible relief contrast on minted coin, got min={min_l} max={max_l}"
    );
}

#[test]
fn mockup3d_renders_distinct_3d_meshes_and_back_face() {
    let mut renderer = match MerchGpuRenderer::new_headless() {
        Ok(renderer) => renderer,
        Err(MerchRenderError::NoAdapter)
            if std::env::var_os("SAIER_MERCH_REQUIRE_GPU").is_none() =>
        {
            return;
        }
        Err(e) => panic!("GPU adapter init failed: {e}"),
    };
    let art = make_gradient_art(128, 128, false);
    renderer.set_artwork(128, 128, art);

    let badge = find_builtin_template("badge_58_circle").unwrap();
    let mut params = MerchStageParams::new(badge);
    params.view_mode = StageViewMode::Mockup3d;
    params.has_artwork = true;
    params.artwork_size = [128, 128];

    params.camera_yaw = -0.45;
    params.camera_pitch = 0.18;
    let badge_front = renderer.render_offscreen_rgba(&params, 320, 240).unwrap();

    params.camera_yaw = PI;
    params.camera_pitch = 0.08;
    let badge_back = renderer.render_offscreen_rgba(&params, 320, 240).unwrap();
    assert_ne!(
        badge_front, badge_back,
        "badge front and safety-pin back must differ"
    );

    params.camera_yaw = -0.45;
    params.camera_pitch = 0.18;
    params.spec = find_builtin_template("badge_57x52_heart").unwrap();
    let heart_front = renderer.render_offscreen_rgba(&params, 320, 240).unwrap();
    assert_ne!(
        badge_front, heart_front,
        "round and heart badges must differ"
    );

    params.spec = find_builtin_template("book_b5_cover_spread").unwrap();
    let book_front = renderer.render_offscreen_rgba(&params, 320, 240).unwrap();
    assert_ne!(badge_front, book_front, "badge and book cover must differ");

    let stand_art = make_gradient_art(128, 128, true);
    let stand_spec = find_builtin_template("acrylic_standee_15cm").unwrap();
    let opts = print_template_die_cut_options(&stand_spec, DieCutTarget::Sheet);
    let contour = extract_die_cut_contour(&stand_art, 128, 128, &opts);
    renderer.set_artwork(128, 128, stand_art);
    params.spec = stand_spec;
    params.contour = contour;
    let standee = renderer.render_offscreen_rgba(&params, 320, 240).unwrap();
    assert_ne!(
        badge_front, standee,
        "badge and acrylic standee must differ"
    );

    params.spec = find_builtin_template("acrylic_keychain_6cm").unwrap();
    params.contour = None;
    let keychain = renderer.render_offscreen_rgba(&params, 320, 240).unwrap();
    assert_ne!(standee, keychain, "standee and keychain must differ");

    params.spec = find_builtin_template("paper_postcard").unwrap();
    let postcard = renderer.render_offscreen_rgba(&params, 320, 240).unwrap();
    assert_ne!(postcard, book_front, "postcard and book cover must differ");
}

#[test]
fn p5_sticker_visual_qa() {
    let Ok(dir) =
        std::env::var("SAIER_MERCH_DUMP_QA_DIR").or_else(|_| std::env::var("SAIER_MERCH_QA_DIR"))
    else {
        return;
    };
    let dir = PathBuf::from(dir);
    let mut renderer = match MerchGpuRenderer::new_headless() {
        Ok(r) => r,
        Err(MerchRenderError::NoAdapter)
            if std::env::var_os("SAIER_MERCH_REQUIRE_GPU").is_none() =>
        {
            eprintln!("No graphics adapter available. Skipped QA image capture.");
            return;
        }
        Err(e) => panic!("GPU adapter init failed: {e}"),
    };
    // A round-eared mascot with deep notches at the neck, arms and feet.
    let mut art = vec![0; 512 * 512 * 4];
    for (i, pixel) in art.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = (((i % 512) as f32 + 0.5) / 512.0 - 0.5).abs();
        let y = ((i / 512) as f32 + 0.5) / 512.0;
        let oval = |cx: f32, cy: f32, rx: f32, ry: f32| ((x - cx) / rx).hypot((y - cy) / ry) < 1.0;
        let rgb = if oval(0.086, 0.39, 0.009, 0.011) {
            [255, 255, 255]
        } else if oval(0.09, 0.4, 0.024, 0.038) || oval(0.0, 0.46, 0.017, 0.012) {
            [49, 39, 80]
        } else if oval(0.16, 0.462, 0.041, 0.019) || oval(0.20, 0.196, 0.054, 0.052) {
            [255, 149, 154]
        } else if oval(0.0, 0.405, 0.233, 0.173) {
            [255, 227, 195]
        } else if oval(0.0, 0.4, 0.275, 0.225)
            || oval(0.20, 0.196, 0.094, 0.091)
            || oval(0.094, 0.835, 0.072, 0.066)
        {
            [75, 82, 162]
        } else if oval(0.0, 0.685, 0.155, 0.145) || oval(0.176, 0.66, 0.081, 0.059) {
            [40, 173, 186]
        } else {
            continue;
        };
        pixel[..3].copy_from_slice(&rgb);
        pixel[3] = 255;
    }
    let mut p = MerchStageParams::new(find_builtin_template("paper_sticker_7cm").unwrap());
    let opts = print_template_die_cut_options(&p.spec, DieCutTarget::Sheet);
    p.contour = extract_die_cut_contour(&art, 512, 512, &opts);
    assert!(p.contour.as_ref().is_some_and(|c| c.points_norm.len() >= 6));
    p.has_artwork = true;
    p.artwork_size = [512, 512];
    renderer.set_artwork(512, 512, art);
    let (w, h) = (960, 800);
    let upload_cut = |r: &mut MerchGpuRenderer, p: &MerchStageParams| {
        let mask = rasterize_contour_mask(&p.spec, p.contour.as_ref(), CONTOUR_MASK_SIZE);
        r.set_contour_mask(CONTOUR_MASK_SIZE, CONTOUR_MASK_SIZE, mask);
    };
    let capture = |r: &mut MerchGpuRenderer, p: &MerchStageParams, name| {
        let rgba = r.render_offscreen_rgba(p, w, h).unwrap();
        save_qa_png(&dir, name, &rgba, w, h);
        rgba
    };
    upload_cut(&mut renderer, &p);
    p.view_mode = StageViewMode::Showcase;
    let showcase = capture(&mut renderer, &p, "p5_sticker_showcase.png");
    p.theme = StageTheme::Dark;
    let dark = renderer.render_offscreen_rgba(&p, w, h).unwrap();
    p.theme = StageTheme::Light;
    p.view_mode = StageViewMode::Mockup3d;
    p.camera_yaw = -0.42;
    p.camera_pitch = 0.22;
    let front = capture(&mut renderer, &p, "p5_sticker_3d_front.png");
    p.camera_yaw = 2.68;
    p.camera_pitch = 0.18;
    let back = capture(&mut renderer, &p, "p5_sticker_3d_back.png");
    assert_all_distinct("sticker faces", &[(0.0, front), (1.0, back)]);
    p.view_mode = StageViewMode::Motion;
    set_amount(&mut p, MotionAction::Peel, 0.0);
    let flat = capture(&mut renderer, &p, "p5_sticker_peel_0.png");
    set_amount(&mut p, MotionAction::Peel, 0.55);
    let curl = capture(&mut renderer, &p, "p5_sticker_peel_55.png");
    assert_all_distinct("sticker peel", &[(0.0, flat), (0.55, curl)]);

    p.spec = find_builtin_template("paper_clear_card").unwrap();
    p.contour = None;
    p.die_cut_enabled = false;
    p.thickness_mm = 0.4;
    p.view_mode = StageViewMode::Showcase;
    upload_cut(&mut renderer, &p);
    let card = capture(&mut renderer, &p, "p5_clear_card_showcase.png");
    p.theme = StageTheme::Dark;
    let card_dark = renderer.render_offscreen_rgba(&p, w, h).unwrap();
    // Probe the unprinted white border and an empty corner in sheet coordinates.
    // Only the clear stock should transmit the change in studio lighting.
    let red = |frame: &[u8], aspect: f32, u: f32, v: f32| {
        let x = (w as f32 * 0.5 + (u - 0.5) * h as f32 * 0.77 * aspect) as usize;
        let y = (h as f32 * (0.5 + (v - 0.5) * 0.77)) as usize;
        frame[(y * w as usize + x) * 4]
    };
    let border = |f: &[u8]| red(f, 1.0, 0.789, 0.4);
    assert!(border(&dark) > 235 && border(&dark).abs_diff(border(&showcase)) < 4);
    let corner = |f: &[u8]| red(f, 67.0 / 92.0, 0.14, 0.81);
    assert!(corner(&card) > corner(&card_dark) + 30);
    assert!(corner(&card_dark) > red(&dark, 1.0, 0.14, 0.81) + 30);
}

#[test]
fn dump_visual_qa_screenshots_when_requested() {
    let Ok(out_dir_str) = std::env::var("SAIER_MERCH_QA_DIR") else {
        return;
    };
    let out_dir = PathBuf::from(out_dir_str);
    let mut renderer = match MerchGpuRenderer::new_headless() {
        Ok(r) => r,
        Err(MerchRenderError::NoAdapter)
            if std::env::var_os("SAIER_MERCH_REQUIRE_GPU").is_none() =>
        {
            eprintln!("No graphics adapter available. Skipped QA image capture.");
            return;
        }
        Err(e) => panic!("GPU adapter init failed: {e}"),
    };

    let (w, h) = (720u32, 540u32);
    let opaque_art = make_gradient_art(256, 256, false);
    let cutout_art = make_gradient_art(256, 256, true);
    let badge = find_builtin_template("badge_58_circle").unwrap();
    let badge_mask = rasterize_contour_mask(&badge, None, CONTOUR_MASK_SIZE);

    renderer.set_artwork(256, 256, opaque_art);
    renderer.set_contour_mask(CONTOUR_MASK_SIZE, CONTOUR_MASK_SIZE, badge_mask);

    // 1. Compare modes (coins & bank card)
    let mut p = MerchStageParams::new(badge.clone());
    p.view_mode = StageViewMode::Compare;
    p.has_artwork = true;
    p.artwork_size = [256, 256];
    for (name, cref, deg) in [
        (
            "compare_coin2019_front.png",
            CompareReference::Coin2019,
            0.0f32,
        ),
        (
            "compare_coin2019_tilted.png",
            CompareReference::Coin2019,
            60.0,
        ),
        (
            "compare_coin2019_side.png",
            CompareReference::Coin2019,
            90.0,
        ),
        (
            "compare_coin1999_front.png",
            CompareReference::Coin1999,
            0.0,
        ),
        (
            "compare_bank_card_tilted.png",
            CompareReference::BankCard,
            48.0,
        ),
    ] {
        p.compare_ref = cref;
        p.compare_tilt_deg = deg;
        let rgba = renderer.render_offscreen_rgba(&p, w, h).unwrap();
        save_qa_png(&out_dir, name, &rgba, w, h);
    }

    // 2. Flat mode
    p.view_mode = StageViewMode::Flat;
    let rgba = renderer.render_offscreen_rgba(&p, w, h).unwrap();
    save_qa_png(&out_dir, "flat_badge.png", &rgba, w, h);

    // 3. Showcase finishes
    p.view_mode = StageViewMode::Showcase;
    for (name, finish, foil) in [
        ("showcase_gloss.png", MerchFinish::Gloss, MerchFoil::None),
        ("showcase_holo.png", MerchFinish::Holo, MerchFoil::None),
        (
            "showcase_gold_foil.png",
            MerchFinish::Matte,
            MerchFoil::Gold,
        ),
    ] {
        p.styling.finish = finish;
        p.styling.foil = foil;
        let rgba = renderer.render_offscreen_rgba(&p, w, h).unwrap();
        save_qa_png(&out_dir, name, &rgba, w, h);
    }
    p.styling.finish = MerchFinish::Gloss;
    p.styling.foil = MerchFoil::None;

    // 4. Booth card & bag
    p.view_mode = StageViewMode::Booth;
    p.poster.scene = PosterScene::Card;
    save_qa_png(
        &out_dir,
        "booth_card.png",
        &renderer.render_offscreen_rgba(&p, w, h).unwrap(),
        w,
        h,
    );
    p.poster.scene = PosterScene::Bag;
    save_qa_png(
        &out_dir,
        "booth_bag.png",
        &renderer.render_offscreen_rgba(&p, w, h).unwrap(),
        w,
        h,
    );

    // 5. Motion peel & swing
    p.view_mode = StageViewMode::Motion;
    p.motion.action = MotionAction::Peel;
    p.motion_pose = perform_motion(MotionAction::Peel, 1.8, None);
    save_qa_png(
        &out_dir,
        "motion_peel.png",
        &renderer.render_offscreen_rgba(&p, w, h).unwrap(),
        w,
        h,
    );
    p.motion.action = MotionAction::Swing;
    p.motion_pose = perform_motion(MotionAction::Swing, 0.9, None);
    save_qa_png(
        &out_dir,
        "motion_swing.png",
        &renderer.render_offscreen_rgba(&p, w, h).unwrap(),
        w,
        h,
    );
    for (name, amount) in [
        ("motion_peel_025.png", 0.25),
        ("motion_peel_040.png", 0.40),
        ("motion_peel_055.png", 0.55),
        ("motion_peel_063.png", 0.63),
        ("motion_peel_068.png", 0.68),
        ("motion_peel_088.png", 0.88),
        ("motion_peel_100.png", 1.0),
    ] {
        set_amount(&mut p, MotionAction::Peel, amount);
        let rgba = renderer.render_offscreen_rgba(&p, w, h).unwrap();
        save_qa_png(&out_dir, name, &rgba, w, h);
    }
    for (name, amount) in OPEN_FRAMES {
        set_amount(&mut p, MotionAction::Open, amount);
        let rgba = renderer.render_offscreen_rgba(&p, w, h).unwrap();
        save_qa_png(&out_dir, name, &rgba, w, h);
    }
    for (name, time) in [
        ("motion_shaker_rest.png", 0.0),
        ("motion_shaker_toss.png", 2.6),
        ("motion_shaker_float.png", 4.2),
    ] {
        set_shaker_time(&mut p, time);
        let rgba = renderer.render_offscreen_rgba(&p, w, h).unwrap();
        save_qa_png(&out_dir, name, &rgba, w, h);
    }
    p.theme = StageTheme::Dark;
    p.poster.palette = MerchPalette::Sky;
    set_shaker_time(&mut p, 1.5);
    let rgba = renderer.render_offscreen_rgba(&p, w, h).unwrap();
    save_qa_png(&out_dir, "motion_shaker_dark_sky.png", &rgba, w, h);
    set_amount(&mut p, MotionAction::Open, 0.35);
    let rgba = renderer.render_offscreen_rgba(&p, h, w).unwrap();
    save_qa_png(&out_dir, "motion_open_dark_sky.png", &rgba, h, w);
    p.poster.palette = MerchPalette::Oat;
    set_amount(&mut p, MotionAction::Peel, 0.45);
    let rgba = renderer.render_offscreen_rgba(&p, w, h).unwrap();
    save_qa_png(&out_dir, "motion_peel_dark_oat.png", &rgba, w, h);
    p.theme = StageTheme::Light;
    p.poster.palette = MerchPalette::Sakura;
    set_amount(&mut p, MotionAction::Peel, 1.0);
    let rgba = renderer.render_offscreen_rgba(&p, h, w).unwrap();
    save_qa_png(&out_dir, "motion_peel_portrait.png", &rgba, h, w);

    // 6. True 3D MSAA PBR mockups
    p.view_mode = StageViewMode::Mockup3d;
    p.camera_yaw = -0.45;
    p.camera_pitch = 0.18;
    p.spec = badge;
    save_qa_png(
        &out_dir,
        "m3d_badge_front.png",
        &renderer.render_offscreen_rgba(&p, w, h).unwrap(),
        w,
        h,
    );
    p.camera_yaw = PI - 0.35;
    p.camera_pitch = 0.10;
    save_qa_png(
        &out_dir,
        "m3d_badge_back.png",
        &renderer.render_offscreen_rgba(&p, w, h).unwrap(),
        w,
        h,
    );
    p.camera_yaw = -0.45;
    p.camera_pitch = 0.18;
    p.spec = find_builtin_template("badge_57x52_heart").unwrap();
    save_qa_png(
        &out_dir,
        "m3d_heart_badge.png",
        &renderer.render_offscreen_rgba(&p, w, h).unwrap(),
        w,
        h,
    );
    p.spec = find_builtin_template("book_b5_cover_spread").unwrap();
    p.camera_yaw = -0.55;
    p.camera_pitch = 0.16;
    save_qa_png(
        &out_dir,
        "m3d_book.png",
        &renderer.render_offscreen_rgba(&p, w, h).unwrap(),
        w,
        h,
    );

    // Acrylic standee with auto die-cut contour matching real app transform (scale = 0.82)
    let stand_spec = find_builtin_template("acrylic_standee_15cm").unwrap();
    let stand_transform = PrintArtworkTransform {
        offset_x: 0.0,
        offset_y: 0.0,
        scale: 0.82,
        rotation: 0.0,
    };
    let sample =
        render_artwork_sample_rgba(&stand_spec, &cutout_art, [256, 256], stand_transform, 192)
            .expect("render standee sample");
    let opts = print_template_die_cut_options(&stand_spec, DieCutTarget::Sheet);
    let contour = extract_die_cut_contour(&sample, 192, 192, &opts);
    renderer.set_artwork(256, 256, cutout_art);
    p.spec = stand_spec;
    p.transform = stand_transform;
    p.contour = contour;
    p.camera_yaw = -0.42;
    p.camera_pitch = 0.14;
    save_qa_png(
        &out_dir,
        "m3d_acrylic_standee.png",
        &renderer.render_offscreen_rgba(&p, w, h).unwrap(),
        w,
        h,
    );

    // Acrylic keychain
    p.spec = find_builtin_template("acrylic_keychain_6cm").unwrap();
    p.transform = PrintArtworkTransform::default();
    p.contour = None;
    save_qa_png(
        &out_dir,
        "m3d_acrylic_keychain.png",
        &renderer.render_offscreen_rgba(&p, w, h).unwrap(),
        w,
        h,
    );
}

#[test]
fn mockup3d_turntable_presets_render_distinct_loop_frames() {
    let mut renderer = match MerchGpuRenderer::new_headless() {
        Ok(r) => r,
        Err(MerchRenderError::NoAdapter)
            if std::env::var_os("SAIER_MERCH_REQUIRE_GPU").is_none() =>
        {
            return;
        }
        Err(e) => panic!("GPU adapter init failed: {e}"),
    };
    renderer.set_artwork(128, 128, make_gradient_art(128, 128, false));

    let badge = find_builtin_template("badge_58_circle").unwrap();
    let mut params = MerchStageParams::new(badge);
    params.view_mode = StageViewMode::Mockup3d;
    params.has_artwork = true;
    params.artwork_size = [128, 128];

    for preset in [
        TurntablePreset::Turntable,
        TurntablePreset::Shimmer,
        TurntablePreset::Flip,
        TurntablePreset::Orbit,
    ] {
        let mut render_at = |u: f64| {
            let pose = sample_turntable_pose(preset, u, DEFAULT_HERO_YAW, DEFAULT_HERO_PITCH, 1.0);
            params.camera_yaw = pose.yaw;
            params.camera_pitch = pose.pitch;
            params.zoom = pose.zoom;
            params.stage_time_secs = pose.shimmer_time;
            renderer
                .render_offscreen_rgba(&params, 240, 320)
                .expect("offscreen turntable render must succeed")
        };

        let f0 = render_at(0.0);
        let f25 = render_at(0.25);
        let f50 = render_at(0.5);
        let f100 = render_at(1.0);

        assert_eq!(f0, f100, "{preset:?} loop endpoints must match identically");
        assert_ne!(f0, f25, "{preset:?} must animate between u=0.0 and u=0.25");
        assert_ne!(f25, f50, "{preset:?} must animate between u=0.25 and u=0.5");
    }
}
