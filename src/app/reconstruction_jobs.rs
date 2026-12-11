use super::Workbench;
use crate::{
    bridge,
    document::Operation,
    preview::{MapSlot, Material},
    reconstruction::{self as r, ReconstructionSettings, Repair},
};
use eframe::egui;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

fn normalize_authoring_settings(settings: &mut ReconstructionSettings) {
    if !settings.imported_geometry && settings.surface.is_none() {
        settings.surface = Some(Default::default());
    }
}

impl Workbench {
    fn track_reconstruction_job(&mut self, layer: u64) {
        if let Some(previous) = self.reconstruction_job_layer.filter(|id| *id != layer)
            && let Some(status) = self.reconstruction_statuses.get_mut(&previous)
            && status.state == "running"
        {
            status.state = "cancelled".into();
            status.error = Some("Superseded by another Reconstruction layer's job".into());
            self.reconstruction_cancelled.insert(previous);
        }
        self.reconstruction_job_layer = Some(layer);
    }
    pub(super) fn reset_reconstruction_runtime(&mut self) {
        self.clear_surface_preview();
        self.reconstruction_worker.cancel();
        self.reconstruction_job_layer = None;
        self.reconstruction_layer = None;
        self.reconstruction_cancelled.clear();
        self.reconstruction_statuses.clear();
        self.reconstruction_bundle = None;
        self.reconstruction_input_hash = None;
        self.reconstruction_status = Default::default();
        self.reconstruction_ui = Default::default();
        self.reconstruction_ui.export_flip = self.settings().normal_flip_y;
        self.reconstruction_ui.export_gutter = self.settings().export_gutter;
    }
    pub(super) fn reconstruction_binding(&self, settings: &ReconstructionSettings) -> String {
        self.reconstruction_layer
            .and_then(|id| {
                crate::engine::reconstruction_binding(&self.session.document, id, settings).ok()
            })
            .unwrap_or_default()
    }
    pub(super) fn reconstruction_layer_input(&self) -> Option<Arc<crate::pixels::Pixels>> {
        self.reconstruction_layer
            .and_then(|id| self.reconstruction_input_for(id))
    }
    pub(super) fn reconstruction_input_for(&self, id: u64) -> Option<Arc<crate::pixels::Pixels>> {
        let i = self
            .session
            .document
            .layers
            .iter()
            .position(|l| l.id == id)?;
        let e = self.evaluation.as_ref()?;
        if i == 0 {
            Some(e.source.clone())
        } else {
            e.stage(self.session.document.layers[i - 1].id)
        }
    }
    pub fn select_reconstruction_layer(&mut self, id: u64) -> Result<(), String> {
        if self.session.document.reconstruction_settings(id).is_none() {
            return Err("Not a Reconstruction layer".into());
        }
        if self.reconstruction_layer != Some(id) {
            self.clear_surface_preview();
            self.reconstruction_bundle = None;
            self.reconstruction_input_hash = None;
            self.reconstruction_status = Default::default();
        }
        self.reconstruction_layer = Some(id);
        self.session.document.sync_reconstruction_alias(Some(id));
        self.selected = Some(id);
        self.workspace.inspector = 0;
        self.workspace.target = super::workspace::Target::Layer;
        self.selected_output = true;
        self.refresh_texture = true;
        Ok(())
    }
    pub fn add_reconstruction_layer(
        &mut self,
        mut settings: ReconstructionSettings,
    ) -> Result<u64, String> {
        normalize_authoring_settings(&mut settings);
        r::validate_settings(&settings)?;
        let before = self.session.document.clone();
        let above = self
            .selected
            .and_then(|id| self.session.document.layers.iter().position(|l| l.id == id));
        let name = "Reconstruction";
        let id = self.session.document.add(
            name,
            Operation::Reconstruction {
                settings,
                state: None,
                sources: Material::default(),
            },
        )?;
        if let Some(i) = above {
            self.session.document.move_layer(id, i + 1)?;
        }
        self.changed(before);
        self.select_reconstruction_layer(id)?;
        Ok(id)
    }
    fn ensure_reconstruction_layer(
        &mut self,
        settings: ReconstructionSettings,
    ) -> Result<u64, String> {
        if let Some(id) = self
            .selected
            .filter(|id| self.session.document.reconstruction_settings(*id).is_some())
            .or(self
                .reconstruction_layer
                .filter(|id| self.session.document.reconstruction_settings(*id).is_some()))
        {
            self.select_reconstruction_layer(id)?;
            Ok(id)
        } else {
            self.add_reconstruction_layer(settings)
        }
    }
    fn upstream_material_ready(&self, id: u64) -> bool {
        let Some(i) = self.session.document.layers.iter().position(|l| l.id == id) else {
            return false;
        };
        self.evaluation.as_ref().is_some_and(|e| {
            !e.reconstruction_issues.iter().any(|(other, _)| {
                self.session.document.layers[..i]
                    .iter()
                    .any(|l| l.id == *other)
            })
        })
    }
    fn reconstruction_cache_key(&self) -> Option<String> {
        self.reconstruction_layer
            .and_then(|id| {
                self.session
                    .document
                    .reconstruction_state(id)
                    .map(|b| (id, b))
            })
            .map(|(id, b)| {
                format!(
                    "{}:{}:{:p}",
                    id,
                    self.reconstruction_binding(&b.settings),
                    Arc::as_ptr(b)
                )
            })
    }
    pub fn start_reconstruction_analysis(
        &mut self,
        mut settings: ReconstructionSettings,
    ) -> Result<u64, String> {
        normalize_authoring_settings(&mut settings);
        r::validate_settings(&settings)?;
        if !self.render_ready() {
            return Err("Wait for the colour stack before analyzing".into());
        }
        let layer = self.ensure_reconstruction_layer(settings.clone())?;
        self.start_reconstruction_analysis_for(layer, settings)
    }
    fn start_reconstruction_analysis_for(
        &mut self,
        layer: u64,
        mut settings: ReconstructionSettings,
    ) -> Result<u64, String> {
        normalize_authoring_settings(&mut settings);
        self.clear_surface_preview();
        if !self.upstream_material_ready(layer) {
            return Err("Wait for upstream Reconstruction layers".into());
        }
        let source = self
            .reconstruction_input_for(layer)
            .ok_or("Wait for the layer input")?;
        let before = self.session.document.clone();
        let pending = self.session.document.reconstruction_state(layer).is_none();
        if pending {
            self.session
                .document
                .set_reconstruction_settings(layer, settings.clone())?;
        }
        if pending
            && settings.imported_geometry
            && self
                .session
                .document
                .reconstruction_sources(layer)
                .is_some_and(|m| m.maps.is_empty())
        {
            let mut sources = Material::default();
            for slot in [MapSlot::Height, MapSlot::Normal] {
                if let Some(a) = self.session.document.material.maps.get(&slot) {
                    sources.maps.insert(slot, a.clone());
                }
            }
            self.session
                .document
                .set_reconstruction_sources(layer, sources)?;
        }
        self.changed(before);
        let binding =
            crate::engine::reconstruction_binding(&self.session.document, layer, &settings)?;
        let (h, n) = if settings.imported_geometry {
            (
                self.session
                    .document
                    .reconstruction_sources(layer)
                    .and_then(|m| m.maps.get(&MapSlot::Height))
                    .cloned(),
                self.session
                    .document
                    .reconstruction_sources(layer)
                    .and_then(|m| m.maps.get(&MapSlot::Normal))
                    .cloned(),
            )
        } else {
            (None, None)
        };
        let id = self.reconstruction_worker.analyze_with_maps(
            source,
            settings,
            self.session.revision,
            binding,
            h,
            n,
        )?;
        self.track_reconstruction_job(layer);
        self.reconstruction_cancelled.remove(&layer);
        self.reconstruction_statuses
            .insert(layer, self.reconstruction_worker.status());
        if self.reconstruction_layer == Some(layer) {
            self.reconstruction_status = self.reconstruction_worker.status();
        }
        Ok(id)
    }
    pub fn start_reconstruction_generation(&mut self) -> Result<u64, String> {
        if !self.render_ready() {
            return Err("Wait for the colour stack before generating".into());
        }
        let layer = self
            .reconstruction_layer
            .ok_or("Select a Reconstruction layer")?;
        self.start_reconstruction_generation_for(layer, false)
    }
    fn start_reconstruction_generation_for(
        &mut self,
        layer: u64,
        restore: bool,
    ) -> Result<u64, String> {
        self.clear_surface_preview();
        if !self.upstream_material_ready(layer) {
            return Err("Wait for upstream Reconstruction layers".into());
        }
        let branch = self
            .session
            .document
            .reconstruction_state(layer)
            .cloned()
            .ok_or("Analyze pattern regions first")?;
        let branch = if !restore
            && !branch.settings.imported_geometry
            && branch.settings.surface.is_none()
        {
            let mut upgraded = (*branch).clone();
            normalize_authoring_settings(&mut upgraded.settings);
            upgraded.bundle = None;
            Arc::new(upgraded)
        } else {
            branch
        };
        if branch.stack_hash
            != crate::engine::reconstruction_binding(
                &self.session.document,
                layer,
                &branch.settings,
            )?
        {
            return Err("Colour input changed; analyze a new candidate before generating".into());
        }
        let (h, n) = if branch.settings.imported_geometry {
            (
                self.session
                    .document
                    .reconstruction_sources(layer)
                    .and_then(|m| m.maps.get(&MapSlot::Height))
                    .cloned(),
                self.session
                    .document
                    .reconstruction_sources(layer)
                    .and_then(|m| m.maps.get(&MapSlot::Normal))
                    .cloned(),
            )
        } else {
            (None, None)
        };
        let source = self
            .reconstruction_input_for(layer)
            .ok_or("Wait for the layer input")?;
        let id = if restore {
            self.reconstruction_worker
                .restore(source, (*branch).clone(), self.session.revision)?
        } else {
            self.reconstruction_worker.generate(
                source,
                (*branch).clone(),
                self.session.revision,
                h,
                n,
            )?
        };
        self.track_reconstruction_job(layer);
        self.reconstruction_cancelled.remove(&layer);
        if branch.bundle.is_none() && self.reconstruction_layer == Some(layer) {
            self.reconstruction_bundle = None;
        }
        self.reconstruction_statuses
            .insert(layer, self.reconstruction_worker.status());
        if self.reconstruction_layer == Some(layer) {
            self.reconstruction_status = self.reconstruction_worker.status();
        }
        self.reconstruction_input_hash = self.reconstruction_cache_key();
        Ok(id)
    }
    pub fn cancel_reconstruction(&mut self) {
        if let Some(id) = self.reconstruction_layer {
            self.reconstruction_cancelled.insert(id);
            if self.reconstruction_job_layer == Some(id) {
                self.reconstruction_worker.cancel();
            }
        }
        self.reconstruction_status.state = "cancelled".into();
        if let Some(layer) = self.reconstruction_layer {
            self.reconstruction_statuses
                .insert(layer, self.reconstruction_status.clone());
        }
        self.reconstruction_input_hash = None;
    }
    pub fn edit_reconstruction(&mut self, action: Value) -> Result<(), String> {
        let layer = self
            .reconstruction_layer
            .ok_or("Select a Reconstruction layer")?;
        let branch = self
            .session
            .document
            .reconstruction
            .as_ref()
            .ok_or("Analyze pattern regions first")?;
        if branch.stack_hash != self.reconstruction_binding(&branch.settings) {
            return Err("The pattern graph belongs to an older colour input".into());
        }
        if self.reconstruction_worker.status().state == "running"
            && self.reconstruction_worker.status().operation == "edit"
        {
            return Err("Wait for the current region edit, or cancel it first".into());
        }
        // Editing an older procedural layer authors the current surface settings
        // with the graph edit, so derived generation adds no second undo step.
        let mut edited = (**branch).clone();
        normalize_authoring_settings(&mut edited.settings);
        edited.bundle = None;
        if branch.graph.width * branch.graph.height > 1_048_576 {
            let (h, n) = if branch.settings.imported_geometry {
                (
                    self.session
                        .document
                        .reconstruction_sources(layer)
                        .and_then(|m| m.maps.get(&MapSlot::Height))
                        .cloned(),
                    self.session
                        .document
                        .reconstruction_sources(layer)
                        .and_then(|m| m.maps.get(&MapSlot::Normal))
                        .cloned(),
                )
            } else {
                (None, None)
            };
            self.reconstruction_worker.edit(
                self.reconstruction_input_for(layer)
                    .ok_or("Wait for the layer input")?,
                edited,
                action,
                self.session.revision,
                h,
                n,
            )?;
            self.track_reconstruction_job(layer);
            self.reconstruction_cancelled.remove(&layer);
            self.reconstruction_statuses
                .insert(layer, self.reconstruction_worker.status());
            if self.reconstruction_layer == Some(layer) {
                self.reconstruction_status = self.reconstruction_worker.status();
            }
            return Ok(());
        }
        let graph = r::graph::edit_repaired(&branch.graph, &branch.repairs, &action, &|| false)?;
        let previous = self.session.document.clone();
        let mut branch = edited;
        branch.graph = Arc::new(graph);
        branch.bundle = None;
        self.session
            .document
            .set_reconstruction_state(layer, Some(Arc::new(branch)))?;
        self.reconstruction_changed(previous);
        Ok(())
    }
    pub fn update_reconstruction_settings(
        &mut self,
        mut settings: ReconstructionSettings,
    ) -> Result<(), String> {
        normalize_authoring_settings(&mut settings);
        r::validate_settings(&settings)?;
        let layer = self
            .reconstruction_layer
            .ok_or("Select a Reconstruction layer")?;
        if self.session.document.reconstruction_state(layer).is_none() {
            let before = self.session.document.clone();
            self.session
                .document
                .set_reconstruction_settings(layer, settings)?;
            self.reconstruction_changed(before);
            return Ok(());
        }
        let branch = self
            .session
            .document
            .reconstruction
            .as_ref()
            .ok_or("Analyze pattern regions first")?;
        if settings.analysis != branch.settings.analysis {
            return Err(
                "Pattern analysis settings changed; use Analyze to create a new pattern candidate"
                    .into(),
            );
        }
        if branch.stack_hash != self.reconstruction_binding(&branch.settings) {
            return Err("Colour or imported input changed; analyze a new candidate".into());
        }
        let previous = self.session.document.clone();
        let mut branch = (**branch).clone();
        if settings.imported_geometry
            && self
                .session
                .document
                .reconstruction_sources(layer)
                .is_some_and(|m| m.maps.is_empty())
        {
            let mut sources = Material::default();
            for slot in [MapSlot::Height, MapSlot::Normal] {
                if let Some(a) = self.session.document.material.maps.get(&slot) {
                    sources.maps.insert(slot, a.clone());
                }
            }
            self.session
                .document
                .set_reconstruction_sources(layer, sources)?;
        }
        branch.stack_hash = self.reconstruction_binding(&settings);
        branch.settings = settings;
        branch.bundle = None;
        self.session
            .document
            .set_reconstruction_state(layer, Some(Arc::new(branch)))?;
        self.reconstruction_changed(previous);
        Ok(())
    }
    pub fn add_reconstruction_repair(&mut self, repair: Repair) -> Result<(), String> {
        let layer = self
            .reconstruction_layer
            .ok_or("Select a Reconstruction layer")?;
        let branch = self
            .session
            .document
            .reconstruction
            .as_ref()
            .ok_or("Analyze pattern regions first")?;
        let [x, y, rr, b] = repair.rect;
        if x >= rr
            || y >= b
            || rr as usize > branch.graph.width
            || b as usize > branch.graph.height
            || branch.repairs.len() >= 128
        {
            return Err("Repair bounds are invalid or repair limit reached".into());
        }
        if let Some(id) = repair.region
            && !branch.graph.regions.iter().any(|r| r.id == id && !r.locked)
        {
            return Err("Repair region is missing or locked".into());
        }
        let previous = self.session.document.clone();
        let mut branch = (**branch).clone();
        branch.repairs.push(repair);
        branch.bundle = None;
        self.session
            .document
            .set_reconstruction_state(layer, Some(Arc::new(branch)))?;
        self.reconstruction_changed(previous);
        Ok(())
    }
    fn reconstruction_changed(&mut self, previous: crate::document::Document) {
        if self.reconstruction_job_layer == self.reconstruction_layer {
            self.reconstruction_worker.cancel();
        }
        if let Some(id) = self.reconstruction_layer {
            self.reconstruction_cancelled.remove(&id);
            self.session.document.sync_reconstruction_alias(Some(id));
        }
        self.reconstruction_bundle = None;
        self.reconstruction_input_hash = None;
        self.reconstruction_status.state = "idle".into();
        self.changed(previous);
    }
    pub(super) fn import_reconstruction_map(
        &mut self,
        slot: MapSlot,
        path: PathBuf,
    ) -> Result<(), String> {
        if !matches!(slot, MapSlot::Height | MapSlot::Normal) {
            return Err("Use a height or normal map".into());
        }
        let layer = self
            .reconstruction_layer
            .ok_or("Select a Reconstruction layer")?;
        let p = crate::pixels::Pixels::decode(&std::fs::read(&path).map_err(|e| e.to_string())?)?;
        let input = self
            .reconstruction_input_for(layer)
            .ok_or("Wait for the layer input")?;
        if (p.width, p.height) != (input.width, input.height) {
            return Err("Map dimensions must match this layer's input".into());
        }
        let asset = crate::engine::import_source(
            path.file_name().and_then(|s| s.to_str()).unwrap_or("map"),
            None,
            &p.png()?,
        )?;
        let before = self.session.document.clone();
        let mut maps = self
            .session
            .document
            .reconstruction_sources(layer)
            .cloned()
            .unwrap_or_default();
        maps.maps.insert(slot, asset);
        self.session
            .document
            .set_reconstruction_sources(layer, maps)?;
        self.reconstruction_changed(before);
        Ok(())
    }
    pub(super) fn remove_reconstruction_map(&mut self, slot: MapSlot) -> Result<(), String> {
        let layer = self
            .reconstruction_layer
            .ok_or("Select a Reconstruction layer")?;
        let before = self.session.document.clone();
        let mut maps = self
            .session
            .document
            .reconstruction_sources(layer)
            .cloned()
            .unwrap_or_default();
        maps.maps.remove(&slot);
        self.session
            .document
            .set_reconstruction_sources(layer, maps)?;
        self.reconstruction_changed(before);
        Ok(())
    }
    fn status_for(&self, layer: u64) -> r::runtime::ReconstructionStatus {
        let worker = self.reconstruction_worker.status();
        let mut status = if self.reconstruction_job_layer == Some(layer) {
            worker
        } else {
            self.reconstruction_statuses
                .get(&layer)
                .cloned()
                .unwrap_or_default()
        };
        if status.state == "running" {
            return status;
        }
        if self.reconstruction_cancelled.contains(&layer) {
            if status.state != "error" {
                status.state = "cancelled".into();
            }
            return status;
        }
        if let Some(b) = self.session.document.reconstruction_state(layer) {
            if crate::engine::reconstruction_binding(&self.session.document, layer, &b.settings)
                .ok()
                .as_deref()
                != Some(&b.stack_hash)
            {
                status.state = "stale".into();
                status.stage = "Layer input changed; analyze a new candidate".into();
            } else if b.bundle.is_some() {
                status.state = "complete".into();
            } else {
                status.state = "idle".into();
            }
        } else {
            status.state = "idle".into();
        }
        status
    }
    pub fn poll_reconstruction(&mut self, ctx: &egui::Context) {
        if let Some(layer) = self.reconstruction_job_layer {
            self.reconstruction_statuses
                .insert(layer, self.reconstruction_worker.status());
        }
        let active = self
            .selected
            .filter(|id| self.session.document.reconstruction_settings(*id).is_some())
            .or(self
                .reconstruction_layer
                .filter(|id| self.session.document.reconstruction_settings(*id).is_some()))
            .or_else(|| self.session.document.reconstruction_ids().last().copied());
        if self.reconstruction_layer != active {
            self.reconstruction_layer = active;
            self.reconstruction_bundle = None;
            self.reconstruction_input_hash = None;
        }
        self.session.document.sync_reconstruction_alias(active);
        if let Some(result) = self.reconstruction_worker.poll() {
            if let Some(layer) = self.reconstruction_job_layer {
                let valid = result.source_revision == self.session.revision
                    && self
                        .session
                        .document
                        .reconstruction_settings(layer)
                        .is_some();
                match result.result {
                    Ok((branch, bundle))
                        if valid
                            && crate::engine::reconstruction_binding(
                                &self.session.document,
                                layer,
                                &branch.settings,
                            )
                            .ok()
                            .as_deref()
                                == Some(&branch.stack_hash) =>
                    {
                        self.clear_surface_preview();
                        if result.preview {
                            if active == Some(layer) {
                                self.show_reconstruction_preview(Arc::new(branch), bundle);
                            }
                            ctx.request_repaint_after(std::time::Duration::from_millis(25));
                            return;
                        }
                        let derived = self
                            .session
                            .document
                            .reconstruction_state(layer)
                            .is_some_and(|old| {
                                let mut a = (**old).clone();
                                let mut b = branch.clone();
                                a.bundle = None;
                                b.bundle = None;
                                a == b
                            });
                        let before = self.session.document.clone();
                        if self
                            .session
                            .document
                            .accept_reconstruction_state(layer, Arc::new(branch))
                            .is_ok()
                        {
                            if derived {
                                if before != self.session.document {
                                    self.dirty_at = Some(std::time::Instant::now());
                                    self.refresh_texture = true;
                                }
                            } else {
                                self.changed(before);
                            }
                            self.session.document.sync_reconstruction_alias(active);
                            if active == Some(layer) {
                                self.reconstruction_bundle = Some(bundle);
                                self.reconstruction_input_hash = self.reconstruction_cache_key();
                                self.reconstruction_status = self.reconstruction_worker.status();
                            }
                        }
                    }
                    Err(error) if valid => {
                        self.reconstruction_cancelled.insert(layer);
                        self.workspace.notice = error.clone();
                        if active == Some(layer) {
                            self.reconstruction_status = self.reconstruction_worker.status();
                            self.reconstruction_status.error = Some(error);
                        }
                    }
                    _ => {
                        if active == Some(layer) {
                            self.reconstruction_bundle = None;
                            self.reconstruction_status.state = "stale".into();
                        }
                    }
                }
            }
        }
        let worker = self.reconstruction_worker.status();
        if worker.state == "running" {
            if worker.source_revision != self.session.revision
                || self.reconstruction_job_layer.is_none_or(|id| {
                    !self
                        .session
                        .document
                        .layers
                        .iter()
                        .any(|l| l.id == id && l.enabled)
                })
            {
                self.reconstruction_worker.cancel();
            } else {
                if self.reconstruction_job_layer == active {
                    self.reconstruction_status = worker;
                }
                ctx.request_repaint_after(std::time::Duration::from_millis(25));
                return;
            }
        }
        if let Some(layer) = active {
            self.reconstruction_status = self.status_for(layer);
            if self.reconstruction_status.state == "stale" {
                self.reconstruction_bundle = None;
            }
            let enabled = self
                .session
                .document
                .layers
                .iter()
                .any(|l| l.id == layer && l.enabled);
            if self.render_ready()
                && enabled
                && self.reconstruction_status.state == "complete"
                && self.reconstruction_input_hash != self.reconstruction_cache_key()
            {
                match self.start_reconstruction_generation_for(layer, true) {
                    Ok(_) => {
                        ctx.request_repaint();
                        return;
                    }
                    Err(e) => {
                        self.reconstruction_cancelled.insert(layer);
                        self.workspace.notice = e;
                    }
                }
            }
        } else {
            self.reconstruction_bundle = None;
        }
        if !self.render_ready() {
            return;
        }
        // Analyze new nodes in stack order. Edited stale IDs require an explicit Analyze.
        for layer in self.session.document.reconstruction_ids() {
            if !self
                .session
                .document
                .layers
                .iter()
                .any(|l| l.id == layer && l.enabled)
                || self.reconstruction_cancelled.contains(&layer)
            {
                continue;
            }
            if !self.upstream_material_ready(layer) {
                break;
            }
            let pending = self.session.document.reconstruction_state(layer).is_none();
            let generate = self
                .session
                .document
                .reconstruction_state(layer)
                .is_some_and(|b| {
                    b.bundle.is_none()
                        && crate::engine::reconstruction_binding(
                            &self.session.document,
                            layer,
                            &b.settings,
                        )
                        .ok()
                        .as_deref()
                            == Some(&b.stack_hash)
                });
            if pending || generate {
                let result = if pending {
                    self.start_reconstruction_analysis_for(
                        layer,
                        self.session
                            .document
                            .reconstruction_settings(layer)
                            .unwrap()
                            .clone(),
                    )
                } else {
                    self.start_reconstruction_generation_for(layer, false)
                };
                if let Err(e) = result {
                    self.reconstruction_cancelled.insert(layer);
                    self.workspace.notice = e;
                }
                ctx.request_repaint();
                break;
            }
        }
    }
    fn requested_reconstruction_layer(&self, params: &Value) -> Result<Option<u64>, String> {
        if let Some(value) = params.get("layer_id") {
            let id = value.as_u64().ok_or("Invalid layer_id")?;
            if self.session.document.reconstruction_settings(id).is_none() {
                return Err("Unknown Reconstruction layer".into());
            }
            Ok(Some(id))
        } else {
            Ok(self.reconstruction_layer)
        }
    }
    pub fn reconstruction_summary(&self) -> Value {
        self.reconstruction_summary_for(self.reconstruction_layer)
    }
    fn reconstruction_summary_for(&self, id: Option<u64>) -> Value {
        let Some(layer) = id else {
            return json!({"status":self.reconstruction_status,"available":false,"layer_id":null});
        };
        let status = self.status_for(layer);
        let enabled = self
            .session
            .document
            .layers
            .iter()
            .any(|l| l.id == layer && l.enabled);
        let sources = self
            .session
            .document
            .reconstruction_sources(layer)
            .map(|m| {
                m.maps
                    .iter()
                    .map(|(slot, a)| json!({"slot":slot,"name":a.name,"sha256":a.sha256}))
                    .collect::<Vec<_>>()
            });
        let Some(branch) = self.session.document.reconstruction_state(layer) else {
            return json!({"status":status,"available":false,"layer_id":layer,"enabled":enabled,"settings":self.session.document.reconstruction_settings(layer),"sources":sources});
        };
        json!({"status":status,"available":true,"layer_id":layer,"enabled":enabled,"stale":branch.stack_hash!=crate::engine::reconstruction_binding(&self.session.document,layer,&branch.settings).unwrap_or_default(),"input_hash":branch.input_hash,"size":[branch.graph.width,branch.graph.height],"family":branch.graph.family,"evidence":branch.graph.evidence,"region_count":branch.graph.regions.len(),"regions":branch.graph.regions.iter().take(128).collect::<Vec<_>>(),"groups":branch.graph.groups,"overlaps":branch.graph.overlaps,"settings":branch.settings,"repairs":branch.repairs,"sources":sources,"saved_results":branch.bundle.is_some(),"metrics":branch.bundle.as_ref().map(|b|&b.metrics),"regions_truncated":branch.graph.regions.len()>128})
    }
    pub fn export_reconstruction(
        &mut self,
        path: PathBuf,
        flip_y: bool,
        gutter: usize,
    ) -> Result<u64, String> {
        if !self.render_ready() {
            return Err("Wait for the current material stack".into());
        }
        let e = self.evaluation.as_ref().unwrap();
        if !e.reconstruction_issues.is_empty() {
            return Err(
                "Reconstruction is stale or unfinished; analyze or bypass the affected layer"
                    .into(),
            );
        }
        let layer = e
            .material_layer
            .ok_or("No enabled reconstructed material")?;
        let mut branch = (**self
            .session
            .document
            .reconstruction_state(layer)
            .ok_or("No reconstructed material")?)
        .clone();
        if let Some(settings) = &e.material_settings {
            branch.settings = settings.clone();
        }
        let bundle = e.material.clone().ok_or("Material maps are not ready")?;
        let remembered = path.clone();
        let job = self.session.jobs.submit(
            self.session.revision,
            path.to_string_lossy().into(),
            move || r::export::export_bundle(&path, &branch, &bundle, flip_y, gutter, &|| false),
        )?;
        self.last_job = Some(job);
        self.remember_export(&remembered);
        Ok(job)
    }
    pub(super) fn reconstruction_read_api(
        &self,
        method: &str,
        params: &Value,
    ) -> Option<Result<Value, String>> {
        if !matches!(
            method,
            "reconstruction.get" | "reconstruction.status" | "reconstruction.regions"
        ) {
            return None;
        }
        Some((|| {
            let id = self.requested_reconstruction_layer(params)?;
            match method {
                "reconstruction.get" => Ok(self.reconstruction_summary_for(id)),
                "reconstruction.status" => Ok(
                    json!({"status":id.map(|id|self.status_for(id)).unwrap_or_default(),"revision":self.session.revision,"layer_id":id,"stack_ready":self.render_ready()&&self.evaluation.as_ref().is_some_and(|e|e.reconstruction_issues.is_empty())}),
                ),
                _ => {
                    let branch = id
                        .and_then(|id| self.session.document.reconstruction_state(id))
                        .ok_or("Analyze regions first")?;
                    let offset = params["offset"].as_u64().unwrap_or(0) as usize;
                    let limit = params["limit"].as_u64().unwrap_or(128).min(256) as usize;
                    Ok(
                        json!({"layer_id":id,"regions":branch.graph.regions.iter().skip(offset).take(limit).collect::<Vec<_>>(),"total":branch.graph.regions.len()}),
                    )
                }
            }
        })())
    }
    pub(super) fn reconstruction_mutation_api(
        &mut self,
        method: &str,
        params: &Value,
        root: &Path,
    ) -> Result<Value, String> {
        if params.get("layer_id").is_some() {
            if let Some(id) = self.requested_reconstruction_layer(params)? {
                self.select_reconstruction_layer(id)?;
            }
        }
        match method {
            "reconstruction.select" => {
                let id = params["layer_id"].as_u64().ok_or("Missing layer_id")?;
                self.select_reconstruction_layer(id)?;
                Ok(json!({"revision":self.session.revision,"layer_id":id}))
            }
            "reconstruction.analyze" => {
                let settings = params
                    .get("settings")
                    .cloned()
                    .map(serde_json::from_value)
                    .transpose()
                    .map_err(|e| e.to_string())?
                    .or_else(|| {
                        self.reconstruction_layer.and_then(|id| {
                            self.session.document.reconstruction_settings(id).cloned()
                        })
                    })
                    .unwrap_or_default();
                let id = self.start_reconstruction_analysis(settings)?;
                Ok(
                    json!({"job_id":id,"revision":self.session.revision,"layer_id":self.reconstruction_layer}),
                )
            }
            "reconstruction.generate" => {
                let id = self.start_reconstruction_generation()?;
                Ok(
                    json!({"job_id":id,"revision":self.session.revision,"layer_id":self.reconstruction_layer}),
                )
            }
            "reconstruction.cancel" => {
                self.cancel_reconstruction();
                Ok(json!({"revision":self.session.revision}))
            }
            "reconstruction.edit" => {
                self.edit_reconstruction(params["action"].clone())?;
                Ok(
                    json!({"revision":self.session.revision,"pending_job":if self.reconstruction_status.state=="running"{Some(self.reconstruction_status.id)}else{None}}),
                )
            }
            "reconstruction.settings" => {
                let settings = serde_json::from_value(params["settings"].clone())
                    .map_err(|e| e.to_string())?;
                self.update_reconstruction_settings(settings)?;
                Ok(json!({"revision":self.session.revision}))
            }
            "reconstruction.repair" => {
                let repair =
                    serde_json::from_value(params["repair"].clone()).map_err(|e| e.to_string())?;
                self.add_reconstruction_repair(repair)?;
                Ok(json!({"revision":self.session.revision}))
            }
            "reconstruction.enable" => {
                let enabled = params["enabled"].as_bool().ok_or("Missing enabled")?;
                let id = self
                    .reconstruction_layer
                    .ok_or("Select a Reconstruction layer")?;
                let before = self.session.document.clone();
                self.session
                    .document
                    .layers
                    .iter_mut()
                    .find(|l| l.id == id)
                    .ok_or("Unknown layer")?
                    .enabled = enabled;
                self.reconstruction_changed(before);
                Ok(json!({"revision":self.session.revision}))
            }
            "reconstruction.import" => {
                let slot =
                    serde_json::from_value(params["slot"].clone()).map_err(|e| e.to_string())?;
                let path = bridge::resolve_path(
                    root,
                    params["path"].as_str().ok_or("Missing path")?,
                    true,
                )?;
                self.import_reconstruction_map(slot, path)?;
                Ok(json!({"revision":self.session.revision}))
            }
            "reconstruction.remove_map" => {
                let slot =
                    serde_json::from_value(params["slot"].clone()).map_err(|e| e.to_string())?;
                self.remove_reconstruction_map(slot)?;
                Ok(json!({"revision":self.session.revision}))
            }
            "reconstruction.export" => {
                let path = bridge::resolve_path(
                    root,
                    params["path"].as_str().ok_or("Missing output directory")?,
                    false,
                )?;
                let id = self.export_reconstruction(
                    path,
                    params["flip_y"].as_bool().unwrap_or(false),
                    params["gutter"].as_u64().unwrap_or(0) as usize,
                )?;
                Ok(json!({"job_id":id,"revision":self.session.revision}))
            }
            _ => Err(format!("Unknown reconstruction method {method}")),
        }
    }
}
