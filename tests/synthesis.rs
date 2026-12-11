use texture_workshop::{
    pixels::{MapKind, Pixels},
    smooth, stochastic,
};

#[test]
fn stochastic_is_seeded_rectangular_and_preserves_constant_data() {
    let a = Pixels::new(16, 24, 3, vec![0.42; 16 * 24 * 3]).unwrap();
    let b = stochastic::synthesize(&a, 42, 2, 4., false, MapKind::Data).unwrap();
    assert_eq!((b.width, b.height), (32, 48));
    assert!(b.data.iter().all(|v| (v - 0.42).abs() < 1e-6));
    let a = Pixels::new(
        16,
        24,
        1,
        (0..16 * 24).map(|v| (v % 17) as f32 / 17.).collect(),
    )
    .unwrap();
    let b = stochastic::synthesize(&a, 42, 2, 4., true, MapKind::Colour).unwrap();
    assert_eq!(
        b,
        stochastic::synthesize(&a, 42, 2, 4., true, MapKind::Colour).unwrap()
    );
    assert_ne!(
        b,
        stochastic::synthesize(&a, 43, 2, 4., true, MapKind::Colour).unwrap()
    );
    assert!(stochastic::synthesize(&a, 42, 9, 4., true, MapKind::Colour).is_err());
}

#[test]
fn invisible_paint_does_not_change_stochastic_contrast_remap() {
    let mut values = vec![];
    for i in 0..16 * 16 {
        values.extend(if i % 3 == 0 {
            [1., 0., 0., 0.]
        } else {
            [0.2 + (i % 7) as f32 * 0.04, 0.4, 0.3, 1.]
        });
    }
    let a = Pixels::new(16, 16, 4, values).unwrap();
    let mut b = a.clone();
    for p in b.data.as_chunks_mut::<4>().0 {
        if p[3] == 0. {
            p[..3].fill(0.);
        }
    }
    let a = stochastic::synthesize(&a, 7, 2, 4., true, MapKind::Colour).unwrap();
    let b = stochastic::synthesize(&b, 7, 2, 4., true, MapKind::Colour).unwrap();
    assert!(
        a.data
            .iter()
            .zip(&b.data)
            .all(|(a, b)| (a - b).abs() < 1e-6)
    );
}

#[test]
fn periodic_smooth_leaves_known_periodic_signal_and_repairs_a_ramp() {
    let a = Pixels::new(32, 24, 1, vec![0.4; 32 * 24]).unwrap();
    assert_eq!(a, smooth::periodic(&a).unwrap());
    let a = Pixels::new(
        32,
        24,
        1,
        (0..32 * 24).map(|i| (i % 32) as f32 / 31.).collect(),
    )
    .unwrap();
    let b = smooth::periodic(&a).unwrap();
    let jump_before = (a.pixel(0, 10)[0] - a.pixel(31, 10)[0]).abs();
    let jump_after = (b.pixel(0, 10)[0] - b.pixel(31, 10)[0]).abs();
    assert!(jump_after < jump_before * 0.1);
    assert!(b.data.iter().sum::<f32>() / b.data.len() as f32 - 0.5 < 1e-5);
}
