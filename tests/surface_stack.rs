//! Main-stack integration; supplied masks are geometry fixtures, not segmentation claims.
#[path = "../examples/support/surface_cases.rs"]
#[allow(dead_code)]
mod surface_cases;
use std::sync::Arc;
use texture_workshop::{
    engine,
    reconstruction::{self as r, *},
};

fn fixture() -> surface_cases::SurfaceCase {
    let mut f = surface_cases::curved_roof().unwrap();
    // Add an unlabelled band to independently exercise physical Y spacing.
    let w = f.source.width;
    let h = f.source.height + 24;
    f.source.data.resize(w * h * f.source.channels, 0.5);
    f.source.height = h;
    Arc::make_mut(&mut f.graph.labels).resize(w * h, 0);
    Arc::make_mut(&mut f.graph.confidence).resize(w * h, 0.9);
    f.graph.height = h;
    graph::rebuild(&mut f.graph).unwrap();
    f
}

fn settings(surface: serde_json::Value) -> ReconstructionSettings {
    let mut value = serde_json::to_value(ReconstructionSettings::default()).unwrap();
    value["surface"] = surface;
    serde_json::from_value(value).unwrap()
}
fn generate(s: &ReconstructionSettings) -> MaterialBundle {
    let f = fixture();
    relief::generate(&f.source, &f.graph, s, &[], None, None, &|| false).unwrap()
}
fn branch(s: ReconstructionSettings) -> ReconstructionBranch {
    let f = fixture();
    ReconstructionBranch {
        enabled: true,
        input_hash: r::input_hash(&f.source),
        stack_hash: "fixture".into(),
        input: engine::import_source("fixture", None, &f.source.png().unwrap()).unwrap(),
        graph: Arc::new(f.graph),
        settings: s,
        repairs: vec![],
        bundle: None,
    }
}
fn encoding(b: &MaterialBundle) -> [f32; 2] {
    b.metrics
        .notes
        .iter()
        .find_map(|n| n.strip_prefix("height_encoding:"))
        .map(|n| serde_json::from_str(n).unwrap())
        .unwrap_or([0., 1.])
}

#[test]
fn automatic_main_stack_matches_standalone_texel_heights_and_non_square_normals() {
    let f = fixture();
    assert_ne!(f.source.width, f.source.height);
    let p = surface::propose(&f.source, &f.graph, None, &|| false).unwrap();
    let expected = surface::generate(&f.graph, &p, &|| false).unwrap();
    let s = settings(serde_json::json!({}));
    let b = generate(&s);
    let [offset, range] = encoding(&b);
    for (&actual, &texels) in b.height.data.iter().zip(&expected.height.data) {
        assert!(
            ((actual * range + offset) * s.relief_scale * f.source.width as f32 - texels).abs()
                < 0.0001,
            "main stack must retain canonical source-texel geometry"
        );
    }
    for (&a, &e) in b.normal.data.iter().zip(&expected.normal.data) {
        assert!(
            (a - e).abs() < 0.0001,
            "normal slope differs: {a} versus {e}"
        );
    }
    assert_eq!(b.graph.labels, f.graph.labels);
    assert_eq!(b.colour.data, f.source.data);
    let summary = serde_json::to_value(&b.metrics).unwrap();
    assert_eq!(summary["surface"]["representative_id"], p.representative_id);
    assert_eq!(
        summary["surface"]["automatic"],
        serde_json::to_value(p.prototype).unwrap()
    );
}

#[test]
fn shared_patch_edits_change_every_piece_without_legacy_profile_mixing() {
    let f = fixture();
    let p = surface::propose(&f.source, &f.graph, None, &|| false).unwrap();
    let mut patch = p.prototype.clone();
    patch.control[1][1] += 0.3;
    let a = settings(serde_json::json!({"representative_id":p.representative_id}));
    let mut s =
        settings(serde_json::json!({"representative_id":p.representative_id,"prototype":patch}));
    let before = generate(&a);
    let after = generate(&s);
    for region in &f.graph.regions {
        if region.role == RegionRole::Structural {
            assert!(
                f.graph
                    .labels
                    .iter()
                    .enumerate()
                    .any(|(i, id)| *id == region.id
                        && (before.height.data[i] - after.height.data[i]).abs() > 0.001),
                "shared edit missed ID {}",
                region.id
            );
        }
    }
    s.modifier.amplitude = 0.;
    s.modifier.elevation = 0.;
    s.modifier.detail = 1.;
    s.shading_detail = 1.;
    s.solve_iterations = 0;
    assert_eq!(generate(&s).height.data, after.height.data);
    assert_eq!(
        serde_json::to_value(before.metrics).unwrap()["surface"]["automatic"],
        serde_json::to_value(after.metrics).unwrap()["surface"]["automatic"]
    );
}

#[test]
fn invalid_surface_settings_and_stale_representatives_are_rejected() {
    for value in [
        serde_json::json!({"representative_id":0}),
        serde_json::json!({"prototype":{"control":[[0.,0.,0.,0.],[0.,0.,0.,0.],[0.,0.,0.,0.],[0.,0.,0.,0.]],"depth_gain":101.,"edge_width":0.04,"thickness":0.02}}),
    ] {
        assert!(validate_settings(&settings(value)).is_err());
    }
    let mut s = settings(serde_json::json!({}));
    s.imported_geometry = true;
    assert!(validate_settings(&s).is_err());
    let s = settings(serde_json::json!({"representative_id":u32::MAX}));
    let f = fixture();
    assert!(relief::generate(&f.source, &f.graph, &s, &[], None, None, &|| false).is_err());
}

#[test]
fn legacy_optional_fields_are_omitted_and_explicit_null_keeps_hash() {
    let legacy = branch(ReconstructionSettings::default());
    let value = serde_json::to_value(&legacy.settings).unwrap();
    assert!(value.get("surface").is_none());
    assert!(
        serde_json::to_value(BundleMetrics::default())
            .unwrap()
            .get("surface")
            .is_none()
    );
    assert_eq!(
        r::settings_hash(&legacy),
        r::settings_hash(&branch(settings(serde_json::Value::Null)))
    );
    assert_ne!(
        r::settings_hash(&legacy),
        r::settings_hash(&branch(settings(serde_json::json!({}))))
    );
    let old: BundleMetrics = serde_json::from_value(
        serde_json::json!({"elapsed_ms":0,"estimated_working_bytes":0,"regions":0,"notes":[]}),
    )
    .unwrap();
    assert_eq!(old, BundleMetrics::default());
    // Recorded before adding the optional field, using the original square fixture.
    let f = surface_cases::curved_roof().unwrap();
    let mut original = branch(ReconstructionSettings::default());
    original.input_hash = r::input_hash(&f.source);
    original.graph = Arc::new(f.graph);
    assert_eq!(
        r::settings_hash(&original),
        "8394184ddb3a5616a0bd920b5e44f11475660de13a3978f720e44790305d3f3d"
    );
}

#[test]
fn portable_round_trip_preserves_surface_metadata_and_normal_slope() {
    let s = settings(serde_json::json!({}));
    let b = generate(&s);
    let mut branch = branch(s);
    branch.bundle = Some(Arc::new(
        export::store(&b, &r::settings_hash(&branch)).unwrap(),
    ));
    let bytes = serde_json::to_vec(&branch).unwrap();
    let restored: ReconstructionBranch = serde_json::from_slice(&bytes).unwrap();
    let f = fixture();
    let loaded = stack::load(&f.source, &restored, &|| false).unwrap();
    assert_eq!(loaded.metrics, b.metrics);
    for (&a, &e) in loaded.normal.data.iter().zip(&b.normal.data) {
        assert!((a - e).abs() < 0.001);
    }
    assert!(serde_json::to_value(loaded.metrics).unwrap()["surface"].is_object());
}

#[test]
fn surface_generation_observes_cancellation() {
    let f = fixture();
    let calls = std::cell::Cell::new(0);
    let result = relief::generate(
        &f.source,
        &f.graph,
        &settings(serde_json::json!({})),
        &[],
        None,
        None,
        &|| {
            calls.set(calls.get() + 1);
            calls.get() > 20
        },
    );
    assert!(result.unwrap_err().to_lowercase().contains("cancel"));
}

#[test]
fn supported_surface_control_extremes_retain_finite_geometry() {
    let p = surface::SurfacePrototype {
        control: [[10.; 4]; 4],
        depth_gain: 100.,
        edge_width: 1.,
        thickness: 10.,
    };
    let s = settings(serde_json::json!({"prototype":p}));
    validate_settings(&s).unwrap();
    let b = generate(&s);
    assert!(
        b.normal
            .data
            .iter()
            .all(|v| v.is_finite() && (0. ..=1.).contains(v))
    );
}

#[test]
fn production_encoding_scale_does_not_apply_artist_depth_twice() {
    let s = settings(serde_json::json!({}));
    let expected = generate(&s);
    let mut small = s.clone();
    small.relief_scale = 0.000001;
    let actual = generate(&small);
    for (&a, &e) in actual.normal.data.iter().zip(&expected.normal.data) {
        assert!((a - e).abs() < 0.0001);
    }
    let [offset, range] = encoding(&actual);
    let [eo, er] = encoding(&expected);
    for (&a, &e) in actual.height.data.iter().zip(&expected.height.data) {
        assert!(
            ((a * range + offset) * small.relief_scale - (e * er + eo) * s.relief_scale).abs()
                < 0.000001
        );
    }
}

#[test]
fn downstream_crop_derives_normals_with_the_surface_affine_range_once() {
    use texture_workshop::{
        document::{Document, Operation},
        pixels::MapKind,
        preview::Material,
    };
    let f = fixture();
    let mut d = Document {
        source: Some(engine::import_source("surface", None, &f.source.png().unwrap()).unwrap()),
        ..Default::default()
    };
    let s = settings(serde_json::json!({}));
    let id = d
        .add(
            "Surface",
            Operation::Reconstruction {
                settings: s.clone(),
                state: None,
                sources: Material::default(),
            },
        )
        .unwrap();
    // Bind to decoded document input, which may quantize the authored colour.
    let source = engine::decode_asset(d.source.as_ref().unwrap()).unwrap();
    let mut b = branch(s.clone());
    b.input_hash = input_hash(&source);
    b.input = d.source.as_ref().unwrap().clone();
    b.stack_hash = engine::reconstruction_binding(&d, id, &s).unwrap();
    let material = relief::generate(&source, &b.graph, &s, &[], None, None, &|| false).unwrap();
    b.bundle = Some(Arc::new(
        export::store(&material, &settings_hash(&b)).unwrap(),
    ));
    d.set_reconstruction_state(id, Some(Arc::new(b))).unwrap();
    d.add(
        "Crop",
        Operation::Crop {
            rect: [4, 3, 124, 151],
        },
    )
    .unwrap();
    let output = engine::evaluate(&d, MapKind::Colour, &|| false)
        .unwrap()
        .material
        .unwrap();
    let (_, range) = export::height_encoding(&output);
    let expected = relief::normals_from_height(
        &output.height,
        s.relief_scale * range,
        output.graph.periodic,
        &|| false,
    )
    .unwrap();
    assert_eq!(output.normal.data, expected.data);
    assert_eq!((output.height.width, output.height.height), (120, 148));
}

#[test]
fn repaired_graph_is_the_surface_fit_input() {
    let f = fixture();
    let repairs = [Repair {
        rect: [0, 0, 48, 144],
        offset: [48, 0],
        region: None,
    }];
    let s = settings(serde_json::json!({}));
    let b = relief::generate(&f.source, &f.graph, &s, &repairs, None, None, &|| false).unwrap();
    let (colour, graph, _) = repair::apply(&f.source, &f.graph, &repairs, &|| false).unwrap();
    let proposal = surface::propose(&colour, &graph, None, &|| false).unwrap();
    let expected = surface::generate(&graph, &proposal, &|| false).unwrap();
    assert_eq!(b.graph.labels, graph.labels);
    assert_ne!(b.graph.labels, f.graph.labels);
    for (&a, &e) in b.normal.data.iter().zip(&expected.normal.data) {
        assert!((a - e).abs() < 0.0001);
    }
}

#[test]
fn export_metadata_retains_affine_units_and_surface_controls() {
    let s = settings(serde_json::json!({}));
    let b = generate(&s);
    let branch = branch(s);
    let root = std::env::temp_dir().join(format!(
        "seamstress-surface-export-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    export::export_bundle(&root, &branch, &b, false, 0, &|| false).unwrap();
    let metadata: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("metadata.json")).unwrap()).unwrap();
    let [offset, range] = encoding(&b);
    assert!((metadata["height"]["offset"].as_f64().unwrap() as f32 - offset).abs() < 0.000001);
    let scale = metadata["height"]["effective_relief_scale"]
        .as_f64()
        .unwrap() as f32;
    assert!((scale - branch.settings.relief_scale * range).abs() < 0.000001);
    assert_eq!(
        metadata["settings"]["surface"],
        serde_json::json!({"representative_id":null,"prototype":null})
    );
    assert!(metadata["metrics"]["surface"]["evidence"].is_array());
    assert_eq!(metadata["height"]["physical_width"], 1.);
    let loaded =
        texture_workshop::pixels::Pixels::decode(&std::fs::read(root.join("height.png")).unwrap());
    assert!(loaded.is_ok());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn surface_layer_settings_are_independent() {
    use texture_workshop::{
        document::{Document, Operation},
        preview::Material,
    };
    let mut d = Document::default();
    let first = d
        .add(
            "Surface one",
            Operation::Reconstruction {
                settings: settings(serde_json::json!({})),
                state: None,
                sources: Material::default(),
            },
        )
        .unwrap();
    let second = d
        .add(
            "Surface two",
            Operation::Reconstruction {
                settings: settings(serde_json::json!({})),
                state: None,
                sources: Material::default(),
            },
        )
        .unwrap();
    let mut edited = d.reconstruction_settings(first).unwrap().clone();
    edited.surface.as_mut().unwrap().prototype = Some(surface::SurfacePrototype {
        depth_gain: 2.,
        ..Default::default()
    });
    d.set_reconstruction_settings(first, edited.clone())
        .unwrap();
    assert_eq!(d.reconstruction_settings(first).unwrap(), &edited);
    assert!(
        d.reconstruction_settings(second)
            .unwrap()
            .surface
            .as_ref()
            .unwrap()
            .prototype
            .is_none()
    );
}
