use texture_workshop::{
    document::{Document, Operation},
    engine,
    pixels::{MapKind, Pixels},
    presets,
    worker::PreviewWorker,
};
fn doc() -> Document {
    let image = Pixels::new(40, 48, 3, vec![0.4; 40 * 48 * 3]).unwrap();
    Document {
        source: Some(engine::import_source("test", None, &image.png().unwrap()).unwrap()),
        ..Document::default()
    }
}
#[test]
fn evaluates_order_and_disabled_layers_without_changing_source() {
    let mut doc = doc();
    let original = doc.source.clone();
    let crop = doc
        .add(
            "Crop",
            Operation::Crop {
                rect: [0, 0, 32, 40],
            },
        )
        .unwrap();
    let bad = doc
        .add(
            "Bypassed bad crop",
            Operation::Crop {
                rect: [0, 0, 999, 999],
            },
        )
        .unwrap();
    doc.layers.last_mut().unwrap().enabled = false;
    let result = engine::evaluate(&doc, MapKind::Colour, &|| false).unwrap();
    assert_eq!((result.output.width, result.output.height), (32, 40));
    assert_eq!(result.stages[0].0, crop);
    assert_eq!(result.stages[1].0, bad);
    assert_eq!(doc.source, original);
    doc.layers.last_mut().unwrap().enabled = true;
    assert!(
        engine::evaluate(&doc, MapKind::Colour, &|| false)
            .unwrap_err()
            .contains("Bypassed bad crop")
    );
}
#[test]
fn every_preset_evaluates_immediately_on_a_real_source() {
    for preset in presets::catalog() {
        let mut doc = doc();
        presets::apply(&mut doc, preset.id).unwrap();
        let result = engine::evaluate(&doc, MapKind::Colour, &|| false).unwrap();
        assert!(!result.diagnostics.is_empty());
    }
}
#[test]
fn background_preview_coalesces_and_publishes_only_latest_generation() {
    let worker = PreviewWorker::new();
    let document = doc();
    for _ in 0..12 {
        worker.submit(document.clone());
    }
    let latest = worker.latest();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut observed = None;
    while std::time::Instant::now() < deadline {
        if let Some(result) = worker.poll() {
            assert_eq!(result.generation, worker.latest());
            observed = Some(result);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(observed.unwrap().generation, latest);
}
