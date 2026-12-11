use eframe::egui;
use serde_json::json;
use std::{
    path::Path,
    time::{Duration, Instant},
};
use texture_workshop::{app::Workbench, engine, pixels::Pixels, settings::AppPaths};

fn root(name: &str) -> std::path::PathBuf {
    let mut id = [0u8; 8];
    getrandom::fill(&mut id).unwrap();
    let root = std::env::current_dir()
        .unwrap()
        .join("outputs")
        .join(format!(
            "settings-extensions-{name}-{:x}",
            u64::from_le_bytes(id)
        ));
    std::fs::create_dir_all(&root).unwrap();
    root
}
fn frame(app: &mut Workbench, ctx: &egui::Context) {
    let _ = ctx.run(egui::RawInput::default(), |ctx| app.ui(ctx));
}
fn ready(app: &mut Workbench, ctx: &egui::Context) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        frame(app, ctx);
        if app
            .handle_agent("render.status", json!({}), Path::new("."))
            .unwrap()["ready"]
            == true
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "render failed: {}",
            app.reconstruction_summary()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn job_ready(app: &mut Workbench, ctx: &egui::Context, root: &Path, job: u64) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        frame(app, ctx);
        let status = app
            .handle_agent("job.status", json!({"id":job}), root)
            .unwrap();
        if status["state"] == "complete" {
            return;
        }
        assert!(Instant::now() < deadline, "export failed: {status}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn user_extension_defaults_preserve_authored_reconstruction_and_reopened_exports() {
    let root = root("reconstruction");
    let ctx = egui::Context::default();
    let mut app = Workbench::demo().unwrap();
    app.configure_settings(
        AppPaths::for_roots(&root.join("roaming"), &root.join("local")),
        true,
    )
    .unwrap();
    let mut settings = app.settings().clone();
    settings.python_executable = Some(root.join("python.exe").to_string_lossy().into());
    settings.extension_dir = Some(root.join("plugins").to_string_lossy().into());
    app.apply_settings(settings, &ctx).unwrap();
    let pixels = Pixels::new(16, 16, 3, vec![0.5; 16 * 16 * 3]).unwrap();
    app.document.source =
        Some(engine::import_source("small", None, &pixels.png().unwrap()).unwrap());
    app.document.layers.clear();
    app.worker.submit(app.document.clone());
    ready(&mut app, &ctx);
    let mut settings = texture_workshop::reconstruction::ReconstructionSettings::default();
    settings.analysis.min_region_area = 1;
    settings.solve_iterations = 0;
    let id = app.add_reconstruction_layer(settings).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        frame(&mut app, &ctx);
        if app
            .document
            .reconstruction_state(id)
            .is_some_and(|b| b.bundle.is_some())
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "generation failed: {}",
            app.reconstruction_summary()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    ready(&mut app, &ctx);
    let binding = engine::reconstruction_binding(
        &app.document,
        id,
        app.document.reconstruction_settings(id).unwrap(),
    )
    .unwrap();
    assert_eq!(
        app.document.reconstruction_state(id).unwrap().stack_hash,
        binding
    );
    let job = app
        .export_reconstruction(root.join("bundle"), false, 0)
        .expect("runtime defaults must not stale an authored branch");
    job_ready(&mut app, &ctx, &root, job);
    let project = root.join("accepted.twproj.json");
    app.save_editor_project(project.clone(), false).unwrap();
    let mut different = app.settings().clone();
    different.python_executable = Some(root.join("different-python.exe").to_string_lossy().into());
    app.apply_settings(different, &ctx).unwrap();
    app.handle_agent(
        "project.load",
        json!({"path":project, "expected_revision":app.revision}),
        &root,
    )
    .unwrap();
    ready(&mut app, &ctx);
    assert!(app.document.extensions.python_executable.is_none());
    assert!(app.document.extensions.search_path.is_none());
    assert_eq!(
        app.document.reconstruction_state(id).unwrap().stack_hash,
        binding
    );
    let job = app
        .export_reconstruction(root.join("reopened-bundle"), false, 0)
        .expect("accepted saved projects remain compatible under different user defaults");
    job_ready(&mut app, &ctx, &root, job);
    assert!(root.join("bundle/height.png").exists());
    assert!(root.join("reopened-bundle/height.png").exists());
}

fn plugin(root: &Path) -> std::path::PathBuf {
    let plugin = root.join("counter");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(
        plugin.join("plugin.json"),
        r#"{"api_version":1,"id":"counter","name":"Counter","entry":"effect.py"}"#,
    )
    .unwrap();
    std::fs::write(plugin.join("effect.py"), "import json,sys,pathlib,time\nfrom PIL import Image\np=pathlib.Path(__file__).with_name('count.txt')\nn=int(p.read_text())+1 if p.exists() else 1\np.write_text(str(n))\ntime.sleep(0.3)\nr=json.load(open(sys.argv[1]))\nim=Image.open(r['input_path'])\nImage.new(im.mode,im.size,(n*20,n*20,n*20)).save(r['output_path'])\n").unwrap();
    plugin
}
#[test]
fn python_layer_uses_user_defaults_without_authored_path_substitution() {
    use texture_workshop::document::Operation;
    let root = root("python-defaults");
    let plugins = root.join("plugins");
    plugin(&plugins);
    let mut app = Workbench::demo().unwrap();
    let ctx = egui::Context::default();
    app.configure_settings(
        AppPaths::for_roots(&root.join("roaming"), &root.join("local")),
        true,
    )
    .unwrap();
    let mut settings = app.settings().clone();
    settings.python_executable = Some(std::env::var("TEXTURE_WORKSHOP_PYTHON").unwrap());
    settings.extension_dir = Some(plugins.to_string_lossy().into());
    app.apply_settings(settings, &ctx).unwrap();
    let pixels = Pixels::new(8, 8, 3, vec![0.5; 8 * 8 * 3]).unwrap();
    app.document.source =
        Some(engine::import_source("small", None, &pixels.png().unwrap()).unwrap());
    app.document.layers.clear();
    app.document
        .add(
            "Python defaults",
            Operation::PythonEffect {
                plugin_id: "counter".into(),
                parameters: json!({}),
            },
        )
        .unwrap();
    app.document.extensions.enabled = vec!["counter".into()];
    app.document.extensions.trusted_root = Some(
        std::fs::canonicalize(&plugins)
            .unwrap()
            .to_string_lossy()
            .into(),
    );
    ready(&mut app, &ctx);
    let job = app.start_image_export(root.join("python.png"), 0).unwrap();
    job_ready(&mut app, &ctx, &root, job);
    let output = Pixels::decode(&std::fs::read(root.join("python.png")).unwrap()).unwrap();
    assert!((output.pixel(0, 0)[0] - 20. / 255.).abs() < 0.00001);
    assert!(app.document.extensions.python_executable.is_none());
    assert!(app.document.extensions.search_path.is_none());
}
#[test]
fn runtime_override_coalesces_cache_changes_but_cancels_changed_permissions() {
    use texture_workshop::{
        document::{Document, Extensions, Operation},
        engine::CachePolicy,
        worker::PreviewWorker,
    };
    let root = root("runtime-coalescing");
    let plugin = plugin(&root);
    let pixels = Pixels::new(8, 8, 3, vec![0.5; 8 * 8 * 3]).unwrap();
    let mut doc = Document {
        source: Some(engine::import_source("small", None, &pixels.png().unwrap()).unwrap()),
        ..Default::default()
    };
    doc.add(
        "first",
        Operation::PythonEffect {
            plugin_id: "counter".into(),
            parameters: json!({}),
        },
    )
    .unwrap();
    let runtime = Extensions {
        python_executable: Some(std::env::var("TEXTURE_WORKSHOP_PYTHON").unwrap()),
        search_path: Some(root.to_string_lossy().into()),
        enabled: vec!["counter".into()],
        trusted_root: Some(
            std::fs::canonicalize(&root)
                .unwrap()
                .to_string_lossy()
                .into(),
        ),
    };
    let worker = PreviewWorker::new();
    let policy = CachePolicy {
        budget_bytes: 0,
        selected: None,
    };
    let wait_count = |expected: &str| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while std::fs::read_to_string(plugin.join("count.txt"))
            .ok()
            .as_deref()
            != Some(expected)
        {
            assert!(
                Instant::now() < deadline,
                "Python did not reach count {expected}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let wait_result = || {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(result) = worker.poll() {
                return result.result;
            }
            assert!(Instant::now() < deadline, "worker timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    worker.submit_with_options(
        doc.clone(),
        policy,
        Some(root.join("cache-one")),
        Some(runtime.clone()),
    );
    wait_count("1");
    worker.submit_with_options(
        doc.clone(),
        CachePolicy {
            budget_bytes: 4096,
            selected: Some(doc.layers[0].id),
        },
        Some(root.join("cache-two")),
        Some(runtime.clone()),
    );
    let output = wait_result().unwrap();
    assert!((output.output.pixel(0, 0)[0] - 20. / 255.).abs() < 0.00001);
    assert_eq!(
        std::fs::read_to_string(plugin.join("count.txt")).unwrap(),
        "1"
    );
    doc.add(
        "second",
        Operation::PythonEffect {
            plugin_id: "counter".into(),
            parameters: json!({}),
        },
    )
    .unwrap();
    worker.submit_with_options(
        doc.clone(),
        policy,
        Some(root.join("cache-two")),
        Some(runtime.clone()),
    );
    wait_count("2");
    let mut revoked = runtime.clone();
    revoked.enabled.clear();
    revoked.trusted_root = None;
    worker.submit_with_options(
        doc.clone(),
        policy,
        Some(root.join("cache-two")),
        Some(revoked),
    );
    assert!(wait_result().unwrap_err().contains("not enabled"));
    assert_eq!(
        std::fs::read_to_string(plugin.join("count.txt")).unwrap(),
        "2",
        "runtime changes cancel before downstream Python"
    );
    worker.submit_with_options(
        doc.clone(),
        policy,
        Some(root.join("cache-two")),
        Some(runtime.clone()),
    );
    wait_count("3");
    let mut changed_interpreter = runtime;
    changed_interpreter.python_executable =
        Some(root.join("missing-python.exe").to_string_lossy().into());
    worker.submit_with_options(
        doc,
        policy,
        Some(root.join("cache-two")),
        Some(changed_interpreter),
    );
    assert!(wait_result().is_err());
    assert_eq!(
        std::fs::read_to_string(plugin.join("count.txt")).unwrap(),
        "3",
        "interpreter changes cancel before downstream Python"
    );
}
