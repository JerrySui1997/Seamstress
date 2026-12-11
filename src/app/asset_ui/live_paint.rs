//! Worker-owned copies of the in-progress native gesture for a linked material.
use super::*;
use crate::asset::{
    AssetProject,
    effects::{EffectScope, LayerEffect},
    protection::QuickMaskSettings,
    stabilization::control::{Counters, ScratchBudget, WorkControl},
};

#[derive(Clone)]
pub(super) enum PropertyValue {
    Filter(EffectScope, LayerEffect),
    Projection(MaterialOperation),
}

#[derive(Clone)]
pub(super) struct LiveProperty {
    pub revision: u64,
    pub set: u64,
    pub layer: u64,
    pub value: PropertyValue,
}

impl AssetUi {
    pub(super) fn set_live_property(&mut self, value: LiveProperty) {
        if self.live_property.is_none() {
            self.live_input_id = self.live_input_id.wrapping_add(1).max(1);
        }
        self.live_input_sequence = self.live_input_sequence.wrapping_add(1).max(1);
        self.live_property = Some(value);
    }
}

enum PaintInputCopy {
    Uv(Stroke),
    Pending(Box<PendingPick>),
    Property(PropertyValue),
}

pub(in crate::app) struct LivePaint {
    set: u64,
    layer: u64,
    mask: bool,
    revision: u64,
    input: PaintInputCopy,
    quick_mask: QuickMaskSettings,
    budget: ScratchBudget,
    gpu: Option<crate::gpu::GpuContext>,
}

impl Workbench {
    /// The first held sample changes an empty Paint layer's shader features.
    /// Give a linked, idle publisher the specific target it can warm in advance.
    pub(in crate::app) fn live_brush_target(&self) -> Option<(u64, bool)> {
        let set = self.asset_ui.set?;
        let layer = self
            .session
            .document
            .asset
            .as_ref()?
            .layer(set, self.selected?)
            .ok()?;
        (layer.enabled && self.asset_ui.mode == PaintMode::Paint
            && !self.asset_ui.paint_mask
            && matches!(&layer.operation, MaterialOperation::Paint { strokes, .. } if strokes.is_empty()))
            .then_some((set, self.asset_ui.mesh_view))
    }

    fn live_uv_input(&self) -> Option<&StrokeGesture> {
        self.asset_ui.active.as_ref().filter(|gesture| {
            gesture.target.revision == self.session.revision
                && self.selected == Some(gesture.target.layer)
        })
    }
    fn live_pending_input(&self) -> Option<&PendingPick> {
        self.asset_ui.pending_pick.as_ref().filter(|pending| {
            pending.revision == self.session.revision
                && pending.layer.is_some()
                && pending.layer == self.selected
                && pending.intent.painting
                && !pending.pixels.is_empty()
                && (!pending.mesh_view || pending.snapshot.is_some())
        })
    }
    fn live_property_input(&self) -> Option<&LiveProperty> {
        self.asset_ui.live_property.as_ref().filter(|property| {
            property.revision == self.session.revision
                && self.selected == Some(property.layer)
                && self.asset_ui.set == Some(property.set)
        })
    }
    pub(in crate::app) fn live_gesture_id(&self) -> u64 {
        if self.live_uv_input().is_some()
            || self.live_pending_input().is_some()
            || self.live_property_input().is_some()
        {
            self.asset_ui.live_input_id
        } else {
            0
        }
    }
    pub(in crate::app) fn live_gesture_key(&self) -> u64 {
        if self.live_gesture_id() == 0 {
            0
        } else {
            self.asset_ui.live_input_sequence
        }
    }
    pub(in crate::app) fn live_paint(&self) -> Option<LivePaint> {
        let (set, layer, mask, tool, input) = if let Some(gesture) = self.live_uv_input() {
            (
                gesture.target.set,
                gesture.target.layer,
                gesture.target.paint_mask,
                gesture.tool.as_ref(),
                PaintInputCopy::Uv(gesture.stroke.clone()),
            )
        } else if let Some(pending) = self.live_pending_input() {
            (
                pending.set,
                pending.layer?,
                pending.intent.paint_mask,
                pending.tool.as_ref(),
                PaintInputCopy::Pending(Box::new(pending.clone())),
            )
        } else {
            let property = self.live_property_input()?;
            (
                property.set,
                property.layer,
                false,
                None,
                PaintInputCopy::Property(property.value.clone()),
            )
        };
        Some(LivePaint {
            set,
            layer,
            mask,
            revision: self.session.revision,
            input,
            quick_mask: tool.map(|t| t.quick_mask.clone()).unwrap_or_default(),
            budget: self.session.stabilization_scratch_budget(),
            gpu: self.session.gpu.clone(),
        })
    }
}

impl LivePaint {
    /// Evaluate against the publisher's private project. A failed or superseded
    /// capture drops the entire candidate, including derived sampling resources.
    pub(in crate::app) fn apply(
        self,
        project: &mut AssetProject,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        let mut control = WorkControl::new(self.budget, Arc::new(Counters::default()));
        let mut stroke = match self.input {
            PaintInputCopy::Property(value) => {
                let layer = project.layer_mut(self.set, self.layer)?;
                match value {
                    PropertyValue::Filter(scope, effect) => {
                        effect.validate(scope)?;
                        effect.operation.validate_layer(scope, &layer.operation)?;
                        let target = scope
                            .get_mut(layer)
                            .iter_mut()
                            .find(|e| e.id == effect.id)
                            .ok_or("Live effect selection changed")?;
                        *target = effect;
                    }
                    PropertyValue::Projection(operation) => layer.operation = operation,
                }
                return Ok(());
            }
            PaintInputCopy::Uv(stroke) => stroke,
            PaintInputCopy::Pending(mut pending) => {
                if pending
                    .tool
                    .as_ref()
                    .is_some_and(|tool| tool.settings.stabilization.enabled)
                {
                    let mut intent = pending.stabilized_request(project)?;
                    // Finish-at-cursor belongs to pen-up.
                    intent.settings.finish = crate::asset::stabilization::FinishPolicy::Stop;
                    let stroke = crate::session::stabilized_paint::resolve_stabilized_path(
                        project,
                        self.set,
                        intent,
                        pending.snapshot.as_deref(),
                        cancel,
                        &mut control,
                    )?;
                    let Some(stroke) = stroke else { return Ok(()) };
                    stroke
                } else {
                    let snapshot = pending
                        .snapshot
                        .as_ref()
                        .ok_or("Awaiting the captured paint surface")?;
                    let output = crate::app::paint_pick::map_samples(
                        &pending.pixels,
                        project.texture_set(self.set)?.material,
                        false,
                        |pixel| {
                            snapshot.pick_cancellable(
                                pixel,
                                pending.size,
                                &pending.settings,
                                cancel,
                            )
                        },
                        cancel,
                    )?;
                    if output.samples.is_empty() {
                        return Ok(());
                    }
                    pending.surface_stroke(project, output.samples)?
                }
            }
        };
        if self.quick_mask.is_active() {
            stroke.protection = self.quick_mask.capture_cancellable(project, cancel)?;
            stroke.evaluator_version = 2;
        }
        crate::asset::particles::prepare(project, self.set, &mut stroke, cancel, &mut control)?;
        if stroke.mode.samples_material() {
            if self.mask {
                return Err("Material sampling requires a paint content target".into());
            }
            let resources = crate::asset::sampling::prepare(
                project,
                self.set,
                self.layer,
                self.revision,
                &mut stroke,
                self.gpu
                    .as_ref()
                    .ok_or("Material sampling requires the editor GPU")?,
                cancel,
                &mut control,
            )?;
            project.resources.extend(resources);
        }
        project.validate_strokes_with_work(
            std::slice::from_ref(&stroke),
            cancel,
            &control.counters,
        )?;
        let layer = project.layer_mut(self.set, self.layer)?;
        if self.mask {
            layer.mask.strokes.push(stroke);
        } else if let MaterialOperation::Paint { strokes, .. } = &mut layer.operation {
            strokes.push(stroke);
        } else {
            return Err("Select a Paint layer before drawing".into());
        }
        Ok(())
    }
}
