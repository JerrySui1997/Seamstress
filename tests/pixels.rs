use texture_workshop::{
    alignment,
    pixels::{MapKind, Pixels},
};

fn field() -> Pixels {
    let mut data = vec![];
    for y in 0..24 {
        for x in 0..32 {
            data.extend([x as f32 / 31., y as f32 / 23., 0.3]);
        }
    }
    Pixels::new(32, 24, 3, data).unwrap()
}

#[test]
fn validates_storage_and_roundtrips_real_png() {
    assert!(Pixels::new(32, 24, 3, vec![0.; 3]).is_err());
    assert!(Pixels::new(32, 24, 5, vec![0.; 32 * 24 * 5]).is_err());
    let a = field();
    let b = Pixels::decode(&a.png().unwrap()).unwrap();
    assert_eq!((b.width, b.height, b.channels), (32, 24, 3));
    for (x, y) in a.data.iter().zip(&b.data) {
        assert!((x - y).abs() < 1. / 255. + 1e-6);
    }
}

#[test]
fn rgb16_input_preserves_variation_below_one_8bit_step() {
    let samples: Vec<u16> = (0..8 * 8 * 3).map(|i| 30000 + i as u16).collect();
    let image = image::DynamicImage::ImageRgb16(
        image::ImageBuffer::from_raw(8, 8, samples.clone()).unwrap(),
    );
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    let decoded = Pixels::decode(bytes.get_ref()).expect("16-bit colour must be accepted");
    assert_eq!((decoded.channels, decoded.bits), (3, 16));
    for (actual, expected) in decoded.data.iter().zip(samples) {
        assert!((actual * 65535. - expected as f32).abs() < 0.01);
    }
    assert!(decoded.data.windows(2).all(|pair| pair[0] < pair[1]));
}

#[test]
fn png16_roundtrip_preserves_colour_and_alpha_for_every_channel_count() {
    for channels in 1..=4 {
        let data: Vec<f32> = (0..16 * 8 * channels)
            .map(|i| (20000 + i) as f32 / 65535.)
            .collect();
        let mut pixels = Pixels::new(16, 8, channels, data).unwrap();
        pixels.bits = 16;
        let encoded = pixels
            .png()
            .expect("all supported channels need 16-bit PNG");
        assert_eq!(encoded[24], 16, "PNG IHDR bit depth");
        let decoded = Pixels::decode(&encoded).unwrap();
        assert_eq!(
            (
                decoded.width,
                decoded.height,
                decoded.channels,
                decoded.bits
            ),
            (16, 8, channels, 16)
        );
        for (actual, expected) in decoded.data.iter().zip(&pixels.data) {
            assert!((actual - expected).abs() < 0.5 / 65535.);
        }
    }
}

#[test]
fn colour_sampling_is_linear_and_alpha_premultiplied() {
    let mut a = Pixels::new(8, 8, 4, vec![0.; 8 * 8 * 4]).unwrap();
    a.data[..8].copy_from_slice(&[1., 1., 1., 1., 1., 0., 0., 0.]);
    let sample = a.sample(0.5, 0., MapKind::Colour);
    assert!((sample[3] - 0.5).abs() < 1e-6);
    assert!((sample[0] - 1.).abs() < 1e-6 && (sample[1] - 1.).abs() < 1e-6);
    let b = Pixels::new(
        8,
        8,
        3,
        (0..8 * 8)
            .flat_map(|i| {
                if i % 8 == 0 {
                    [0., 0., 0.]
                } else {
                    [1., 1., 1.]
                }
            })
            .collect(),
    )
    .unwrap();
    assert!((b.sample(0.5, 0., MapKind::Colour)[0] - 0.735357).abs() < 1e-4);
    assert!((b.sample(0.5, 0., MapKind::Data)[0] - 0.5).abs() < 1e-6);
}

#[test]
fn identity_warps_keep_analytic_map_and_crop_ratio() {
    let a = field();
    let b = alignment::perspective(
        &a,
        [[0., 0.], [31., 0.], [31., 23.], [0., 23.]],
        MapKind::Data,
    )
    .unwrap();
    assert_eq!((a.width, a.height), (b.width, b.height));
    assert!(
        a.data
            .iter()
            .zip(&b.data)
            .all(|(x, y)| (x - y).abs() < 1e-5)
    );
    let b = alignment::perspective(
        &a,
        [[8., 0.], [23., 0.], [23., 23.], [8., 23.]],
        MapKind::Data,
    )
    .unwrap();
    assert_eq!((b.width, b.height), (16, 24));
    let points = vec![vec![[0., 0.], [31., 0.]], vec![[0., 23.], [31., 23.]]];
    let b = alignment::grid(&a, &points, MapKind::Data).unwrap();
    assert!(
        a.data
            .iter()
            .zip(&b.data)
            .all(|(x, y)| (x - y).abs() < 1e-5)
    );
}

#[test]
fn folded_or_badly_compressed_guides_are_rejected() {
    let a = field();
    let folded = vec![vec![[31., 0.], [0., 0.]], vec![[31., 23.], [0., 23.]]];
    assert!(alignment::grid(&a, &folded, MapKind::Data).is_err());
    let compressed = vec![
        vec![[0., 0.], [15.5, 0.], [31., 0.]],
        vec![[0., 11.5], [3., 11.5], [31., 11.5]],
        vec![[0., 23.], [15.5, 23.], [31., 23.]],
    ];
    assert!(alignment::grid(&a, &compressed, MapKind::Data).is_err());
}

#[test]
fn normal_samples_stay_unit_and_grayscale16_survives() {
    let a = Pixels::new(8, 8, 3, vec![0.5; 8 * 8 * 3]).unwrap();
    let n = a.sample(0.5, 0.5, MapKind::Normal);
    assert_eq!(n, vec![0.5, 0.5, 1.]);
    let mut a = Pixels::new(
        8,
        8,
        1,
        (0..64).map(|v| (v * 997) as f32 / 65535.).collect(),
    )
    .unwrap();
    a.bits = 16;
    let b = Pixels::decode(&a.png().unwrap()).unwrap();
    assert_eq!(b.bits, 16);
    assert_eq!(b.channels, 1);
    assert!(
        a.data
            .iter()
            .zip(&b.data)
            .all(|(x, y)| (x - y).abs() < 1. / 65535.)
    );
}
