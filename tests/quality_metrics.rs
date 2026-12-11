#[path = "../examples/support/quality.rs"]
mod quality;
use texture_workshop::pixels::Pixels;

#[test]
fn seam_measurement_detects_a_ramp_and_does_not_require_equal_edge_pixels() {
    let ramp = Pixels::new(
        32,
        32,
        1,
        (0..1024).map(|i| (i % 32) as f32 / 31.).collect(),
    )
    .unwrap();
    let q = quality::measure(&ramp);
    assert!((q.x.wrap_ratio - 31.).abs() < 0.001);
    let wave = Pixels::new(
        64,
        64,
        1,
        (0..4096)
            .map(|i| 0.5 + 0.2 * ((i % 64) as f32 * std::f32::consts::TAU / 16.).sin())
            .collect(),
    )
    .unwrap();
    let q = quality::measure(&wave);
    assert!(
        q.x.wrap_rms > 0.01,
        "A sampled periodic wave need not have equal edge pixels"
    );
    assert!(q.x.wrap_ratio < 1.5);
}

#[test]
fn invisible_rgb_does_not_invent_a_visible_seam_and_constants_are_finite() {
    let p = Pixels::new(
        8,
        8,
        4,
        (0..64).flat_map(|i| [i as f32 / 63., 0., 0., 0.]).collect(),
    )
    .unwrap();
    let q = quality::measure(&p);
    assert_eq!(q.x.wrap_rms, 0.);
    assert_eq!(q.y.wrap_rms, 0.);
    assert!(q.x.wrap_ratio.is_finite());
}

#[test]
fn an_internal_line_is_reported_even_when_outer_edges_match() {
    let p = Pixels::new(
        32,
        32,
        1,
        (0..1024)
            .map(|i| if i / 32 == 16 { 0. } else { 0.4 })
            .collect(),
    )
    .unwrap();
    let q = quality::measure(&p);
    assert_eq!(q.y.wrap_rms, 0.);
    assert!(q.y.strongest_line_ratio > 3.5);
}
