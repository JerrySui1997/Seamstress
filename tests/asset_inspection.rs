use serde_json::json;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use texture_workshop::{
    asset::{
        AssetProject, Channel, MaterialLayer, MaterialOperation, evaluator::GpuEvaluator, mesh,
        render::ViewSettings,
    },
    document::Document,
    gpu::GpuContext,
    session::EditorSession,
};

#[test]
fn readonly_observation_preserves_revision_and_resolves_its_surface() {
    observation_workflow(false);
}
#[test]
fn readonly_resident_capture_preserves_manifest_and_surface_contract() {
    observation_workflow(true);
}
fn observation_workflow(resident: bool) {
    let mesh = mesh::from_obj(b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/1 3/3 4/4\n", "panel").unwrap();
    let mut project = AssetProject::new(mesh, [16, 16]).unwrap();
    let mut layer = MaterialLayer::new(2, "Red enamel", MaterialOperation::Fill);
    layer
        .channels
        .insert(Channel::BaseColor, [0.7, 0.1, 0.05, 1.]);
    project.texture_sets[0].layers.push(layer);
    let settings = ViewSettings::framed(&project.mesh);
    let gpu = GpuContext::headless().unwrap();
    let evaluated = GpuEvaluator::new(gpu.clone())
        .unwrap()
        .evaluate_set(&project, 1, [16, 16], &|| false)
        .unwrap();
    let mut document = Document::default();
    document.set_asset(project).unwrap();
    let mut session = EditorSession::new(document);
    if resident {
        let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
        session.asset_resident = Some(Arc::new(
            evaluator
                .evaluate_resident(session.document.asset.as_ref().unwrap(), 1, 0, &|| false)
                .unwrap(),
        ));
        session.asset_readback =
            Some(texture_workshop::asset::evaluator::resident::ResidentReadback::new(gpu.clone()));
    }
    session.gpu = Some(gpu);
    session.asset_maps = Some(Arc::new([(1, Arc::new(evaluated))].into()));
    if resident {
        session.asset_maps = None;
    }
    session.asset_rendered_revision = Some(0);
    session.read_only = true;
    let root = std::env::temp_dir().join(format!(
        "tw-observation-{}-{}",
        std::process::id(),
        session.session_id
    ));
    std::fs::create_dir(&root).unwrap();
    let before = session.document.clone();
    let captured = session.command("asset.capture",json!({"expected_revision":0,"path":"capture","size":[64,48],"views":[{"name":"front","settings":settings}]}),&root).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let status = session
            .jobs
            .status(captured["job_id"].as_u64().unwrap())
            .unwrap();
        if status.state == "complete" {
            break;
        }
        assert_eq!(status.state, "running", "{:?}", status.error);
        assert!(Instant::now() < deadline, "capture timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
    let bundle: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("capture/observation.json")).unwrap())
            .unwrap();
    assert_eq!(bundle["revision"], 0);
    assert_eq!(bundle["images"].as_array().unwrap().len(), 7);
    for image in bundle["images"].as_array().unwrap() {
        let decoded =
            image::open(root.join("capture").join(image["path"].as_str().unwrap())).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (64, 48));
        assert_eq!(
            image["settings"]["camera"],
            bundle["images"][0]["settings"]["camera"]
        );
    }
    let picked = session.command("asset.pick_view",json!({"camera":bundle["images"][0]["settings"]["camera"],"pixel":[32.,24.],"size":[64,48]}),&root).unwrap();
    assert_eq!(picked["hit"]["mesh_hash"], bundle["mesh_hash"]);
    let sampled = session
        .command(
            "asset.sample",
            json!({"texture_set_id":1,"uv":picked["hit"]["uv"]}),
            &root,
        )
        .unwrap();
    assert!((sampled["channels"]["base_color"][0].as_f64().unwrap() - 0.7).abs() < 0.001);
    assert!(
        session
            .command(
                "asset.layer.remove",
                json!({"expected_revision":0,"texture_set_id":1,"layer_id":2}),
                &root
            )
            .is_err()
    );
    assert_eq!(session.revision, 0);
    assert_eq!(session.document, before);
    assert_eq!(session.history.counts(), (0, 0));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn resident_observations_match_cpu_reference_and_pin_revision() {
    use texture_workshop::{
        asset::{evaluator::resident::ResidentReadback, inspection},
        bridge::Request,
    };
    let gpu = GpuContext::headless().unwrap();
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "panel",
    )
    .unwrap();
    let mut project = AssetProject::new(mesh, [19, 17]).unwrap();
    let mut layer = MaterialLayer::new(2, "fill", MaterialOperation::Fill);
    layer
        .channels
        .insert(Channel::BaseColor, [0.23, 0.57, 0.81, 1.]);
    project.texture_sets[0].layers.push(layer);
    let mut evaluator = GpuEvaluator::new(gpu.clone()).unwrap();
    let maps = [(
        1,
        Arc::new(
            evaluator
                .evaluate_set(&project, 1, [19, 17], &|| false)
                .unwrap(),
        ),
    )]
    .into();
    let resident = Arc::new(
        evaluator
            .evaluate_resident(&project, 5, 0, &|| false)
            .unwrap(),
    );
    let expected = inspection::sample(&maps, 1, [0.37, 0.82]).unwrap();
    let diagnostics = inspection::diagnostics(&project, Some(&maps));
    let mut document = Document::default();
    document.set_asset(project).unwrap();
    let mut session = EditorSession::new(document);
    session.asset_resident = Some(resident);
    session.asset_readback = Some(ResidentReadback::new(gpu.clone()));
    session.gpu = Some(gpu);
    session.asset_rendered_revision = Some(0);
    let root = std::env::temp_dir();
    let observed = session
        .command("asset.diagnostics", json!({}), &root)
        .unwrap();
    assert_eq!(observed["diagnostics"], diagnostics);
    let params = json!({"texture_set_id":1,"uv":[0.37,0.82],"request_id":"sample","session_id":session.session_id});
    let (reply, receiver) = std::sync::mpsc::channel();
    session.defer_observation(Request {
        prepared_identity: None,
        method: "asset.sample".into(),
        params: params.clone(),
        reply: reply.into(),
        expires_at: Instant::now() + Duration::from_secs(30),
    });
    let (reply, joined) = std::sync::mpsc::channel();
    session.defer_observation(Request {
        prepared_identity: None,
        method: "asset.sample".into(),
        params: params.clone(),
        reply: reply.into(),
        expires_at: Instant::now() + Duration::from_secs(30),
    });
    session
        .command(
            "asset.layer.remove",
            json!({"expected_revision":0,"texture_set_id":1,"layer_id":2}),
            &root,
        )
        .unwrap();
    assert_eq!(session.revision, 1);
    let deadline = Instant::now() + Duration::from_secs(30);
    let result = loop {
        session.poll_observations();
        if let Ok(result) = receiver.try_recv() {
            break result.unwrap();
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(result["revision"], 0);
    for key in ["channels", "texel", "evaluated_resolution", "uv"] {
        assert_eq!(result[key], expected[key]);
    }
    assert_eq!(joined.recv().unwrap().unwrap(), result);
    assert_eq!(
        session
            .command("asset.sample", params.clone(), &root)
            .unwrap(),
        result
    );
    let mut changed = params;
    changed["uv"] = json!([0.1, 0.2]);
    assert!(
        session
            .command("asset.sample", changed, &root)
            .unwrap_err()
            .contains("request_id")
    );
}
