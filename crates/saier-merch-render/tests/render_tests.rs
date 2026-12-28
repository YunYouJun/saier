use saier_merch_core::motion::perform_motion;
use saier_merch_core::template::find_builtin_template;
use saier_merch_render::{
    rasterize_contour_mask, MerchGpuRenderer, MerchRenderError, MerchStageParams, StageViewMode,
    CONTOUR_MASK_SIZE,
};

#[test]
fn headless_renders_all_six_stage_modes() {
    let mut renderer = match MerchGpuRenderer::new_headless() {
        Ok(renderer) => renderer,
        Err(MerchRenderError::NoAdapter) => return,
        Err(e) => panic!("GPU adapter init failed: {e}"),
    };
    let spec = find_builtin_template("badge_58_circle").unwrap();

    let mut params = MerchStageParams::new(spec.clone());
    params.has_artwork = true;
    params.artwork_size = [64, 64];
    params.motion_pose = perform_motion(params.motion.action, 1.5, None);

    let mut art = vec![0u8; 64 * 64 * 4];
    for y in 0..64 {
        for x in 0..64 {
            let off = (y * 64 + x) * 4;
            art[off] = (x * 4) as u8;
            art[off + 1] = (y * 4) as u8;
            art[off + 2] = 220;
            art[off + 3] = 255;
        }
    }
    renderer.set_artwork(64, 64, art);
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

    // Verify modes produce visually distinct renders.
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
