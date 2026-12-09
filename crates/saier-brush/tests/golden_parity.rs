use saier_brush::{
    subdivide_catmull_rom_segment, BrushPreset, DabGenerator, PressureCurve, Stabilizer,
    StrokePoint,
};
use serde::Deserialize;

const FIXTURE_JSON: &str = include_str!("../../../schemas/golden/brush-algorithms.v1.json");
const TOL: f32 = 1e-3;

#[derive(Deserialize)]
struct GoldenPoint {
    x: f32,
    y: f32,
    pressure: f32,
    time: f64,
}

impl From<&GoldenPoint> for StrokePoint {
    fn from(p: &GoldenPoint) -> Self {
        Self {
            x: p.x,
            y: p.y,
            pressure: p.pressure,
            tilt_x: 0.0,
            tilt_y: 0.0,
            time_ms: p.time,
        }
    }
}

#[derive(Deserialize)]
struct GoldenExpectedPoint {
    x: f32,
    y: f32,
    pressure: f32,
}

#[derive(Deserialize)]
struct GuideCoord {
    x: f32,
    y: f32,
}

#[derive(Deserialize)]
struct StabilizerExpected {
    pushed: Vec<GoldenExpectedPoint>,
    guide_segment: Option<[GuideCoord; 2]>,
    flushed: Vec<GoldenExpectedPoint>,
}

#[derive(Deserialize)]
struct StabilizerCase {
    name: String,
    level: u8,
    points: Vec<GoldenPoint>,
    expected: StabilizerExpected,
}

#[derive(Deserialize)]
struct SplineCase {
    name: String,
    q0: GoldenPoint,
    q1: GoldenPoint,
    q2: GoldenPoint,
    q3: GoldenPoint,
    expected: Vec<GoldenExpectedPoint>,
}

#[derive(Deserialize)]
struct DabEnvelopeParams {
    base_radius: f32,
    rust_spacing: f32,
    ts_spacing_ratio: f32,
    pressure_min: f32,
    pressure_max: f32,
}

#[derive(Deserialize)]
struct Pos2D {
    x: f32,
    y: f32,
}

#[derive(Deserialize)]
struct BBox {
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
}

#[derive(Deserialize)]
struct DabEnvelopeExpected {
    start: Pos2D,
    end: Pos2D,
    end_tolerance_px: f32,
    min_radius_bounds: [f32; 2],
    max_radius_bounds: [f32; 2],
    bbox: BBox,
    min_dabs: usize,
    max_dabs: usize,
}

#[derive(Deserialize)]
struct DabEnvelopeCase {
    name: String,
    params: DabEnvelopeParams,
    points: Vec<GoldenPoint>,
    expected: DabEnvelopeExpected,
}

#[derive(Deserialize)]
struct ConstantSpacingExpected {
    expected_step_px: f32,
    step_tolerance_px: f32,
    expected_radius: f32,
    min_dabs: usize,
    max_dabs: usize,
}

#[derive(Deserialize)]
struct ConstantSpacingCase {
    name: String,
    params: DabEnvelopeParams,
    points: Vec<GoldenPoint>,
    expected: ConstantSpacingExpected,
}

#[derive(Deserialize)]
struct GoldenFixture {
    sai2_stabilizer: Vec<StabilizerCase>,
    catmull_rom_subdivide: Vec<SplineCase>,
    dab_envelope: DabEnvelopeCase,
    constant_pressure_spacing: ConstantSpacingCase,
}

#[test]
fn sai2_stabilizer_matches_golden_fixture() {
    let fixture: GoldenFixture = serde_json::from_str(FIXTURE_JSON).expect("valid golden json");

    for case in &fixture.sai2_stabilizer {
        let mut stab = Stabilizer::from_sai2_level(case.level);
        let pushed: Vec<StrokePoint> = case
            .points
            .iter()
            .map(|p| stab.push(StrokePoint::from(p)))
            .collect();

        assert_eq!(pushed.len(), case.expected.pushed.len(), "{}", case.name);
        for (i, (actual, exp)) in pushed.iter().zip(&case.expected.pushed).enumerate() {
            assert!(
                (actual.x - exp.x).abs() < TOL,
                "{}[{}].x: {} != {}",
                case.name,
                i,
                actual.x,
                exp.x
            );
            assert!(
                (actual.y - exp.y).abs() < TOL,
                "{}[{}].y: {} != {}",
                case.name,
                i,
                actual.y,
                exp.y
            );
            assert!(
                (actual.pressure - exp.pressure).abs() < TOL,
                "{}[{}].pressure: {} != {}",
                case.name,
                i,
                actual.pressure,
                exp.pressure
            );
        }

        match (stab.guide_segment(), &case.expected.guide_segment) {
            (None, None) => {}
            (Some((ink, raw)), Some([exp_ink, exp_raw])) => {
                assert!(
                    (ink[0] - exp_ink.x).abs() < TOL,
                    "{}.guide ink.x",
                    case.name
                );
                assert!(
                    (ink[1] - exp_ink.y).abs() < TOL,
                    "{}.guide ink.y",
                    case.name
                );
                assert!(
                    (raw[0] - exp_raw.x).abs() < TOL,
                    "{}.guide raw.x",
                    case.name
                );
                assert!(
                    (raw[1] - exp_raw.y).abs() < TOL,
                    "{}.guide raw.y",
                    case.name
                );
            }
            (actual, expected) => {
                panic!(
                    "{}.guide mismatch: actual={:?}, expected_some={}",
                    case.name,
                    actual,
                    expected.is_some()
                );
            }
        }

        let flushed = stab.flush_tail();
        assert_eq!(
            flushed.len(),
            case.expected.flushed.len(),
            "{}.flush",
            case.name
        );
        for (i, (actual, exp)) in flushed.iter().zip(&case.expected.flushed).enumerate() {
            assert!(
                (actual.x - exp.x).abs() < TOL,
                "{}.flush[{}].x: {} != {}",
                case.name,
                i,
                actual.x,
                exp.x
            );
            assert!(
                (actual.y - exp.y).abs() < TOL,
                "{}.flush[{}].y: {} != {}",
                case.name,
                i,
                actual.y,
                exp.y
            );
            assert!(
                (actual.pressure - exp.pressure).abs() < TOL,
                "{}.flush[{}].pressure: {} != {}",
                case.name,
                i,
                actual.pressure,
                exp.pressure
            );
        }
    }
}

#[test]
fn catmull_rom_subdivide_matches_golden_fixture() {
    let fixture: GoldenFixture = serde_json::from_str(FIXTURE_JSON).expect("valid golden json");

    for case in &fixture.catmull_rom_subdivide {
        let actual = subdivide_catmull_rom_segment(
            StrokePoint::from(&case.q0),
            StrokePoint::from(&case.q1),
            StrokePoint::from(&case.q2),
            StrokePoint::from(&case.q3),
        );
        assert_eq!(actual.len(), case.expected.len(), "{}", case.name);
        for (i, (a, e)) in actual.iter().zip(&case.expected).enumerate() {
            assert!(
                (a.x - e.x).abs() < TOL,
                "{}[{}].x: {} != {}",
                case.name,
                i,
                a.x,
                e.x
            );
            assert!(
                (a.y - e.y).abs() < TOL,
                "{}[{}].y: {} != {}",
                case.name,
                i,
                a.y,
                e.y
            );
            assert!(
                (a.pressure - e.pressure).abs() < TOL,
                "{}[{}].pressure: {} != {}",
                case.name,
                i,
                a.pressure,
                e.pressure
            );
        }
    }
}

#[test]
fn dab_envelope_matches_golden_fixture() {
    let fixture: GoldenFixture = serde_json::from_str(FIXTURE_JSON).expect("valid golden json");
    let case = &fixture.dab_envelope;
    let params = &case.params;
    assert!((params.ts_spacing_ratio - params.rust_spacing * 2.0).abs() < 1e-6);

    let mut preset = BrushPreset::default_pen(params.base_radius);
    preset.spacing = params.rust_spacing;
    preset.pressure_size = PressureCurve {
        gamma: 1.0,
        min: params.pressure_min,
        max: params.pressure_max,
    };

    let mut gen = DabGenerator::new();
    gen.begin_stroke();
    let color = [0.0, 0.0, 0.0, 1.0];
    let mut dabs = Vec::new();
    for pt in &case.points {
        dabs.extend(gen.add_point(&preset, color, StrokePoint::from(pt)));
    }
    dabs.extend(gen.finish_stroke(&preset, color));

    let exp = &case.expected;
    assert!(
        dabs.len() >= exp.min_dabs && dabs.len() <= exp.max_dabs,
        "{}: dab count {} outside [{}, {}]",
        case.name,
        dabs.len(),
        exp.min_dabs,
        exp.max_dabs
    );

    let first = dabs.first().expect("non-empty dabs");
    let last = dabs.last().expect("non-empty dabs");
    assert!((first.x - exp.start.x).hypot(first.y - exp.start.y) < 0.5);
    assert!((last.x - exp.end.x).hypot(last.y - exp.end.y) < exp.end_tolerance_px);

    let min_r = dabs.iter().map(|d| d.radius).fold(f32::INFINITY, f32::min);
    let max_r = dabs.iter().map(|d| d.radius).fold(0.0_f32, f32::max);
    assert!(
        min_r >= exp.min_radius_bounds[0] && min_r <= exp.min_radius_bounds[1],
        "min_r={min_r}"
    );
    assert!(
        max_r >= exp.max_radius_bounds[0] && max_r <= exp.max_radius_bounds[1],
        "max_r={max_r}"
    );

    for d in &dabs {
        assert!(d.x >= exp.bbox.min_x && d.x <= exp.bbox.max_x, "x={}", d.x);
        assert!(d.y >= exp.bbox.min_y && d.y <= exp.bbox.max_y, "y={}", d.y);
    }
}

#[test]
fn constant_pressure_spacing_matches_golden_fixture() {
    let fixture: GoldenFixture = serde_json::from_str(FIXTURE_JSON).expect("valid golden json");
    let case = &fixture.constant_pressure_spacing;
    let params = &case.params;
    assert!((params.ts_spacing_ratio - params.rust_spacing * 2.0).abs() < 1e-6);

    let mut preset = BrushPreset::default_pen(params.base_radius);
    preset.spacing = params.rust_spacing;
    preset.pressure_size = PressureCurve {
        gamma: 1.0,
        min: params.pressure_min,
        max: params.pressure_max,
    };

    let mut gen = DabGenerator::new();
    gen.begin_stroke();
    let color = [0.0, 0.0, 0.0, 1.0];
    let mut dabs = Vec::new();
    for pt in &case.points {
        dabs.extend(gen.add_point(&preset, color, StrokePoint::from(pt)));
    }
    dabs.extend(gen.finish_stroke(&preset, color));

    let exp = &case.expected;
    assert!(
        dabs.len() >= exp.min_dabs && dabs.len() <= exp.max_dabs,
        "{}: dab count {} outside [{}, {}]",
        case.name,
        dabs.len(),
        exp.min_dabs,
        exp.max_dabs
    );

    for d in &dabs {
        assert!(
            (d.radius - exp.expected_radius).abs() < TOL,
            "radius {} != {}",
            d.radius,
            exp.expected_radius
        );
    }

    let mut step_count = 0usize;
    for pair in dabs.windows(2) {
        let step = (pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y);
        if step > 1e-4 {
            assert!(
                (step - exp.expected_step_px).abs() < exp.step_tolerance_px,
                "step {} != {}",
                step,
                exp.expected_step_px
            );
            step_count += 1;
        }
    }
    assert!(step_count >= 18, "step_count={step_count}");
}
