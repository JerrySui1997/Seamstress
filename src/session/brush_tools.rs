//! Transient next-stroke settings. Authored strokes retain their own snapshots.
use super::EditorSession;
use crate::asset::{
    BrushSizing, MaterialOperation, StrokePath,
    brush_presets::{BrushAlignmentMode, BrushFootprint, BrushToolSettings},
    mesh::MeshAsset,
};
use serde::Serialize;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct BrushToolBinding {
    pub document_epoch: u64,
    pub texture_set_id: u64,
    pub layer_id: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct BrushToolSnapshot {
    #[serde(flatten)]
    pub binding: BrushToolBinding,
    pub tool_generation: u64,
    pub settings: BrushToolSettings,
    pub projector: crate::asset::projector::ProjectorSettings,
    pub sampling: crate::asset::sampling::SamplingSettings,
    pub quick_mask: crate::asset::protection::QuickMaskSettings,
    pub ready: bool,
    pub unavailable_inputs: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct RadiusMemory {
    projector: crate::asset::projector::ProjectorSettings,
    sampling: crate::asset::sampling::SamplingSettings,
    quick_mask: crate::asset::protection::QuickMaskSettings,
    legacy: Option<f32>,
    object: Option<f32>,
    viewport: Option<f32>,
    texture: Option<f32>,
}
impl RadiusMemory {
    pub(super) fn record(&mut self, settings: &BrushToolSettings) {
        match settings.footprint {
            BrushFootprint::Legacy => self.legacy = Some(settings.brush.radius),
            BrushFootprint::Mesh {
                sizing: BrushSizing::Object,
                ..
            } => self.object = Some(settings.brush.radius),
            BrushFootprint::Mesh {
                sizing: BrushSizing::Viewport,
                ..
            } => self.viewport = Some(settings.brush.radius),
            BrushFootprint::Mesh {
                sizing: BrushSizing::Texture,
                ..
            } => self.texture = Some(settings.brush.radius),
        }
    }
}

#[derive(Default)]
pub(super) struct BrushTools {
    mesh: Option<Arc<MeshAsset>>,
    epoch: u64,
    pub(super) generation: u64,
    pub(super) entries: BTreeMap<(u64, u64), (u64, BrushToolSettings, RadiusMemory)>,
}

#[derive(Clone, Debug, Default)]
pub struct BrushInputReservation {
    pub target: Option<(u64, u64)>,
    pub retiring: bool,
    pub document_epoch: u64,
    pub phase: &'static str,
    pub origin: &'static str,
    pub request_id: Option<u64>,
}

impl EditorSession {
    pub fn brush_document_epoch(&self) -> u64 {
        self.brush_tools.epoch
    }
    pub(crate) fn check_brush_epoch_capacity(&self) -> Result<(), String> {
        self.brush_tools
            .epoch
            .checked_add(1)
            .map(|_| ())
            .ok_or("Brush document epoch limit reached".into())
    }
    pub fn publish_brush_input(&mut self, reservations: Vec<BrushInputReservation>) {
        self.brush_input = reservations;
    }
    pub fn set_brush_selection_epoch(&mut self, epoch: u64) {
        self.brush_selection_epoch = epoch;
    }
    pub fn check_brush_input(&self, set: u64, layer: u64) -> Result<(), String> {
        if let Some((reserved_set, reserved_layer, retiring)) =
            self.stabilized_paint.reserved_target()
            && reserved_set == set
            && reserved_layer == layer
        {
            return Err(if retiring {
                "Wait for cancelled strokes to finish"
            } else {
                "Finish or cancel the prepared stroke before applying a preset"
            }
            .into());
        }
        if let Some(input) = self
            .brush_input
            .iter()
            .find(|r| r.target.is_none_or(|t| t == (set, layer)))
        {
            return Err(if input.retiring {
                "Wait for cancelled strokes to finish"
            } else {
                "Finish or cancel the current gesture before applying a preset"
            }
            .into());
        }
        Ok(())
    }
    /// Reconcile history and direct native replacement without relying on IDs/hashes.
    pub fn reconcile_brush_tools(&mut self) -> Result<(), String> {
        let mesh = self.document.asset.as_ref().map(|p| p.mesh.clone());
        let same = match (&mesh, &self.brush_tools.mesh) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.reset_brush_tools()?;
        }
        if let Some(project) = &self.document.asset {
            self.brush_tools.entries.retain(|(set, layer), _| {
                project
                    .texture_sets
                    .iter()
                    .find(|s| s.id == *set)
                    .is_some_and(|s| {
                        s.layers.iter().any(|l| {
                            l.id == *layer && matches!(l.operation, MaterialOperation::Paint { .. })
                        })
                    })
            });
        }
        Ok(())
    }

    pub fn reset_brush_tools(&mut self) -> Result<(), String> {
        let epoch = self
            .brush_tools
            .epoch
            .checked_add(1)
            .ok_or("Brush document epoch limit reached")?;
        self.brush_tools.epoch = epoch;
        self.brush_tools.mesh = self.document.asset.as_ref().map(|p| p.mesh.clone());
        self.brush_tools.entries.clear();
        Ok(())
    }

    pub fn brush_tool_snapshot(
        &mut self,
        texture_set_id: u64,
        layer_id: u64,
    ) -> Result<BrushToolSnapshot, String> {
        self.reconcile_brush_tools()?;
        let project = self.document.asset.as_ref().ok_or("Import a mesh first")?;
        let layer = project
            .texture_sets
            .iter()
            .find(|s| s.id == texture_set_id)
            .and_then(|s| s.layers.iter().find(|l| l.id == layer_id))
            .ok_or("Paint target is unavailable")?;
        let MaterialOperation::Paint { strokes, .. } = &layer.operation else {
            return Err("Select a Paint layer".into());
        };
        if !self
            .brush_tools
            .entries
            .contains_key(&(texture_set_id, layer_id))
        {
            let explicit = match strokes.last().map(|stroke| &stroke.path) {
                Some(StrokePath::SurfaceBrushFrame(path)) => Some((&path.alignment, path.sizing)),
                Some(StrokePath::SurfaceStabilized(path)) => match &path.footprint {
                    crate::asset::stabilization::StabilizedFootprint::Explicit {
                        alignment,
                        sizing,
                        ..
                    } => Some((alignment, *sizing)),
                    crate::asset::stabilization::StabilizedFootprint::Legacy { .. } => None,
                },
                _ => None,
            };
            let footprint = explicit.map_or(BrushFootprint::Legacy, |(alignment, sizing)| {
                BrushFootprint::Mesh {
                    sizing,
                    alignment: match alignment {
                        crate::asset::BrushAlignment::TangentPlane => {
                            BrushAlignmentMode::TangentPlane
                        }
                        crate::asset::BrushAlignment::FixedPlane { .. } => {
                            BrushAlignmentMode::FixedPlane
                        }
                        crate::asset::BrushAlignment::CameraPlane => {
                            BrushAlignmentMode::CameraPlane
                        }
                    },
                }
            });
            let settings = BrushToolSettings {
                particles: None,
                stabilization: Default::default(),
                footprint,
                brush: strokes.last().map(|s| s.brush.clone()).unwrap_or_default(),
                surface_reach: strokes
                    .iter()
                    .rev()
                    .find_map(|s| match &s.path {
                        StrokePath::SurfaceBrush(path) => Some(path.reach),
                        StrokePath::SurfaceBrushFrame(path) => Some(path.reach),
                        StrokePath::SurfaceStabilized(path) => Some(match path.footprint {
                            crate::asset::stabilization::StabilizedFootprint::Legacy {
                                reach,
                                ..
                            }
                            | crate::asset::stabilization::StabilizedFootprint::Explicit {
                                reach,
                                ..
                            } => reach,
                        }),
                        StrokePath::Surface { .. } => Some(Default::default()),
                        _ => None,
                    })
                    .unwrap_or_default(),
            };
            settings.validate()?;
            let generation = self
                .brush_tools
                .generation
                .checked_add(1)
                .ok_or("Brush generation limit reached")?;
            self.brush_tools.generation = generation;
            let mut radii = RadiusMemory::default();
            radii.record(&settings);
            self.brush_tools
                .entries
                .insert((texture_set_id, layer_id), (generation, settings, radii));
        }
        let (generation, settings, memory) = &self.brush_tools.entries[&(texture_set_id, layer_id)];
        let alpha_ready = settings
            .brush
            .alpha
            .as_ref()
            .is_none_or(|key| project.resources.contains_key(key));
        let mut unavailable_inputs = Vec::new();
        if !alpha_ready {
            unavailable_inputs.push("Alpha unavailable: reapply the preset or clear alpha".into());
        }
        if memory.projector.enabled
            && memory
                .projector
                .resource_keys()
                .any(|key| !project.resources.contains_key(key))
        {
            unavailable_inputs.push("Projector image unavailable: restore it, clear its binding or turn the projector Off".into());
        }
        if let Err(error) = memory.quick_mask.validate(project) {
            unavailable_inputs.push(error);
        }
        Ok(BrushToolSnapshot {
            binding: BrushToolBinding {
                document_epoch: self.brush_tools.epoch,
                texture_set_id,
                layer_id,
            },
            tool_generation: *generation,
            settings: settings.clone(),
            projector: memory.projector.clone(),
            sampling: memory.sampling.clone(),
            quick_mask: memory.quick_mask.clone(),
            ready: unavailable_inputs.is_empty(),
            unavailable_inputs,
        })
    }

    /// Deliberate native footprint transition. Every candidate is validated before replacement.
    pub fn change_brush_footprint(
        &mut self,
        binding: BrushToolBinding,
        expected_tool_generation: u64,
        footprint: BrushFootprint,
    ) -> Result<BrushToolSnapshot, String> {
        let current = self.brush_tool_snapshot(binding.texture_set_id, binding.layer_id)?;
        if current.binding != binding || current.tool_generation != expected_tool_generation {
            return Err("Brush tool changed; inspect the current draft and reconcile".into());
        }
        let mut settings = current.settings.clone();
        let radii = &self.brush_tools.entries[&(binding.texture_set_id, binding.layer_id)].2;
        let unit = |value: BrushFootprint| match value {
            BrushFootprint::Legacy => None,
            BrushFootprint::Mesh { sizing, .. } => Some(sizing),
        };
        if unit(settings.footprint) != unit(footprint) {
            settings.brush.radius = match footprint {
                BrushFootprint::Legacy => radii.legacy.unwrap_or(16.),
                BrushFootprint::Mesh {
                    sizing: BrushSizing::Viewport,
                    ..
                } => radii.viewport.unwrap_or(16.),
                BrushFootprint::Mesh {
                    sizing: BrushSizing::Texture,
                    ..
                } => radii.texture.unwrap_or(16.),
                BrushFootprint::Mesh {
                    sizing: BrushSizing::Object,
                    ..
                } => match radii.object {
                    Some(radius) => radius,
                    None => {
                        let project = self.document.asset.as_ref().ok_or("Import a mesh first")?;
                        crate::asset::brush_geometry::legacy_reference_radius_world(
                            radii.legacy.unwrap_or(16.),
                            project.texture_set(binding.texture_set_id)?.resolution,
                            project.mesh.bounds(),
                        )?
                    }
                },
            };
        }
        settings.footprint = footprint;
        self.update_brush_tool(binding, expected_tool_generation, settings)
    }

    pub fn reset_brush_footprint(
        &mut self,
        binding: BrushToolBinding,
        expected_tool_generation: u64,
    ) -> Result<BrushToolSnapshot, String> {
        let current = self.brush_tool_snapshot(binding.texture_set_id, binding.layer_id)?;
        if current.binding != binding || current.tool_generation != expected_tool_generation {
            return Err("Brush tool changed; inspect the current draft and reconcile".into());
        }
        let key = (binding.texture_set_id, binding.layer_id);
        let mut settings = current.settings.clone();
        settings.footprint = BrushFootprint::Legacy;
        settings.brush.radius = 16.;
        settings.surface_reach = Default::default();
        settings.validate()?;
        let memory = &self.brush_tools.entries[&key].2;
        if settings != current.settings
            || memory.object.is_some()
            || memory.viewport.is_some()
            || memory.texture.is_some()
        {
            // Clearing remembered Object radius changes future gestures even when
            // the visible Legacy settings already match. Reserve identity first.
            let generation = self
                .brush_tools
                .generation
                .checked_add(1)
                .ok_or("Brush generation limit reached")?;
            let radii = RadiusMemory {
                projector: memory.projector.clone(),
                sampling: memory.sampling.clone(),
                quick_mask: memory.quick_mask.clone(),
                legacy: Some(16.),
                object: None,
                viewport: None,
                texture: None,
            };
            self.brush_tools
                .entries
                .insert(key, (generation, settings, radii));
            self.brush_tools.generation = generation;
        }
        self.brush_tool_snapshot(binding.texture_set_id, binding.layer_id)
    }

    pub fn reset_brush_stabilization(
        &mut self,
        binding: BrushToolBinding,
        expected_tool_generation: u64,
    ) -> Result<BrushToolSnapshot, String> {
        let current = self.brush_tool_snapshot(binding.texture_set_id, binding.layer_id)?;
        let mut settings = current.settings;
        settings.stabilization = Default::default();
        self.update_brush_tool(binding, expected_tool_generation, settings)
    }

    pub fn update_brush_sampling(
        &mut self,
        binding: BrushToolBinding,
        generation: u64,
        settings: crate::asset::sampling::SamplingSettings,
    ) -> Result<BrushToolSnapshot, String> {
        settings.validate()?;
        let current = self.brush_tool_snapshot(binding.texture_set_id, binding.layer_id)?;
        if current.binding != binding || current.tool_generation != generation {
            return Err("Brush tool changed; inspect and reconcile".into());
        }
        if current.sampling != settings {
            let next = self
                .brush_tools
                .generation
                .checked_add(1)
                .ok_or("Brush generation limit reached")?;
            let entry = self
                .brush_tools
                .entries
                .get_mut(&(binding.texture_set_id, binding.layer_id))
                .ok_or("Paint target unavailable")?;
            entry.0 = next;
            entry.2.sampling = settings;
            self.brush_tools.generation = next;
        }
        self.brush_tool_snapshot(binding.texture_set_id, binding.layer_id)
    }
    pub fn update_brush_projector(
        &mut self,
        binding: BrushToolBinding,
        expected_tool_generation: u64,
        projector: crate::asset::projector::ProjectorSettings,
    ) -> Result<BrushToolSnapshot, String> {
        projector.validate()?;
        let current = self.brush_tool_snapshot(binding.texture_set_id, binding.layer_id)?;
        if current.binding != binding || current.tool_generation != expected_tool_generation {
            return Err("Brush tool changed; inspect the current draft and reconcile".into());
        }
        let project = self.document.asset.as_ref().ok_or("Import a mesh first")?;
        if projector.enabled
            && projector
                .resource_keys()
                .any(|key| !project.resources.contains_key(key))
        {
            return Err(
                "Projector image unavailable; import it before applying this binding".into(),
            );
        }
        if current.projector != projector {
            let generation = self
                .brush_tools
                .generation
                .checked_add(1)
                .ok_or("Brush generation limit reached")?;
            let entry = self
                .brush_tools
                .entries
                .get_mut(&(binding.texture_set_id, binding.layer_id))
                .ok_or("Paint target unavailable")?;
            entry.0 = generation;
            entry.2.projector = projector;
            self.brush_tools.generation = generation;
        }
        self.brush_tool_snapshot(binding.texture_set_id, binding.layer_id)
    }

    /// Native callers cancel drawing first; API entry points also check input
    /// reservations, which can still include this UI frame's control click.
    pub fn update_quick_mask(
        &mut self,
        binding: BrushToolBinding,
        generation: u64,
        settings: crate::asset::protection::QuickMaskSettings,
    ) -> Result<BrushToolSnapshot, String> {
        let current = self.brush_tool_snapshot(binding.texture_set_id, binding.layer_id)?;
        if current.binding != binding || current.tool_generation != generation {
            return Err("Brush tool changed; inspect the current draft and reconcile".into());
        }
        settings.validate(self.document.asset.as_ref().ok_or("Import a mesh first")?)?;
        if current.quick_mask != settings {
            let next = self
                .brush_tools
                .generation
                .checked_add(1)
                .ok_or("Brush generation limit reached")?;
            let entry = self
                .brush_tools
                .entries
                .get_mut(&(binding.texture_set_id, binding.layer_id))
                .ok_or("Paint target unavailable")?;
            entry.0 = next;
            entry.2.quick_mask = settings;
            self.brush_tools.generation = next;
        }
        self.brush_tool_snapshot(binding.texture_set_id, binding.layer_id)
    }
    pub fn update_brush_tool(
        &mut self,
        binding: BrushToolBinding,
        expected_tool_generation: u64,
        settings: BrushToolSettings,
    ) -> Result<BrushToolSnapshot, String> {
        settings.validate()?;
        let current = self.brush_tool_snapshot(binding.texture_set_id, binding.layer_id)?;
        if current.binding != binding || current.tool_generation != expected_tool_generation {
            return Err("Brush tool changed; inspect the current draft and reconcile".into());
        }
        if settings != current.settings {
            let generation = self
                .brush_tools
                .generation
                .checked_add(1)
                .ok_or("Brush generation limit reached")?;
            self.brush_tools.generation = generation;
            let key = (binding.texture_set_id, binding.layer_id);
            let mut radii = self.brush_tools.entries[&key].2.clone();
            radii.record(&settings);
            self.brush_tools
                .entries
                .insert(key, (generation, settings, radii));
        }
        self.brush_tool_snapshot(binding.texture_set_id, binding.layer_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn fixture() -> (EditorSession, u64) {
        let mesh = crate::asset::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "epoch",
        )
        .unwrap();
        let mut document = crate::document::Document::default();
        document
            .set_asset(crate::asset::AssetProject::new(mesh, [64, 64]).unwrap())
            .unwrap();
        let mut session = EditorSession::new(document);
        let layer=session.command("asset.layer.add",json!({"expected_revision":0,"texture_set_id":1,"name":"Paint","operation":{"type":"paint"}}),&std::env::current_dir().unwrap()).unwrap()["selected_layer"].as_u64().unwrap();
        (session, layer)
    }
    #[test]
    fn geometry_exclusion_is_independent_of_quick_mask_and_snapshot_portable() {
        let (mut session, layer) = fixture();
        let root = std::env::current_dir().unwrap();
        let current = session.brush_tool_snapshot(1, layer).unwrap();
        let part = session.document.asset.as_ref().unwrap().mesh.triangles[0].part;
        let params = json!({"expected_revision":session.revision,"texture_set_id":1,"layer_id":layer,
            "expected_tool_generation":current.tool_generation,"parts":[part]});
        let result = session
            .command("paint.exclusion.set", params.clone(), &root)
            .unwrap();
        assert_eq!(result["quick_mask"]["enabled"], false);
        assert_eq!(result["quick_mask"]["excluded_parts"], json!([part]));
        assert_eq!(session.history.counts(), (1, 0));
        assert_eq!(session.revision, 1);
        assert!(
            session
                .command("paint.exclusion.set", params, &root)
                .is_err()
        );
    }
    #[test]
    fn native_protection_changes_accept_control_input_while_api_respects_reservations() {
        let (mut session, layer) = fixture();
        let root = std::env::current_dir().unwrap();
        let before = session.document.clone();
        let counts = session.history.counts();
        let current = session.brush_tool_snapshot(1, layer).unwrap();
        session.publish_brush_input(vec![BrushInputReservation {
            target: Some((1, layer)),
            document_epoch: current.binding.document_epoch,
            phase: "raw_frame",
            origin: "automation",
            ..Default::default()
        }]);
        for method in ["paint.quick_mask.set", "paint.exclusion.set"] {
            let mut params = json!({"texture_set_id":1,"layer_id":layer,
                "expected_revision":session.revision,"expected_tool_generation":current.tool_generation});
            if method == "paint.quick_mask.set" {
                params["settings"] = json!({"enabled":true});
            } else {
                params["parts"] = json!([0]);
            }
            let error = session.command(method, params, &root).unwrap_err();
            assert!(error.contains("Finish or cancel"), "{method}: {error}");
            assert_eq!(
                session.brush_tool_snapshot(1, layer).unwrap().quick_mask,
                current.quick_mask
            );
        }
        // The native caller cancels its drawing draft before changing the tool.
        // Its pointer-release reservation is retired at the end of the UI frame.
        let mut changed = current.quick_mask;
        changed.enabled = true;
        changed.excluded_parts = vec![0];
        let updated = session
            .update_quick_mask(current.binding, current.tool_generation, changed)
            .unwrap();
        assert!(updated.quick_mask.enabled);
        assert_eq!(updated.quick_mask.excluded_parts, vec![0]);
        assert_eq!(session.document, before);
        assert_eq!(session.history.counts(), counts);
    }
    #[test]
    fn quick_mask_is_guarded_transient_and_target_local() {
        let (mut session, layer) = fixture();
        let root = std::env::current_dir().unwrap();
        let before = session.document.clone();
        let counts = session.history.counts();
        let first = session.brush_tool_snapshot(1, layer).unwrap();
        let params = json!({"texture_set_id":1,"layer_id":layer,"expected_revision":session.revision,
            "expected_tool_generation":first.tool_generation,
            "settings":{"enabled":true,"selection":null,"image":null,"inverted":true}});
        let updated = session
            .command("paint.quick_mask.set", params.clone(), &root)
            .unwrap();
        assert_eq!(updated["quick_mask"]["enabled"], true);
        assert!(updated["tool_generation"].as_u64().unwrap() > first.tool_generation);
        assert!(
            session
                .command("paint.quick_mask.set", params, &root)
                .is_err()
        );
        assert!(
            crate::asset::evaluator::incremental::same_authored_project(
                before.asset.as_deref().unwrap(),
                session.document.asset.as_deref().unwrap(),
                &|| false
            )
            .unwrap()
        );
        assert_eq!(session.history.counts(), counts);
        let current = session.brush_tool_snapshot(1, layer).unwrap();
        session
            .reset_brush_footprint(current.binding, current.tool_generation)
            .unwrap();
        assert_eq!(
            serde_json::to_value(session.brush_tool_snapshot(1, layer).unwrap()).unwrap()["quick_mask"],
            updated["quick_mask"]
        );
        session.reset_brush_tools().unwrap();
        assert_eq!(
            serde_json::to_value(session.brush_tool_snapshot(1, layer).unwrap()).unwrap()["quick_mask"]
                ["enabled"],
            false
        );
    }
    #[test]
    fn sampling_drafts_are_guarded_target_local_and_preserved_by_brush_resets() {
        let (mut session, layer) = fixture();
        let root = std::env::current_dir().unwrap();
        let other=session.command("asset.layer.add",json!({"expected_revision":1,"texture_set_id":1,"name":"Other","operation":{"type":"paint"}}),&root).unwrap()["selected_layer"].as_u64().unwrap();
        let first = session.brush_tool_snapshot(1, layer).unwrap();
        let untouched = session.brush_tool_snapshot(1, other).unwrap();
        let before = session.document.clone();
        let counts = session.history.counts();
        let params = json!({"texture_set_id":1,"layer_id":layer,"expected_revision":2,"expected_tool_generation":first.tool_generation,"settings":{"blur_radius_texels":8,"smudge_pull":0.75}});
        session
            .command("paint.sampling.set", params.clone(), &root)
            .unwrap();
        assert!(
            session
                .command("paint.sampling.set", params.clone(), &root)
                .is_err()
        );
        assert_eq!(
            session.brush_tool_snapshot(1, other).unwrap().sampling,
            untouched.sampling
        );
        let mut invalid = params;
        invalid["expected_tool_generation"] = json!(
            session
                .brush_tool_snapshot(1, layer)
                .unwrap()
                .tool_generation
        );
        invalid["settings"]["smudge_pull"] = json!(2);
        assert!(
            session
                .command("paint.sampling.set", invalid, &root)
                .is_err()
        );
        let current = session.brush_tool_snapshot(1, layer).unwrap();
        let expected = current.sampling.clone();
        let mut brush = current.settings;
        brush.brush.radius = 23.;
        let changed = session
            .update_brush_tool(current.binding, current.tool_generation, brush)
            .unwrap();
        let reset = session
            .reset_brush_footprint(changed.binding, changed.tool_generation)
            .unwrap();
        assert_eq!(reset.sampling, expected);
        assert_eq!(session.document, before);
        assert_eq!(session.history.counts(), counts);
        assert_eq!(session.revision, 2);
        let mut reopened = EditorSession::new(before);
        assert_eq!(
            reopened.brush_tool_snapshot(1, layer).unwrap().sampling,
            Default::default()
        );
    }
    #[test]
    fn exhausted_generation_rejects_changed_draft_without_touching_state() {
        let (mut session, layer) = fixture();
        let snapshot = session.brush_tool_snapshot(1, layer).unwrap();
        session.brush_tools.generation = u64::MAX;
        let mut changed = snapshot.settings.clone();
        changed.brush.radius = 22.;
        let document = session.document.clone();
        let history = session.history.counts();
        assert!(
            session
                .update_brush_tool(snapshot.binding, snapshot.tool_generation, changed)
                .is_err()
        );
        assert_eq!(
            session.brush_tool_snapshot(1, layer).unwrap().settings,
            snapshot.settings
        );
        assert_eq!(session.document, document);
        assert_eq!(session.history.counts(), history);
    }
    #[test]
    fn exhausted_generation_rejects_memory_only_reset_before_mutation() {
        for sizing in [
            crate::asset::BrushSizing::Object,
            crate::asset::BrushSizing::Viewport,
            crate::asset::BrushSizing::Texture,
        ] {
            for exhausted in [false, true] {
                let (mut session, layer) = fixture();
                let initial = session.brush_tool_snapshot(1, layer).unwrap();
                let explicit = BrushFootprint::Mesh {
                    sizing,
                    alignment: BrushAlignmentMode::TangentPlane,
                };
                let selected = session
                    .change_brush_footprint(initial.binding, initial.tool_generation, explicit)
                    .unwrap();
                let mut settings = selected.settings;
                settings.brush.radius = 29.;
                let selected = session
                    .update_brush_tool(selected.binding, selected.tool_generation, settings)
                    .unwrap();
                let legacy = session
                    .change_brush_footprint(
                        selected.binding,
                        selected.tool_generation,
                        BrushFootprint::Legacy,
                    )
                    .unwrap();
                assert_eq!(legacy.settings, initial.settings);
                let memory = session.brush_tools.entries[&(1, layer)].2.clone();
                if exhausted {
                    session.brush_tools.generation = u64::MAX;
                }
                let generation = session.brush_tools.generation;
                let before = session.document.clone();
                let history = session.history.counts();
                let revision = session.revision;
                let result = session.reset_brush_footprint(legacy.binding, legacy.tool_generation);
                if exhausted {
                    assert!(result.is_err());
                    let after = session.brush_tool_snapshot(1, layer).unwrap();
                    assert_eq!(after.settings, legacy.settings);
                    assert_eq!(after.tool_generation, legacy.tool_generation);
                    assert_eq!(session.brush_tools.generation, generation);
                    let actual = &session.brush_tools.entries[&(1, layer)].2;
                    assert_eq!(
                        (
                            actual.legacy,
                            actual.object,
                            actual.viewport,
                            actual.texture
                        ),
                        (
                            memory.legacy,
                            memory.object,
                            memory.viewport,
                            memory.texture
                        )
                    );
                } else {
                    let reset = result.unwrap();
                    assert_eq!(reset.settings, legacy.settings);
                    assert_eq!(reset.tool_generation, generation + 1);
                    let actual = &session.brush_tools.entries[&(1, layer)].2;
                    assert_eq!(
                        (actual.object, actual.viewport, actual.texture),
                        (None, None, None)
                    );
                    let restored = session
                        .change_brush_footprint(reset.binding, reset.tool_generation, explicit)
                        .unwrap();
                    let expected = if sizing == crate::asset::BrushSizing::Object {
                        0.25
                    } else {
                        16.
                    };
                    assert_eq!(restored.settings.brush.radius, expected);
                }
                assert_eq!(session.document, before);
                assert_eq!(session.history.counts(), history);
                assert_eq!(session.revision, revision);
            }
        }
    }

    #[test]
    fn exhausted_document_epoch_rejects_edit_and_history_before_mutation() {
        let (mut session, layer) = fixture();
        session.brush_tool_snapshot(1, layer).unwrap();
        session.brush_tools.epoch = u64::MAX;
        let document = session.document.clone();
        let history = session.history.counts();
        assert!(
            session
                .edit(1, |doc| {
                    doc.asset = None;
                    Ok(())
                })
                .is_err()
        );
        assert!(session.undo(1).is_err());
        assert_eq!(session.document, document);
        assert_eq!(session.history.counts(), history);
        assert_eq!(session.revision, 1);
    }
    #[test]
    fn reopened_resolved_strokes_initialize_portable_context_with_default_off_intent() {
        use crate::asset::stabilization::*;
        use crate::asset::{Brush, BrushSizing, CapturedBrushView, PaintMode, SurfaceBrushReach};
        for surface in [false, true] {
            let (session, layer_id) = fixture();
            let mut document = session.document.clone();
            let project = document.asset.as_ref().unwrap();
            let reach = SurfaceBrushReach {
                depth_radius: 0.375,
                normal_min_dot: 0.3,
                same_component: true,
            };
            let mut request = StabilizedStrokeRequest {
                protection: None,
                particles: None,
                sampling: None,
                projector: None,
                reference_resolution: [64, 64],
                mode: PaintMode::Paint,
                brush: Brush {
                    radius: if surface { 0.001 } else { 23. },
                    spacing: 1.,
                    ..Default::default()
                },
                clone_offset: [0.; 2],
                settings: LazyMouseSettings {
                    distance: 29.,
                    finish: FinishPolicy::Cursor,
                    ..Default::default()
                },
                input: RawStrokeInput::Uv {
                    points: vec![InputPoint {
                        position: [0.25, 0.25],
                        pressure: 1.,
                    }],
                },
            };
            let stroke = if surface {
                request.input = RawStrokeInput::Screen {
                    points: vec![InputPoint {
                        position: [500., 500.],
                        pressure: 1.,
                    }],
                    mesh_hash: project.mesh.sha256.clone(),
                    view: CapturedBrushView {
                        camera: crate::asset::geometry::Camera {
                            eye: [0.25, 0.25, 1.],
                            target: [0.25, 0.25, 0.],
                            up: [0., 1., 0.],
                            vertical_fov_degrees: 90.,
                            near: 0.01,
                            far: 10.,
                        },
                        viewport: [1000, 1000],
                    },
                    footprint: StabilizedFootprintIntent::Explicit {
                        alignment: BrushAlignmentMode::FixedPlane,
                        sizing: BrushSizing::Object,
                        reach,
                    },
                };
                let snapshot = crate::asset::picking::PickSnapshot::from_scene(
                    project,
                    &Default::default(),
                    true,
                    0,
                )
                .unwrap();
                screen::prepare_screen(project, 1, request, &snapshot, &|| false)
                    .unwrap()
                    .unwrap()
            } else {
                let RawStrokeInput::Uv { points } = request.input else {
                    panic!()
                };
                let path = prepare_uv(
                    request.settings,
                    points,
                    request.reference_resolution,
                    &request.brush,
                    &|| false,
                )
                .unwrap();
                crate::asset::Stroke {
                    protection: None,
                    particles: None,
                    sampling: None,
                    projector: None,
                    evaluator_version: 2,
                    reference_resolution: request.reference_resolution,
                    mode: request.mode,
                    brush: request.brush,
                    path: StrokePath::UvStabilized(path),
                    clone_offset: request.clone_offset,
                }
            };
            let MaterialOperation::Paint { strokes, .. } =
                &mut Arc::make_mut(document.asset.as_mut().unwrap())
                    .layer_mut(1, layer_id)
                    .unwrap()
                    .operation
            else {
                panic!()
            };
            strokes.push(stroke);
            let bytes = crate::asset::archive::encode(&document).unwrap();
            let reopened = crate::asset::archive::decode(&bytes).unwrap();
            let mut session = EditorSession::new(reopened);
            let snapshot = session
                .brush_tool_snapshot(1, layer_id)
                .expect("Resolved context must initialize without Legacy reinterpretation");
            assert!(snapshot.ready);
            assert_eq!(
                snapshot.settings.stabilization,
                StabilizationIntent::default()
            );
            assert_eq!(
                snapshot.settings.brush.radius,
                if surface { 0.001 } else { 23. }
            );
            if surface {
                assert_eq!(
                    snapshot.settings.footprint,
                    BrushFootprint::Mesh {
                        alignment: BrushAlignmentMode::FixedPlane,
                        sizing: BrushSizing::Object
                    }
                );
                assert_eq!(snapshot.settings.surface_reach, reach);
            } else {
                assert_eq!(snapshot.settings.footprint, BrushFootprint::Legacy);
            }
        }
    }
}
