use serde_json::json;
use texture_workshop::{
    asset::{AssetProject, mesh},
    document::Document,
    session::EditorSession,
};

fn painted_session() -> (EditorSession, u64) {
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "fixture",
    )
    .unwrap();
    let mut doc = Document::default();
    doc.set_asset(AssetProject::new(mesh, [64, 64]).unwrap())
        .unwrap();
    let mut session = EditorSession::new(doc);
    let layer=session.command("asset.layer.add",json!({"expected_revision":0,"texture_set_id":1,"name":"Paint","operation":{"type":"paint"}}),&std::env::current_dir().unwrap()).unwrap()["selected_layer"].as_u64().unwrap();
    (session, layer)
}

#[test]
fn projector_drafts_are_guarded_independent_and_recover_after_resource_undo() {
    use sha2::{Digest, Sha256};
    use std::sync::Arc;
    use texture_workshop::asset::{
        Channel, Resource,
        projector::{ProjectorSettings, StencilSettings},
    };
    let (mut session, layer) = painted_session();
    let root = std::env::current_dir().unwrap();
    let other = session
        .command(
            "asset.layer.add",
            json!({"expected_revision":1,"texture_set_id":1,"name":"Other Paint","operation":{"type":"paint"}}),
            &root,
        )
        .unwrap()["selected_layer"]
        .as_u64()
        .unwrap();
    let bytes = texture_workshop::pixels::Pixels::new(8, 8, 1, vec![0.5; 64])
        .unwrap()
        .png()
        .unwrap();
    let key = format!("{:x}", Sha256::digest(&bytes));
    session
        .edit(2, |doc| {
            Arc::make_mut(doc.asset.as_mut().unwrap()).resources.insert(
                key.clone(),
                Arc::new(Resource {
                    name: "stencil".into(),
                    sha256: key.clone(),
                    bytes: Arc::new(bytes),
                    provenance: None,
                }),
            );
            Ok(())
        })
        .unwrap();
    let tool = session.brush_tool_snapshot(1, layer).unwrap();
    let doc = session.document.clone();
    let history = session.history.counts();
    let settings = ProjectorSettings {
        enabled: true,
        stencil: Some(StencilSettings {
            image: key.clone(),
            ..Default::default()
        }),
        images: [(Channel::Roughness, key)].into(),
        ..Default::default()
    };
    let params = json!({"expected_revision":3,"texture_set_id":1,"layer_id":layer,"expected_tool_generation":tool.tool_generation,"settings":settings});
    let applied = session
        .command("paint.projector.set", params.clone(), &root)
        .unwrap();
    assert!(applied["tool_generation"].as_u64().unwrap() > tool.tool_generation);
    assert_eq!(applied["revision"], 3);
    assert_eq!(session.document, doc);
    assert_eq!(session.history.counts(), history);
    assert!(
        !session
            .brush_tool_snapshot(1, other)
            .unwrap()
            .projector
            .enabled
    );
    assert!(
        session
            .command("paint.projector.set", params.clone(), &root)
            .is_err()
    );
    let current = session.brush_tool_snapshot(1, layer).unwrap();
    let mut invalid = params;
    invalid["expected_tool_generation"] = json!(current.tool_generation);
    invalid["settings"]["scale"] = json!([0, 1]);
    assert!(
        session
            .command("paint.projector.set", invalid, &root)
            .is_err()
    );
    // Ordinary brush changes and footprint reset preserve the independent projector.
    let mut brush = current.settings.clone();
    brush.brush.opacity = 0.37;
    let changed = session
        .update_brush_tool(current.binding, current.tool_generation, brush)
        .unwrap();
    let changed = session
        .reset_brush_footprint(changed.binding, changed.tool_generation)
        .unwrap();
    assert_eq!(changed.projector, settings);
    session.undo(3).unwrap();
    let missing = session.brush_tool_snapshot(1, layer).unwrap();
    assert!(!missing.ready);
    assert_eq!(missing.projector, settings);
    // Turning Off must work even when undo removed its imported image.
    let mut off = missing.projector;
    off.enabled = false;
    assert!(
        session
            .update_brush_projector(missing.binding, missing.tool_generation, off)
            .unwrap()
            .ready
    );
    session.redo(4).unwrap();
    let restored = session.brush_tool_snapshot(1, layer).unwrap();
    assert!(
        session
            .update_brush_projector(restored.binding, restored.tool_generation, settings)
            .unwrap()
            .ready
    );
}

#[test]
fn removed_restored_draft_never_reuses_generation_without_intermediate_inspection() {
    let (mut session, layer) = painted_session();
    let root = std::env::current_dir().unwrap();
    let before = session.brush_tool_snapshot(1, layer).unwrap();
    session
        .command(
            "asset.layer.remove",
            json!({"expected_revision":1,"texture_set_id":1,"layer_id":layer}),
            &root,
        )
        .unwrap();
    session.undo(2).unwrap();
    let after = session.brush_tool_snapshot(1, layer).unwrap();
    assert!(after.tool_generation > before.tool_generation);
    assert!(
        session
            .update_brush_tool(before.binding, before.tool_generation, before.settings)
            .is_err()
    );
}

#[test]
fn unavailable_alpha_draft_survives_resource_undo_and_recovers_on_redo() {
    use sha2::{Digest, Sha256};
    use std::sync::Arc;
    let (mut session, layer) = painted_session();
    let bytes = texture_workshop::pixels::Pixels::new(8, 8, 1, vec![1.; 64])
        .unwrap()
        .png()
        .unwrap();
    let key = format!("{:x}", Sha256::digest(&bytes));
    session
        .edit(1, |doc| {
            Arc::make_mut(doc.asset.as_mut().unwrap()).resources.insert(
                key.clone(),
                Arc::new(texture_workshop::asset::Resource {
                    name: "alpha".into(),
                    sha256: key.clone(),
                    bytes: Arc::new(bytes),
                    provenance: None,
                }),
            );
            Ok(())
        })
        .unwrap();
    let before = session.brush_tool_snapshot(1, layer).unwrap();
    let mut settings = before.settings;
    settings.brush.alpha = Some(key);
    let applied = session
        .update_brush_tool(before.binding, before.tool_generation, settings)
        .unwrap();
    session.undo(2).unwrap();
    let unavailable = session.brush_tool_snapshot(1, layer).unwrap();
    assert!(!unavailable.ready);
    assert_eq!(unavailable.settings, applied.settings);
    assert_eq!(unavailable.tool_generation, applied.tool_generation);
    session.redo(3).unwrap();
    assert!(session.brush_tool_snapshot(1, layer).unwrap().ready);
}

#[test]
fn independent_drafts_reject_stale_updates_without_document_history_edits() {
    let (mut session, layer) = painted_session();
    let other=session.command("asset.layer.add",json!({"expected_revision":1,"texture_set_id":1,"name":"Other","operation":{"type":"paint"}}),&std::env::current_dir().unwrap()).unwrap()["selected_layer"].as_u64().unwrap();
    let first = session.brush_tool_snapshot(1, layer).unwrap();
    let second = session.brush_tool_snapshot(1, other).unwrap();
    let document = session.document.clone();
    let history = session.history.counts();
    let mut changed = first.settings.clone();
    changed.brush.radius = 600.0;
    let edited = session
        .update_brush_tool(first.binding, first.tool_generation, changed)
        .unwrap();
    assert!(
        session
            .update_brush_tool(first.binding, first.tool_generation, first.settings)
            .is_err()
    );
    assert_eq!(
        session.brush_tool_snapshot(1, layer).unwrap().settings,
        edited.settings
    );
    assert_eq!(
        session.brush_tool_snapshot(1, other).unwrap().settings,
        second.settings
    );
    assert_eq!(session.document, document);
    assert_eq!(session.history.counts(), history);
    assert_eq!(session.revision, 2);
}

#[test]
fn inspecting_brush_draft_preserves_authored_state_and_generation() {
    let mesh = mesh::from_obj(
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        "triangle",
    )
    .unwrap();
    let mut doc = Document::default();
    doc.set_asset(AssetProject::new(mesh, [64, 64]).unwrap())
        .unwrap();
    let mut session = EditorSession::new(doc);
    let root = std::env::current_dir().unwrap();
    let layer = session.command("asset.layer.add", json!({"expected_revision":0,"texture_set_id":1,"name":"Paint","operation":{"type":"paint"}}), &root).unwrap()["selected_layer"].clone();
    let before = session.document.clone();
    let history = session.history.counts();
    let params = json!({"texture_set_id":1,"layer_id":layer});
    let first = session
        .command("paint.tool.get", params.clone(), &root)
        .expect("Paint draft inspection is available");
    let second = session.command("paint.tool.get", params, &root).unwrap();
    assert_eq!(first, second);
    assert_eq!(first["ready"], true);
    assert_eq!(first["settings"]["brush"]["radius"], 16.0);
    assert_eq!(session.document, before);
    assert_eq!(session.history.counts(), history);
    assert_eq!(session.revision, 1);
    let folder = std::env::temp_dir().join(format!("brush-session-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let saved = session.command("paint.preset.save", json!({"expected_revision":1,"texture_set_id":1,"layer_id":layer,"name":"Round","settings":first["settings"]}), &folder).expect("save a captured brush");
    let applied = session.command("paint.preset.apply", json!({"expected_revision":1,"texture_set_id":1,"layer_id":layer,"id":saved["id"],"preset_sha256":saved["preset_sha256"],"expected_tool_generation":first["tool_generation"]}), &folder).expect("apply reviewed brush");
    assert_eq!(applied["resource_imported"], false);
    assert_eq!(applied["tool_generation"], first["tool_generation"]);
    assert_eq!(session.document, before);
    assert_eq!(session.history.counts(), history);
}

#[test]
fn object_footprint_restores_unit_radii_and_reset_reinitializes() {
    use texture_workshop::asset::brush_presets::{BrushAlignmentMode, BrushFootprint};
    let (mut session, layer) = painted_session();
    let before = session.brush_tool_snapshot(1, layer).unwrap();
    let revision = session.revision;
    let history = session.history.counts();
    let object = BrushFootprint::Mesh {
        sizing: texture_workshop::asset::BrushSizing::Object,
        alignment: BrushAlignmentMode::TangentPlane,
    };
    let first = session
        .change_brush_footprint(before.binding, before.tool_generation, object)
        .unwrap();
    assert_eq!(first.settings.brush.radius, 0.25);
    let mut precise = first.settings;
    precise.brush.radius = 0.001;
    let precise = session
        .update_brush_tool(first.binding, first.tool_generation, precise)
        .unwrap();
    let legacy = session
        .change_brush_footprint(
            precise.binding,
            precise.tool_generation,
            BrushFootprint::Legacy,
        )
        .unwrap();
    assert_eq!(legacy.settings.brush.radius, 16.);
    let restored = session
        .change_brush_footprint(legacy.binding, legacy.tool_generation, object)
        .unwrap();
    assert_eq!(restored.settings.brush.radius, 0.001);
    let inspected = session.brush_tool_snapshot(1, layer).unwrap();
    assert_eq!(inspected.tool_generation, restored.tool_generation);
    let reset = session
        .reset_brush_footprint(restored.binding, restored.tool_generation)
        .unwrap();
    let fresh = session
        .change_brush_footprint(reset.binding, reset.tool_generation, object)
        .unwrap();
    assert_eq!(fresh.settings.brush.radius, 0.25);
    assert_eq!(session.revision, revision);
    assert_eq!(session.history.counts(), history);
}

#[test]
fn reset_invalidates_saved_object_memory_even_when_legacy_values_match() {
    use texture_workshop::asset::brush_presets::{BrushAlignmentMode, BrushFootprint};
    let (mut session, layer) = painted_session();
    let initial = session.brush_tool_snapshot(1, layer).unwrap();
    let object = session
        .change_brush_footprint(
            initial.binding,
            initial.tool_generation,
            BrushFootprint::Mesh {
                sizing: texture_workshop::asset::BrushSizing::Object,
                alignment: BrushAlignmentMode::FixedPlane,
            },
        )
        .unwrap();
    let legacy = session
        .change_brush_footprint(
            object.binding,
            object.tool_generation,
            BrushFootprint::Legacy,
        )
        .unwrap();
    let reset = session
        .reset_brush_footprint(legacy.binding, legacy.tool_generation)
        .unwrap();
    assert_eq!(reset.settings, legacy.settings);
    assert!(reset.tool_generation > legacy.tool_generation);
    assert!(
        session
            .update_brush_tool(legacy.binding, legacy.tool_generation, legacy.settings)
            .is_err()
    );
}

#[test]
fn frame_stroke_initializes_precise_mode_without_captured_context() {
    use texture_workshop::asset::brush_presets::{BrushAlignmentMode, BrushFootprint};
    use texture_workshop::asset::{
        Brush, BrushAlignment, BrushSizing, CapturedBrushView, Stroke, StrokePath,
        SurfaceBrushFramePath, SurfaceSample, geometry::Camera,
    };
    for (sizing, alignment, mode, radius) in [
        (
            BrushSizing::Object,
            BrushAlignment::CameraPlane,
            BrushAlignmentMode::CameraPlane,
            0.001,
        ),
        (
            BrushSizing::Viewport,
            BrushAlignment::FixedPlane {
                frame: texture_workshop::asset::ObjectPlaneFrame {
                    tangent: [1., 0., 0.],
                    bitangent: [0., 1., 0.],
                    normal: [0., 0., 1.],
                },
            },
            BrushAlignmentMode::FixedPlane,
            23.,
        ),
        (
            BrushSizing::Texture,
            BrushAlignment::CameraPlane,
            BrushAlignmentMode::CameraPlane,
            47.,
        ),
    ] {
        let (mut session, layer) = painted_session();
        let mesh_hash = session.document.asset.as_ref().unwrap().mesh.sha256.clone();
        let stroke = Stroke {
            protection: None,
            particles: None,
            sampling: None,
            projector: None,
            evaluator_version: 2,
            reference_resolution: [64, 64],
            mode: texture_workshop::asset::PaintMode::Paint,
            brush: Brush {
                radius,
                ..Default::default()
            },
            path: StrokePath::SurfaceBrushFrame(SurfaceBrushFramePath {
                mesh_hash,
                points: vec![SurfaceSample {
                    triangle: 0,
                    barycentric: [0.5, 0.25, 0.25],
                    pressure: 1.,
                }],
                reach: texture_workshop::asset::SurfaceBrushReach {
                    depth_radius: 0.6,
                    ..Default::default()
                },
                alignment,
                sizing,
                view: Some(CapturedBrushView {
                    camera: Camera {
                        eye: [0.25, 0.25, 2.],
                        target: [0.25, 0.25, 0.],
                        up: [0., 1., 0.],
                        vertical_fov_degrees: 60.,
                        near: 0.1,
                        far: 10.,
                    },
                    viewport: [300, 200],
                }),
            }),
            clone_offset: [0.; 2],
        };
        session
            .command(
                "paint.stroke",
                json!({"expected_revision":1,"texture_set_id":1,"layer_id":layer,"stroke":stroke}),
                &std::env::current_dir().unwrap(),
            )
            .unwrap();
        let snapshot = session.brush_tool_snapshot(1, layer).unwrap();
        assert_eq!(snapshot.settings.brush.radius, radius);
        assert_eq!(snapshot.settings.surface_reach.depth_radius, 0.6);
        assert_eq!(
            snapshot.settings.footprint,
            BrushFootprint::Mesh {
                sizing,
                alignment: mode
            }
        );
        let wire = serde_json::to_value(snapshot.settings).unwrap();
        assert_eq!(wire["alignment"], serde_json::to_value(mode).unwrap());
        assert!(wire.get("view").is_none());
        assert!(wire.get("frame").is_none());
        assert!(wire.get("reference_resolution").is_none());
    }
}

#[test]
fn new_units_have_independent_memory_and_reset() {
    use texture_workshop::asset::{
        BrushSizing,
        brush_presets::{BrushAlignmentMode, BrushFootprint},
    };
    let (mut session, layer) = painted_session();
    let initial = session.brush_tool_snapshot(1, layer).unwrap();
    let revision = session.revision;
    let history = session.history.counts();
    let footprints = [
        BrushFootprint::Legacy,
        BrushFootprint::Mesh {
            alignment: BrushAlignmentMode::TangentPlane,
            sizing: BrushSizing::Object,
        },
        BrushFootprint::Mesh {
            alignment: BrushAlignmentMode::TangentPlane,
            sizing: BrushSizing::Viewport,
        },
        BrushFootprint::Mesh {
            alignment: BrushAlignmentMode::TangentPlane,
            sizing: BrushSizing::Texture,
        },
    ];
    let radii = [31., 0.003, 23., 47.];
    let mut current = initial;
    for (footprint, radius) in footprints.iter().zip(radii) {
        current = session
            .change_brush_footprint(current.binding, current.tool_generation, *footprint)
            .unwrap();
        if matches!(
            footprint,
            BrushFootprint::Mesh {
                sizing: BrushSizing::Viewport | BrushSizing::Texture,
                ..
            }
        ) {
            assert_eq!(current.settings.brush.radius, 16.);
        }
        let mut settings = current.settings.clone();
        settings.brush.radius = radius;
        current = session
            .update_brush_tool(current.binding, current.tool_generation, settings)
            .unwrap();
    }
    for (footprint, radius) in footprints.iter().zip(radii) {
        current = session
            .change_brush_footprint(current.binding, current.tool_generation, *footprint)
            .unwrap();
        assert_eq!(current.settings.brush.radius, radius);
        if let BrushFootprint::Mesh {
            sizing: sizing @ (BrushSizing::Viewport | BrushSizing::Texture),
            ..
        } = footprint
        {
            for alignment in [
                BrushAlignmentMode::FixedPlane,
                BrushAlignmentMode::CameraPlane,
            ] {
                current = session
                    .change_brush_footprint(
                        current.binding,
                        current.tool_generation,
                        BrushFootprint::Mesh {
                            sizing: *sizing,
                            alignment,
                        },
                    )
                    .unwrap();
                assert_eq!(current.settings.brush.radius, radius);
            }
        }
    }
    current = session
        .reset_brush_footprint(current.binding, current.tool_generation)
        .unwrap();
    for unit in [BrushSizing::Texture, BrushSizing::Viewport] {
        current = session
            .change_brush_footprint(
                current.binding,
                current.tool_generation,
                BrushFootprint::Mesh {
                    alignment: BrushAlignmentMode::FixedPlane,
                    sizing: unit,
                },
            )
            .unwrap();
        assert_eq!(current.settings.brush.radius, 16.);
    }
    assert_eq!(session.revision, revision);
    assert_eq!(session.history.counts(), history);
}
