use texture_workshop::{
    cuts,
    document::{Axes, Emphasis},
    pixels::{MapKind, Pixels},
};

#[test]
fn exact_periodic_source_keeps_its_known_signal_after_cuts() {
    let mut data = vec![];
    for y in 0..80 {
        for x in 0..80 {
            data.push(
                0.5 + 0.2 * (x as f32 * std::f32::consts::TAU / 16.).sin()
                    + 0.1 * (y as f32 * std::f32::consts::TAU / 16.).cos(),
            );
        }
    }
    let source = Pixels::new(80, 80, 1, data).unwrap();
    let (result, steps) = cuts::apply(
        &source,
        [Some(16), Some(16)],
        Axes::Both,
        Emphasis::Structured,
        1,
    )
    .unwrap();
    assert_eq!((result.width, result.height), (64, 64));
    assert_eq!(steps.len(), 2);
    for y in 0..64 {
        for x in 0..64 {
            assert!((source.pixel(x, y)[0] - result.pixel(x, y)[0]).abs() < 1e-5);
        }
    }
    assert_eq!(
        cuts::replay(&source, &steps, MapKind::Colour).unwrap(),
        result
    );
}

#[test]
fn cuts_reject_invalid_feather_and_replay_footprints() {
    let source = Pixels::new(40, 48, 3, vec![0.4; 40 * 48 * 3]).unwrap();
    assert!(cuts::apply(&source, [Some(5), None], Axes::X, Emphasis::Painted, 4).is_err());
    let (_, mut steps) =
        cuts::apply(&source, [Some(9), None], Axes::X, Emphasis::Painted, 1).unwrap();
    steps[0].path.clear();
    assert!(cuts::replay(&source, &steps, MapKind::Data).is_err());
}

#[test]
fn automatic_overlap_and_normal_map_replay_are_deterministic() {
    let source = Pixels::new(
        48,
        56,
        3,
        (0..48 * 56)
            .flat_map(|i| [0.3 + (i % 13) as f32 * 0.01, 0.4, 0.5])
            .collect(),
    )
    .unwrap();
    let (a, steps) =
        cuts::apply(&source, [None, None], Axes::Both, Emphasis::Directional, 1).unwrap();
    assert_eq!(
        a,
        cuts::apply(&source, [None, None], Axes::Both, Emphasis::Directional, 1)
            .unwrap()
            .0
    );
    let normals = Pixels::new(
        48,
        56,
        3,
        (0..48 * 56).flat_map(|_| [0.8, 0.5, 0.9]).collect(),
    )
    .unwrap();
    let out = cuts::replay(&normals, &steps, MapKind::Normal).unwrap();
    for p in out.data.as_chunks::<3>().0 {
        let len = p.iter().map(|v| (v * 2. - 1.).powi(2)).sum::<f32>().sqrt();
        assert!((len - 1.).abs() < 1e-5);
    }
}
