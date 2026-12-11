use texture_workshop::pixels::{MapKind, Pixels};
#[test]
fn gutters_copy_wrapped_neighbours_and_four_way_corners() {
    let a = Pixels::new(16, 24, 1, (0..16 * 24).map(|v| v as f32 / 384.).collect()).unwrap();
    let b = a.wrap_gutter(3).unwrap();
    assert_eq!((b.width, b.height), (22, 30));
    for y in 0..b.height {
        for x in 0..b.width {
            assert_eq!(b.pixel(x, y), a.pixel((x + 16 - 3) % 16, (y + 24 - 3) % 24));
        }
    }
}
#[test]
fn wrapped_mips_filter_in_linear_space_and_allow_one_pixel_preview() {
    let a = Pixels::new(
        16,
        16,
        1,
        (0..16 * 16)
            .map(|i| if i % 2 == 0 { 0. } else { 1. })
            .collect(),
    )
    .unwrap();
    let b = a.mip(1, MapKind::Colour).unwrap();
    assert_eq!((b.width, b.height), (8, 8));
    assert!(b.data.iter().all(|v| (v - 0.735357).abs() < 1e-4));
    let b = a.mip(4, MapKind::Data).unwrap();
    assert_eq!((b.width, b.height), (1, 1));
    assert!((b.data[0] - 0.5).abs() < 1e-5);
}
