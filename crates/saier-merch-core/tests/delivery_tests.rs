use saier_merch_core::artwork::PrintArtworkTransform;
use saier_merch_core::cmyk::{rgba_to_cmyk_bytes, srgb_to_cmyk};
use saier_merch_core::delivery::{
    delivery_filename, print_spec_readme, BleedFillMode, DeliveryKind,
};
use saier_merch_core::export::{
    apply_bleed_extension_rgba, export_print_bundle_zip, generate_white_ink_rgba,
};
use saier_merch_core::pdf::export_print_pdf;
use saier_merch_core::preflight::{
    preflight_print_with_bleed_fill, BleedIssue, PreflightContour, PrintPreflightInput,
    PrintSheetSample,
};
use saier_merch_core::psd::{export_layered_psd, PsdLayer};
use saier_merch_core::template::find_builtin_template;

#[test]
fn delivery_filename_summary_and_readme_bom() {
    let badge = find_builtin_template("badge_58_circle").unwrap();
    let name = delivery_filename("我的:作品/测试?.png", &badge, DeliveryKind::Print);
    assert!(!name.contains('/'));
    assert!(!name.contains(':'));
    assert!(!name.contains('?'));
    assert!(name.contains("送印稿-含出血"));
    assert!(name.ends_with(".png"));

    let readme = print_spec_readme(
        &badge,
        BleedFillMode::Mirror,
        true,
        true,
        &["a.png".to_owned()],
    );
    assert!(readme.starts_with('\u{FEFF}'));
    assert!(readme.contains("镜像自动补出血"));
    assert!(readme.contains("白墨参考层"));
    assert!(readme.contains("a.png"));
}

#[test]
fn auto_bleed_edge_mirror_and_noop() {
    let (w, h) = (10usize, 10usize);
    let make = || {
        let mut buf = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let o = (y * w + x) * 4;
                buf[o] = (x * 25) as u8;
                buf[o + 1] = (y * 25) as u8;
                buf[o + 2] = 100;
                buf[o + 3] = 255;
            }
        }
        buf
    };

    let mut unchanged = make();
    apply_bleed_extension_rgba(&mut unchanged, w, h, 2.0, 2.0, BleedFillMode::None);
    assert_eq!(unchanged, make());

    let mut edge = make();
    apply_bleed_extension_rgba(&mut edge, w, h, 2.0, 2.0, BleedFillMode::Edge);
    assert_eq!(edge[(5 * w) * 4], 50);
    assert_eq!(edge[(5 * w + 9) * 4], 175);

    let mut mirror = make();
    apply_bleed_extension_rgba(&mut mirror, w, h, 2.0, 2.0, BleedFillMode::Mirror);
    assert_eq!(mirror[(5 * w) * 4], 100);
    assert_eq!(mirror[(5 * w + 1) * 4], 75);
    assert_eq!(mirror[(5 * w + 5) * 4], 125);
}

#[test]
fn white_ink_choke_and_fallback() {
    let (w, h) = (9usize, 9usize);
    let mut square = vec![0u8; w * h * 4];
    for y in 2..=6 {
        for x in 2..=6 {
            square[(y * w + x) * 4 + 3] = 255;
        }
    }
    let choked = generate_white_ink_rgba(&square, w, h, 1, 38);
    assert_eq!(choked[(2 * w + 2) * 4 + 3], 0);
    assert_eq!(&choked[(4 * w + 4) * 4..(4 * w + 4) * 4 + 4], &[255; 4]);

    let mut dot = vec![0u8; w * h * 4];
    dot[(4 * w + 4) * 4 + 3] = 255;
    let fallback = generate_white_ink_rgba(&dot, w, h, 2, 38);
    assert_eq!(fallback[(4 * w + 4) * 4 + 3], 255);
}

#[test]
fn cmyk_gcr_and_tac_limit() {
    assert_eq!(srgb_to_cmyk(255, 255, 255), [0, 0, 0, 0]);
    let black = srgb_to_cmyk(0, 0, 0);
    let tac = black.iter().map(|&v| f64::from(v) / 255.0).sum::<f64>();
    assert!(tac <= 3.01);
    assert!(black[3] > 200);

    let rgba = [255u8, 0, 0, 255, 0, 0, 0, 0];
    let cmyk = rgba_to_cmyk_bytes(&rgba, 2, 1, true);
    assert_eq!(&cmyk[4..8], &[0, 0, 0, 0]);
    assert!(cmyk[1] > 200 && cmyk[2] > 200);
}

#[test]
fn bundle_zip_pdf_and_psd_formats() {
    let mut badge = find_builtin_template("badge_58_circle").unwrap();
    badge.dpi = 72.0;
    let art = vec![200u8; 16 * 16 * 4];
    let zip = export_print_bundle_zip(
        "demo.png",
        &badge,
        Some(&art),
        [16, 16],
        PrintArtworkTransform::default(),
        None,
        BleedFillMode::Mirror,
        false,
    )
    .unwrap();
    assert_eq!(&zip[0..4], &0x0403_4B50u32.to_le_bytes());
    assert_eq!(&zip[6..8], &0x0800u16.to_le_bytes()); // UTF-8 filename flag

    let rgba = vec![255u8; 4 * 4 * 4];
    let pdf = export_print_pdf(&badge, &rgba, 4, 4, true, None, Some(true)).unwrap();
    let pdf_text = String::from_utf8_lossy(&pdf);
    assert!(pdf_text.starts_with("%PDF-1.4"));
    assert!(pdf_text.contains("/DeviceCMYK"));
    assert!(pdf_text.contains("/TrimBox"));
    assert!(pdf_text.contains("/Count 2"));
    assert!(pdf_text.trim_end().ends_with("%%EOF"));

    let layers = [
        PsdLayer {
            name: "印刷稿（含出血）",
            rgba: &rgba,
            visible: true,
        },
        PsdLayer {
            name: "刀模与裁切参考",
            rgba: &rgba,
            visible: false,
        },
    ];
    let psd = export_layered_psd(4, 4, 300.0, true, &layers, &rgba).unwrap();
    assert_eq!(&psd[0..4], b"8BPS");
    assert_eq!(u16::from_be_bytes([psd[12], psd[13]]), 4); // CMYK channels
    assert!(psd.windows(8).any(|w| w == b"8BIMluni"));

    let sample_data = vec![255u8; 64 * 64 * 4];
    let without_bleed = preflight_print_with_bleed_fill(
        PrintPreflightInput {
            spec: &badge,
            source: [1000.0, 1000.0],
            transform: PrintArtworkTransform {
                offset_x: 0.0,
                offset_y: 0.0,
                scale: 0.9,
                rotation: 0.0,
            },
            sample: PrintSheetSample {
                width: 64,
                height: 64,
                data: &sample_data,
            },
            contour: PreflightContour::Template,
        },
        BleedFillMode::None,
    )
    .unwrap();
    assert!(without_bleed.bleed.issues.contains(&BleedIssue::Uncovered));

    let with_bleed = preflight_print_with_bleed_fill(
        PrintPreflightInput {
            spec: &badge,
            source: [1000.0, 1000.0],
            transform: PrintArtworkTransform {
                offset_x: 0.0,
                offset_y: 0.0,
                scale: 0.9,
                rotation: 0.0,
            },
            sample: PrintSheetSample {
                width: 64,
                height: 64,
                data: &sample_data,
            },
            contour: PreflightContour::Template,
        },
        BleedFillMode::Mirror,
    )
    .unwrap();
    assert!(!with_bleed.bleed.issues.contains(&BleedIssue::Uncovered));
}
