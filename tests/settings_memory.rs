use std::sync::Arc;
use texture_workshop::{
    document::{Document, Operation},
    engine::{self, CachePolicy, Evaluator},
    history::History,
    pixels::{MapKind, Pixels},
};

fn document() -> Document {
    let image = Pixels::new(
        16,
        16,
        3,
        (0..768).map(|i| (i % 251) as f32 / 251.).collect(),
    )
    .unwrap();
    let mut doc = Document {
        source: Some(engine::import_source("test", None, &image.png().unwrap()).unwrap()),
        ..Default::default()
    };
    for (name, rect) in [
        ("one", [1, 1, 15, 15]),
        ("two", [1, 1, 13, 13]),
        ("three", [1, 1, 11, 11]),
        ("four", [1, 1, 9, 9]),
    ] {
        doc.add(name, Operation::Crop { rect }).unwrap();
    }
    doc
}

#[test]
fn zero_budget_keeps_selected_input_output_final_and_all_dimensions() {
    let doc = document();
    let expected = engine::evaluate(&doc, MapKind::Colour, &|| false).unwrap();
    let mut evaluator = Evaluator::default();
    let selected = doc.layers[1].id;
    let actual = evaluator
        .evaluate_interactive(
            &doc,
            MapKind::Colour,
            &|| false,
            CachePolicy {
                budget_bytes: 0,
                selected: Some(selected),
            },
        )
        .unwrap();
    assert_eq!(actual.stages.len(), 3);
    assert_eq!(
        actual
            .stage_metadata
            .iter()
            .map(|(_, size)| *size)
            .collect::<Vec<_>>(),
        vec![[14, 14], [12, 12], [10, 10], [8, 8]]
    );
    assert_eq!(actual.source, expected.source);
    assert_eq!(actual.output, expected.output);
    assert_eq!(actual.stage(selected), expected.stage(selected));
    assert!(actual.stage(doc.layers[2].id).is_none());
    assert_eq!(
        actual.retained_bytes(),
        (16 * 16 + 14 * 14 + 12 * 12 + 8 * 8) * 3 * 4
    );
}

#[test]
fn switching_selection_recomputes_exact_stages_and_clear_releases_cache_aliases() {
    let doc = document();
    let mut evaluator = Evaluator::default();
    let full = evaluator
        .evaluate(&doc, MapKind::Colour, &|| false)
        .unwrap();
    let evicted = Arc::downgrade(&full.stage(doc.layers[0].id).unwrap());
    let expected = full.stage(doc.layers[2].id).unwrap();
    drop(full);
    let policy = CachePolicy {
        budget_bytes: 0,
        selected: None,
    };
    evaluator.clear_releasable(CachePolicy::default());
    assert!(
        evicted.upgrade().is_none(),
        "all evaluator aliases must be evicted"
    );
    let sparse = evaluator
        .evaluate_interactive(&doc, MapKind::Colour, &|| false, policy)
        .unwrap();
    assert_eq!(sparse.stages.len(), 1);
    let selected = evaluator
        .evaluate_interactive(
            &doc,
            MapKind::Colour,
            &|| false,
            CachePolicy {
                selected: Some(doc.layers[2].id),
                ..policy
            },
        )
        .unwrap();
    assert_eq!(selected.stage(doc.layers[2].id).unwrap(), expected);
    assert_eq!(selected.output, sparse.output);
    assert_eq!(
        evaluator
            .evaluate(&doc, MapKind::Colour, &|| false)
            .unwrap()
            .stages
            .len(),
        4
    );
}

#[test]
fn nonzero_budget_counts_shared_images_once_and_full_contract_remains_complete() {
    let mut doc = document();
    let duplicate = doc
        .add("disabled alias", Operation::PeriodicSmooth)
        .unwrap();
    doc.layers.last_mut().unwrap().enabled = false;
    let mut evaluator = Evaluator::default();
    let sparse = evaluator
        .evaluate_interactive(
            &doc,
            MapKind::Colour,
            &|| false,
            CachePolicy {
                budget_bytes: 1200,
                selected: None,
            },
        )
        .unwrap();
    assert!(sparse.stage(doc.layers[0].id).is_none());
    assert!(sparse.stage(doc.layers[1].id).is_none());
    assert!(sparse.stage(doc.layers[2].id).is_some());
    assert!(Arc::ptr_eq(
        &sparse.output,
        &sparse.stage(duplicate).unwrap()
    ));
    assert_eq!(sparse.retained_bytes(), (16 * 16 + 10 * 10 + 8 * 8) * 3 * 4);
    let full = evaluator
        .evaluate(&doc, MapKind::Colour, &|| false)
        .unwrap();
    assert_eq!(full.stages.len(), doc.layers.len());
    assert_eq!(full.stage_metadata.len(), doc.layers.len());
    assert_eq!(full.output, sparse.output);
}

fn worker_result(worker: &texture_workshop::worker::PreviewWorker) -> engine::Evaluation {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(result) = worker.poll() {
            return result.result.unwrap();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "preview worker timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn worker_policy_is_per_request_and_clear_releases_worker_cache() {
    let doc = document();
    let worker = texture_workshop::worker::PreviewWorker::new();
    worker.submit(doc.clone());
    let full = worker_result(&worker);
    assert_eq!(full.stages.len(), 4);
    let evicted = Arc::downgrade(&full.stage(doc.layers[0].id).unwrap());
    let expected = full.output.clone();
    drop(full);
    let policy = CachePolicy {
        budget_bytes: 0,
        selected: None,
    };
    worker.clear_cache(policy);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while evicted.upgrade().is_some() {
        assert!(
            std::time::Instant::now() < deadline,
            "worker clear must execute without another document request"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    worker.submit_with_policy(doc, policy);
    let sparse = worker_result(&worker);
    assert_eq!(sparse.stages.len(), 1);
    assert_eq!(sparse.output, expected);
}

#[test]
fn history_shrinks_both_directions_immediately_and_preserves_nearest() {
    let mut history = History::default();
    let mut current = Document::default();
    for i in 0..5 {
        history.record(current.clone());
        current.name = format!("state {i}");
    }
    for _ in 0..3 {
        assert!(history.undo(&mut current));
    }
    assert_eq!(history.counts(), (2, 3));
    history.configure(2, 0);
    assert_eq!(history.counts().0 + history.counts().1, 2);
    assert!(history.undo(&mut current));
    assert_eq!(current.name, "state 0");
    history.configure(0, 0);
    assert_eq!(history.counts().0 + history.counts().1, 1);
    assert_eq!(history.retained_bytes(), 0);
}

#[test]
fn history_deduplicates_shared_planes_and_budgets_redo() {
    use texture_workshop::reconstruction::{self as r, ReconstructionBranch};
    let mut doc = document();
    let input = doc.source.clone().unwrap();
    let pixels = engine::decode_asset(&input).unwrap();
    let graph = Arc::new(r::analysis::analyze(&pixels, &Default::default(), &|| false).unwrap());
    doc.reconstruction = Some(Arc::new(ReconstructionBranch {
        enabled: true,
        input_hash: r::input_hash(&pixels),
        stack_hash: String::new(),
        input: input.clone(),
        graph,
        settings: Default::default(),
        repairs: vec![],
        bundle: None,
    }));
    let mut history = History::default();
    for i in 0..3 {
        doc.name = format!("shared {i}");
        history.record(doc.clone());
    }
    let one = input.encoded_base64.len() + 16 * 16 * 8;
    assert_eq!(
        history.retained_bytes(),
        one,
        "metadata-only snapshots share all planes"
    );
    // Create brush-like snapshots with independently allocated label planes.
    for i in 0..3 {
        let branch = Arc::make_mut(doc.reconstruction.as_mut().unwrap());
        let graph = Arc::make_mut(&mut branch.graph);
        Arc::make_mut(&mut graph.labels)[0] = i + 1;
        doc.name = format!("brush {i}");
        history.record(doc.clone());
    }
    while history.undo(&mut doc) {}
    assert_eq!(history.counts().0, 0);
    assert!(history.retained_bytes() > one);
    history.configure(100, one);
    assert!(history.retained_bytes() <= one);
    assert!(history.redo(&mut doc));
    assert_eq!(doc.name, "shared 1", "nearest redo survives trimming");
    assert!(history.retained_bytes() <= one);
}

#[test]
fn selection_and_cache_clear_preserve_python_boundary_but_authored_edit_reruns_it() {
    use texture_workshop::document::Extensions;
    let python = std::env::var("TEXTURE_WORKSHOP_PYTHON").expect("Set TEXTURE_WORKSHOP_PYTHON");
    let root = std::env::temp_dir().join(format!(
        "seamstress-memory-python-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let plugin = root.join("counter");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(
        plugin.join("plugin.json"),
        r#"{"api_version":1,"id":"counter","name":"Counter","entry":"effect.py"}"#,
    )
    .unwrap();
    std::fs::write(plugin.join("effect.py"), "import json,sys,pathlib\nfrom PIL import Image\np=pathlib.Path(__file__).with_name('count.txt')\nn=int(p.read_text())+1 if p.exists() else 1\np.write_text(str(n))\nr=json.load(open(sys.argv[1]))\nim=Image.open(r['input_path'])\nImage.new(im.mode,im.size,(n*20,n*20,n*20)).save(r['output_path'])\n").unwrap();
    texture_workshop::extensions::with_scratch_root(Some(&root.join("cache")), || {
        let mut doc = document();
        doc.layers.truncate(1);
        let python_id = doc
            .add(
                "Python",
                Operation::PythonEffect {
                    plugin_id: "counter".into(),
                    parameters: serde_json::json!({}),
                },
            )
            .unwrap();
        doc.add(
            "after",
            Operation::Crop {
                rect: [1, 1, 13, 13],
            },
        )
        .unwrap();
        doc.add(
            "last",
            Operation::Crop {
                rect: [1, 1, 11, 11],
            },
        )
        .unwrap();
        doc.extensions = Extensions {
            python_executable: Some(python),
            search_path: Some(root.to_string_lossy().into()),
            trusted_root: Some(
                std::fs::canonicalize(&root)
                    .unwrap()
                    .to_string_lossy()
                    .into(),
            ),
            enabled: vec!["counter".into()],
        };
        let mut evaluator = Evaluator::default();
        let policy = CachePolicy {
            budget_bytes: 0,
            selected: None,
        };
        let initial = evaluator
            .evaluate_interactive(&doc, MapKind::Colour, &|| false, policy)
            .unwrap();
        let boundary = initial.stage(python_id).unwrap();
        evaluator.clear_releasable(policy);
        for selected in [doc.layers[0].id, doc.layers[2].id, python_id] {
            let next = evaluator
                .evaluate_interactive(
                    &doc,
                    MapKind::Colour,
                    &|| false,
                    CachePolicy {
                        selected: Some(selected),
                        ..policy
                    },
                )
                .unwrap();
            assert!(Arc::ptr_eq(&boundary, &next.stage(python_id).unwrap()));
            assert_eq!(next.output, initial.output);
        }
        assert_eq!(
            std::fs::read_to_string(plugin.join("count.txt")).unwrap(),
            "1"
        );
        doc.layers[0].name = "authored edit".into();
        let changed = evaluator
            .evaluate_interactive(&doc, MapKind::Colour, &|| false, policy)
            .unwrap();
        assert_ne!(changed.output, initial.output);
        assert_eq!(
            std::fs::read_to_string(plugin.join("count.txt")).unwrap(),
            "2"
        );
    });
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn interactive_reconstruction_preserves_authored_state_and_releases_hidden_material_cache() {
    use texture_workshop::reconstruction::{self as r, ReconstructionBranch};
    let mut doc = document();
    doc.layers.truncate(1);
    let id = doc
        .add(
            "material",
            Operation::Reconstruction {
                settings: Default::default(),
                state: None,
                sources: Default::default(),
            },
        )
        .unwrap();
    let source = engine::evaluate(&doc, MapKind::Colour, &|| false)
        .unwrap()
        .output;
    let mut settings = doc.reconstruction_settings(id).unwrap().clone();
    settings.analysis.min_region_area = 1;
    settings.solve_iterations = 0;
    doc.set_reconstruction_settings(id, settings.clone())
        .unwrap();
    let graph = r::analysis::analyze(&source, &settings.analysis, &|| false).unwrap();
    let mut branch = ReconstructionBranch {
        enabled: true,
        input_hash: r::input_hash(&source),
        stack_hash: engine::reconstruction_binding(&doc, id, &settings).unwrap(),
        input: engine::import_source("input", None, &source.png().unwrap()).unwrap(),
        graph: Arc::new(graph),
        settings,
        repairs: vec![],
        bundle: None,
    };
    let bundle = r::relief::generate(
        &source,
        &branch.graph,
        &branch.settings,
        &branch.repairs,
        None,
        None,
        &|| false,
    )
    .unwrap();
    branch.bundle = Some(Arc::new(
        r::export::store(&bundle, &r::settings_hash(&branch)).unwrap(),
    ));
    doc.set_reconstruction_state(id, Some(Arc::new(branch)))
        .unwrap();
    doc.add("crop material", Operation::Crop { rect: [1, 1, 9, 9] })
        .unwrap();
    let authored = doc.clone();
    let mut evaluator = Evaluator::default();
    let full = evaluator
        .evaluate(&doc, MapKind::Colour, &|| false)
        .unwrap();
    let expected = full.output.clone();
    let sparse = evaluator
        .evaluate_interactive(
            &doc,
            MapKind::Colour,
            &|| false,
            CachePolicy {
                budget_bytes: 0,
                selected: None,
            },
        )
        .unwrap();
    assert_eq!(sparse.output, expected);
    assert_eq!(
        sparse.material.as_ref().unwrap().height,
        full.material.as_ref().unwrap().height
    );
    assert_eq!(doc, authored);
    assert!(sparse.reconstruction_issues.is_empty());
    assert!(sparse.stage(id).is_none());
    // The full-sized reconstruction colour must not hide in material_cache after
    // the stage was evicted. Only its cropped material remains required.
    let evicted = Arc::downgrade(&full.stage(id).unwrap());
    drop(full);
    assert!(evicted.upgrade().is_none());
}

#[test]
fn in_flight_policy_requests_coalesce_without_reexecuting_python() {
    use texture_workshop::document::Extensions;
    let python = std::env::var("TEXTURE_WORKSHOP_PYTHON").expect("Set TEXTURE_WORKSHOP_PYTHON");
    let root = std::env::temp_dir().join(format!(
        "seamstress-in-flight-python-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let plugin = root.join("counter");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(
        plugin.join("plugin.json"),
        r#"{"api_version":1,"id":"counter","name":"Counter","entry":"effect.py"}"#,
    )
    .unwrap();
    // The counter is also a handshake: submit the selection changes only after
    // Python has started, before its nondeterministic result has completed.
    std::fs::write(plugin.join("effect.py"), "import json,sys,pathlib,time\nfrom PIL import Image\np=pathlib.Path(__file__).with_name('count.txt')\nn=int(p.read_text())+1 if p.exists() else 1\np.write_text(str(n))\ntime.sleep(0.4)\nr=json.load(open(sys.argv[1]))\nim=Image.open(r['input_path'])\nImage.new(im.mode,im.size,(n*20,n*20,n*20)).save(r['output_path'])\n").unwrap();
    let mut doc = document();
    doc.layers.truncate(1);
    let python_id = doc
        .add(
            "Python",
            Operation::PythonEffect {
                plugin_id: "counter".into(),
                parameters: serde_json::json!({}),
            },
        )
        .unwrap();
    let after = doc
        .add(
            "after",
            Operation::Crop {
                rect: [1, 1, 13, 13],
            },
        )
        .unwrap();
    doc.add(
        "last",
        Operation::Crop {
            rect: [1, 1, 11, 11],
        },
    )
    .unwrap();
    doc.extensions = Extensions {
        python_executable: Some(python),
        search_path: Some(root.to_string_lossy().into()),
        trusted_root: Some(
            std::fs::canonicalize(&root)
                .unwrap()
                .to_string_lossy()
                .into(),
        ),
        enabled: vec!["counter".into()],
    };
    let scratch = Some(root.join("cache"));
    let worker = texture_workshop::worker::PreviewWorker::new();
    worker.submit_with_runtime(
        doc.clone(),
        CachePolicy {
            budget_bytes: 0,
            selected: None,
        },
        scratch.clone(),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !plugin.join("count.txt").exists() {
        assert!(std::time::Instant::now() < deadline, "Python did not start");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    worker.submit_with_runtime(
        doc.clone(),
        CachePolicy {
            budget_bytes: 500,
            selected: Some(after),
        },
        scratch.clone(),
    );
    let latest = worker.submit_with_runtime(
        doc.clone(),
        CachePolicy {
            budget_bytes: 0,
            selected: Some(doc.layers[0].id),
        },
        scratch.clone(),
    );
    assert_eq!(worker.latest(), latest);
    let result = worker_result(&worker);
    assert_eq!(
        std::fs::read_to_string(plugin.join("count.txt")).unwrap(),
        "1"
    );
    assert!(result.stage(doc.layers[0].id).is_some());
    assert!(
        result.stage(after).is_none(),
        "only the newest requested policy publishes"
    );
    assert!(result.stage(python_id).is_some());
    assert!((result.output.pixel(0, 0)[0] - 20. / 255.).abs() < 0.00001);
    // Authored edits still invalidate the Python boundary.
    doc.layers[0].name = "authored edit".into();
    worker.submit_with_runtime(
        doc.clone(),
        CachePolicy {
            budget_bytes: 0,
            selected: None,
        },
        scratch.clone(),
    );
    let changed = worker_result(&worker);
    assert_eq!(
        std::fs::read_to_string(plugin.join("count.txt")).unwrap(),
        "2"
    );
    assert!((changed.output.pixel(0, 0)[0] - 40. / 255.).abs() < 0.00001);
    // A genuine edit during the next run must still cancel before a downstream
    // second Python effect executes. Its replacement fails before Python.
    doc.add(
        "second Python",
        Operation::PythonEffect {
            plugin_id: "counter".into(),
            parameters: serde_json::json!({}),
        },
    )
    .unwrap();
    worker.submit_with_runtime(
        doc.clone(),
        CachePolicy {
            budget_bytes: 0,
            selected: None,
        },
        scratch.clone(),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::fs::read_to_string(plugin.join("count.txt"))
        .ok()
        .as_deref()
        != Some("3")
    {
        assert!(
            std::time::Instant::now() < deadline,
            "edited Python did not start"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    doc.layers[0].operation = Operation::Crop {
        rect: [0, 0, 999, 999],
    };
    let latest = worker.submit_with_runtime(
        doc,
        CachePolicy {
            budget_bytes: 0,
            selected: None,
        },
        scratch,
    );
    let failed = loop {
        if let Some(result) = worker.poll() {
            break result;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "authored replacement timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(failed.generation, latest);
    assert!(failed.result.is_err());
    assert_eq!(
        std::fs::read_to_string(plugin.join("count.txt")).unwrap(),
        "3",
        "authored edits cancel before downstream Python effects"
    );
    drop(worker);
    std::fs::remove_dir_all(root).unwrap();
}
