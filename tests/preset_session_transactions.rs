use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use texture_workshop::{
    asset::{
        AssetProject, Resource,
        brush_presets::{self, BrushToolSettings},
        mesh,
    },
    bridge::Request,
    document::Document,
    session::{EditorSession, brush_tools::BrushInputReservation},
};

struct Fixture {
    root: PathBuf,
    session: EditorSession,
    first: u64,
    second: u64,
    preset: Value,
    settings: BrushToolSettings,
}
impl Fixture {
    fn new(alpha: bool) -> Self {
        let mut random = [0; 8];
        getrandom::fill(&mut random).unwrap();
        let root = std::env::temp_dir().join(format!(
            "tw-preset-session-{:x}",
            u64::from_le_bytes(random)
        ));
        std::fs::create_dir(&root).unwrap();
        let mesh = mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "triangle",
        )
        .unwrap();
        let mut document = Document::default();
        document
            .set_asset(AssetProject::new(mesh, [64, 64]).unwrap())
            .unwrap();
        let mut session = EditorSession::new(document);
        let mut add = |name| {
            session.command("asset.layer.add",json!({"expected_revision":session.revision,"texture_set_id":1,"name":name,"operation":{"type":"paint"}}),&root).unwrap()["selected_layer"].as_u64().unwrap()
        };
        let first = add("First");
        let second = add("Second");
        let mut settings = BrushToolSettings::default();
        settings.brush.radius = 33.;
        settings.brush.seed = 382;
        settings.surface_reach.depth_radius = 0.6;
        let resource = alpha.then(|| {
            use sha2::{Digest, Sha256};
            let bytes = texture_workshop::pixels::Pixels::new(16, 24, 1, vec![0.4; 384])
                .unwrap()
                .png()
                .unwrap();
            let sha256 = format!("{:x}", Sha256::digest(&bytes));
            settings.brush.alpha = Some(sha256.clone());
            Resource {
                name: "Source alpha".into(),
                sha256,
                provenance: Some("source provenance".into()),
                bytes: Arc::new(bytes),
            }
        });
        let preset =
            brush_presets::save(&root, "Test", &[], &settings, resource.as_ref(), &|| false)
                .unwrap();
        Self {
            root,
            session,
            first,
            second,
            preset,
            settings,
        }
    }
    fn params(&mut self, layer: u64) -> Value {
        let snapshot = self.session.brush_tool_snapshot(1, layer).unwrap();
        json!({"expected_revision":self.session.revision,"texture_set_id":1,"layer_id":layer,"expected_tool_generation":snapshot.tool_generation,"id":self.preset["id"],"preset_sha256":self.preset["preset_sha256"]})
    }
    fn apply(&mut self, layer: u64) -> Value {
        let params = self.params(layer);
        self.session
            .command("paint.preset.apply", params, &self.root)
            .unwrap()
    }
    fn request(&self, params: Value) -> (Request, mpsc::Receiver<Result<Value, String>>) {
        let (reply, receiver) = mpsc::channel();
        (
            Request {
                prepared_identity: None,
                method: "paint.preset.apply".into(),
                params,
                reply: reply.into(),
                expires_at: Instant::now() + Duration::from_secs(30),
            },
            receiver,
        )
    }
    fn complete(
        &mut self,
        receiver: &mpsc::Receiver<Result<Value, String>>,
    ) -> Result<Value, String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.session.poll_presets();
            match receiver.try_recv() {
                Ok(result) => return result,
                Err(mpsc::TryRecvError::Disconnected) => panic!("Preset reply disconnected"),
                Err(mpsc::TryRecvError::Empty) => {
                    assert!(Instant::now() < deadline, "Preset completion timed out")
                }
            }
            std::thread::yield_now();
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn draft_only_apply_preserves_document_history_and_independent_layer() {
    let mut f = Fixture::new(false);
    f.session.command("paint.stroke",json!({
        "expected_revision":f.session.revision,"texture_set_id":1,"layer_id":f.first,
        "stroke":{"evaluator_version":1,"reference_resolution":[64,64],"mode":"paint",
            "brush":texture_workshop::asset::Brush::default(),"path":{"space":"uv","points":[[0.3,0.3,1.],[0.6,0.6,1.]]}}
    }),&f.root).unwrap();
    let before = f.session.document.clone();
    let revision = f.session.revision;
    let history = f.session.history.counts();
    let other = f.session.brush_tool_snapshot(1, f.second).unwrap();
    let result = f.apply(f.first);
    assert_eq!(result["resource_imported"], false);
    assert_eq!(f.session.document, before);
    assert_eq!(f.session.revision, revision);
    assert_eq!(f.session.history.counts(), history);
    assert_eq!(
        f.session.brush_tool_snapshot(1, f.first).unwrap().settings,
        f.settings
    );
    let after = f.session.brush_tool_snapshot(1, f.second).unwrap();
    assert_eq!(after.settings, other.settings);
    assert_eq!(after.tool_generation, other.tool_generation);
    let generation = result["tool_generation"].clone();
    assert_eq!(f.apply(f.first)["tool_generation"], generation);
}

#[test]
fn nonpaint_targets_and_readonly_save_reject_before_pack_publication() {
    let mut f = Fixture::new(false);
    let fill=f.session.command("asset.layer.add",json!({"expected_revision":f.session.revision,"texture_set_id":1,"name":"Fill","operation":{"type":"fill"}}),&f.root).unwrap()["selected_layer"].clone();
    let mut params = f.params(f.first);
    params["layer_id"] = fill;
    let before = f.session.document.clone();
    let history = f.session.history.counts();
    assert!(
        f.session
            .command("paint.preset.apply", params, &f.root)
            .is_err()
    );
    f.session.read_only = true;
    assert!(f.session.command("paint.preset.save",json!({"expected_revision":f.session.revision,"texture_set_id":1,"layer_id":f.first,"name":"Forbidden","settings":f.settings}),&f.root).is_err());
    assert_eq!(f.session.document, before);
    assert_eq!(f.session.history.counts(), history);
    let list = brush_presets::query(&f.root, "list", &json!({"root":"."}), &|| false).unwrap();
    assert_eq!(list["total"], 1);
}

#[test]
fn import_and_asset_tile_history_roundtrips_invalidate_old_bindings_without_intermediate_reads() {
    let mut f = Fixture::new(false);
    f.apply(f.first);
    let old = f.session.brush_tool_snapshot(1, f.first).unwrap();
    let mesh = f.root.join("triangle.obj");
    std::fs::write(
        &mesh,
        b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
    )
    .unwrap();
    f.session.command("asset.import",json!({"expected_revision":f.session.revision,"path":"triangle.obj","resolution":[64,64]}),&f.root).unwrap();
    f.session.undo(f.session.revision).unwrap();
    let restored = f.session.brush_tool_snapshot(1, f.first).unwrap();
    assert!(restored.binding.document_epoch > old.binding.document_epoch);
    assert!(restored.tool_generation > old.tool_generation);
    assert!(
        f.session
            .update_brush_tool(old.binding, old.tool_generation, old.settings)
            .is_err()
    );
    f.session
        .edit(f.session.revision, |document| {
            *document = Document::default();
            Ok(())
        })
        .unwrap();
    f.session.undo(f.session.revision).unwrap();
    let after_tile = f.session.brush_tool_snapshot(1, f.first).unwrap();
    assert!(after_tile.binding.document_epoch > restored.binding.document_epoch);
    assert!(after_tile.tool_generation > restored.tool_generation);
}

#[test]
fn stale_and_invalid_apply_requests_leave_all_authored_and_draft_state_unchanged() {
    let mut f = Fixture::new(true);
    let base = f.params(f.first);
    for (field, value) in [
        ("expected_revision", json!(0)),
        ("expected_tool_generation", json!(99999)),
        ("preset_sha256", json!("0".repeat(64))),
        ("texture_set_id", json!(999)),
        ("layer_id", json!(999)),
    ] {
        let mut params = base.clone();
        params[field] = value;
        let before = f.session.document.clone();
        let history = f.session.history.counts();
        let revision = f.session.revision;
        let draft = f.session.brush_tool_snapshot(1, f.first).unwrap();
        assert!(
            f.session
                .command("paint.preset.apply", params, &f.root)
                .is_err(),
            "field {field}"
        );
        assert_eq!(f.session.document, before);
        assert_eq!(f.session.history.counts(), history);
        assert_eq!(f.session.revision, revision);
        let after = f.session.brush_tool_snapshot(1, f.first).unwrap();
        assert_eq!(after.settings, draft.settings);
        assert_eq!(after.tool_generation, draft.tool_generation);
    }
    f.session.read_only = true;
    assert!(
        f.session
            .command("paint.preset.apply", base, &f.root)
            .unwrap_err()
            .contains("read-only")
    );
    assert!(
        f.session
            .document
            .asset
            .as_ref()
            .unwrap()
            .resources
            .is_empty()
    );
}

#[test]
fn new_alpha_is_one_edit_and_undo_redo_changes_readiness_without_rewriting_draft() {
    let mut f = Fixture::new(true);
    let revision = f.session.revision;
    let history = f.session.history.counts();
    let result = f.apply(f.first);
    assert_eq!(result["resource_imported"], true);
    assert_eq!(f.session.revision, revision + 1);
    assert_eq!(f.session.history.counts(), (history.0 + 1, 0));
    let applied = f.session.brush_tool_snapshot(1, f.first).unwrap();
    f.session.undo(f.session.revision).unwrap();
    let unavailable = f.session.brush_tool_snapshot(1, f.first).unwrap();
    assert!(!unavailable.ready);
    assert_eq!(unavailable.settings, applied.settings);
    assert_eq!(unavailable.tool_generation, applied.tool_generation);
    f.session.redo(f.session.revision).unwrap();
    assert!(f.session.brush_tool_snapshot(1, f.first).unwrap().ready);
    let before = f.session.document.clone();
    let history = f.session.history.counts();
    let revision = f.session.revision;
    let second = f.apply(f.second);
    assert_eq!(second["resource_imported"], false);
    assert_eq!(f.session.document, before);
    assert_eq!(f.session.history.counts(), history);
    assert_eq!(f.session.revision, revision);
}

#[test]
fn existing_verified_resource_preserves_original_metadata_and_corrupt_identity_fails() {
    let mut f = Fixture::new(true);
    let prepared = brush_presets::prepare_apply(&f.root, &f.preset, &|| false).unwrap();
    let mut resource = prepared.resource.unwrap();
    resource.name = "Original user name".into();
    resource.provenance = Some("Original user provenance".into());
    let key = resource.sha256.clone();
    f.session
        .edit(f.session.revision, |doc| {
            Arc::make_mut(doc.asset.as_mut().unwrap())
                .resources
                .insert(key.clone(), Arc::new(resource));
            Ok(())
        })
        .unwrap();
    let before = f.session.document.clone();
    let revision = f.session.revision;
    f.apply(f.first);
    assert_eq!(f.session.document, before);
    assert_eq!(f.session.revision, revision);
    let project = Arc::make_mut(f.session.document.asset.as_mut().unwrap());
    let bad = Arc::make_mut(project.resources.get_mut(&key).unwrap());
    bad.bytes = Arc::new(b"corrupt".to_vec());
    let params = f.params(f.second);
    let before = f.session.document.clone();
    assert!(
        f.session
            .command("paint.preset.apply", params, &f.root)
            .is_err()
    );
    assert_eq!(f.session.document, before);
}

#[test]
fn removing_and_restoring_without_intermediate_inspection_never_reuses_generation() {
    let mut f = Fixture::new(false);
    f.apply(f.first);
    let old = f.session.brush_tool_snapshot(1, f.first).unwrap();
    f.session
        .command(
            "asset.layer.remove",
            json!({"expected_revision":f.session.revision,"texture_set_id":1,"layer_id":f.first}),
            &f.root,
        )
        .unwrap();
    f.session.undo(f.session.revision).unwrap();
    let restored = f.session.brush_tool_snapshot(1, f.first).unwrap();
    assert!(restored.tool_generation > old.tool_generation);
    assert_eq!(restored.settings, BrushToolSettings::default());
    assert!(
        f.session
            .update_brush_tool(old.binding, old.tool_generation, old.settings)
            .is_err()
    );
}

#[test]
fn identical_receipt_replays_after_revision_changes_and_conflicting_id_rejects() {
    let mut f = Fixture::new(true);
    let mut params = f.params(f.first);
    params["session_id"] = json!(f.session.session_id);
    params["request_id"] = json!("apply-once");
    let first = f
        .session
        .command("paint.preset.apply", params.clone(), &f.root)
        .unwrap();
    let before = f.session.document.clone();
    let history = f.session.history.counts();
    assert_eq!(
        f.session
            .command("paint.preset.apply", params.clone(), &f.root)
            .unwrap(),
        first
    );
    assert_eq!(f.session.document, before);
    assert_eq!(f.session.history.counts(), history);
    params["layer_id"] = json!(f.second);
    assert!(
        f.session
            .command("paint.preset.apply", params, &f.root)
            .unwrap_err()
            .contains("different command")
    );
}

#[test]
fn deferred_request_joins_bound_waiters_and_refuses_conflicts_without_duplicate_edits() {
    let mut f = Fixture::new(true);
    let mut params = f.params(f.first);
    params["session_id"] = json!(f.session.session_id);
    params["request_id"] = json!("deferred");
    let mut receivers = Vec::new();
    // Withhold owner polling. Even a completed worker cannot finalize or release the queue.
    for _ in 0..32 {
        let (request, receiver) = f.request(params.clone());
        f.session.defer_preset(request, f.root.clone(), false);
        receivers.push(receiver);
    }
    let (overflow, overflow_reply) = f.request(params.clone());
    f.session.defer_preset(overflow, f.root.clone(), false);
    assert!(
        overflow_reply
            .try_recv()
            .unwrap()
            .unwrap_err()
            .contains("queue is full")
    );
    let mut conflict = params.clone();
    conflict["layer_id"] = json!(f.second);
    let (request, reply) = f.request(conflict);
    f.session.defer_preset(request, f.root.clone(), false);
    assert!(
        reply
            .try_recv()
            .unwrap()
            .unwrap_err()
            .contains("different command")
    );
    let revision = f.session.revision;
    assert!(
        f.session
            .command(
                "asset.diagnostics",
                json!({"session_id":f.session.session_id,"request_id":"deferred"}),
                &f.root
            )
            .unwrap_err()
            .contains("different command")
    );
    let first = f.complete(&receivers[0]).unwrap();
    for receiver in &receivers[1..] {
        assert_eq!(receiver.try_recv().unwrap().unwrap(), first);
    }
    assert_eq!(f.session.revision, revision + 1);
    assert_eq!(
        f.session
            .command("paint.preset.apply", params, &f.root)
            .unwrap(),
        first
    );
}

#[test]
fn accepted_save_keeps_captured_revision_and_published_receipt_after_cancel() {
    let mut f = Fixture::new(false);
    let source = f.session.revision;
    let params = json!({"session_id":f.session.session_id,"request_id":"save-once","expected_revision":source,"texture_set_id":1,"layer_id":f.first,"name":"Captured save","settings":f.settings});
    let (reply, receiver) = mpsc::channel();
    f.session.defer_preset(
        Request {
            prepared_identity: None,
            method: "paint.preset.save".into(),
            params: params.clone(),
            reply: reply.into(),
            expires_at: Instant::now() + Duration::from_secs(30),
        },
        f.root.clone(),
        false,
    );
    f.session.command("asset.layer.update",json!({"expected_revision":f.session.revision,"texture_set_id":1,"layer_id":f.second,"opacity":0.5}),&f.root).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::fs::read_dir(f.root.join(".texture-workshop/brush-presets"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("manifest.json").is_file())
        .count()
        < 2
    {
        assert!(Instant::now() < deadline, "Save publication timed out");
        std::thread::yield_now();
    }
    f.session.cancel_preset_io();
    let result = f.complete(&receiver).unwrap();
    assert_eq!(result["source_revision"], source);
    assert_eq!(result["revision"], source + 1);
    let got = brush_presets::query(&f.root, "get", &json!({"id":result["id"]}), &|| false).unwrap();
    assert_eq!(got["settings"], serde_json::to_value(&f.settings).unwrap());
    assert_eq!(
        f.session
            .command("paint.preset.save", params, &f.root)
            .unwrap(),
        result
    );
}

#[test]
fn deferred_finalization_rechecks_revision_draft_busy_selection_and_cancellation() {
    for change in ["revision", "draft", "busy", "selection", "cancel"] {
        let mut f = Fixture::new(true);
        let params = f.params(f.first);
        let (request, reply) = f.request(params);
        f.session
            .defer_preset(request, f.root.clone(), change == "selection");
        match change {
            "revision" => {
                f.session.command("asset.layer.update",json!({"expected_revision":f.session.revision,"texture_set_id":1,"layer_id":f.second,"opacity":0.5}),&f.root).unwrap();
            }
            "draft" => {
                let snapshot = f.session.brush_tool_snapshot(1, f.first).unwrap();
                let mut settings = snapshot.settings;
                settings.brush.radius = 80.;
                f.session
                    .update_brush_tool(snapshot.binding, snapshot.tool_generation, settings)
                    .unwrap();
            }
            "busy" => f.session.publish_brush_input(vec![BrushInputReservation {
                target: Some((1, f.first)),
                retiring: true,
                ..Default::default()
            }]),
            "selection" => f.session.set_brush_selection_epoch(1),
            "cancel" => f.session.cancel_preset_io(),
            _ => unreachable!(),
        }
        let before = f.session.document.clone();
        let history = f.session.history.counts();
        let revision = f.session.revision;
        let draft = f.session.brush_tool_snapshot(1, f.first).unwrap();
        assert!(f.complete(&reply).is_err(), "{change}");
        assert_eq!(f.session.document, before);
        assert_eq!(f.session.history.counts(), history);
        assert_eq!(f.session.revision, revision);
        let after = f.session.brush_tool_snapshot(1, f.first).unwrap();
        assert_eq!(after.settings, draft.settings);
        assert_eq!(after.tool_generation, draft.tool_generation);
    }
}

#[test]
fn v2_preset_preserves_capture_and_delivery_barriers_then_restores_v1_units() {
    use texture_workshop::asset::brush_presets::{BrushAlignmentMode, BrushFootprint};
    let mut f = Fixture::new(true);
    let legacy = f.preset.clone();
    let prepared = brush_presets::prepare_apply(
        &f.root,
        &json!({"id":legacy["id"],"preset_sha256":legacy["preset_sha256"]}),
        &|| false,
    )
    .unwrap();
    f.settings.footprint = BrushFootprint::Mesh {
        sizing: texture_workshop::asset::BrushSizing::Object,
        alignment: BrushAlignmentMode::FixedPlane,
    };
    f.settings.brush.radius = 0.001;
    f.preset = brush_presets::save(
        &f.root,
        "Object preset",
        &[],
        &f.settings,
        prepared.resource.as_ref(),
        &|| false,
    )
    .unwrap();
    for delivery in [false, true] {
        let params = f.params(f.first);
        let before = f.session.document.clone();
        let history = f.session.history.counts();
        let draft = f.session.brush_tool_snapshot(1, f.first).unwrap();
        let reply = if delivery {
            let (request, reply) = f.request(params.clone());
            f.session.defer_preset(request, f.root.clone(), false);
            Some(reply)
        } else {
            None
        };
        f.session.publish_brush_input(vec![BrushInputReservation {
            target: Some((1, f.first)),
            retiring: true,
            ..Default::default()
        }]);
        if let Some(reply) = reply {
            assert!(f.complete(&reply).is_err());
        } else {
            assert!(
                f.session
                    .command("paint.preset.apply", params, &f.root)
                    .is_err()
            );
        }
        assert_eq!(f.session.document, before);
        assert_eq!(f.session.history.counts(), history);
        let after = f.session.brush_tool_snapshot(1, f.first).unwrap();
        assert_eq!(after.settings, draft.settings);
        assert_eq!(after.tool_generation, draft.tool_generation);
        f.session.publish_brush_input(vec![]);
    }
    let before = f.session.revision;
    f.apply(f.first);
    assert_eq!(f.session.revision, before + 1);
    assert_eq!(
        f.session.brush_tool_snapshot(1, f.first).unwrap().settings,
        f.settings
    );
    f.session.undo(f.session.revision).unwrap();
    assert!(!f.session.brush_tool_snapshot(1, f.first).unwrap().ready);
    f.apply(f.first);
    assert!(f.session.brush_tool_snapshot(1, f.first).unwrap().ready);
    f.preset = legacy;
    f.apply(f.first);
    let recovered = f.session.brush_tool_snapshot(1, f.first).unwrap();
    assert_eq!(recovered.settings.footprint, BrushFootprint::Legacy);
    assert_eq!(recovered.settings.brush.radius, 33.);
    let restored = f
        .session
        .change_brush_footprint(
            recovered.binding,
            recovered.tool_generation,
            BrushFootprint::Mesh {
                sizing: texture_workshop::asset::BrushSizing::Object,
                alignment: BrushAlignmentMode::CameraPlane,
            },
        )
        .unwrap();
    assert_eq!(restored.settings.brush.radius, 0.001);
}

#[test]
fn new_unit_presets_update_only_selected_memory_and_stale_delivery_preserves_all_slots() {
    use texture_workshop::asset::{
        BrushSizing,
        brush_presets::{BrushAlignmentMode, BrushFootprint},
    };
    let mut f = Fixture::new(false);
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
    let mut radii = [31., 0.003, 23., 47.];
    let mut draft = f.session.brush_tool_snapshot(1, f.first).unwrap();
    for (footprint, radius) in footprints.iter().zip(radii) {
        draft = f
            .session
            .change_brush_footprint(draft.binding, draft.tool_generation, *footprint)
            .unwrap();
        let mut settings = draft.settings;
        settings.brush.radius = radius;
        draft = f
            .session
            .update_brush_tool(draft.binding, draft.tool_generation, settings)
            .unwrap();
    }
    for (index, radius) in [(2, 61.), (3, 79.)] {
        f.settings.footprint = footprints[index];
        f.settings.brush.radius = radius;
        f.preset = brush_presets::save(
            &f.root,
            &format!("Unit {index}"),
            &[],
            &f.settings,
            None,
            &|| false,
        )
        .unwrap();
        f.apply(f.first);
        radii[index] = radius;
        draft = f.session.brush_tool_snapshot(1, f.first).unwrap();
        assert_eq!(draft.settings, f.settings);
        for (footprint, expected) in footprints.iter().zip(radii) {
            draft = f
                .session
                .change_brush_footprint(draft.binding, draft.tool_generation, *footprint)
                .unwrap();
            assert_eq!(draft.settings.brush.radius, expected);
        }
    }
    // A pending Texture delivery becomes stale when the target's draft changes.
    let params = f.params(f.first);
    let (request, reply) = f.request(params);
    f.session.defer_preset(request, f.root.clone(), false);
    let mut changed = draft.settings;
    changed.brush.angle = 0.75;
    draft = f
        .session
        .update_brush_tool(draft.binding, draft.tool_generation, changed)
        .unwrap();
    let document = f.session.document.clone();
    let revision = f.session.revision;
    let history = f.session.history.counts();
    assert!(f.complete(&reply).is_err());
    let actual = f.session.brush_tool_snapshot(1, f.first).unwrap();
    assert_eq!(actual.settings, draft.settings);
    assert_eq!(actual.tool_generation, draft.tool_generation);
    assert_eq!(actual.binding, draft.binding);
    assert_eq!(f.session.document, document);
    assert_eq!(f.session.revision, revision);
    assert_eq!(f.session.history.counts(), history);
    for (footprint, expected) in footprints.iter().zip(radii) {
        draft = f
            .session
            .change_brush_footprint(draft.binding, draft.tool_generation, *footprint)
            .unwrap();
        assert_eq!(draft.settings.brush.radius, expected);
    }
    assert_eq!(f.session.document, document);
    assert_eq!(f.session.revision, revision);
    assert_eq!(f.session.history.counts(), history);
}
