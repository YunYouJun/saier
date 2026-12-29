use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;

use saier_merch_core::artwork::{
    fit_print_artwork, print_artwork_scale, print_template_pixel_size, FitMode,
    PrintArtworkTransform,
};
use saier_merch_core::delivery::BleedFillMode;
use saier_merch_core::die_cut::{
    extract_die_cut_contour, polygon_has_self_intersection, print_template_die_cut_options,
    triangulate_simple_polygon_2d, DieCutContourResult, DieCutTarget,
};
use saier_merch_core::export::{
    export_guide_svg, export_sheet_png, output_pixel_size, render_artwork_sample_rgba,
    render_sheet_rgba, ExportKind,
};
use saier_merch_core::motion::{
    perform_motion, rest_pose, star_drop, MotionAction, MotionDirection,
};
use saier_merch_core::png_meta::{
    create_print_png_text_chunk, encode_rgba_png_with_dpi, set_print_png_dpi,
};
use saier_merch_core::preflight::{
    preflight_print, PreflightContour, PrintPreflight, PrintPreflightInput, PrintSheetSample,
};
use saier_merch_core::project::{
    MerchAssetRefs, MerchDesignSnapshot, MerchFinish, MerchFoil, MerchProject, MerchProjectAssets,
    MerchProjectManifest, MerchUndoStack, MotionPreferences, PosterSettings, ShowcaseStyling,
    DEFAULT_UNDO_LIMIT, MERCH_PROJECT_SCHEMA,
};
use saier_merch_core::template::{
    build_print_template_geometry, builtin_print_templates, find_builtin_template,
    print_template_total_height_mm, print_template_total_width_mm,
    resolve_print_template_canvas_size, PrintGuideRole, PrintTemplateSpec,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct GoldenFile {
    schema: String,
    templates: Vec<GoldenTemplate>,
    artwork_fit: Vec<GoldenArtworkFit>,
    die_cut: Vec<GoldenDieCut>,
    preflight: Vec<GoldenPreflight>,
    motion: Vec<GoldenMotion>,
}

#[derive(Deserialize)]
struct GoldenTemplate {
    id: String,
    pixel_size: [u32; 2],
    recommended_canvas_size: [u32; 2],
    total_width_mm: f64,
    total_height_mm: f64,
    trim_mask_loop_doc: Vec<[f64; 2]>,
    guides: Vec<GoldenGuide>,
}

#[derive(Deserialize)]
struct GoldenGuide {
    role: PrintGuideRole,
    closed: bool,
    points_doc: Vec<[f64; 2]>,
}

#[derive(Deserialize)]
struct GoldenArtworkFit {
    sheet: [f64; 2],
    image: [f64; 2],
    fit: FitMode,
    rotation: f64,
    scale_at_1: f64,
    transform: PrintArtworkTransform,
}

#[derive(Deserialize)]
struct GoldenDieCut {
    name: String,
    template_id: String,
    target: DieCutTarget,
    recipe: String,
    width: usize,
    height: usize,
    result: Option<GoldenDieCutResult>,
}

#[derive(Deserialize)]
struct GoldenDieCutResult {
    has_tab: bool,
    tab_center_x_norm: f64,
    bounds_norm: [f64; 4],
    point_count: usize,
    points_norm: Vec<[f64; 2]>,
    self_intersects: bool,
    triangle_count: usize,
}

#[derive(Deserialize)]
struct GoldenPreflight {
    name: String,
    spec_id: String,
    #[serde(default)]
    spec_overrides: Option<serde_json::Value>,
    source: [f64; 2],
    transform: PrintArtworkTransform,
    sample_kind: String,
    sample_width: usize,
    sample_height: usize,
    contour_kind: String,
    expected: PrintPreflight,
}

#[derive(Deserialize)]
struct GoldenMotion {
    action: MotionAction,
    time: f64,
    amount: f64,
    velocity: f64,
    angle: f64,
    side: f64,
    star_x: f64,
    star_touching: bool,
}

fn load_golden() -> GoldenFile {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/print-golden/v1.json");
    let raw = fs::read_to_string(&path).expect("failed to read print-golden v1.json");
    serde_json::from_str(&raw).expect("failed to parse print-golden v1.json")
}

fn assert_close(actual: f64, expected: f64, eps: f64, ctx: &str) {
    let diff = (actual - expected).abs();
    assert!(
        diff <= eps,
        "{ctx}: expected {expected}, got {actual} (diff={diff} > {eps})"
    );
}

fn assert_points_close(actual: &[[f64; 2]], expected: &[[f64; 2]], eps: f64, ctx: &str) {
    assert_eq!(
        actual.len(),
        expected.len(),
        "{ctx}: point count mismatch (actual={}, expected={})",
        actual.len(),
        expected.len()
    );
    for (i, (a, e)) in actual.iter().zip(expected.iter()).enumerate() {
        assert_close(a[0], e[0], eps, &format!("{ctx}[{i}].x"));
        assert_close(a[1], e[1], eps, &format!("{ctx}[{i}].y"));
    }
}

fn make_die_cut_rgba(kind: &str, width: usize, height: usize) -> Vec<u8> {
    let mut data = vec![0u8; width * height * 4];
    let w = width as f64;
    let h = height as f64;
    let m = w.min(h);
    for y in 0..height {
        for x in 0..width {
            let px = x as f64 + 0.5;
            let py = y as f64 + 0.5;
            let opaque = match kind {
                "blank" => false,
                "opaque" => true,
                "circle" => {
                    let dx = px - w * 0.5;
                    let dy = py - h * 0.5;
                    let r = m * 0.28;
                    dx * dx + dy * dy <= r * r
                }
                "standee_with_island" => {
                    let body =
                        (px - w * 0.45).abs() <= w * 0.16 && py >= h * 0.22 && py <= h * 0.88;
                    let hdx = px - w * 0.45;
                    let hdy = py - h * 0.22;
                    let hr = m * 0.14;
                    let head = hdx * hdx + hdy * hdy <= hr * hr;
                    let idx = px - w * 0.80;
                    let idy = py - h * 0.30;
                    let ir = m * 0.07;
                    let island = idx * idx + idy * idy <= ir * ir;
                    body || head || island
                }
                "keychain_silhouette" => {
                    let nx = (px - w * 0.5) / (w * 0.26);
                    let ny = (py - h * 0.58) / (h * 0.26);
                    nx * nx + ny * ny <= 1.0
                }
                other => panic!("unknown die_cut recipe: {other}"),
            };
            if opaque {
                let off = (y * width + x) * 4;
                data[off] = 200;
                data[off + 1] = 160;
                data[off + 2] = 220;
                data[off + 3] = 255;
            }
        }
    }
    data
}

fn make_sample(kind: &str, width: usize, height: usize) -> Vec<u8> {
    let mut data = vec![0u8; width * height * 4];
    for y in 0..height {
        for x in 0..width {
            let fx = x as f64 / width as f64;
            let fy = y as f64 / height as f64;
            let ink = match kind {
                "full" => true,
                "blank" => false,
                "left_strip" => fx < 0.02,
                "center_blob" => (fx - 0.5).abs() < 0.03 && (fy - 0.5).abs() < 0.1,
                "book_pages" => (fx == 0.25 || fx == 0.75) && fy == 0.5,
                "top_gap_center" => fx != 0.5 || fy > 0.0,
                "corner_cut" => fx + fy > 0.1,
                "upper_part" => fy < 0.75,
                other => panic!("unknown sample kind: {other}"),
            };
            data[(y * width + x) * 4 + 3] = if ink { 255 } else { 0 };
        }
    }
    data
}

fn make_contour(kind: &str) -> Option<DieCutContourResult> {
    let rect = DieCutContourResult {
        points_norm: vec![[0.2, 0.1], [0.8, 0.1], [0.8, 0.9], [0.2, 0.9]],
        bounds_norm: [0.2, 0.1, 0.8, 0.9],
        has_tab: false,
        tab_center_x_norm: 0.5,
    };
    let standee_tab = DieCutContourResult {
        points_norm: vec![
            [0.1, 0.1],
            [0.9, 0.1],
            [0.9, 0.8],
            [0.65, 0.8],
            [0.65, 0.96],
            [0.35, 0.96],
            [0.35, 0.8],
            [0.1, 0.8],
        ],
        bounds_norm: [0.1, 0.1, 0.9, 0.96],
        has_tab: true,
        tab_center_x_norm: 0.5,
    };
    match kind {
        "valid_rect" => Some(rect),
        "close_to_trim" => Some(DieCutContourResult {
            points_norm: vec![[3.999 / 58.0, 0.1], [0.8, 0.1], [0.8, 0.9], [0.2, 0.9]],
            ..rect
        }),
        "outside_trim" => Some(DieCutContourResult {
            points_norm: vec![[3.9 / 58.0, 0.1], [0.8, 0.1], [0.8, 0.9], [0.2, 0.9]],
            ..rect
        }),
        "outside_sheet" => Some(DieCutContourResult {
            points_norm: vec![[-0.02, 0.4], [0.5, 0.2], [0.5, 0.8]],
            ..rect
        }),
        "self_intersect" => Some(DieCutContourResult {
            points_norm: vec![[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.5]],
            ..rect
        }),
        "degenerate" => Some(DieCutContourResult {
            points_norm: vec![[0.0, 0.0], [0.0, 0.1], [0.0, 0.3]],
            ..rect
        }),
        "through_hole" => Some(DieCutContourResult {
            points_norm: rect
                .points_norm
                .iter()
                .map(|&[x, y]| [x, y.max(0.11)])
                .collect(),
            ..rect
        }),
        "standee_tab_good" | "standee_tab_narrow" => Some(standee_tab),
        "none" | "fallback_null" => None,
        other => panic!("unknown contour kind: {other}"),
    }
}

fn apply_spec_overrides(
    base: &PrintTemplateSpec,
    overrides: &Option<serde_json::Value>,
) -> PrintTemplateSpec {
    let Some(ov) = overrides else {
        return base.clone();
    };
    let mut val = serde_json::to_value(base).expect("serialize base spec");
    if let (Some(base_obj), Some(ov_obj)) = (val.as_object_mut(), ov.as_object()) {
        for (k, v) in ov_obj {
            base_obj.insert(k.clone(), v.clone());
        }
    }
    serde_json::from_value(val).expect("deserialize overridden spec")
}

#[test]
fn golden_templates_match_ts() {
    let golden = load_golden();
    assert_eq!(golden.schema, "saier.print-golden.v1");
    let builtins = builtin_print_templates();
    assert_eq!(golden.templates.len(), builtins.len());
    assert_eq!(builtins.len(), 28);
    assert_eq!(builtins[0].spec.id, "badge_58_circle");

    // Verify catalog metadata invariants and canonical soft-proof schema enum.
    let schema_raw = include_str!("../../../schemas/print-template.v1.json");
    let schema_json: serde_json::Value = serde_json::from_str(schema_raw).unwrap();
    let allowed_proofs: Vec<&str> = schema_json["properties"]["recommended_soft_proof"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let mut defaults_per_family = std::collections::HashMap::<String, usize>::new();
    let mut unique_ids = std::collections::HashSet::new();
    for preset in &builtins {
        assert!(
            unique_ids.insert(preset.spec.id.clone()),
            "duplicate template id {}",
            preset.spec.id
        );
        let spec_json = serde_json::to_value(&preset.spec).unwrap();
        let proof = spec_json["recommended_soft_proof"].as_str().unwrap();
        assert!(
            allowed_proofs.contains(&proof),
            "{}: invalid serialized soft-proof enum {proof}",
            preset.spec.id
        );
        let cat = preset
            .catalog
            .as_ref()
            .unwrap_or_else(|| panic!("missing catalog for {}", preset.spec.id));
        if cat.is_family_default {
            *defaults_per_family
                .entry(cat.family_id.clone())
                .or_insert(0) += 1;
        }
        // Legacy alias deserializes cleanly.
        let mut legacy = spec_json.clone();
        legacy["recommended_soft_proof"] = serde_json::json!("japan_color2001_coated");
        let parsed: PrintTemplateSpec = serde_json::from_value(legacy).unwrap();
        let reserialized = serde_json::to_value(&parsed).unwrap();
        assert_eq!(
            reserialized["recommended_soft_proof"].as_str().unwrap(),
            "japan_color_2001_coated"
        );
    }
    assert_eq!(defaults_per_family.len(), 12);
    for (fid, count) in &defaults_per_family {
        assert_eq!(
            *count, 1,
            "family {fid} expected exactly 1 default, got {count}"
        );
    }

    for tc in &golden.templates {
        let spec = find_builtin_template(&tc.id).expect("template must exist");
        assert_eq!(print_template_pixel_size(&spec), tc.pixel_size, "{}", tc.id);
        assert_eq!(
            resolve_print_template_canvas_size(&spec, 16_384),
            tc.recommended_canvas_size,
            "{}",
            tc.id
        );
        assert_close(
            print_template_total_width_mm(&spec),
            tc.total_width_mm,
            1e-4,
            &format!("{}.total_width_mm", tc.id),
        );
        assert_close(
            print_template_total_height_mm(&spec),
            tc.total_height_mm,
            1e-4,
            &format!("{}.total_height_mm", tc.id),
        );
        let geom = build_print_template_geometry(&spec, tc.pixel_size);
        assert_points_close(
            &geom.trim_mask_loop_doc,
            &tc.trim_mask_loop_doc,
            1e-4,
            &format!("{}.trim_mask_loop_doc", tc.id),
        );
        assert_eq!(geom.guides.len(), tc.guides.len(), "{}.guides.len", tc.id);
        for (i, (actual, expected)) in geom.guides.iter().zip(tc.guides.iter()).enumerate() {
            assert_eq!(actual.role, expected.role, "{}.guides[{i}].role", tc.id);
            assert_eq!(
                actual.closed, expected.closed,
                "{}.guides[{i}].closed",
                tc.id
            );
            assert_points_close(
                &actual.points_doc,
                &expected.points_doc,
                1e-4,
                &format!("{}.guides[{i}]", tc.id),
            );
        }
    }
}

#[test]
fn golden_artwork_fit_matches_ts() {
    let golden = load_golden();
    for (i, tc) in golden.artwork_fit.iter().enumerate() {
        let scale = print_artwork_scale(tc.sheet, tc.image, 1.0).unwrap();
        assert_close(
            scale,
            tc.scale_at_1,
            1e-9,
            &format!("artwork_fit[{i}].scale_at_1"),
        );
        let actual = fit_print_artwork(tc.sheet, tc.image, tc.fit, tc.rotation).unwrap();
        assert_close(
            actual.offset_x,
            tc.transform.offset_x,
            1e-9,
            &format!("artwork_fit[{i}].offset_x"),
        );
        assert_close(
            actual.offset_y,
            tc.transform.offset_y,
            1e-9,
            &format!("artwork_fit[{i}].offset_y"),
        );
        assert_close(
            actual.scale,
            tc.transform.scale,
            1e-9,
            &format!("artwork_fit[{i}].scale"),
        );
        assert_close(
            actual.rotation,
            tc.transform.rotation,
            1e-9,
            &format!("artwork_fit[{i}].rotation"),
        );
    }
}

#[test]
fn golden_die_cut_matches_ts() {
    let golden = load_golden();
    for tc in &golden.die_cut {
        let spec = find_builtin_template(&tc.template_id).unwrap();
        let rgba = make_die_cut_rgba(&tc.recipe, tc.width, tc.height);
        let opts = print_template_die_cut_options(&spec, tc.target);
        let actual = extract_die_cut_contour(&rgba, tc.width, tc.height, &opts);
        match (&actual, &tc.result) {
            (None, None) => {}
            (Some(a), Some(e)) => {
                assert_eq!(a.has_tab, e.has_tab, "{}.has_tab", tc.name);
                assert_close(
                    a.tab_center_x_norm,
                    e.tab_center_x_norm,
                    1e-4,
                    &format!("{}.tab_center_x_norm", tc.name),
                );
                for k in 0..4 {
                    assert_close(
                        a.bounds_norm[k],
                        e.bounds_norm[k],
                        1e-4,
                        &format!("{}.bounds_norm[{k}]", tc.name),
                    );
                }
                assert_eq!(
                    a.points_norm.len(),
                    e.point_count,
                    "{}.point_count",
                    tc.name
                );
                assert_points_close(&a.points_norm, &e.points_norm, 1e-4, &tc.name);
                assert_eq!(
                    polygon_has_self_intersection(&a.points_norm),
                    e.self_intersects,
                    "{}.self_intersects",
                    tc.name
                );
                assert_eq!(
                    triangulate_simple_polygon_2d(&a.points_norm).len() / 3,
                    e.triangle_count,
                    "{}.triangle_count",
                    tc.name
                );
            }
            _ => panic!(
                "{}: presence mismatch (actual={}, expected={})",
                tc.name,
                actual.is_some(),
                tc.result.is_some()
            ),
        }
    }
}

#[test]
fn golden_preflight_matches_ts() {
    let golden = load_golden();
    for tc in &golden.preflight {
        let base_spec = find_builtin_template(&tc.spec_id).unwrap();
        let spec = apply_spec_overrides(&base_spec, &tc.spec_overrides);
        let sample_buf = make_sample(&tc.sample_kind, tc.sample_width, tc.sample_height);
        let contour_data = make_contour(&tc.contour_kind);
        let contour = match tc.contour_kind.as_str() {
            "none" => PreflightContour::Template,
            "fallback_null" => PreflightContour::Fallback,
            _ => PreflightContour::Automatic(contour_data.as_ref().unwrap()),
        };
        let actual = preflight_print(PrintPreflightInput {
            spec: &spec,
            source: tc.source,
            transform: tc.transform,
            sample: PrintSheetSample {
                width: tc.sample_width,
                height: tc.sample_height,
                data: &sample_buf,
            },
            contour,
        })
        .unwrap();

        assert_close(
            actual.resolution.effective_ppi,
            tc.expected.resolution.effective_ppi,
            1e-4,
            &format!("{}.resolution.effective_ppi", tc.name),
        );
        assert_eq!(
            actual.resolution.target_dpi, tc.expected.resolution.target_dpi,
            "{}",
            tc.name
        );
        assert_eq!(
            actual.resolution.recommended_dpi, tc.expected.resolution.recommended_dpi,
            "{}",
            tc.name
        );
        assert_eq!(
            actual.resolution.required_pixels, tc.expected.resolution.required_pixels,
            "{}",
            tc.name
        );
        assert_eq!(
            actual.resolution.issues, tc.expected.resolution.issues,
            "{}",
            tc.name
        );
        assert_eq!(actual.bleed, tc.expected.bleed, "{}", tc.name);
        assert_eq!(actual.safe, tc.expected.safe, "{}", tc.name);
        assert_eq!(actual.cut.kind, tc.expected.cut.kind, "{}", tc.name);
        assert_eq!(actual.cut.issues, tc.expected.cut.issues, "{}", tc.name);
        match (actual.cut.tab_width_mm, tc.expected.cut.tab_width_mm) {
            (None, None) => {}
            (Some(a), Some(e)) => {
                assert_close(a, e, 1e-4, &format!("{}.cut.tab_width_mm", tc.name))
            }
            _ => panic!("{}: tab_width_mm presence mismatch", tc.name),
        }
    }
}

#[test]
fn golden_motion_matches_ts() {
    let golden = load_golden();
    let dir = Some(MotionDirection {
        angle: rest_pose().angle,
        side: rest_pose().side,
    });
    for tc in &golden.motion {
        let pose = perform_motion(tc.action, tc.time, dir);
        let ctx = format!("{:?}@{}", tc.action, tc.time);
        assert_close(pose.amount, tc.amount, 1e-9, &format!("{ctx}.amount"));
        assert_close(pose.velocity, tc.velocity, 1e-9, &format!("{ctx}.velocity"));
        assert_close(pose.angle, tc.angle, 1e-9, &format!("{ctx}.angle"));
        assert_close(pose.side, tc.side, 1e-9, &format!("{ctx}.side"));
        let drop = star_drop(&pose);
        assert_close(drop.x, tc.star_x, 1e-9, &format!("{ctx}.star_x"));
        assert_eq!(drop.touching, tc.star_touching, "{ctx}.star_touching");
    }
}

#[test]
fn png_meta_and_dpi_round_trip() {
    let chunk = create_print_png_text_chunk("Software", "Saier Merch Core").unwrap();
    assert_eq!(&chunk[4..8], b"tEXt");
    assert!(create_print_png_text_chunk("bad  key", "ok").is_err());
    assert!(create_print_png_text_chunk("Author", "中文").is_err());

    let rgba = [255u8, 128, 64, 255].repeat(4);
    let encoded = encode_rgba_png_with_dpi(&rgba, 2, 2, 350.0).unwrap();
    let decoder = png::Decoder::new(Cursor::new(&encoded));
    let reader = decoder.read_info().unwrap();
    let dims = reader.info().pixel_dims.expect("pHYs chunk must exist");
    let expected_ppm = (350.0_f64 / 0.0254 + 0.5).floor() as u32;
    assert_eq!(dims.xppu, expected_ppm);
    assert_eq!(dims.yppu, expected_ppm);
    assert_eq!(dims.unit, png::Unit::Meter);

    // Replacing existing pHYs must succeed cleanly.
    let updated = set_print_png_dpi(&encoded, 600.0).unwrap();
    let decoder2 = png::Decoder::new(Cursor::new(&updated));
    let reader2 = decoder2.read_info().unwrap();
    let dims2 = reader2.info().pixel_dims.unwrap();
    assert_eq!(dims2.xppu, (600.0_f64 / 0.0254 + 0.5).floor() as u32);
}

#[test]
fn export_svg_sample_and_sheet_render() {
    let mut spec = find_builtin_template("acrylic_keychain_6cm").unwrap();
    spec.dpi = 72.0; // keep CPU test fast
    let art_size = [96u32, 112u32];
    let art_rgba = make_die_cut_rgba(
        "keychain_silhouette",
        art_size[0] as usize,
        art_size[1] as usize,
    );
    let sample = render_artwork_sample_rgba(
        &spec,
        &art_rgba,
        art_size,
        PrintArtworkTransform::default(),
        192,
    )
    .unwrap();
    let contour = extract_die_cut_contour(
        &sample,
        192,
        192,
        &print_template_die_cut_options(&spec, DieCutTarget::Sheet),
    )
    .expect("silhouette contour must be extracted");

    let svg = export_guide_svg(&spec, Some(&contour));
    assert!(svg.contains("width=\"58mm\""));
    assert!(svg.contains("height=\"68mm\""));
    assert!(svg.contains("data-role=\"bleed\""));
    assert!(svg.contains("data-role=\"punch\""));
    assert!(svg.contains("data-role=\"contour\""));

    let print_size = output_pixel_size(&spec, ExportKind::Print);
    let trim_size = output_pixel_size(&spec, ExportKind::Trim);
    assert!(trim_size[0] < print_size[0] && trim_size[1] < print_size[1]);

    let (tw, th, trim_rgba) = render_sheet_rgba(
        &spec,
        Some(&art_rgba),
        art_size,
        PrintArtworkTransform::default(),
        ExportKind::Trim,
        Some(&contour),
    )
    .unwrap();
    assert_eq!([tw, th], trim_size);
    // Corner pixel outside die-cut contour must stay transparent.
    assert_eq!(trim_rgba[3], 0);
    // Punch hole center must be cleared to alpha=0.
    let hole_x = tw as usize / 2;
    let hole_y = (4.5 / 60.0 * th as f64).round() as usize;
    assert_eq!(trim_rgba[(hole_y * tw as usize + hole_x) * 4 + 3], 0);

    let png_bytes = export_sheet_png(
        &spec,
        Some(&art_rgba),
        art_size,
        PrintArtworkTransform::default(),
        ExportKind::Print,
        None,
    )
    .unwrap();
    assert_eq!(&png_bytes[0..8], &[137, 80, 78, 71, 13, 10, 26, 10]);

    let preflight = preflight_print(PrintPreflightInput {
        spec: &spec,
        source: [art_size[0] as f64, art_size[1] as f64],
        transform: PrintArtworkTransform::default(),
        sample: PrintSheetSample {
            width: 192,
            height: 192,
            data: &sample,
        },
        contour: PreflightContour::Automatic(&contour),
    })
    .unwrap();
    assert_eq!(
        preflight.cut.kind,
        saier_merch_core::preflight::CutKind::Automatic
    );
}

#[test]
fn project_zip_round_trip_and_undo_stack() {
    let spec = find_builtin_template("badge_58_circle").unwrap();
    let mut thicknesses_mm = BTreeMap::new();
    thicknesses_mm.insert("badge_58_circle".to_owned(), 3.2);
    let project = MerchProject {
        manifest: MerchProjectManifest {
            schema: MERCH_PROJECT_SCHEMA.to_owned(),
            spec: spec.clone(),
            transform: PrintArtworkTransform {
                offset_x: 0.05,
                offset_y: -0.02,
                scale: 1.25,
                rotation: 15.0,
            },
            hidden_guides: vec![PrintGuideRole::Safe],
            die_cut_enabled: true,
            bleed_fill: BleedFillMode::None,
            thicknesses_mm,
            styling: ShowcaseStyling {
                finish: MerchFinish::Holo,
                foil: MerchFoil::Gold,
                ..ShowcaseStyling::default()
            },
            poster: PosterSettings {
                title: "小云晴天徽章".to_owned(),
                ..PosterSettings::default()
            },
            motion: MotionPreferences::default(),
            turntable: saier_merch_core::turntable::TurntablePreferences::default(),
            assets: MerchAssetRefs {
                artwork_path: Some("assets/art.png".to_owned()),
                foil_mask_path: Some("assets/foil.png".to_owned()),
                preview_path: Some("preview.png".to_owned()),
            },
        },
        assets: MerchProjectAssets {
            artwork: Some(vec![1, 2, 3, 4, 5]),
            foil_mask: Some(vec![9, 8, 7]),
            preview_png: Some(vec![137, 80, 78, 71]),
        },
    };

    let bytes = project.to_zip_bytes().unwrap();
    let loaded = MerchProject::from_zip_bytes(&bytes).unwrap();
    assert_eq!(loaded, project);

    // Corrupt a payload byte -> CRC-32 mismatch must be rejected.
    let mut corrupted = bytes.clone();
    corrupted[45] ^= 0xFF;
    assert!(MerchProject::from_zip_bytes(&corrupted).is_err());

    // Path traversal entry must be rejected.
    let mut bad_proj = project.clone();
    bad_proj.manifest.assets.artwork_path = Some("../evil.png".to_owned());
    assert!(bad_proj.to_zip_bytes().is_err());

    // Missing manifest / truncated bytes must be rejected.
    assert!(MerchProject::from_zip_bytes(&[0u8; 10]).is_err());

    // Undo stack enforces 40-step cap and tracks only print design snapshots.
    let base = MerchDesignSnapshot {
        spec,
        transform: PrintArtworkTransform::default(),
        hidden_guides: Vec::new(),
        die_cut_enabled: true,
        bleed_fill: BleedFillMode::None,
        artwork_id: Some("art-1".to_owned()),
    };
    let mut stack = MerchUndoStack::new(base.clone(), DEFAULT_UNDO_LIMIT);
    for i in 1..=50 {
        let mut next = base.clone();
        next.transform.offset_x = i as f64 * 0.01;
        stack.commit(next);
    }
    assert_eq!(stack.past_len(), DEFAULT_UNDO_LIMIT);
    assert!(stack.can_undo());
    assert!(!stack.can_redo());
    let undone = stack.undo().unwrap();
    assert_close(undone.transform.offset_x, 0.49, 1e-12, "undo");
    assert!(stack.can_redo());
    let redone = stack.redo().unwrap();
    assert_close(redone.transform.offset_x, 0.50, 1e-12, "redo");
}

#[test]
fn sticker_physical_margins_preserve_mm_on_large_and_wide_sheets() {
    let base = find_builtin_template("paper_sticker_7cm").expect("sticker template must exist");
    let (rw, rh) = (192usize, 192usize);
    let mut rgba = vec![0u8; rw * rh * 4];
    for y in 0..rh {
        for x in 0..rw {
            if x >= rw * 3 / 10 && x < rw * 7 / 10 && y >= rh * 3 / 10 && y < rh * 7 / 10 {
                let i = (y * rw + x) * 4;
                rgba[i] = 240;
                rgba[i + 1] = 100;
                rgba[i + 2] = 140;
                rgba[i + 3] = 255;
            }
        }
    }

    // 400×400mm sticker with 2mm bleed: 1mm, 2mm, 3mm must yield strictly increasing bounds.
    let mut widths = Vec::new();
    for margin_mm in [1.0, 2.0, 3.0] {
        let mut spec = base.clone();
        spec.trim_width_mm = 400.0;
        spec.trim_height_mm = 400.0;
        spec.bleed_mm = 2.0;
        spec.cut_policy = Some(saier_merch_core::template::PrintCutPolicy {
            default_mode: saier_merch_core::template::PrintCutMode::Alpha,
            allow_alpha: true,
            margin_mm: Some(margin_mm),
        });
        let opts = print_template_die_cut_options(&spec, DieCutTarget::Sheet);
        let c = extract_die_cut_contour(&rgba, rw, rh, &opts).expect("contour");
        widths.push(c.bounds_norm[2] - c.bounds_norm[0]);
    }
    assert!(
        widths[0] < widths[1] && widths[1] < widths[2],
        "expected strictly increasing widths for 1/2/3mm on 400x400mm, got {widths:?}"
    );

    // 400×100mm wide sticker with 2mm bleed and 2mm border keeps equal physical borders.
    let mut wide = base;
    wide.trim_width_mm = 400.0;
    wide.trim_height_mm = 100.0;
    wide.bleed_mm = 2.0;
    wide.cut_policy = Some(saier_merch_core::template::PrintCutPolicy {
        default_mode: saier_merch_core::template::PrintCutMode::Alpha,
        allow_alpha: true,
        margin_mm: Some(2.0),
    });
    let wide_opts = print_template_die_cut_options(&wide, DieCutTarget::Sheet);
    let wide_c = extract_die_cut_contour(&rgba, rw, rh, &wide_opts).expect("wide contour");
    let left_mm = (0.3 - wide_c.bounds_norm[0]) * print_template_total_width_mm(&wide);
    let top_mm = (0.3 - wide_c.bounds_norm[1]) * print_template_total_height_mm(&wide);
    assert!(
        (left_mm - 2.0).abs() < 1.4,
        "left border {left_mm}mm far from 2mm"
    );
    assert!(
        (top_mm - 2.0).abs() < 0.8,
        "top border {top_mm}mm far from 2mm"
    );

    // P1 repro: 500×500mm sticker with 2mm bleed and 1mm border must stay OUTSIDE artwork.
    let mut small = find_builtin_template("paper_sticker_7cm").unwrap();
    small.trim_width_mm = 500.0;
    small.trim_height_mm = 500.0;
    small.bleed_mm = 2.0;
    small.cut_policy = Some(saier_merch_core::template::PrintCutPolicy {
        default_mode: saier_merch_core::template::PrintCutMode::Alpha,
        allow_alpha: true,
        margin_mm: Some(1.0),
    });
    let mut sq = vec![0u8; rw * rh * 4];
    for y in 0..rh {
        for x in 0..rw {
            if x >= rw / 4 && x < rw * 3 / 4 && y >= rh / 4 && y < rh * 3 / 4 {
                let i = (y * rw + x) * 4;
                sq[i] = 240;
                sq[i + 1] = 100;
                sq[i + 2] = 140;
                sq[i + 3] = 255;
            }
        }
    }
    let small_opts = print_template_die_cut_options(&small, DieCutTarget::Sheet);
    let small_c = extract_die_cut_contour(&sq, rw, rh, &small_opts).expect("small contour");
    assert!(
        small_c.bounds_norm[0] < 0.25
            && small_c.bounds_norm[1] < 0.25
            && small_c.bounds_norm[2] > 0.75
            && small_c.bounds_norm[3] > 0.75,
        "1mm border on 500x500mm cut inside artwork: {:?}",
        small_c.bounds_norm
    );

    // P2 repro: 10cm standee with 3mm cut_policy margin compensates plug width using X margin.
    let mut standee = find_builtin_template("acrylic_standee_10cm").unwrap();
    standee.cut_policy = Some(saier_merch_core::template::PrintCutPolicy {
        default_mode: saier_merch_core::template::PrintCutMode::Alpha,
        allow_alpha: true,
        margin_mm: Some(3.0),
    });
    let standee_opts = print_template_die_cut_options(&standee, DieCutTarget::Sheet);
    let standee_c = extract_die_cut_contour(&sq, rw, rh, &standee_opts).expect("standee contour");
    let pf = preflight_print(PrintPreflightInput {
        spec: &standee,
        source: [rw as f64, rh as f64],
        transform: PrintArtworkTransform::default(),
        sample: PrintSheetSample {
            width: rw,
            height: rh,
            data: &sq,
        },
        contour: PreflightContour::Automatic(&standee_c),
    })
    .expect("preflight");
    assert!(
        !pf.cut
            .issues
            .contains(&saier_merch_core::preflight::CutIssue::Slot),
        "expected no slot issue on 10cm standee with 3mm border, got {:?}",
        pf.cut.issues
    );
}

#[test]
fn undo_stack_coalesces_live_gestures_and_skips_noops() {
    let spec = find_builtin_template("badge_58_circle").unwrap();
    let initial = MerchDesignSnapshot {
        spec: spec.clone(),
        transform: PrintArtworkTransform::default(),
        hidden_guides: Vec::new(),
        die_cut_enabled: true,
        bleed_fill: BleedFillMode::None,
        artwork_id: Some("art".to_owned()),
    };
    let mut stack = MerchUndoStack::new(initial.clone(), DEFAULT_UNDO_LIMIT);

    // Drag across several frames, then return to start: commit_from must not push a no-op step.
    let mut moved = initial.clone();
    moved.transform.offset_x = 0.25;
    stack.replace_current(moved);
    assert_eq!(stack.past_len(), 0);
    stack.replace_current(initial.clone());
    stack.commit_from(initial.clone());
    assert_eq!(stack.past_len(), 0);
    assert!(!stack.can_undo());

    // Push a baseline commit so we have redo history to confirm commit_from clears future.
    let mut step1 = initial.clone();
    step1.transform.offset_x = 0.1;
    stack.commit(step1.clone());
    assert_eq!(stack.past_len(), 1);
    stack.undo();
    assert!(stack.can_redo());

    // Live drag ending at a new position commits as exactly one undo step and clears redo.
    let start = stack.current().clone();
    let mut live = start.clone();
    for i in 1..=5 {
        live.transform.offset_x = 0.05 * f64::from(i);
        stack.replace_current(live.clone());
    }
    assert_eq!(stack.past_len(), 0);
    stack.commit_from(start);
    assert_eq!(stack.past_len(), 1);
    assert!(!stack.can_redo());
    assert_eq!(stack.current().transform.offset_x, 0.25);

    let restored = stack.undo().unwrap();
    assert_eq!(restored.transform.offset_x, 0.0);
    assert!(!stack.can_undo());
    assert!(stack.can_redo());

    // Floating-point drift (0.1 + 0.2 - 0.3 = 5.55e-17) must not clear redo or push an undo step.
    let drift_start = stack.current().clone();
    let mut drifted = drift_start.clone();
    drifted.transform.offset_x = 0.0 + 0.1 + 0.2 - 0.3;
    assert_ne!(drifted.transform.offset_x, 0.0);
    stack.replace_current(drifted);
    stack.commit_from(drift_start);
    assert_eq!(stack.past_len(), 0);
    assert!(stack.can_redo());
    assert_eq!(stack.current().transform.offset_x, 0.0);
}
