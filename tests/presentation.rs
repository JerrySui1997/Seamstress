use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use texture_workshop::{
    pixels::{MapKind, Pixels},
    presentation::{PresentationWorker, prepare},
};

#[test]
fn display_is_bounded_without_changing_authoring_pixels() {
    let source = Arc::new(Pixels::new(4096, 16, 1, vec![0.5; 4096 * 16]).unwrap());
    let display = prepare(&source, 0, false, 2048, &|| false).unwrap();
    assert_eq!(display.size, [2048, 8]);
    assert_eq!(source.width, 4096);
    assert_eq!(display.rgba.len(), 2048 * 8 * 4);
    assert!(prepare(&source, 0, false, 2048, &|| true).is_err());
    assert!(
        source
            .mip_cancellable(2, MapKind::Colour, &|| true)
            .is_err()
    );
}

#[test]
fn only_latest_presentation_reaches_viewport() {
    let worker = PresentationWorker::new();
    let source = Arc::new(Pixels::new(64, 64, 1, vec![0.25; 64 * 64]).unwrap());
    worker.submit(source.clone(), source.clone(), 3, true);
    let id = worker.submit(source.clone(), source, 1, false);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(result) = worker.poll() {
            assert_eq!(result.generation, id);
            let (a, b) = result.result.unwrap();
            assert_eq!(a.size, [32, 32]);
            assert_eq!(a.rgba, b.rgba);
            break;
        }
        assert!(Instant::now() < deadline, "Presentation worker timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn pixel_inspection_requests_full_resolution_without_changing_default_preview_limit() {
    let worker = PresentationWorker::new();
    let source = Arc::new(Pixels::new(4096, 8, 1, vec![0.5; 4096 * 8]).unwrap());
    worker.submit_with_limit(source.clone(), source, 0, false, 8192);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(result) = worker.poll() {
            assert_eq!(result.result.unwrap().0.size, [4096, 8]);
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
}
