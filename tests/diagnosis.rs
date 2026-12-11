use texture_workshop::{diagnostics, pixels::Pixels};
#[test]
fn constant_has_no_invented_edges_or_warp() {
    let a = Pixels::new(96, 128, 3, vec![0.4; 96 * 128 * 3]).unwrap();
    let d = diagnostics::analyze(&a, None).unwrap();
    assert!(!d.automatic_warp_approved);
    assert!(d.edges.is_empty());
    assert!(d.proposed_corners.is_none());
}
#[test]
fn valid_periodic_slope_is_not_a_boundary_defect() {
    let a = Pixels::new(
        256,
        128,
        1,
        (0..256 * 128)
            .map(|i| 0.5 + 0.4 * (std::f32::consts::TAU * (i % 256) as f32 / 32.).sin())
            .collect(),
    )
    .unwrap();
    let d = diagnostics::analyze(&a, None).unwrap();
    assert!(
        !d.issues
            .iter()
            .any(|i| i.title.contains("Boundary discrepancy"))
    );
}
#[test]
fn actual_roof_reports_taper_and_keeps_correspondence_unconfirmed() {
    let bytes = std::fs::read("assets/kit/Roof.png").unwrap();
    let a = Pixels::decode(&bytes).unwrap();
    let original = a.clone();
    let d = diagnostics::analyze(&a, None).unwrap();
    assert_eq!(a, original);
    assert!(d.spacing_confidence > 0.25);
    assert!(d.bottom_pitch.unwrap() / d.top_pitch.unwrap() > 1.08);
    assert!(d.edges.len() >= 4);
    assert!(d.issues.iter().any(|i| i.title.contains("course")));
    assert!(!d.automatic_warp_approved);
}
