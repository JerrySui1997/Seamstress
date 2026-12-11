use super::*;
use crate::{document::Document, session::EditorSession};
use serde_json::{Value, json};

fn session() -> EditorSession {
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "mixing",
    )
    .unwrap();
    let mut document = Document::default();
    document
        .set_asset(AssetProject::new(mesh, [8, 8]).unwrap())
        .unwrap();
    EditorSession::new(document)
}

#[test]
fn per_channel_mixing_is_owned_atomic_reversible_and_portable() {
    let mut editor = session();
    let root = std::env::current_dir().unwrap();
    let add = editor.command("asset.layer.add", json!({"expected_revision":0,"texture_set_id":1,"name":"Independent mixing","operation":{"type":"fill"}}), &root).unwrap();
    let id = add["selected_layer"].as_u64().unwrap();
    let baseline = editor.document.clone();
    let mixing = json!({"base_color":{"opacity":0.25,"blend":"multiply"},"height":{"blend":"maximum"},"normal":{"normal_blend":"whiteout"}});
    editor.command("asset.layer.update", json!({"expected_revision":editor.revision,"texture_set_id":1,"layer_id":id,"channel_mixing":mixing}), &root).unwrap();
    let current = editor.document.clone();
    let saved =
        serde_json::to_value(current.asset.as_ref().unwrap().layer(1, id).unwrap()).unwrap();
    assert_eq!(saved["channel_mixing"]["base_color"]["opacity"], 0.25);
    assert_eq!(saved["channel_mixing"]["height"]["blend"], "maximum");
    assert_eq!(archive::project_version(current.asset.as_ref().unwrap()), 8);
    assert_eq!(
        archive::decode(&archive::encode(&current).unwrap()).unwrap(),
        current
    );
    for bad in [
        json!({"height":{"opacity":1.1}}),
        json!({"height":{"normal_blend":"whiteout"}}),
        json!({"normal":{"blend":"multiply"}}),
        json!({"roughness":{"unknown":1}}),
    ] {
        let revision = editor.revision;
        let counts = editor.history.counts();
        assert!(editor.command("asset.layer.update",json!({"expected_revision":revision,"texture_set_id":1,"layer_id":id,"channel_mixing":bad}),&root).is_err());
        assert_eq!(editor.document, current);
        assert_eq!(editor.revision, revision);
        assert_eq!(editor.history.counts(), counts);
    }
    let listed = editor
        .command("asset.layers", json!({"texture_set_id":1}), &root)
        .unwrap();
    assert_eq!(
        listed["layers"][0]["channel_mixing"],
        saved["channel_mixing"]
    );
    editor
        .command(
            "history.undo",
            json!({"expected_revision":editor.revision}),
            &root,
        )
        .unwrap();
    assert_eq!(editor.document, baseline);
    editor
        .command(
            "history.redo",
            json!({"expected_revision":editor.revision}),
            &root,
        )
        .unwrap();
    assert_eq!(editor.document, current);
    editor.command("asset.layer.update",json!({"expected_revision":editor.revision,"texture_set_id":1,"layer_id":id,"channel_mixing":{}}),&root).unwrap();
    assert!(
        serde_json::to_value(
            editor
                .document
                .asset
                .as_ref()
                .unwrap()
                .layer(1, id)
                .unwrap()
        )
        .unwrap()
        .get("channel_mixing")
        .is_none()
    );
}

#[test]
fn gpu_channel_mixing_matches_independent_scalar_colour_and_normal_references() {
    use crate::{asset::evaluator::GpuEvaluator, gpu::GpuContext};
    let mut editor = session();
    let project = std::sync::Arc::make_mut(editor.document.asset.as_mut().unwrap());
    let mut base = MaterialLayer::new(2, "Base", MaterialOperation::Fill);
    let mut top = MaterialLayer::new(3, "Top", MaterialOperation::Fill);
    for (layer, value, height) in [(&mut base, 0.7, -0.02), (&mut top, 0.2, 0.01)] {
        layer.channels = [
            (Channel::Roughness, [value, value, value, 1.]),
            (Channel::BaseColor, [value, value, value, 1.]),
            (Channel::Height, [height, height, height, 1.]),
        ]
        .into();
    }
    top.opacity = 0.5;
    project.texture_sets[0].layers = vec![base, top];
    let mut gpu = GpuEvaluator::new(GpuContext::headless().unwrap()).unwrap();
    let blend = |a: f64, b: f64, mode: BlendMode| match mode {
        BlendMode::Normal => b,
        BlendMode::Multiply => a * b,
        BlendMode::Add => a + b,
        BlendMode::Screen => a + b - a * b,
        BlendMode::Overlay => {
            if a <= 0.5 {
                2. * a * b
            } else {
                1. - 2. * (1. - a) * (1. - b)
            }
        }
        BlendMode::Subtract => a - b,
        BlendMode::Difference => (a - b).abs(),
        BlendMode::Minimum => a.min(b),
        BlendMode::Maximum => a.max(b),
        BlendMode::Average => (a + b) / 2.,
        BlendMode::Exclusion => a + b - 2. * a * b,
    };
    let decode = |v: f64| ((v + 0.055) / 1.055).powf(2.4);
    let encode = |v: f64| {
        if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        }
    };
    for mode in BlendMode::ALL {
        project.texture_sets[0].layers[1].channel_mixing = [
            (
                Channel::Roughness,
                ChannelMixing {
                    opacity: 0.4,
                    blend: Some(mode),
                    ..Default::default()
                },
            ),
            (
                Channel::BaseColor,
                ChannelMixing {
                    opacity: 0.8,
                    blend: Some(mode),
                    ..Default::default()
                },
            ),
            (
                Channel::Height,
                ChannelMixing {
                    opacity: 0.6,
                    blend: Some(mode),
                    ..Default::default()
                },
            ),
        ]
        .into();
        let result = gpu.evaluate_set(project, 1, [8, 8], &|| false).unwrap();
        for (channel, expected) in [
            (Channel::Roughness, 0.7 * 0.8 + blend(0.7, 0.2, mode) * 0.2),
            (
                Channel::BaseColor,
                encode(decode(0.7) * 0.6 + blend(decode(0.7), decode(0.2), mode) * 0.4),
            ),
            (
                Channel::Height,
                -0.02 * 0.7 + blend(-0.02, 0.01, mode) * 0.3,
            ),
        ] {
            assert!(
                (result.maps[&channel].data[0] as f64 - expected).abs() < 3e-6,
                "{mode:?} {channel:?}: {} != {expected}",
                result.maps[&channel].data[0]
            );
        }
    }
    project.texture_sets[0].layers[0].channels = [(Channel::Normal, [0.6, 0., 0.8, 1.])].into();
    project.texture_sets[0].layers[1].channels = [(Channel::Normal, [0., 0.8, 0.6, 1.])].into();
    for (normal_blend, combined) in [
        (NormalBlend::Reoriented, [0.36_f64, 0.8, 0.48]),
        (NormalBlend::Whiteout, [0.6, 0.8, 0.48]),
        (NormalBlend::Linear, [0.6, 0.8, 1.4]),
        (NormalBlend::Replace, [0., 0.8, 0.6]),
    ] {
        project.texture_sets[0].layers[1].channel_mixing = [(
            Channel::Normal,
            ChannelMixing {
                opacity: 0.7,
                normal_blend,
                ..Default::default()
            },
        )]
        .into();
        let length = combined.iter().map(|v| v * v).sum::<f64>().sqrt();
        let expected = std::array::from_fn::<_, 3, _>(|i| {
            [0.6, 0., 0.8][i] * 0.65 + combined[i] / length * 0.35
        });
        let length = expected.iter().map(|v| v * v).sum::<f64>().sqrt();
        let result = gpu.evaluate_set(project, 1, [8, 8], &|| false).unwrap();
        for (i, expected) in expected.into_iter().enumerate() {
            assert!(
                (result.maps[&Channel::Normal].data[i] as f64 - (expected / length * 0.5 + 0.5))
                    .abs()
                    < 3e-6,
                "{normal_blend:?}"
            );
        }
    }
}

#[test]
fn old_layers_keep_their_original_representation() {
    let layer = MaterialLayer::new(2, "Legacy", MaterialOperation::Fill);
    let encoded = serde_json::to_value(&layer).unwrap();
    assert!(encoded.get("channel_mixing").is_none());
    let restored: MaterialLayer = serde_json::from_value(encoded).unwrap();
    assert_eq!(restored, layer);
    for name in [
        "subtract",
        "difference",
        "minimum",
        "maximum",
        "average",
        "exclusion",
    ] {
        let mode: BlendMode = serde_json::from_value(Value::String(name.into())).unwrap();
        let mut updated = restored.clone();
        updated.blend = mode;
        let mut editor = session();
        std::sync::Arc::make_mut(editor.document.asset.as_mut().unwrap()).texture_sets[0]
            .layers
            .push(updated);
        assert_eq!(
            archive::project_version(editor.document.asset.as_ref().unwrap()),
            8
        );
    }
}

#[test]
fn mixed_layers_reject_archive_downgrades_including_disabled_overrides() {
    use std::io::{Cursor, Read, Write};
    let mut editor = session();
    let project = std::sync::Arc::make_mut(editor.document.asset.as_mut().unwrap());
    let mut layer = MaterialLayer::new(2, "Disabled override", MaterialOperation::Fill);
    layer.enabled = false;
    layer
        .channel_mixing
        .insert(Channel::Height, Default::default());
    project.texture_sets[0].layers.push(layer);
    let project = project.clone();
    editor.document.set_asset(project).unwrap();
    let bytes = archive::encode(&editor.document).unwrap();
    for version in 4..8 {
        let mut source = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for index in 0..source.len() {
            let mut file = source.by_index(index).unwrap();
            let name = file.name().to_owned();
            let mut content = Vec::new();
            file.read_to_end(&mut content).unwrap();
            if name == "manifest.json" {
                let mut manifest: Value = serde_json::from_slice(&content).unwrap();
                manifest["version"] = json!(version);
                content = serde_json::to_vec(&manifest).unwrap();
            }
            output
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            output.write_all(&content).unwrap();
        }
        assert!(
            archive::decode(&output.finish().unwrap().into_inner())
                .unwrap_err()
                .contains("version 8")
        );
    }
}
