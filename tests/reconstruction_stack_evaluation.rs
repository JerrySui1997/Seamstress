use std::sync::Arc;
use texture_workshop::{
    document::{Document, Operation},
    engine,
    pixels::{MapKind, Pixels},
    preview::Material,
    reconstruction::{self as r, *},
};
fn image(w: usize, h: usize) -> Pixels {
    Pixels::new(
        w,
        h,
        3,
        (0..w * h * 3).map(|i| (i % 137) as f32 / 137.).collect(),
    )
    .unwrap()
}
fn doc() -> Document {
    Document {
        source: Some(engine::import_source("test", None, &image(32, 32).png().unwrap()).unwrap()),
        ..Default::default()
    }
}
fn add(d: &mut Document) -> u64 {
    d.add(
        "Reconstruction",
        Operation::Reconstruction {
            settings: Default::default(),
            state: None,
            sources: Material::default(),
        },
    )
    .unwrap()
}
fn accept(d: &mut Document, id: u64) {
    let input = engine::evaluate(d, MapKind::Colour, &|| false).unwrap();
    let index = d.layers.iter().position(|l| l.id == id).unwrap();
    let source = if index == 0 {
        input.source
    } else {
        input.stages[index - 1].1.clone()
    };
    let mut s = d.reconstruction_settings(id).unwrap().clone();
    s.analysis.min_region_area = 1;
    s.solve_iterations = 0;
    d.set_reconstruction_settings(id, s.clone()).unwrap();
    let graph = r::analysis::analyze(&source, &s.analysis, &|| false).unwrap();
    let mut b = ReconstructionBranch {
        enabled: true,
        input_hash: r::input_hash(&source),
        stack_hash: engine::reconstruction_binding(d, id, &s).unwrap(),
        input: engine::import_source("input", None, &source.png().unwrap()).unwrap(),
        graph: Arc::new(graph),
        settings: s,
        repairs: vec![],
        bundle: None,
    };
    let bundle = r::relief::generate(
        &source,
        &b.graph,
        &b.settings,
        &b.repairs,
        None,
        None,
        &|| false,
    )
    .unwrap();
    b.bundle = Some(Arc::new(
        r::export::store(&bundle, &r::settings_hash(&b)).unwrap(),
    ));
    d.set_reconstruction_state(id, Some(Arc::new(b))).unwrap();
}
#[test]
fn pending_is_explicit_and_bypass_has_no_issue() {
    let mut d = doc();
    let id = add(&mut d);
    let e = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap();
    assert!(e.material.is_none());
    assert_eq!(e.reconstruction_issues[0].0, id);
    d.layers[0].enabled = false;
    assert!(
        engine::evaluate(&d, MapKind::Colour, &|| false)
            .unwrap()
            .reconstruction_issues
            .is_empty()
    );
}
#[test]
fn reads_actual_crop_input_and_binding_ignores_above() {
    let mut d = doc();
    d.add(
        "crop",
        Operation::Crop {
            rect: [4, 5, 28, 29],
        },
    )
    .unwrap();
    let id = add(&mut d);
    accept(&mut d, id);
    let before =
        engine::reconstruction_binding(&d, id, d.reconstruction_settings(id).unwrap()).unwrap();
    d.add(
        "above",
        Operation::Crop {
            rect: [0, 0, 16, 16],
        },
    )
    .unwrap();
    assert_eq!(
        before,
        engine::reconstruction_binding(&d, id, d.reconstruction_settings(id).unwrap()).unwrap()
    );
    let e = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap();
    assert!(
        e.reconstruction_issues.is_empty(),
        "{:?}",
        e.reconstruction_issues
    );
    let b = e.material.unwrap();
    assert_eq!((b.height.width, b.height.height), (16, 16));
    assert_eq!(b.graph.labels.len(), 256);
    assert_eq!(*b.colour, *e.output);
    d.layers[0].operation = Operation::Crop {
        rect: [0, 0, 24, 24],
    };
    let stale = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap();
    assert!(stale.material.is_none());
    assert_eq!(stale.reconstruction_issues[0].0, id);
}
#[test]
fn colour_only_preserves_ids_height_and_line_masks() {
    let mut d = doc();
    let id = add(&mut d);
    accept(&mut d, id);
    let before = engine::evaluate(&d, MapKind::Colour, &|| false)
        .unwrap()
        .material
        .unwrap();
    d.add("smooth", Operation::PeriodicSmooth).unwrap();
    d.add(
        "report",
        Operation::Diagnose {
            expected_columns: None,
        },
    )
    .unwrap();
    let e = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap();
    let after = e.material.unwrap();
    assert_eq!(before.height, after.height);
    assert_eq!(before.graph.labels, after.graph.labels);
    assert_eq!(before.lines, after.lines);
    assert_eq!(before.ink, after.ink);
    assert_eq!(after.colour, e.output);
}
#[test]
fn second_node_replaces_maps_and_bypass_restores_first() {
    let mut d = doc();
    let a = add(&mut d);
    accept(&mut d, a);
    let first = engine::evaluate(&d, MapKind::Colour, &|| false)
        .unwrap()
        .material
        .unwrap();
    let b = add(&mut d);
    let mut s = d.reconstruction_settings(b).unwrap().clone();
    s.modifier.elevation = 0.8;
    d.set_reconstruction_settings(b, s).unwrap();
    accept(&mut d, b);
    let second = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap();
    assert_eq!(second.material_layer, Some(b));
    assert_ne!(first.height, second.material.unwrap().height);
    d.layers.last_mut().unwrap().enabled = false;
    let bypass = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap();
    assert_eq!(bypass.material_layer, Some(a));
    assert_eq!(first.height, bypass.material.unwrap().height);
}
fn assert_normals(b: &MaterialBundle, s: &ReconstructionSettings) {
    let expected =
        r::relief::normals_from_height(&b.height, s.relief_scale, b.graph.periodic, &|| false)
            .unwrap();
    assert_eq!(b.normal.as_ref(), &expected);
    for p in b.normal.data.as_chunks::<3>().0 {
        let len = p.iter().map(|v| (v * 2. - 1.).powi(2)).sum::<f32>().sqrt();
        assert!((len - 1.).abs() < 1e-5);
    }
    r::graph::validate(&b.graph).unwrap();
}
#[test]
fn crop_perspective_grid_and_cuts_carry_categorical_topology_and_normals() {
    use texture_workshop::document::{Axes, Emphasis};
    let mut base = doc();
    let id = add(&mut base);
    accept(&mut base, id);
    let original = engine::evaluate(&base, MapKind::Colour, &|| false)
        .unwrap()
        .material
        .unwrap();
    for op in [
        Operation::Crop {
            rect: [3, 4, 27, 28],
        },
        Operation::Perspective {
            corners: [[2., 3.], [28., 2.], [29., 28.], [3., 29.]],
        },
        Operation::Grid {
            points: vec![vec![[0., 0.], [31., 0.]], vec![[0., 31.], [31., 31.]]],
        },
        Operation::Cuts {
            overlap: [Some(7), Some(7)],
            axes: Axes::Both,
            emphasis: Emphasis::Structured,
            feather: 1,
            mask: None,
        },
    ] {
        let mut d = base.clone();
        d.add("transform", op).unwrap();
        let e = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap();
        let b = e.material.unwrap();
        assert_eq!(b.graph.width, e.output.width);
        assert_eq!(b.graph.height, e.output.height);
        assert!(
            b.graph
                .labels
                .iter()
                .all(|label| original.graph.labels.contains(label))
        );
        assert_normals(&b, e.material_settings.as_ref().unwrap());
        if let Operation::Crop { rect } = &d.layers.last().unwrap().operation {
            for y in 0..b.graph.height {
                for x in 0..b.graph.width {
                    assert_eq!(
                        b.graph.labels[y * b.graph.width + x],
                        original.graph.labels[(y + rect[1] as usize) * 32 + x + rect[0] as usize]
                    );
                }
            }
        }
    }
}
#[test]
fn variation_uses_existing_integer_ids_and_generates_normals_from_blended_height() {
    let mut d = doc();
    let id = add(&mut d);
    accept(&mut d, id);
    let before = engine::evaluate(&d, MapKind::Colour, &|| false)
        .unwrap()
        .material
        .unwrap();
    d.add(
        "vary",
        Operation::Stochastic {
            seed: 123,
            scale: 2,
            sharpness: 3.,
            restore_luminance: true,
        },
    )
    .unwrap();
    let e = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap();
    let b = e.material.unwrap();
    assert_eq!(b.graph.width, 64);
    assert!(
        b.graph
            .labels
            .iter()
            .all(|id| before.graph.labels.contains(id))
    );
    assert!(
        b.metrics
            .notes
            .iter()
            .any(|n| n.contains("greatest-weight"))
    );
    assert_normals(&b, e.material_settings.as_ref().unwrap());
}
#[test]
fn corrupt_maps_and_changed_state_invalidate_reused_evaluator() {
    let mut d = doc();
    let id = add(&mut d);
    accept(&mut d, id);
    let mut evaluator = engine::Evaluator::default();
    assert!(
        evaluator
            .evaluate(&d, MapKind::Colour, &|| false)
            .unwrap()
            .material
            .is_some()
    );
    let mut branch = (**d.reconstruction_state(id).unwrap()).clone();
    let stored = Arc::make_mut(branch.bundle.as_mut().unwrap());
    let map = Arc::make_mut(stored.maps.get_mut("height").unwrap());
    map.encoded_base64 = "broken".into();
    d.set_reconstruction_state(id, Some(Arc::new(branch)))
        .unwrap();
    let invalid = evaluator.evaluate(&d, MapKind::Colour, &|| false).unwrap();
    assert!(invalid.material.is_none());
    assert_eq!(invalid.reconstruction_issues.len(), 1);
    assert!(!invalid.reconstruction_issues[0].1.is_empty());
}
#[test]
fn restore_does_not_quantize_unrepaired_float_colour() {
    let mut d = doc();
    let id = add(&mut d);
    accept(&mut d, id);
    let branch = d.reconstruction_state(id).unwrap();
    let source = engine::decode_asset(d.source.as_ref().unwrap()).unwrap();
    let mut float = source.clone();
    float.data[0] += 0.000001;
    let mut branch = (**branch).clone();
    branch.input_hash = r::input_hash(&float);
    branch.bundle = Some(Arc::new(
        r::export::store(
            &r::relief::generate(
                &float,
                &branch.graph,
                &branch.settings,
                &branch.repairs,
                None,
                None,
                &|| false,
            )
            .unwrap(),
            &r::settings_hash(&branch),
        )
        .unwrap(),
    ));
    let loaded = r::stack::load(&float, &branch, &|| false).unwrap();
    assert_eq!(*loaded.colour, float);
}
#[test]
fn cropped_rectangular_warp_ids_match_the_colour_coordinate_footprint_exactly() {
    let mut d = doc();
    let id = add(&mut d);
    accept(&mut d, id);
    let original = engine::evaluate(&d, MapKind::Colour, &|| false)
        .unwrap()
        .material
        .unwrap();
    d.add(
        "perspective",
        Operation::Perspective {
            corners: [[4., 5.], [27., 5.], [27., 28.], [4., 28.]],
        },
    )
    .unwrap();
    let e = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap();
    let b = e.material.unwrap();
    assert_eq!((b.graph.width, b.graph.height), (24, 24));
    for y in 0..24 {
        for x in 0..24 {
            assert_eq!(
                b.graph.labels[y * 24 + x],
                original.graph.labels[(y + 5) * 32 + x + 4]
            );
            assert!(
                (b.height.data[y * 24 + x] - original.height.data[(y + 5) * 32 + x + 4]).abs()
                    < 1e-6
            );
        }
    }
}
#[test]
fn cuts_reuse_colour_resolved_paths_and_cache_keeps_the_same_correspondence() {
    use texture_workshop::document::{Axes, Emphasis};
    let mut d = doc();
    let id = add(&mut d);
    accept(&mut d, id);
    let before = engine::evaluate(&d, MapKind::Colour, &|| false)
        .unwrap()
        .material
        .unwrap();
    let (_, steps) = texture_workshop::cuts::apply(
        &before.colour,
        [Some(7), None],
        Axes::X,
        Emphasis::Structured,
        1,
    )
    .unwrap();
    d.add(
        "cut",
        Operation::Cuts {
            overlap: [Some(7), None],
            axes: Axes::X,
            emphasis: Emphasis::Structured,
            feather: 1,
            mask: None,
        },
    )
    .unwrap();
    let mut evaluator = engine::Evaluator::default();
    for _ in 0..2 {
        let e = evaluator.evaluate(&d, MapKind::Colour, &|| false).unwrap();
        let b = e.material.unwrap();
        let expected =
            texture_workshop::cuts::replay(&before.height, &steps, MapKind::Data).unwrap();
        assert_eq!(b.height.as_ref(), &expected);
        for y in 0..32 {
            for x in 0..25 {
                let sx = if x < 7 && x < steps[0].path[y] {
                    25 + x
                } else {
                    x
                };
                assert_eq!(b.graph.labels[y * 25 + x], before.graph.labels[y * 32 + sx]);
            }
        }
    }
}
#[test]
fn prefix_binding_uses_node_imports_and_legacy_ordinary_stack_bytes() {
    use sha2::{Digest, Sha256};
    use texture_workshop::preview::MapSlot;
    let mut d = doc();
    d.add(
        "crop",
        Operation::Crop {
            rect: [0, 0, 24, 24],
        },
    )
    .unwrap();
    let id = add(&mut d);
    let mut settings = d.reconstruction_settings(id).unwrap().clone();
    settings.imported_geometry = true;
    d.set_reconstruction_settings(id, settings.clone()).unwrap();
    let asset = engine::import_source(
        "height",
        None,
        &Pixels::new(24, 24, 1, vec![0.3; 576])
            .unwrap()
            .png()
            .unwrap(),
    )
    .unwrap();
    let mut sources = Material::default();
    sources.maps.insert(MapSlot::Height, asset.clone());
    d.set_reconstruction_sources(id, sources).unwrap();
    let mut hash = Sha256::new();
    hash.update(d.source.as_ref().unwrap().sha256.as_bytes());
    let prefix = &d.layers[0];
    hash.update(prefix.id.to_le_bytes());
    hash.update([prefix.enabled as u8]);
    hash.update(serde_json::to_vec(&prefix.operation).unwrap());
    hash.update(serde_json::to_vec(&d.extensions).unwrap());
    hash.update(asset.sha256.as_bytes());
    assert_eq!(
        engine::reconstruction_binding(&d, id, &settings).unwrap(),
        format!("{:x}", hash.finalize())
    );
    let first = engine::reconstruction_binding(&d, id, &settings).unwrap();
    d.material
        .maps
        .insert(MapSlot::Height, d.source.as_ref().unwrap().clone());
    assert_eq!(
        engine::reconstruction_binding(&d, id, &settings).unwrap(),
        first
    );
    d.layers[0].enabled = false;
    assert_ne!(
        engine::reconstruction_binding(&d, id, &settings).unwrap(),
        first
    );
}
#[test]
fn python_colour_effect_keeps_maps_and_undeclared_resize_is_rejected() {
    let python = std::env::var("TEXTURE_WORKSHOP_PYTHON")
        .expect("Set TEXTURE_WORKSHOP_PYTHON for real Python material-stack checks");
    let mut nonce = [0; 8];
    getrandom::fill(&mut nonce).unwrap();
    let root = std::env::temp_dir().join(format!(
        "reconstruction-stack-python-{:x}",
        u64::from_le_bytes(nonce)
    ));
    let plugin = root.join("effect");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(plugin.join("plugin.json"),serde_json::json!({"api_version":1,"id":"material_test","name":"Material test","entry":"effect.py"}).to_string()).unwrap();
    let entry = plugin.join("effect.py");
    std::fs::write(&entry,"import json,sys\nfrom PIL import Image,ImageOps\nr=json.load(open(sys.argv[1]))\nImageOps.invert(Image.open(r['input_path'])).save(r['output_path'])\n").unwrap();
    let mut d = doc();
    let id = add(&mut d);
    accept(&mut d, id);
    let before = engine::evaluate(&d, MapKind::Colour, &|| false)
        .unwrap()
        .material
        .unwrap();
    d.extensions.python_executable = Some(python);
    d.extensions.search_path = Some(root.to_string_lossy().into());
    d.extensions.trusted_root = Some(
        std::fs::canonicalize(&root)
            .unwrap()
            .to_string_lossy()
            .into(),
    );
    d.extensions.enabled.push("material_test".into());
    // Extensions are part of the prefix binding; this newly trusted configuration
    // is accepted explicitly before adding the effect above the material node.
    let mut branch = (**d.reconstruction_state(id).unwrap()).clone();
    branch.stack_hash = engine::reconstruction_binding(&d, id, &branch.settings).unwrap();
    d.set_reconstruction_state(id, Some(Arc::new(branch)))
        .unwrap();
    d.add(
        "python",
        Operation::PythonEffect {
            plugin_id: "material_test".into(),
            parameters: serde_json::json!({}),
        },
    )
    .unwrap();
    let after = engine::evaluate(&d, MapKind::Colour, &|| false)
        .unwrap()
        .material
        .unwrap();
    assert_eq!(after.height, before.height);
    assert_eq!(after.graph.labels, before.graph.labels);
    assert_ne!(after.colour, before.colour);
    std::fs::write(&entry,"import json,sys\nfrom PIL import Image\nr=json.load(open(sys.argv[1]))\nImage.open(r['input_path']).resize((16,16)).save(r['output_path'])\n").unwrap();
    let error = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap_err();
    assert!(error.contains("changed dimensions"), "{error}");
    assert_eq!(root.parent(), Some(std::env::temp_dir().as_path()));
    std::fs::remove_dir_all(&root).unwrap();
}
#[test]
fn repaired_colour_is_emitted_at_its_layer_before_downstream_crop() {
    let mut d = doc();
    let id = add(&mut d);
    accept(&mut d, id);
    let source = engine::decode_asset(d.source.as_ref().unwrap()).unwrap();
    let mut branch = (**d.reconstruction_state(id).unwrap()).clone();
    branch.repairs.push(Repair {
        rect: [0, 0, 4, 4],
        offset: [9, 7],
        region: None,
    });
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
    d.set_reconstruction_state(id, Some(Arc::new(branch)))
        .unwrap();
    d.add(
        "crop",
        Operation::Crop {
            rect: [0, 0, 16, 16],
        },
    )
    .unwrap();
    let e = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap();
    assert_eq!(e.stages[0].1.pixel(0, 0), source.pixel(9, 7));
    assert_eq!(e.output.pixel(0, 0), source.pixel(9, 7));
    assert_eq!(e.output.pixel(10, 10), source.pixel(10, 10));
    assert_eq!(e.material.as_ref().unwrap().colour, e.output);
}
#[test]
fn variation_categorical_ids_follow_the_greatest_colour_blend_contributor() {
    let mut d = doc();
    let id = add(&mut d);
    accept(&mut d, id);
    let before = engine::evaluate(&d, MapKind::Colour, &|| false)
        .unwrap()
        .material
        .unwrap();
    let seed = 873;
    d.add(
        "vary",
        Operation::Stochastic {
            seed,
            scale: 2,
            sharpness: 2.,
            restore_luminance: false,
        },
    )
    .unwrap();
    let b = engine::evaluate(&d, MapKind::Colour, &|| false)
        .unwrap()
        .material
        .unwrap();
    let mut state = seed;
    let mut offsets = vec![];
    let mut random = || {
        state = state.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    };
    for _ in 0..9 {
        offsets.push(((random() % 32) as usize, (random() % 32) as usize));
    }
    let blend = |v: f32| {
        let s = v * v * (3. - 2. * v);
        s * s / (s * s + (1. - s) * (1. - s))
    };
    for y in 0..64 {
        for x in 0..64 {
            let gx = x as f32 * 3. / 64.;
            let gy = y as f32 * 3. / 64.;
            let ix = gx.floor() as usize;
            let iy = gy.floor() as usize;
            let fx = blend(gx - ix as f32);
            let fy = blend(gy - iy as f32);
            let mut contributors = vec![];
            for (dy, wy) in [(0, 1. - fy), (1, fy)] {
                for (dx, wx) in [(0, 1. - fx), (1, fx)] {
                    let (ox, oy) = offsets[((iy + dy) % 3) * 3 + (ix + dx) % 3];
                    contributors.push((wx * wy, ((y + oy) % 32) * 32 + (x + ox) % 32));
                }
            }
            let mut best = contributors[0];
            for c in contributors.into_iter().skip(1) {
                if c.0 > best.0 {
                    best = c;
                }
            }
            assert_eq!(b.graph.labels[y * 64 + x], before.graph.labels[best.1]);
        }
    }
}
#[test]
fn transforms_keep_u32_ids_above_float_precision_and_prune_absent_overlap_regions() {
    let mut d = doc();
    let id = add(&mut d);
    accept(&mut d, id);
    let source = engine::decode_asset(d.source.as_ref().unwrap()).unwrap();
    let mut branch = (**d.reconstruction_state(id).unwrap()).clone();
    let mut graph = (*branch.graph).clone();
    let mut a = graph.regions[0].clone();
    a.id = 16_777_217;
    a.group = None;
    let mut b = a.clone();
    b.id = 16_777_219;
    graph.regions = vec![a, b];
    graph.groups.clear();
    graph.labels = Arc::new(
        (0..1024)
            .map(|i| if i % 32 < 16 { 16_777_217 } else { 16_777_219 })
            .collect(),
    );
    graph.next_id = 16_777_220;
    graph.overlaps = vec![Overlap {
        upper: 16_777_217,
        lower: 16_777_219,
        rect: [0, 0, 32, 32],
        height: 0.1,
    }];
    r::graph::rebuild(&mut graph).unwrap();
    branch.graph = Arc::new(graph);
    let bundle = r::relief::generate(
        &source,
        &branch.graph,
        &branch.settings,
        &[],
        None,
        None,
        &|| false,
    )
    .unwrap();
    branch.bundle = Some(Arc::new(
        r::export::store(&bundle, &r::settings_hash(&branch)).unwrap(),
    ));
    d.set_reconstruction_state(id, Some(Arc::new(branch)))
        .unwrap();
    d.add(
        "crop",
        Operation::Crop {
            rect: [0, 0, 16, 32],
        },
    )
    .unwrap();
    let e = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap();
    let b = e.material.unwrap();
    assert!(b.graph.labels.iter().all(|id| *id == 16_777_217));
    assert_eq!(b.graph.regions.len(), 1);
    assert!(b.graph.overlaps.is_empty());
    assert_eq!(d.reconstruction_state(id).unwrap().graph.overlaps.len(), 1);
    r::graph::validate(&b.graph).unwrap();
    assert!(
        b.metrics
            .notes
            .iter()
            .any(|n| n.contains("remain authored"))
    );
}
#[test]
fn worker_restore_uses_exact_float_repaired_input_instead_of_cached_png_colour() {
    use texture_workshop::reconstruction::runtime::ReconstructionWorker;
    let mut d = doc();
    let id = add(&mut d);
    accept(&mut d, id);
    let mut source = engine::decode_asset(d.source.as_ref().unwrap()).unwrap();
    source.data[0] += 0.000001;
    source.data[31 * 3] += 0.000002;
    let mut branch = (**d.reconstruction_state(id).unwrap()).clone();
    branch.input_hash = r::input_hash(&source);
    branch.repairs.push(Repair {
        rect: [4, 4, 8, 8],
        offset: [5, 7],
        region: None,
    });
    let generated = r::relief::generate(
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
        r::export::store(&generated, &r::settings_hash(&branch)).unwrap(),
    ));
    let expected = r::repair::apply(&source, &branch.graph, &branch.repairs, &|| false)
        .unwrap()
        .0;
    let worker = ReconstructionWorker::new();
    worker.restore(Arc::new(source), branch, 0).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(result) = worker.poll() {
            assert_eq!(result.result.unwrap().1.colour.as_ref(), &expected);
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
#[test]
fn stack_layer_enable_is_authoritative_for_legacy_disabled_state() {
    let mut d = doc();
    let id = add(&mut d);
    accept(&mut d, id);
    let mut branch = (**d.reconstruction_state(id).unwrap()).clone();
    branch.enabled = false;
    d.set_reconstruction_state(id, Some(Arc::new(branch)))
        .unwrap();
    let e = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap();
    assert!(e.material.is_some(), "{:?}", e.reconstruction_issues);
    d.layers[0].enabled = false;
    assert!(
        engine::evaluate(&d, MapKind::Colour, &|| false)
            .unwrap()
            .material
            .is_none()
    );
}
#[test]
fn transformed_normals_keep_height_encoding_range_and_retained_features_aligned() {
    let mut d = doc();
    let id = add(&mut d);
    accept(&mut d, id);
    let source = engine::decode_asset(d.source.as_ref().unwrap()).unwrap();
    let mut branch = (**d.reconstruction_state(id).unwrap()).clone();
    let mut graph = (*branch.graph).clone();
    graph.labels = Arc::new(vec![graph.regions[0].id; 1024]);
    graph.regions.truncate(1);
    graph.regions[0].group = None;
    graph.groups.clear();
    graph.overlaps.clear();
    r::graph::rebuild(&mut graph).unwrap();
    branch.graph = Arc::new(graph);
    branch.settings.modifier.elevation = 0.9;
    branch.settings.modifier.amplitude = 1.;
    let mut generated = r::relief::generate(
        &source,
        &branch.graph,
        &branch.settings,
        &[],
        None,
        None,
        &|| false,
    )
    .unwrap();
    generated
        .feature_masks
        .insert("imported_normal_feature".into(), generated.lines.clone());
    let range = generated
        .metrics
        .notes
        .iter()
        .find_map(|n| n.strip_prefix("height_encoding:"))
        .map(|n| serde_json::from_str::<[f32; 2]>(n).unwrap()[1])
        .expect("fixture exceeds normalized height range");
    assert!(range > 1.);
    branch.bundle = Some(Arc::new(
        r::export::store(&generated, &r::settings_hash(&branch)).unwrap(),
    ));
    d.set_reconstruction_state(id, Some(Arc::new(branch)))
        .unwrap();
    let before = engine::evaluate(&d, MapKind::Colour, &|| false)
        .unwrap()
        .material
        .unwrap();
    d.add(
        "crop",
        Operation::Crop {
            rect: [4, 5, 28, 29],
        },
    )
    .unwrap();
    let e = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap();
    let b = e.material.unwrap();
    let expected = r::relief::normals_from_height(
        &b.height,
        e.material_settings.unwrap().relief_scale * range,
        b.graph.periodic,
        &|| false,
    )
    .unwrap();
    assert_eq!(b.normal.as_ref(), &expected);
    assert_eq!(
        b.feature_masks["imported_normal_feature"].as_ref(),
        &before.feature_masks["imported_normal_feature"]
            .crop([4, 5, 28, 29])
            .unwrap()
    );
}

fn regenerate_existing(d: &mut Document, id: u64) {
    let evaluated = engine::evaluate(d, MapKind::Colour, &|| false).unwrap();
    let index = d.layers.iter().position(|l| l.id == id).unwrap();
    let source = if index == 0 {
        evaluated.source
    } else {
        evaluated.stages[index - 1].1.clone()
    };
    let mut branch = (**d.reconstruction_state(id).unwrap()).clone();
    branch.stack_hash = engine::reconstruction_binding(d, id, &branch.settings).unwrap();
    let generated = r::relief::generate(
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
        r::export::store(&generated, &r::settings_hash(&branch)).unwrap(),
    ));
    d.set_reconstruction_state(id, Some(Arc::new(branch)))
        .unwrap();
}

#[test]
fn upstream_geometry_and_line_regeneration_preserves_accepted_downstream_node() {
    let mut d = doc();
    let a = add(&mut d);
    accept(&mut d, a);
    let b = add(&mut d);
    accept(&mut d, b);
    let accepted_b = d.reconstruction_state(b).unwrap().clone();
    let original_binding = engine::reconstruction_binding(&d, b, &accepted_b.settings).unwrap();
    let original_output = engine::evaluate(&d, MapKind::Colour, &|| false)
        .unwrap()
        .output;
    for edit_lines in [false, true] {
        let mut settings = d.reconstruction_settings(a).unwrap().clone();
        if edit_lines {
            settings.lines.width = 3.;
            settings.lines.opacity = 0.35;
        } else {
            settings.relief_scale = 0.075;
            settings.modifier.elevation = 0.65;
        }
        d.set_reconstruction_settings(a, settings).unwrap();
        let pending = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap();
        assert!(
            pending.material.is_none(),
            "An upstream node with no accepted maps blocks complete material"
        );
        assert!(pending.reconstruction_issues.iter().any(|(id, _)| *id == a));
        regenerate_existing(&mut d, a);
        assert_eq!(
            engine::reconstruction_binding(&d, b, &accepted_b.settings).unwrap(),
            original_binding
        );
        let evaluated = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap();
        assert!(
            evaluated.reconstruction_issues.is_empty(),
            "{:?}",
            evaluated.reconstruction_issues
        );
        assert_eq!(evaluated.material_layer, Some(b));
        assert_eq!(evaluated.output, original_output);
        assert!(Arc::ptr_eq(d.reconstruction_state(b).unwrap(), &accepted_b));
    }
    // Graph authoring that does not affect colour also leaves the downstream
    // node valid after accepting the regenerated geometry.
    let mut branch = (**d.reconstruction_state(a).unwrap()).clone();
    Arc::make_mut(&mut branch.graph).regions[0].name = "Renamed structural piece".into();
    branch.bundle = None;
    d.set_reconstruction_state(a, Some(Arc::new(branch)))
        .unwrap();
    regenerate_existing(&mut d, a);
    let evaluated = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap();
    assert!(
        evaluated.reconstruction_issues.is_empty(),
        "{:?}",
        evaluated.reconstruction_issues
    );
    assert_eq!(evaluated.material_layer, Some(b));
}

#[test]
fn upstream_colour_repair_stales_downstream_accepted_node() {
    let mut d = doc();
    let a = add(&mut d);
    accept(&mut d, a);
    let b = add(&mut d);
    accept(&mut d, b);
    let accepted_b = d.reconstruction_state(b).unwrap().clone();
    let mut branch = (**d.reconstruction_state(a).unwrap()).clone();
    branch.repairs.push(Repair {
        rect: [0, 0, 4, 4],
        offset: [9, 7],
        region: None,
    });
    branch.bundle = None;
    d.set_reconstruction_state(a, Some(Arc::new(branch)))
        .unwrap();
    regenerate_existing(&mut d, a);
    let evaluated = engine::evaluate(&d, MapKind::Colour, &|| false).unwrap();
    assert!(evaluated.material.is_none());
    assert!(
        evaluated
            .reconstruction_issues
            .iter()
            .any(|(id, error)| *id == b && error.contains("stale"))
    );
    assert!(Arc::ptr_eq(d.reconstruction_state(b).unwrap(), &accepted_b));
}
