//! Transient authoring previews. Accepted document state is never modified here.
use super::Workbench;
use crate::{
    preview::MapSlot,
    reconstruction::{
        MaterialBundle, ReconstructionBranch, ReconstructionSettings, runtime::SurfacePreviewWorker,
    },
};
use eframe::egui;
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone, PartialEq)]
struct Identity {
    layer: u64,
    revision: u64,
    branch: usize,
    binding: String,
    settings: ReconstructionSettings,
}
#[derive(Clone)]
pub(super) struct SurfaceLivePreview {
    pub branch: Arc<ReconstructionBranch>,
    pub bundle: Arc<MaterialBundle>,
}
#[derive(Default)]
pub(super) struct SurfacePreviewState {
    worker: SurfacePreviewWorker,
    identity: Option<Identity>,
    changed_at: Option<Instant>,
    request: Option<u64>,
    live: Option<SurfaceLivePreview>,
    error: Option<String>,
    compare_saved: bool,
}
impl Workbench {
    fn surface_preview_identity(&self) -> Option<Identity> {
        let layer = self.reconstruction_layer?;
        if self.selected != Some(layer)
            || self.reconstruction_ui.layer != Some(layer)
            || !self
                .session
                .document
                .layers
                .iter()
                .any(|l| l.id == layer && l.enabled)
        {
            return None;
        }
        let branch = self.session.document.reconstruction_state(layer)?;
        let draft = &self.reconstruction_ui.settings;
        if draft == &branch.settings
            || draft.analysis != branch.settings.analysis
            || draft.imported_geometry != branch.settings.imported_geometry
            || draft.surface.is_none()
            || crate::reconstruction::validate_settings(draft).is_err()
            || self.reconstruction_worker.status().state == "running"
            || !self.render_ready()
        {
            return None;
        }
        let binding =
            crate::engine::reconstruction_binding(&self.session.document, layer, &branch.settings)
                .ok()?;
        if binding != branch.stack_hash {
            return None;
        }
        Some(Identity {
            layer,
            revision: self.session.revision,
            branch: Arc::as_ptr(branch) as usize,
            binding,
            settings: draft.clone(),
        })
    }
    pub(super) fn poll_surface_preview(&mut self, ctx: &egui::Context) {
        let identity = self.surface_preview_identity();
        if identity != self.surface_preview.identity {
            self.clear_surface_preview();
            self.surface_preview.identity = identity;
            self.surface_preview.changed_at = Some(Instant::now());
        }
        let Some(identity) = self.surface_preview.identity.clone() else {
            return;
        };
        if let Some(result) = self.surface_preview.worker.poll() {
            if Some(result.id) == self.surface_preview.request {
                match result.result {
                    Ok((branch, bundle)) => {
                        self.surface_preview.live = Some(SurfaceLivePreview { branch, bundle })
                    }
                    Err(error) => self.surface_preview.error = Some(error),
                }
                self.refresh_texture = true;
            }
        }
        if self.surface_preview.request.is_none()
            && self
                .surface_preview
                .changed_at
                .is_some_and(|t| t.elapsed() >= Duration::from_millis(180))
        {
            if let (Some(source), Some(branch)) = (
                self.reconstruction_input_for(identity.layer),
                self.session
                    .document
                    .reconstruction_state(identity.layer)
                    .cloned(),
            ) {
                let maps = self.session.document.reconstruction_sources(identity.layer);
                let height = maps.and_then(|m| m.maps.get(&MapSlot::Height)).cloned();
                let normal = maps.and_then(|m| m.maps.get(&MapSlot::Normal)).cloned();
                match self.surface_preview.worker.submit(
                    source,
                    branch,
                    identity.settings,
                    height,
                    normal,
                ) {
                    Ok(id) => self.surface_preview.request = Some(id),
                    Err(error) => self.surface_preview.error = Some(error),
                }
            }
        }
        if self.surface_preview.live.is_none() && self.surface_preview.error.is_none() {
            ctx.request_repaint_after(Duration::from_millis(25));
        }
    }
    pub(super) fn surface_live_preview(&self) -> Option<SurfaceLivePreview> {
        if self.surface_preview.compare_saved
            || self.surface_preview.identity != self.surface_preview_identity()
        {
            return None;
        }
        self.surface_preview.live.clone()
    }
    pub(super) fn surface_preview_state(&self) -> Value {
        let valid = self.surface_preview.identity.is_some()
            && self.surface_preview.identity == self.surface_preview_identity();
        let live = valid
            .then_some(self.surface_preview.live.as_ref())
            .flatten();
        json!({
            "state": if !valid { "idle" } else if self.surface_preview.error.is_some() { "error" }
                else if live.is_some() { "ready" } else { "pending" },
            "compare_saved": self.surface_preview.compare_saved,
            "size": live.map(|p| [p.bundle.height.width, p.bundle.height.height]),
            "error": if valid { self.surface_preview.error.as_deref() } else { None },
            "request_id": self.surface_preview.request,
            "layer_id": valid.then(|| self.surface_preview.identity.as_ref().unwrap().layer),
        })
    }
    pub(super) fn set_surface_compare_saved(&mut self, saved: bool) {
        self.surface_preview.compare_saved = saved;
        self.refresh_texture = true;
    }
    pub(super) fn clear_surface_preview(&mut self) {
        self.surface_preview.worker.cancel();
        self.surface_preview.identity = None;
        self.surface_preview.changed_at = None;
        self.surface_preview.request = None;
        self.surface_preview.live = None;
        self.surface_preview.error = None;
        self.surface_preview.compare_saved = false;
        self.refresh_texture = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine,
        pixels::{MapKind, Pixels},
        reconstruction::{
            self as r,
            surface::{SurfacePrototype, SurfaceSettings},
        },
    };

    fn fixture() -> (Workbench, egui::Context, u64) {
        let mut app = Workbench::demo().unwrap();
        let pixels = Pixels::new(48, 32, 3, vec![0.5; 48 * 32 * 3]).unwrap();
        let input =
            engine::import_source("Preview lifecycle", None, &pixels.png().unwrap()).unwrap();
        app.document = crate::document::Document {
            source: Some(input.clone()),
            ..Default::default()
        };
        app.evaluation = Some(engine::evaluate(&app.document, MapKind::Colour, &|| false).unwrap());
        let settings = ReconstructionSettings {
            surface: Some(SurfaceSettings {
                representative_id: Some(1),
                prototype: Some(SurfacePrototype::default()),
            }),
            ..Default::default()
        };
        let layer = app.add_reconstruction_layer(settings.clone()).unwrap();
        let mut graph = r::PatternGraph {
            width: 48,
            height: 32,
            family: r::MaterialFamily::Roof,
            periodic: false,
            labels: Arc::new(vec![1; 48 * 32]),
            confidence: Arc::new(vec![1.; 48 * 32]),
            regions: vec![],
            groups: vec![],
            adjacency: vec![],
            overlaps: vec![],
            next_id: 2,
            evidence: r::AnalysisEvidence {
                orientation: std::f32::consts::FRAC_PI_2,
                confidence: 1.,
                ..Default::default()
            },
        };
        r::graph::rebuild(&mut graph).unwrap();
        let mut branch = ReconstructionBranch {
            enabled: true,
            input_hash: r::input_hash(&engine::decode_asset(&input).unwrap()),
            stack_hash: engine::reconstruction_binding(&app.document, layer, &settings).unwrap(),
            input,
            graph: Arc::new(graph),
            settings: settings.clone(),
            repairs: vec![],
            bundle: None,
        };
        let accepted_maps = r::relief::generate(
            &engine::decode_asset(&branch.input).unwrap(),
            &branch.graph,
            &branch.settings,
            &[],
            None,
            None,
            &|| false,
        )
        .unwrap();
        branch.bundle = Some(Arc::new(
            r::export::store(&accepted_maps, &r::settings_hash(&branch)).unwrap(),
        ));
        app.document
            .set_reconstruction_state(layer, Some(Arc::new(branch)))
            .unwrap();
        app.document.sync_reconstruction_alias(Some(layer));
        app.dirty_at = None;
        app.rendered_generation = app.worker.latest();
        app.reconstruction_ui.layer = Some(layer);
        app.reconstruction_ui.settings = settings;
        app.reconstruction_ui
            .settings
            .surface
            .as_mut()
            .unwrap()
            .prototype
            .as_mut()
            .unwrap()
            .thickness = 0.05;
        (app, egui::Context::default(), layer)
    }
    fn ready(app: &mut Workbench, ctx: &egui::Context) -> SurfaceLivePreview {
        app.poll_surface_preview(ctx);
        app.surface_preview.changed_at = Some(Instant::now() - Duration::from_millis(200));
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            app.poll_surface_preview(ctx);
            if let Some(preview) = app.surface_live_preview() {
                return preview;
            }
            assert!(
                Instant::now() < until,
                "preview timed out: {}",
                app.surface_preview_state()
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    #[test]
    fn visible_draft_compare_and_revert_never_mutate_document_revision_or_history() {
        let (mut app, ctx, layer) = fixture();
        let accepted = app.document.clone();
        assert!(
            accepted
                .reconstruction_state(layer)
                .unwrap()
                .bundle
                .is_some(),
            "the saved map bytes must remain present throughout draft viewing"
        );
        let revision = app.revision;
        let history = app.history.counts();
        let first = ready(&mut app, &ctx);
        app.set_surface_compare_saved(true);
        assert!(app.surface_live_preview().is_none());
        assert_eq!(app.surface_preview_state()["state"], "ready");
        app.set_surface_compare_saved(false);
        assert!(Arc::ptr_eq(
            &first.bundle,
            &app.surface_live_preview().unwrap().bundle
        ));
        app.reconstruction_ui
            .settings
            .surface
            .as_mut()
            .unwrap()
            .prototype
            .as_mut()
            .unwrap()
            .thickness = 0.1;
        assert!(
            app.surface_live_preview().is_none(),
            "changed settings hide old maps even before polling"
        );
        let second = ready(&mut app, &ctx);
        let physical = |b: &MaterialBundle| {
            let (offset, range) = r::export::height_encoding(b);
            b.height.data[0] * range + offset
        };
        assert_ne!(physical(&first.bundle), physical(&second.bundle));
        assert_eq!(app.document, accepted);
        assert_eq!(app.revision, revision);
        assert_eq!(app.history.counts(), history);
        app.reconstruction_ui.settings =
            app.document.reconstruction_settings(layer).unwrap().clone();
        app.clear_surface_preview();
        app.poll_surface_preview(&ctx);
        assert_eq!(app.surface_preview_state()["state"], "idle");
        assert!(app.surface_live_preview().is_none());
    }
    #[test]
    fn selected_layer_revision_branch_and_input_identity_hide_stale_results_immediately() {
        let (mut app, ctx, layer) = fixture();
        ready(&mut app, &ctx);
        app.selected = None;
        assert!(app.surface_live_preview().is_none());
        app.selected = Some(layer);
        app.revision += 1;
        assert!(app.surface_live_preview().is_none());
        ready(&mut app, &ctx);
        let old = app.document.reconstruction_state(layer).unwrap().clone();
        app.document
            .set_reconstruction_state(layer, Some(Arc::new((*old).clone())))
            .unwrap();
        assert!(
            app.surface_live_preview().is_none(),
            "equal graph replacement is a new accepted branch identity"
        );
        ready(&mut app, &ctx);
        app.document
            .source
            .as_mut()
            .map(|a| Arc::make_mut(a).sha256 = "changed-input".into());
        assert!(app.surface_live_preview().is_none());
        app.poll_surface_preview(&ctx);
        assert_eq!(app.surface_preview_state()["state"], "idle");
    }
    #[test]
    fn apply_clears_transient_maps_and_commits_exactly_one_undo_transaction() {
        let (mut app, ctx, layer) = fixture();
        ready(&mut app, &ctx);
        let counts = app.history.counts();
        let revision = app.revision;
        let draft = app.reconstruction_ui.settings.clone();
        app.update_reconstruction_settings(draft.clone()).unwrap();
        assert_eq!(app.document.reconstruction_settings(layer), Some(&draft));
        assert_eq!(app.history.counts().0, counts.0 + 1);
        assert_eq!(app.revision, revision + 1);
        assert!(app.surface_live_preview().is_none());
        assert_eq!(app.surface_preview_state()["state"], "idle");
        app.undo();
        assert_ne!(app.document.reconstruction_settings(layer), Some(&draft));
    }
    #[test]
    fn invalid_analysis_and_layer_switch_cancel_pending_preview_requests() {
        let (mut app, ctx, layer) = fixture();
        app.poll_surface_preview(&ctx);
        assert_eq!(app.surface_preview_state()["state"], "pending");
        app.surface_preview.changed_at = Some(Instant::now() - Duration::from_millis(200));
        app.poll_surface_preview(&ctx);
        assert!(app.surface_preview.request.is_some());
        app.reconstruction_ui.settings.analysis.edge_threshold += 0.01;
        app.poll_surface_preview(&ctx);
        assert_eq!(app.surface_preview_state()["state"], "idle");
        assert!(app.surface_preview.request.is_none());
        app.reconstruction_ui.settings.analysis = app
            .document
            .reconstruction_settings(layer)
            .unwrap()
            .analysis
            .clone();
        ready(&mut app, &ctx);
        let other = app
            .add_reconstruction_layer(ReconstructionSettings::default())
            .unwrap();
        assert_ne!(other, layer);
        assert!(app.surface_live_preview().is_none());
        assert_eq!(app.surface_preview_state()["state"], "idle");
        assert!(app.surface_preview.worker.poll().is_none());
    }
    #[test]
    fn legacy_regeneration_upgrades_settings_keeps_ids_and_does_not_bypass_input_guard() {
        let (mut app, ctx, layer) = fixture();
        ready(&mut app, &ctx);
        let mut legacy = (**app.document.reconstruction_state(layer).unwrap()).clone();
        legacy.settings.surface = None;
        legacy.bundle = None;
        let labels = legacy.graph.labels.clone();
        app.document
            .set_reconstruction_state(layer, Some(Arc::new(legacy)))
            .unwrap();
        app.start_reconstruction_generation().unwrap();
        assert!(app.surface_live_preview().is_none());
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(result) = app.reconstruction_worker.poll() {
                let (branch, _) = result.result.unwrap();
                assert!(branch.settings.surface.is_some());
                assert!(Arc::ptr_eq(&labels, &branch.graph.labels));
                break;
            }
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(2));
        }
        app.document
            .source
            .as_mut()
            .map(|a| Arc::make_mut(a).sha256 = "upstream-mutated".into());
        assert!(
            app.start_reconstruction_generation()
                .unwrap_err()
                .contains("input changed")
        );
    }

    #[test]
    fn small_legacy_region_edit_upgrades_in_one_transaction_and_preserves_imported_exception() {
        let (mut app, ctx, layer) = fixture();
        let mut legacy = (**app.document.reconstruction_state(layer).unwrap()).clone();
        legacy.settings.surface = None;
        legacy.bundle = None;
        let labels = legacy.graph.labels.clone();
        app.document
            .set_reconstruction_state(layer, Some(Arc::new(legacy)))
            .unwrap();
        app.document.sync_reconstruction_alias(Some(layer));
        let before = app.document.clone();
        let revision = app.revision;
        let counts = app.history.counts();
        assert!(
            app.edit_reconstruction(json!({"type":"region","id":99,"name":"Invalid"}))
                .is_err()
        );
        assert_eq!(app.document, before);
        assert_eq!(app.revision, revision);
        assert_eq!(app.history.counts(), counts);
        app.edit_reconstruction(json!({"type":"region","id":1,"name":"Small authored piece"}))
            .unwrap();
        let edited = app.document.reconstruction_state(layer).unwrap();
        assert!(
            edited.settings.surface.is_some(),
            "upgrade and graph edit must be authored together before generation"
        );
        assert!(Arc::ptr_eq(&labels, &edited.graph.labels));
        assert_eq!(app.revision, revision + 1);
        assert_eq!(app.history.counts().0, counts.0 + 1);
        app.dirty_at = None;
        app.rendered_generation = app.worker.latest();
        app.start_reconstruction_generation().unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            app.poll_reconstruction(&ctx);
            if app
                .document
                .reconstruction_state(layer)
                .unwrap()
                .bundle
                .is_some()
            {
                break;
            }
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(
            app.revision,
            revision + 1,
            "derived map acceptance adds no second authored transaction"
        );
        assert_eq!(app.history.counts().0, counts.0 + 1);
        app.undo();
        let restored = app.document.reconstruction_state(layer).unwrap();
        assert!(restored.settings.surface.is_none());
        assert_eq!(
            restored.graph.regions[0].name,
            before.reconstruction_state(layer).unwrap().graph.regions[0].name
        );
        let mut imported = (**restored).clone();
        imported.settings.imported_geometry = true;
        imported.bundle = None;
        imported.stack_hash =
            engine::reconstruction_binding(&app.document, layer, &imported.settings).unwrap();
        app.document
            .set_reconstruction_state(layer, Some(Arc::new(imported)))
            .unwrap();
        app.document.sync_reconstruction_alias(Some(layer));
        app.edit_reconstruction(json!({"type":"region","id":1,"name":"Imported piece"}))
            .unwrap();
        assert!(
            app.document
                .reconstruction_settings(layer)
                .unwrap()
                .imported_geometry
        );
        assert!(
            app.document
                .reconstruction_settings(layer)
                .unwrap()
                .surface
                .is_none()
        );
    }

    #[test]
    fn legacy_accepted_maps_restore_without_upgrading_settings_or_adding_history() {
        let (mut app, ctx, layer) = fixture();
        let mut legacy = (**app.document.reconstruction_state(layer).unwrap()).clone();
        legacy.settings.surface = None;
        legacy.bundle = None;
        let source = engine::decode_asset(&legacy.input).unwrap();
        let maps = r::relief::generate(
            &source,
            &legacy.graph,
            &legacy.settings,
            &[],
            None,
            None,
            &|| false,
        )
        .unwrap();
        legacy.bundle = Some(Arc::new(
            r::export::store(&maps, &r::settings_hash(&legacy)).unwrap(),
        ));
        app.document
            .set_reconstruction_state(layer, Some(Arc::new(legacy)))
            .unwrap();
        app.document.sync_reconstruction_alias(Some(layer));
        let before = app.document.clone();
        let history = app.history.counts();
        let revision = app.revision;
        app.reconstruction_bundle = None;
        app.reconstruction_input_hash = None;
        app.poll_reconstruction(&ctx);
        assert_eq!(app.reconstruction_worker.status().operation, "restore");
        let until = Instant::now() + Duration::from_secs(5);
        while app.reconstruction_bundle.is_none() {
            app.poll_reconstruction(&ctx);
            assert!(Instant::now() < until, "saved map restore timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(app.document, before);
        assert_eq!(app.revision, revision);
        assert_eq!(app.history.counts(), history);
        assert!(
            app.document
                .reconstruction_settings(layer)
                .unwrap()
                .surface
                .is_none()
        );
    }

    #[test]
    fn large_legacy_region_edit_generates_representative_surfaces_without_reassigning_ids() {
        let (mut app, ctx, layer) = fixture();
        let (w, h) = (1025, 1024);
        assert!(w * h > 1_048_576, "exercise the asynchronous edit path");
        let pixels = Pixels::new(w, h, 3, vec![128. / 255.; w * h * 3]).unwrap();
        let input = engine::import_source("Large saved legacy layer", None, &pixels.png().unwrap())
            .unwrap();
        app.document.source = Some(input.clone());
        let mut upstream = app.document.clone();
        upstream.layers.clear();
        upstream.reconstruction = None;
        app.evaluation = Some(engine::evaluate(&upstream, MapKind::Colour, &|| false).unwrap());
        let mut legacy = (**app.document.reconstruction_state(layer).unwrap()).clone();
        legacy.settings.surface = None;
        legacy.bundle = None;
        legacy.input = input.clone();
        legacy.input_hash = r::input_hash(&engine::decode_asset(&input).unwrap());
        legacy.stack_hash =
            engine::reconstruction_binding(&app.document, layer, &legacy.settings).unwrap();
        let mut graph = (*legacy.graph).clone();
        graph.width = w;
        graph.height = h;
        graph.labels = Arc::new(vec![1; w * h]);
        graph.confidence = Arc::new(vec![1.; w * h]);
        r::graph::rebuild(&mut graph).unwrap();
        let labels = graph.labels.clone();
        legacy.graph = Arc::new(graph);
        app.document
            .set_reconstruction_state(layer, Some(Arc::new(legacy)))
            .unwrap();
        app.document.sync_reconstruction_alias(Some(layer));
        let before = app.document.clone();
        let revision = app.revision;
        let history = app.history.counts();
        app.edit_reconstruction(json!({"type":"region", "id":1, "name":"Authored large piece"}))
            .unwrap();
        assert_eq!(app.reconstruction_worker.status().operation, "edit");
        assert_eq!(
            app.document, before,
            "the queued edit does not commit before worker acceptance"
        );
        let until = Instant::now() + Duration::from_secs(45);
        loop {
            app.poll_reconstruction(&ctx);
            if let Some(branch) = app.document.reconstruction_state(layer)
                && branch.graph.regions[0].name == "Authored large piece"
            {
                assert!(
                    branch.settings.surface.is_some(),
                    "large legacy edits must upgrade before generating either draft or full maps"
                );
                assert_eq!(branch.graph.regions[0].id, 1);
                assert_eq!(branch.graph.regions[0].name, "Authored large piece");
                assert!(
                    Arc::ptr_eq(&labels, &branch.graph.labels),
                    "metadata edits preserve the original ID plane"
                );
                let bundle = branch
                    .bundle
                    .as_ref()
                    .expect("accepted edit must include generated maps");
                let height = engine::decode_asset(&bundle.maps["height"]).unwrap();
                assert_eq!((height.width, height.height), (w, h));
                assert!(bundle.metrics.surface.is_some());
                assert_eq!(
                    branch.stack_hash,
                    app.reconstruction_binding(&branch.settings)
                );
                break;
            }
            assert!(Instant::now() < until, "large region edit timed out");
            std::thread::sleep(Duration::from_millis(3));
        }
        assert_eq!(app.history.counts().0, history.0 + 1);
        assert_eq!(app.revision, revision + 1);
        app.document
            .source
            .as_mut()
            .map(|a| Arc::make_mut(a).sha256 = "stale-large-input".into());
        let stale = app.document.clone();
        assert!(
            app.edit_reconstruction(json!({"type":"region", "id":1, "name":"Rejected"}))
                .unwrap_err()
                .contains("older colour input")
        );
        assert_eq!(app.document, stale);
        app.undo();
        let restored = app.document.reconstruction_state(layer).unwrap();
        assert!(restored.settings.surface.is_none());
        assert_eq!(
            restored.graph.regions[0].name,
            before.reconstruction_state(layer).unwrap().graph.regions[0].name
        );
        assert!(Arc::ptr_eq(&labels, &restored.graph.labels));
    }
}
