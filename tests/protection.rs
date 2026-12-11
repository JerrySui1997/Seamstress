use texture_workshop::{
    cuts,
    document::{Axes, Emphasis},
    pixels::Pixels,
};
#[test]
fn protected_interior_is_exact_and_overlap_conflicts_are_rejected() {
    let image = Pixels::new(
        64,
        64,
        3,
        (0..64 * 64)
            .flat_map(|i| [(i % 17) as f32 / 17., 0.4, 0.5])
            .collect(),
    )
    .unwrap();
    let mut mask = Pixels::new(64, 64, 1, vec![0.; 64 * 64]).unwrap();
    for y in 24..32 {
        for x in 24..32 {
            mask.data[y * 64 + x] = 1.;
        }
    }
    let (out, _) = cuts::apply_protected(
        &image,
        [Some(9), Some(9)],
        Axes::Both,
        Emphasis::Painted,
        1,
        Some(&mask),
    )
    .unwrap();
    for y in 24..32 {
        for x in 24..32 {
            assert_eq!(out.pixel(x, y), image.pixel(x, y));
        }
    }
    mask.data[3 * 64 + 2] = 1.;
    assert!(
        cuts::apply_protected(
            &image,
            [Some(9), None],
            Axes::X,
            Emphasis::Painted,
            1,
            Some(&mask)
        )
        .is_err()
    );
}
