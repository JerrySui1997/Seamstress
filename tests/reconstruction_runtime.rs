use std::sync::Arc;
use texture_workshop::{
    pixels::Pixels,
    reconstruction::{self, ReconstructionSettings, runtime::ReconstructionWorker},
};

fn fixture() -> Arc<Pixels> {
    Arc::new(Pixels::new(48, 32, 3, vec![0.4; 48 * 32 * 3]).unwrap())
}
#[test]
fn reconstruction_worker_publishes_only_current_generation_and_can_cancel() {
    let worker = ReconstructionWorker::new();
    let mut s = ReconstructionSettings::default();
    s.analysis.family = reconstruction::MaterialFamily::Continuous;
    let first = worker
        .analyze(fixture(), s.clone(), 1, "first".into())
        .unwrap();
    let second = worker.analyze(fixture(), s, 2, "second".into()).unwrap();
    assert!(second > first);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        if let Some(result) = worker.poll() {
            assert_eq!(result.id, second);
            assert_eq!(result.source_revision, 2);
            let (branch, bundle) = result.result.unwrap();
            assert_eq!(branch.stack_hash, "second");
            assert_eq!(bundle.height.width, 48);
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    worker.cancel();
    assert_eq!(worker.status().state, "cancelled");
    assert!(worker.poll().is_none());
}
#[test]
fn invalid_parameters_are_rejected_before_a_job_starts() {
    let worker = ReconstructionWorker::new();
    let mut s = ReconstructionSettings::default();
    s.relief_scale = f32::NAN;
    assert!(worker.analyze(fixture(), s, 0, String::new()).is_err());
    assert_eq!(worker.status().state, "idle");
}

#[test]
fn large_refinement_emits_a_bounded_draft_before_native_resolution_results() {
    let worker = ReconstructionWorker::new();
    let source = Arc::new(Pixels::new(4096, 32, 3, vec![0.5; 4096 * 32 * 3]).unwrap());
    let mut s = ReconstructionSettings::default();
    s.analysis.family = reconstruction::MaterialFamily::Continuous;
    worker
        .analyze(source.clone(), s, 1, "large".into())
        .unwrap();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(25);
    let branch = loop {
        if let Some(r) = worker.poll() {
            break r.result.unwrap().0;
        }
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(1));
    };
    worker.generate(source, branch, 2, None, None).unwrap();
    let mut saw_preview = false;
    loop {
        if let Some(r) = worker.poll() {
            let (_, b) = r.result.unwrap();
            if r.preview {
                assert!(b.height.width <= 1024 && b.height.height <= 1024);
                assert_eq!(worker.status().state, "running");
                saw_preview = true;
            } else {
                assert_eq!(b.height.width, 4096);
                assert_eq!(b.height.height, 32);
                assert!(
                    saw_preview,
                    "A native-size refinement must expose a bounded draft first"
                );
                break;
            }
        }
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
