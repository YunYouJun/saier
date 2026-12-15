//! Local, opt-in checks for artist-approved files. No artwork is copied into the repo.
use saier_scene::{composite_roi, RectU32};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    file: String,
    canvas: (u32, u32),
    layers: usize,
    masks: usize,
    pixels: Vec<(u32, u32, [u8; 4])>,
}

#[test]
#[ignore = "requires SAIER_ARTWORK_MANIFEST with authorized PSD/SAI2 files"]
fn artist_imports_match_reference() {
    let path = std::path::PathBuf::from(
        std::env::var_os("SAIER_ARTWORK_MANIFEST").expect("set SAIER_ARTWORK_MANIFEST"),
    );
    let cases: Vec<Case> = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(!cases.is_empty());
    for (index, case) in cases.iter().enumerate() {
        let file = path.parent().unwrap().join(&case.file);
        let store = match file
            .extension()
            .unwrap()
            .to_ascii_lowercase()
            .to_str()
            .unwrap()
        {
            "psd" => saier_storage::import_psd_from_path(file).unwrap(),
            "sai2" => saier_storage::import_sai2_from_path(file).unwrap().store,
            _ => panic!("case {index}: expected PSD or SAI2"),
        };
        let snap = store.snapshot("main").unwrap();
        assert_eq!(snap.canvas_size, case.canvas, "case {index}");
        assert_eq!(snap.nodes.len() - 1, case.layers, "case {index}");
        assert_eq!(
            snap.nodes
                .values()
                .filter(|n| n.mask_tiles.is_some())
                .count(),
            case.masks,
            "case {index}"
        );
        assert!(
            !case.pixels.is_empty(),
            "case {index} needs reference pixels"
        );
        for &(x, y, rgba) in &case.pixels {
            assert!(x < case.canvas.0 && y < case.canvas.1);
            let actual = composite_roi(&snap, store.pool(), RectU32::new(x, y, 1, 1));
            assert_eq!(actual, rgba, "case {index} at ({x},{y})");
        }
    }
}
