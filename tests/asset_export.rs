use std::{collections::BTreeMap, sync::Arc};
use texture_workshop::{
    asset::{
        Channel,
        evaluator::EvaluatedSet,
        export::{encode_maps, encode_maps_with_bit_depth},
    },
    pixels::Pixels,
};

#[path = "support/export_delivery.rs"]
mod delivery;

#[test]
fn unity_packing_keeps_color_normal_and_physical_height_semantics() {
    let mut maps = BTreeMap::new();
    for channel in Channel::ALL {
        let value = match channel {
            Channel::BaseColor => [0.8, 0.2, 0.1, 1.],
            Channel::Roughness => [0.25; 4],
            Channel::Metallic => [0.7; 4],
            Channel::Opacity => [0.4; 4],
            Channel::Normal => [0.5, 0.8, 1., 1.],
            Channel::Height => [-0.002; 4],
            _ => channel.default_value(),
        };
        maps.insert(
            channel,
            Arc::new(Pixels::new(8, 8, 4, value.repeat(64)).unwrap()),
        );
    }
    let evaluated = EvaluatedSet {
        texture_set_id: 1,
        resolution: [8, 8],
        maps,
    };
    let encoded = encode_maps(&evaluated, false).unwrap();
    let color = Pixels::decode(&encoded.files["base_color.png"]).unwrap();
    assert!((color.data[3] - 0.4).abs() < 0.005);
    let packed = Pixels::decode(&encoded.files["metallic_smoothness.png"]).unwrap();
    assert!((packed.data[0] - 0.7).abs() < 0.005);
    assert!((packed.data[3] - 0.75).abs() < 0.005);
    let normal = Pixels::decode(&encoded.files["normal.png"]).unwrap();
    assert!((normal.data[1] - 0.8).abs() < 0.005);
    let flipped = encode_maps(&evaluated, true).unwrap();
    let normal = Pixels::decode(&flipped.files["normal.png"]).unwrap();
    assert!((normal.data[1] - 0.2).abs() < 0.005);
    assert_eq!(encoded.height_min_metres, -0.002);
    assert_eq!(encoded.height_max_metres, -0.002);
    assert!(encoded.transparent);
}

#[test]
fn png16_material_export_keeps_sub_8bit_variation_and_legacy_defaults() {
    let mut maps = BTreeMap::new();
    for channel in Channel::ALL {
        let data = (0..16 * 8)
            .flat_map(|i| {
                let value = 0.45 + i as f32 / 100000.;
                match channel {
                    Channel::Normal => [value, 0.50021, 1., 1.],
                    Channel::Height => [-0.002 + i as f32 / 1000000., 0., 0., 1.],
                    _ => [value, 0.50021, 0.60031, value],
                }
            })
            .collect();
        maps.insert(channel, Arc::new(Pixels::new(16, 8, 4, data).unwrap()));
    }
    let evaluated = EvaluatedSet {
        texture_set_id: 1,
        resolution: [16, 8],
        maps,
    };
    let high = encode_maps_with_bit_depth(&evaluated, false, 16).unwrap();
    let legacy = encode_maps(&evaluated, false).unwrap();
    let explicit8 = encode_maps_with_bit_depth(&evaluated, false, 8).unwrap();
    assert_eq!(
        legacy.files, explicit8.files,
        "default 8-bit pixels stay byte-identical"
    );
    for (name, bytes) in &high.files {
        let decoded = Pixels::decode(bytes).unwrap();
        assert_eq!(
            (decoded.width, decoded.height, decoded.bits),
            (16, 8, 16),
            "{name}"
        );
        let old = Pixels::decode(&legacy.files[name]).unwrap();
        assert_eq!(old.bits, if name == "height.png" { 16 } else { 8 });
    }
    let color = Pixels::decode(&high.files["base_color.png"]).unwrap();
    let old_color = Pixels::decode(&legacy.files["base_color.png"]).unwrap();
    assert_eq!(old_color.pixel(0, 0)[0], old_color.pixel(15, 7)[0]);
    assert!(color.pixel(15, 7)[0] - color.pixel(0, 0)[0] > 0.0012);
    for i in 0..16 * 8 {
        assert!(
            (color.data[i * 4] - evaluated.maps[&Channel::BaseColor].data[i * 4]).abs()
                < 0.51 / 65535.
        );
        assert!(
            (color.data[i * 4 + 3] - evaluated.maps[&Channel::Opacity].data[i * 4]).abs()
                < 0.51 / 65535.
        );
    }
    let normal = Pixels::decode(
        &encode_maps_with_bit_depth(&evaluated, true, 16)
            .unwrap()
            .files["normal.png"],
    )
    .unwrap();
    assert!((normal.data[1] - (1. - 0.50021)).abs() < 0.51 / 65535.);
    assert!(encode_maps_with_bit_depth(&evaluated, false, 12).is_err());
}

#[test]
fn selected_maps_keep_legacy_bytes_and_packed_dependencies() {
    use texture_workshop::asset::export::{OutputMap, encode_selected_maps};
    let maps = Channel::ALL
        .into_iter()
        .map(|channel| {
            let value = match channel {
                Channel::Roughness => [0.25; 4],
                Channel::Metallic => [0.7; 4],
                Channel::Opacity => [0.4; 4],
                _ => channel.default_value(),
            };
            (
                channel,
                Arc::new(Pixels::new(16, 8, 4, value.repeat(128)).unwrap()),
            )
        })
        .collect();
    let evaluated = EvaluatedSet {
        texture_set_id: 1,
        resolution: [16, 8],
        maps,
    };
    let selected = [
        OutputMap::BaseColor,
        OutputMap::MetallicSmoothness,
        OutputMap::Height,
    ];
    for bits in [8, 16] {
        let all = encode_maps_with_bit_depth(&evaluated, false, bits).unwrap();
        let subset = encode_selected_maps(&evaluated, false, bits, &selected).unwrap();
        assert_eq!(subset.files.len(), 3);
        for (name, bytes) in &subset.files {
            assert_eq!(bytes, &all.files[name]);
        }
        assert_eq!(subset.height_min_metres, all.height_min_metres);
        assert_eq!(subset.transparent, all.transparent);
        let packed = Pixels::decode(&subset.files["metallic_smoothness.png"]).unwrap();
        assert!((packed.data[0] - 0.7).abs() < 0.005);
        assert!((packed.data[3] - 0.75).abs() < 0.005);
    }
    assert!(encode_selected_maps(&evaluated, false, 8, &[]).is_err());
    assert!(
        encode_selected_maps(
            &evaluated,
            false,
            8,
            &[OutputMap::Normal, OutputMap::Normal]
        )
        .is_err()
    );
}

fn two_set_project() -> texture_workshop::asset::AssetProject {
    let mesh = texture_workshop::asset::mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nusemtl first\nf 1/1 2/2 3/3\nusemtl second\nf 1/1 3/3 4/4\n", "two sets"
    ).unwrap();
    texture_workshop::asset::AssetProject::new(mesh, [32, 16]).unwrap()
}

#[test]
fn export_plan_resolves_precedence_and_rejects_invalid_selection() {
    use texture_workshop::asset::export::{ExportOptions, ExportSelection, SetOverride};
    let project = two_set_project();
    let a = project.texture_sets[0].id;
    let b = project.texture_sets[1].id;
    let selection = ExportSelection {
        texture_sets: Some(vec![b, a]),
        maps: Some(vec!["normal".into()]),
        set_overrides: vec![SetOverride {
            texture_set_id: b,
            resolution: Some([16, 8]),
            bit_depth: Some(16),
            maps: Some(vec!["height".into()]),
        }],
        ..ExportSelection::default()
    };
    let options = ExportOptions {
        resolution: Some([64, 32]),
        preset: "standard",
        bit_depth: 8,
        selection: &selection,
    };
    let plan = options.plan(&project).unwrap();
    assert_eq!(
        plan.iter().map(|p| p.set.id).collect::<Vec<_>>(),
        vec![a, b]
    );
    assert_eq!(
        (
            plan[0].resolution,
            plan[0].bit_depth,
            plan[0].maps.as_slice()
        ),
        ([64, 32], 8, &["normal".to_string()][..])
    );
    assert_eq!(
        (
            plan[1].resolution,
            plan[1].bit_depth,
            plan[1].maps.as_slice()
        ),
        ([16, 8], 16, &["height".to_string()][..])
    );
    for bad in [
        serde_json::json!({"texture_sets":[]}),
        serde_json::json!({"texture_sets":[a,a]}),
        serde_json::json!({"texture_sets":[999]}),
        serde_json::json!({"maps":[]}),
        serde_json::json!({"maps":["normal","normal"]}),
        serde_json::json!({"texture_sets":[a],"set_overrides":[{"texture_set_id":b,"bit_depth":16}]}),
        serde_json::json!({"set_overrides":[{"texture_set_id":b,"resolution":[0,16]}]}),
        serde_json::json!({"set_overrides":[{"texture_set_id":b,"bit_depth":12}]}),
        serde_json::json!({"set_overrides":[{"texture_set_id":b},{"texture_set_id":b}]}),
    ] {
        let selection: ExportSelection = serde_json::from_value(bad.clone()).unwrap();
        assert!(
            ExportOptions {
                selection: &selection,
                ..options
            }
            .plan(&project)
            .is_err(),
            "{bad}"
        );
    }
    let typo: ExportSelection =
        serde_json::from_value(serde_json::json!({"maps":["typo"]})).unwrap();
    assert!(
        ExportOptions {
            selection: &typo,
            ..options
        }
        .plan(&project)
        .is_err()
    );
}

#[test]
fn selective_export_publishes_only_requested_maps_without_dangling_mtl_paths() {
    use texture_workshop::{
        asset::export::{ExportOptions, ExportSelection, SetOverride, export_project_with_options},
        gpu::GpuContext,
        jobs::{JobControl, Jobs},
    };
    let project = two_set_project();
    let a = project.texture_sets[0].id;
    let b = project.texture_sets[1].id;
    let selection = ExportSelection {
        texture_sets: Some(vec![b]),
        maps: Some(vec!["normal".into()]),
        set_overrides: vec![SetOverride {
            texture_set_id: b,
            resolution: Some([16, 8]),
            bit_depth: Some(16),
            maps: Some(vec!["metallic_smoothness".into(), "height".into()]),
        }],
        ..ExportSelection::default()
    };
    let destination =
        std::env::temp_dir().join(format!("tw-selected-export-{}", std::process::id()));
    assert!(!destination.exists());
    let gpu = GpuContext::headless().unwrap();
    let options = ExportOptions {
        resolution: None,
        preset: "standard",
        bit_depth: 8,
        selection: &selection,
    };
    export_project_with_options(
        &project,
        gpu.clone(),
        41,
        &destination,
        options,
        &JobControl::default(),
    )
    .unwrap();
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(destination.join("texture-workshop.json")).unwrap())
            .unwrap();
    assert_eq!(manifest["source_revision"], 41);
    assert_eq!(manifest["partial"], true);
    assert_eq!(manifest["materials"].as_array().unwrap().len(), 1);
    assert_eq!(manifest["materials"][0]["texture_set_id"], b);
    assert_eq!(
        manifest["materials"][0]["resolution"],
        serde_json::json!([16, 8])
    );
    assert!(!destination.join(format!("set_{a}")).exists());
    let folder = destination.join(format!("set_{b}"));
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
    for name in ["height.png", "metallic_smoothness.png"] {
        let decoded = Pixels::decode(&std::fs::read(folder.join(name)).unwrap()).unwrap();
        assert_eq!((decoded.width, decoded.height, decoded.bits), (16, 8, 16));
    }
    let mtl = std::fs::read_to_string(destination.join("asset.mtl")).unwrap();
    assert!(!mtl.contains("map_Kd"));
    assert!(mtl.contains(&format!(
        "newmtl material_{}",
        project.texture_sets[0].material
    )));
    assert!(
        export_project_with_options(
            &project,
            gpu.clone(),
            41,
            &destination,
            options,
            &JobControl::default()
        )
        .is_err()
    );
    std::fs::remove_dir_all(&destination).unwrap();
    // A cancelled job must not publish a directory or leave staging debris.
    let cancel_path = destination.with_extension("cancelled");
    let mut jobs = Jobs::default();
    let path = cancel_path.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let id = jobs
        .submit_controlled(41, "cancel fixture".into(), move |control| {
            rx.recv().unwrap();
            export_project_with_options(
                &project,
                gpu,
                41,
                &path,
                ExportOptions {
                    resolution: None,
                    preset: "standard",
                    bit_depth: 8,
                    selection: &selection,
                },
                &control,
            )
        })
        .unwrap();
    jobs.cancel(id).unwrap();
    tx.send(()).unwrap();
    drop(jobs);
    assert!(!cancel_path.exists());
}
