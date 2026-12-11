use texture_workshop::{
    document::{Axes, Document, Emphasis, Operation},
    engine,
    pixels::{MapKind, Pixels},
    recipe,
};
fn document() -> Document {
    let a = Pixels::new(
        48,
        56,
        3,
        (0..48 * 56)
            .flat_map(|i| [(i % 48) as f32 / 48., 0.4, 0.6])
            .collect(),
    )
    .unwrap();
    let mut doc = Document {
        source: Some(engine::import_source("colour", None, &a.png().unwrap()).unwrap()),
        ..Document::default()
    };
    doc.add(
        "Crop",
        Operation::Crop {
            rect: [0, 0, 40, 48],
        },
    )
    .unwrap();
    doc.add(
        "Cuts",
        Operation::Cuts {
            overlap: [Some(9), Some(9)],
            axes: Axes::Both,
            emphasis: Emphasis::Painted,
            feather: 1,
            mask: None,
        },
    )
    .unwrap();
    doc.add(
        "Stochastic",
        Operation::Stochastic {
            seed: 42,
            scale: 2,
            sharpness: 4.,
            restore_luminance: true,
        },
    )
    .unwrap();
    doc
}
#[test]
fn full_recipe_replays_geometry_and_preserves_normal_semantics() {
    let doc = document();
    let recipe = recipe::compile(&doc).unwrap();
    let base = engine::evaluate(&doc, MapKind::Colour, &|| false).unwrap();
    let b = recipe::replay(&base.source, &recipe, MapKind::Colour).unwrap();
    assert_eq!(b, *base.output);
    let normals = Pixels::new(
        48,
        56,
        3,
        (0..48 * 56).flat_map(|_| [0.8, 0.5, 0.9]).collect(),
    )
    .unwrap();
    let n = recipe::replay(&normals, &recipe, MapKind::Normal).unwrap();
    assert_eq!((n.width, n.height), (b.width, b.height));
    for p in n.data.as_chunks::<3>().0 {
        assert!((p.iter().map(|v| (v * 2. - 1.).powi(2)).sum::<f32>().sqrt() - 1.).abs() < 1e-5);
    }
    let text = serde_json::to_string(&recipe).unwrap();
    let restored = serde_json::from_str(&text).unwrap();
    assert_eq!(
        b,
        recipe::replay(&base.source, &restored, MapKind::Colour).unwrap()
    );
}
#[test]
fn recipes_reject_mismatched_source_and_colour_correction_on_data() {
    let mut doc = document();
    doc.add("Colour correction", Operation::PeriodicSmooth)
        .unwrap();
    let recipe = recipe::compile(&doc).unwrap();
    let wrong = Pixels::new(32, 32, 1, vec![0.5; 32 * 32]).unwrap();
    assert!(recipe::replay(&wrong, &recipe, MapKind::Colour).is_err());
    let map = Pixels::new(48, 56, 4, vec![0.5; 48 * 56 * 4]).unwrap();
    assert!(recipe::replay(&map, &recipe, MapKind::Data).is_err());
}

#[test]
fn normal_replay_rejects_non_rgb_even_with_an_empty_recipe() {
    let map = Pixels::new(16, 16, 1, vec![0.5; 256]).unwrap();
    let recipe = recipe::Recipe {
        version: 1,
        source_size: [16, 16],
        steps: vec![],
    };
    assert!(recipe::replay(&map, &recipe, MapKind::Normal).is_err());
}
