use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use texture_workshop::{app::Workbench, reconstruction::ReconstructionSettings};
use texture_workshop::{
    pixels::Pixels,
    reconstruction::{self as r, runtime::SurfacePreviewWorker},
};

#[test]
fn current_authoring_normalizes_missing_surface_but_keeps_imported_compatibility() {
    let mut app = Workbench::demo().unwrap();
    let id = app
        .add_reconstruction_layer(ReconstructionSettings::default())
        .unwrap();
    assert!(
        app.document
            .reconstruction_settings(id)
            .unwrap()
            .surface
            .is_some(),
        "current authoring must create representative surfaces"
    );
    let imported = app
        .add_reconstruction_layer(ReconstructionSettings {
            imported_geometry: true,
            ..Default::default()
        })
        .unwrap();
    assert!(
        app.document
            .reconstruction_settings(imported)
            .unwrap()
            .surface
            .is_none()
    );
}

fn branch(w: usize, h: usize) -> (Arc<Pixels>, Arc<r::ReconstructionBranch>) {
    let source = Arc::new(Pixels::new(w, h, 3, vec![0.5; w * h * 3]).unwrap());
    let mut graph = r::PatternGraph {
        width: w,
        height: h,
        family: r::MaterialFamily::Roof,
        periodic: false,
        labels: Arc::new(vec![1; w * h]),
        confidence: Arc::new(vec![0.75; w * h]),
        regions: vec![],
        groups: vec![],
        adjacency: vec![],
        overlaps: vec![],
        next_id: 2,
        evidence: r::AnalysisEvidence {
            orientation: std::f32::consts::FRAC_PI_2,
            confidence: 0.75,
            ..Default::default()
        },
    };
    r::graph::rebuild(&mut graph).unwrap();
    let settings = ReconstructionSettings {
        surface: Some(r::surface::SurfaceSettings {
            representative_id: Some(1),
            prototype: Some(r::surface::SurfacePrototype {
                edge_width: 0.,
                ..Default::default()
            }),
        }),
        ..Default::default()
    };
    let branch = Arc::new(r::ReconstructionBranch {
        enabled: true,
        input_hash: r::input_hash(&source),
        stack_hash: "preview".into(),
        input: texture_workshop::engine::import_source("preview", None, &source.png().unwrap())
            .unwrap(),
        graph: Arc::new(graph),
        settings,
        repairs: vec![],
        bundle: None,
    });
    (source, branch)
}
fn wait(worker: &SurfacePreviewWorker) -> r::runtime::SurfacePreviewResult {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(result) = worker.poll() {
            return result;
        }
        assert!(Instant::now() < until, "CPU preview timed out");
        std::thread::sleep(Duration::from_millis(3));
    }
}

#[test]
fn bounded_worker_changes_maps_without_mutating_accepted_graph_or_persisting_maps() {
    let (source, accepted) = branch(2048, 64);
    let original = (*accepted).clone();
    let worker = SurfacePreviewWorker::default();
    worker
        .submit(
            source.clone(),
            accepted.clone(),
            accepted.settings.clone(),
            None,
            None,
        )
        .unwrap();
    let (first_branch, first) = wait(&worker).result.unwrap();
    let mut draft = accepted.settings.clone();
    let p = draft.surface.as_mut().unwrap().prototype.as_mut().unwrap();
    for row in &mut p.control {
        row[1] = 0.18;
        row[2] = 0.18;
    }
    worker
        .submit(source, accepted.clone(), draft, None, None)
        .unwrap();
    let (second_branch, second) = wait(&worker).result.unwrap();
    assert_eq!((second.height.width, second.height.height), (1024, 32));
    assert_eq!(
        (second_branch.graph.width, second_branch.graph.height),
        (1024, 32)
    );
    assert!(
        first_branch.bundle.is_none() && second_branch.bundle.is_none(),
        "previews must never be portable accepted assets"
    );
    assert_eq!(
        *accepted, original,
        "accepted graph, settings, source and maps stay unchanged"
    );
    assert_ne!(
        first.height.data, second.height.data,
        "shape edits must be visible in the preview"
    );
    assert_ne!(
        first.normal.data, second.normal.data,
        "shape edits must change normals"
    );
    assert!(second_branch.graph.confidence.iter().all(|c| *c == 0.75));
    let (offset, range) = r::export::height_encoding(&first);
    assert!(
        ((first.height.data[16 * 1024 + 512] * range + offset) * accepted.settings.relief_scale
            - 0.02)
            .abs()
            < 0.0001,
        "physical height must survive bounded resampling"
    );
}

#[test]
fn superseded_and_cancelled_preview_results_are_discarded_independently_of_full_jobs() {
    let (source, accepted) = branch(128, 64);
    let worker = SurfacePreviewWorker::default();
    let full = r::runtime::ReconstructionWorker::new();
    let full_id = full
        .generate(source.clone(), (*accepted).clone(), 5, None, None)
        .unwrap();
    let obsolete = worker
        .submit(
            source.clone(),
            accepted.clone(),
            accepted.settings.clone(),
            None,
            None,
        )
        .unwrap();
    let current = worker
        .submit(
            source.clone(),
            accepted.clone(),
            accepted.settings.clone(),
            None,
            None,
        )
        .unwrap();
    let result = wait(&worker);
    assert_ne!(obsolete, current);
    assert_eq!(result.id, current);
    assert!(result.result.is_ok());
    worker
        .submit(
            source,
            accepted.clone(),
            accepted.settings.clone(),
            None,
            None,
        )
        .unwrap();
    worker.cancel();
    std::thread::sleep(Duration::from_millis(30));
    assert!(worker.poll().is_none());
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(result) = full.poll() {
            assert_eq!(result.id, full_id);
            assert!(result.result.unwrap().0.bundle.is_some());
            break;
        }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(3));
    }
}
