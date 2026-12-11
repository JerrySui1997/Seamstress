use super::Workbench;
mod codex_chat;
mod effects;
mod exporting;
pub(in crate::app) mod live_paint;
mod material_projection;
mod mesh_maps;
mod mixing;
mod polygroup;
mod procedural;
mod projector;
mod protection;
mod resources;
mod sampling;
mod selection;
pub(super) mod stabilized;
mod stack_presets;
use super::paint_input::{
    Action as PaintAction, Origin as InputOrigin, PaintInput, Sample as PaintSample,
};
#[cfg(test)]
use crate::asset::Brush;
use crate::asset::brush_presets::{BrushAlignmentMode, BrushFootprint};
use crate::asset::evaluator::{
    EvaluatedSet,
    resident::{ReadbackJob, ResidentMaterial},
};
use crate::asset::render::{ViewMode, ViewSettings};
use crate::asset::{
    BlendMode, BrushSizing, Channel, MaterialOperation, PaintMode, Stroke, StrokePath,
    SurfaceBrushPath, SurfaceBrushReach,
};
use eframe::egui::{self, Color32, Sense, Vec2};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    path::Path,
    sync::{Arc, mpsc},
    time::Duration,
};
type PickObservation = (
    Arc<ResidentMaterial>,
    Result<Arc<crate::asset::runtime::MaterialMaps>, String>,
);
type UvObservation = (
    (u64, u64, Channel),
    Result<Arc<crate::pixels::Pixels>, String>,
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PickIntent {
    painting: bool,
    paint_mask: bool,
    pick_color: bool,
    polygon_tool: bool,
    mode: PaintMode,
}
#[derive(Clone)]
struct PendingPick {
    baked: Option<Stroke>,
    mesh_view: bool,
    gesture_id: u64,
    origin: InputOrigin,
    intent: PickIntent,
    revision: u64,
    source_revision: u64,
    source_scene: u64,
    snapshot: Option<Arc<crate::asset::render::PickSnapshot>>,
    layer: Option<u64>,
    set: u64,
    pixels: Vec<PaintSample>,
    clicked: bool,
    released: bool,
    tool: Option<crate::session::brush_tools::BrushToolSnapshot>,
    mode: PaintMode,
    clone_offset: [f32; 2],
    size: [u32; 2],
    settings: ViewSettings,
    rect: egui::Rect,
    pixels_per_point: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GestureTarget {
    revision: u64,
    set: u64,
    layer: u64,
    mode: PaintMode,
    paint_mask: bool,
    mesh_view: bool,
}
struct StrokeGesture {
    tool: Option<crate::session::brush_tools::BrushToolSnapshot>,
    origin: InputOrigin,
    target: GestureTarget,
    stroke: Stroke,
}

impl PendingPick {
    fn surface_stroke(&self, project: &crate::asset::AssetProject, samples: Vec<crate::asset::SurfaceSample>) -> Result<Stroke, String> {
        let set = project.texture_set(self.set)?;
        let captured = self
            .tool
            .as_ref()
            .map(|tool| tool.settings.clone())
            .unwrap_or_default();
        let footprint = captured.footprint;
        let brush = captured.brush;
        let reach = captured.surface_reach;
        let path = match footprint {
            BrushFootprint::Legacy => {
                let (low, high) = project.mesh.bounds();
                let world_scale = (glam::Vec3::from(high) - glam::Vec3::from(low)).max_element();
                let radius_world =
                    brush.radius / set.resolution[0].max(set.resolution[1]) as f32 * world_scale;
                if reach == SurfaceBrushReach::default() {
                    StrokePath::Surface {
                        mesh_hash: project.mesh.sha256.clone(),
                        points: samples,
                        radius_world,
                    }
                } else {
                    StrokePath::SurfaceBrush(SurfaceBrushPath {
                        mesh_hash: project.mesh.sha256.clone(),
                        points: samples,
                        radius_world,
                        reach,
                    })
                }
            }
            BrushFootprint::Mesh { alignment, sizing } => {
                let alignment = match alignment {
                    BrushAlignmentMode::TangentPlane => crate::asset::BrushAlignment::TangentPlane,
                    BrushAlignmentMode::CameraPlane => crate::asset::BrushAlignment::CameraPlane,
                    BrushAlignmentMode::FixedPlane => {
                        let first = &samples[0];
                        let hit = project.mesh.surface_point(
                            &project.mesh.sha256,
                            first.triangle,
                            first.barycentric,
                        )?;
                        crate::asset::BrushAlignment::FixedPlane {
                            frame: crate::asset::brush_geometry::tangent_frame(hit.normal)?,
                        }
                    }
                };
                let view = (matches!(alignment, crate::asset::BrushAlignment::CameraPlane)
                    || sizing == BrushSizing::Viewport)
                    .then(|| crate::asset::CapturedBrushView {
                        camera: self.settings.camera.clone(),
                        viewport: self.size,
                    });
                StrokePath::SurfaceBrushFrame(crate::asset::SurfaceBrushFramePath {
                    mesh_hash: project.mesh.sha256.clone(),
                    points: samples,
                    reach,
                    alignment,
                    sizing,
                    view,
                })
            }
        };
        let projector = self
            .tool
            .as_ref()
            .map(|tool| {
                tool.projector.capture(
                    &project.mesh.sha256,
                    crate::asset::CapturedBrushView {
                        camera: self.settings.camera.clone(),
                        viewport: self.size,
                    },
                )
            })
            .transpose()?
            .flatten();
        Ok(Stroke {
            protection: None,
            particles: self
                .tool
                .as_ref()
                .and_then(|tool| tool.settings.particles.clone())
                .map(crate::asset::particles::ParticleStroke::intent),
            sampling: self
                .tool
                .as_ref()
                .and_then(|tool| sampling::intent(tool, self.mode)),
            projector: projector.clone(),
            evaluator_version: if brush.dynamics.is_legacy()
                && reach == SurfaceBrushReach::default()
                && matches!(footprint, BrushFootprint::Legacy)
                && projector.is_none()
                && !self.mode.samples_material()
                && brush.procedural_alpha.is_none()
                && self
                    .tool
                    .as_ref()
                    .is_none_or(|tool| tool.settings.particles.is_none())
            {
                1
            } else {
                2
            },
            reference_resolution: set.resolution,
            mode: self.mode,
            brush,
            path,
            clone_offset: self.clone_offset,
        })
    }
    fn point_count(&self) -> usize {
        match self.baked.as_ref().map(|stroke| &stroke.path) {
            Some(StrokePath::Uv { points }) => points.len(),
            Some(StrokePath::UvPolygon { points }) => points.len(),
            Some(path) => path.surface_points().map_or(0, |points| points.len()),
            None => self.pixels.len(),
        }
    }
    fn local_sample(&self, sample: PaintSample) -> PaintSample {
        if !self.mesh_view {
            let point = uv_sample(sample, self.rect);
            return PaintSample {
                position: egui::pos2(point[0], point[1]),
                pressure: sample.pressure,
            };
        }
        let mut local = local_sample(sample, self.rect);
        if self.tool.as_ref().is_some_and(|tool| {
            tool.settings.stabilization.enabled
                || matches!(tool.settings.footprint, BrushFootprint::Mesh { .. })
        }) {
            local.position.x *= self.size[0] as f32 / self.rect.width();
            local.position.y *= self.size[1] as f32 / self.rect.height();
        }
        local
    }
    fn matches_canvas(
        &self,
        rect: egui::Rect,
        size: [u32; 2],
        settings: &ViewSettings,
        pixels_per_point: f32,
    ) -> bool {
        self.rect == rect
            && self.size == size
            && self.settings.camera == settings.camera
            && self.pixels_per_point == pixels_per_point
    }
    fn first_hit(
        &self,
        mut pick: impl FnMut([f32; 2]) -> Option<crate::asset::mesh::SurfacePoint>,
    ) -> Option<crate::asset::mesh::SurfacePoint> {
        self.pixels
            .iter()
            .find_map(|pixel| pick([pixel.position.x, pixel.position.y]))
    }
    fn matches_intent(&self, intent: PickIntent) -> bool {
        self.intent == intent
    }
}

type PendingPresetResponse = (String, u64, mpsc::Receiver<crate::bridge::SharedReply>);

pub(super) struct AssetUi {
    set: Option<u64>,
    channel: Channel,
    requested: Option<(u64, u64, Channel)>,
    displayed: Option<(u64, u64, Channel)>,
    texture: Option<egui::TextureHandle>,
    mode: PaintMode,
    paint_mask: bool,
    clone_offset: [f32; 2],
    active: Option<StrokeGesture>,
    input: PaintInput,
    tether: super::paint_tether::Tether,
    stabilized_job: Option<stabilized::NativeJob>,
    projector_preview: projector::Preview,
    material_projection: material_projection::Draft,
    next_gesture_id: u64,
    live_property: Option<live_paint::LiveProperty>,
    live_input_id: u64,
    live_input_sequence: u64,
    canvas_epoch: u64,
    canvas_exhausted: bool,
    pending_command: Option<stabilized::PendingCommand>,
    prepared_replies: Vec<stabilized::PreparedReply>,
    next_command_id: u64,
    polygon_tool: bool,
    polygon: Option<(u64, u64, u64, Stroke, bool)>,
    polygon_apply: Option<stabilized::PolygonApply>,
    show_uv: bool,
    mesh_view: bool,
    screen_selection: selection::ScreenDraft,
    resources: resources::ResourceDraft,
    mesh_maps: mesh_maps::MeshMapDraft,
    effect_ui: effects::EffectUi,
    mixing_channel: Channel,
    stack_presets: stack_presets::StackPresetUi,
    view: Option<ViewSettings>,
    polygroup_rename: Option<(u64, String, String)>,
    polygroup_split: Option<polygroup::SplitDraft>,
    codex_chat: codex_chat::Chat,
    scene_revision: Option<u64>,
    mesh_hash: String,
    picked: Option<crate::asset::mesh::SurfacePoint>,
    pick_color: bool,
    pending_pick: Option<PendingPick>,
    completed_picks: VecDeque<PendingPick>,
    pick_worker: Option<super::paint_pick::PickWorker>,
    pick_job: Option<(u64, PendingPick)>,
    pick_reservation: Option<crate::session::brush_tools::BrushInputReservation>,
    performance_edit: Option<(u64, std::time::Instant)>,
    export_bit_depth: u8,
    export_dialog: Option<exporting::ExportDialog>,
    pick_observation: Option<mpsc::Receiver<PickObservation>>,
    pick_requested: Option<Arc<ResidentMaterial>>,
    pick_ready_scene: Option<(u64, u64)>,
    uv_observation: Option<mpsc::Receiver<UvObservation>>,
    uv_presenting: Option<(u64, u64, Channel)>,
    color_observation: Option<(
        u64,
        crate::session::brush_tools::BrushToolSnapshot,
        ReadbackJob,
    )>,
    preset_list: Vec<Value>,
    preset_selected: Option<Value>,
    preset_name: String,
    preset_query: String,
    preset_pending: Option<PendingPresetResponse>,
    preset_request: Option<crate::bridge::Request>,
    preset_selection: (u64, Option<u64>, Option<u64>),
    preset_selection_epoch: u64,
    preset_selection_exhausted: bool,
}
impl Default for AssetUi {
    fn default() -> Self {
        Self {
            set: None,
            channel: Channel::BaseColor,
            requested: None,
            displayed: None,
            texture: None,
            mode: PaintMode::Paint,
            paint_mask: false,
            clone_offset: [0.; 2],
            active: None,
            input: PaintInput::default(),
            tether: Default::default(),
            stabilized_job: None,
            projector_preview: Default::default(),
            material_projection: Default::default(),
            next_gesture_id: 0,
            live_property: None,
            live_input_id: 0,
            live_input_sequence: 0,
            canvas_epoch: 0,
            canvas_exhausted: false,
            pending_command: None,
            prepared_replies: Vec::new(),
            next_command_id: 0,
            polygon_tool: false,
            polygon: None,
            polygon_apply: None,
            show_uv: true,
            mesh_view: true,
            screen_selection: Default::default(),
            resources: Default::default(),
            mesh_maps: Default::default(),
            effect_ui: Default::default(),
            mixing_channel: Channel::BaseColor,
            stack_presets: Default::default(),
            view: None,
            polygroup_rename: None,
            polygroup_split: None,
            codex_chat: Default::default(),
            scene_revision: None,
            mesh_hash: String::new(),
            picked: None,
            pick_color: false,
            pending_pick: None,
            completed_picks: VecDeque::new(),
            pick_worker: None,
            pick_job: None,
            pick_reservation: None,
            performance_edit: None,
            export_bit_depth: 8,
            export_dialog: None,
            pick_observation: None,
            pick_requested: None,
            pick_ready_scene: None,
            uv_observation: None,
            uv_presenting: None,
            color_observation: None,
            preset_list: Vec::new(),
            preset_selected: None,
            preset_name: String::new(),
            preset_query: String::new(),
            preset_pending: None,
            preset_request: None,
            preset_selection: (0, None, None),
            preset_selection_epoch: 0,
            preset_selection_exhausted: false,
        }
    }
}

impl AssetUi {
    pub(super) fn has_captured_paint_input(&self) -> bool {
        self.active.is_some()
            || self
                .pending_pick
                .as_ref()
                .is_some_and(|pick| pick.intent.painting)
            || self.completed_picks.iter().any(|pick| pick.intent.painting)
            || self.polygon_apply.is_some()
            || self
                .stabilized_job
                .as_ref()
                .is_some_and(|job| !job.cancelled)
    }

    pub(super) fn stabilized_preparation_pending(&self) -> bool {
        self.stabilized_job.is_some()
            || self.polygon_apply.is_some()
            || self.pending_command.is_some()
            || !self.prepared_replies.is_empty()
            || self
                .completed_picks
                .iter()
                .any(|pending| pending.baked.is_some())
    }
    fn filter_mesh_begins(&mut self, actions: &mut Vec<PaintAction>, eligible: bool) -> bool {
        // Lifecycle cancellation applies to retained packets even when a new
        // Begin is refused because presentation trails a known own commit.
        if actions.contains(&PaintAction::CancelNative) {
            self.cancel_native_input();
        }
        if !eligible
            && let Some(first) = actions
                .iter()
                .position(|action| matches!(action, PaintAction::Begin(..)))
        {
            // Earlier samples/End belong to an already bound gesture. Refuse
            // only new gestures until the current scene is displayed.
            actions.truncate(first);
            self.input.cancel();
            true
        } else {
            false
        }
    }
    pub(super) fn cancel_asset_input(&mut self) {
        self.cancel_input();
    }
    pub(super) fn reset_document_view(&mut self) {
        self.cancel_input();
        let worker = self.pick_worker.take();
        let stabilized = self.stabilized_job.take();
        let tether = std::mem::take(&mut self.tether);
        let mut projector_preview = std::mem::take(&mut self.projector_preview);
        projector_preview.reset();
        let next_gesture_id = self.next_gesture_id;
        let canvas_epoch = self.canvas_epoch;
        let canvas_exhausted = self.canvas_exhausted;
        let pending_command = self.pending_command.take();
        let prepared_replies = std::mem::take(&mut self.prepared_replies);
        let next_command_id = self.next_command_id;
        let mut codex_chat = std::mem::take(&mut self.codex_chat);
        codex_chat.clear_focus();
        *self = Self::default();
        self.pick_worker = worker;
        self.stabilized_job = stabilized;
        self.tether = tether;
        self.projector_preview = projector_preview;
        self.next_gesture_id = next_gesture_id;
        self.canvas_epoch = canvas_epoch;
        self.canvas_exhausted = canvas_exhausted;
        self.pending_command = pending_command;
        self.prepared_replies = prepared_replies;
        self.next_command_id = next_command_id;
        self.codex_chat = codex_chat;
    }
    fn retained_pick_leases(&self) -> BTreeMap<usize, u64> {
        let mut leases = BTreeMap::new();
        for context in self
            .completed_picks
            .iter()
            .chain(self.pending_pick.iter())
            .chain(self.stabilized_job.iter().map(|job| &job.pending))
            .filter_map(|pending| pending.snapshot.as_ref())
        {
            for (key, bytes) in context.opacity_leases() {
                leases.insert(key, bytes);
            }
        }
        if let Some(worker) = &self.pick_worker {
            for (key, bytes) in worker.opacity_leases() {
                leases.insert(key, bytes);
            }
        }
        leases
    }
    pub(super) fn retire_cancelled_pick(&mut self) {
        if self.pick_job.is_none()
            && let Some(worker) = &mut self.pick_worker
        {
            let _ = worker.poll();
        }
    }
    fn queue_mesh_actions(
        &mut self,
        actions: &[PaintAction],
        template: &PendingPick,
    ) -> Result<(), String> {
        for action in actions {
            match *action {
                PaintAction::Begin(sample, origin) => {
                    if self.pending_pick.is_some() {
                        return Err("An unfinished surface gesture already owns input".into());
                    }
                    let mut pending = template.clone();
                    if pending
                        .tool
                        .as_ref()
                        .is_some_and(|tool| tool.settings.stabilization.enabled)
                    {
                        if self.canvas_exhausted {
                            return Err("Input identity limit reached. Save and restart.".into());
                        }
                        self.next_gesture_id = self
                            .next_gesture_id
                            .checked_add(1)
                            .ok_or("Gesture identity limit reached. Save and restart.")?;
                        pending.gesture_id = self.next_gesture_id;
                        self.tether.reserve_id(pending.gesture_id)?;
                    }
                    pending.origin = origin;
                    pending.pixels = vec![template.local_sample(sample)];
                    self.pending_pick = Some(pending);
                }
                PaintAction::Sample(sample) => {
                    if let Some(pending) = &mut self.pending_pick {
                        let local = pending.local_sample(sample);
                        pending.pixels.push(local);
                    }
                }
                PaintAction::End => {
                    if let Some(mut pending) = self.pending_pick.take() {
                        pending.released = true;
                        self.completed_picks.push_back(pending);
                    }
                }
                PaintAction::Cancel => {
                    self.cancel_input();
                    return Ok(());
                }
                PaintAction::CancelNative => self.cancel_native_input(),
            }
            let count = self.completed_picks.len()
                + usize::from(self.pending_pick.is_some())
                + usize::from(self.stabilized_job.is_some())
                + usize::from(
                    self.pick_worker
                        .as_ref()
                        .is_some_and(|worker| worker.busy()),
                );
            let points: usize = self
                .completed_picks
                .iter()
                .chain(self.pending_pick.iter())
                .map(PendingPick::point_count)
                .sum();
            let points = points
                + self.stabilized_job.as_ref().map_or(0, |job| job.points)
                + self
                    .pick_worker
                    .as_ref()
                    .map_or(0, |worker| worker.point_count());
            if count > 64 || points > 100_000 {
                self.cancel_input();
                return Err("Pending surface input exceeds 64 gestures or 100000 samples. Start a new stroke after picking is ready.".into());
            }
        }
        Ok(())
    }
    fn bind_pick_snapshot(
        &mut self,
        snapshot: Arc<crate::asset::render::PickSnapshot>,
        revision: u64,
        limit: u64,
    ) -> Result<(), String> {
        let waiting: Vec<_> = self
            .completed_picks
            .iter()
            .chain(self.pending_pick.iter())
            .filter(|pending| {
                pending.baked.is_none()
                    && pending.snapshot.is_none()
                    && pending.source_revision == revision
            })
            .collect();
        if waiting.is_empty() {
            return Ok(());
        }
        if waiting
            .iter()
            .any(|pending| pending.source_scene != snapshot.scene_epoch())
        {
            return Err("The mesh view changed before surface picking was ready. Start a new stroke on the current view.".into());
        }
        let mut leases = self.retained_pick_leases();
        for (key, bytes) in snapshot.opacity_leases() {
            leases.insert(key, bytes);
        }
        if leases
            .values()
            .try_fold(0u64, |sum, bytes| sum.checked_add(*bytes))
            .is_none_or(|bytes| bytes > limit)
        {
            return Err("Pending surface opacity observations exceed the 128 MiB input budget. Finish the current interaction before another stroke.".into());
        }
        for pending in self
            .completed_picks
            .iter_mut()
            .chain(self.pending_pick.iter_mut())
        {
            if pending.baked.is_none()
                && pending.snapshot.is_none()
                && pending.source_revision == revision
            {
                pending.snapshot = Some(snapshot.clone());
            }
        }
        Ok(())
    }
    pub(super) fn reset_document_drafts(&mut self) {
        self.cancel_input();
        self.active = None;
        self.pending_pick = None;
        self.completed_picks.clear();
        self.polygon = None;
        self.pick_color = false;
        self.input.cancel();
    }
    fn cancel_changed_gesture(&mut self, target: GestureTarget) -> bool {
        let staged_changed = self.polygon_apply.as_ref().is_some_and(|apply| {
            apply.revision != target.revision
                || apply.set != target.set
                || apply.layer != target.layer
                || apply.stroke.mode != target.mode
                || apply.mask != target.paint_mask
                || !self.polygon_tool
                || self.pick_color
        });
        let active_changed = self
            .active
            .as_ref()
            .is_some_and(|gesture| gesture.target != target)
            || (self.active.is_some() && (self.polygon_tool || self.pick_color));
        let pending_changed = self
            .pending_pick
            .iter()
            .chain(self.completed_picks.iter())
            .chain(self.pick_job.iter().map(|(_, pending)| pending))
            .chain(
                self.stabilized_job
                    .iter()
                    .filter(|job| !job.cancelled)
                    .map(|job| &job.pending),
            )
            .any(|pending| {
                GestureTarget {
                    revision: pending.revision,
                    set: pending.set,
                    layer: pending.layer.unwrap_or(0),
                    mode: pending.mode,
                    paint_mask: pending.intent.paint_mask,
                    mesh_view: pending.mesh_view,
                } != target
                    || pending.intent.pick_color != self.pick_color
                    || pending.intent.polygon_tool != self.polygon_tool
            });
        if active_changed {
            self.active = None;
        }
        if pending_changed {
            self.pending_pick = None;
            self.completed_picks.clear();
        }
        if active_changed || pending_changed || staged_changed {
            self.cancel_input();
        }
        active_changed || pending_changed || staged_changed
    }

    fn paint_actions(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        enabled: bool,
        events: &[(InputOrigin, egui::Event)],
        overflow: bool,
    ) -> Vec<PaintAction> {
        let viewport = ui.ctx().viewport_id();
        let pixels_per_point = ui.ctx().pixels_per_point();
        let input_changed = self.input.set_pixel_density(pixels_per_point);
        let pending_changed = self
            .pending_pick
            .iter()
            .chain(self.completed_picks.iter())
            .chain(self.pick_job.iter().map(|(_, pending)| pending))
            .chain(
                self.stabilized_job
                    .iter()
                    .filter(|job| !job.cancelled)
                    .map(|job| &job.pending),
            )
            .any(|pending| pending.pixels_per_point != pixels_per_point);
        if input_changed || pending_changed {
            self.cancel_input();
            // Retire contacts from this consumed frame without authoring stale
            // samples or starting a gesture in the changed geometry.
            self.input.tagged_frame(
                viewport,
                events,
                overflow,
                ui.input(|input| input.focused),
                rect,
                false,
            );
            return vec![PaintAction::Cancel];
        }
        let positions: Vec<egui::Pos2> = events
            .iter()
            .take(super::paint_input::MAX_FRAME_EVENTS)
            .filter_map(|(_, event)| match event {
                egui::Event::Touch { pos, .. } | egui::Event::PointerButton { pos, .. } => {
                    Some(*pos)
                }
                egui::Event::PointerMoved(pos) => Some(*pos),
                _ => None,
            })
            .collect();
        let blocked = positions
            .into_iter()
            .filter(|position| {
                !ui.clip_rect().contains(*position)
                    || ui
                        .ctx()
                        .layer_id_at(*position)
                        .is_some_and(|layer| layer != ui.layer_id())
            })
            .collect();
        self.input.set_blocked_samples(blocked);
        ui.input(|input| {
            self.input.tagged_frame(
                viewport,
                events,
                overflow,
                input.focused,
                rect,
                enabled && ui.is_enabled(),
            )
        })
    }

    fn cancel_native_input(&mut self) {
        self.live_property = None;
        if self
            .polygon_apply
            .as_ref()
            .is_some_and(|apply| apply.origin == InputOrigin::Native)
        {
            self.polygon_apply = None;
        }
        if let Some(job) = &mut self.stabilized_job
            && job.pending.origin == InputOrigin::Native
        {
            job.cancelled = true;
        }
        self.tether.cancel_native();
        self.input.cancel_native();
        if self
            .active
            .as_ref()
            .is_some_and(|gesture| gesture.origin == InputOrigin::Native)
        {
            self.active = None;
        }
        if self
            .pending_pick
            .as_ref()
            .is_some_and(|pending| pending.origin == InputOrigin::Native)
        {
            self.pending_pick = None;
        }
        self.completed_picks
            .retain(|pending| pending.origin != InputOrigin::Native);
        if self
            .pick_job
            .as_ref()
            .is_some_and(|(_, pending)| pending.origin == InputOrigin::Native)
        {
            if let Some(worker) = &mut self.pick_worker {
                worker.cancel();
            }
            // The worker's retained lease survives until normal retirement.
            self.pick_job = None;
        }
    }

    fn cancel_input(&mut self) {
        self.live_property = None;
        self.polygon_apply = None;
        if let Some(job) = &mut self.stabilized_job {
            job.cancelled = true;
        }
        if let Some(next) = self.canvas_epoch.checked_add(1) {
            self.canvas_epoch = next;
        } else {
            self.canvas_exhausted = true;
        }
        self.tether.cancel();
        if let Some(worker) = &mut self.pick_worker {
            worker.cancel();
        }
        self.pick_job = None;
        self.input.cancel();
        self.active = None;
        self.pending_pick = None;
        self.completed_picks.clear();
    }
}

impl Workbench {
    #[cfg(all(test, windows))]
    pub(super) fn acceptance_phase(&self) -> Value {
        let worker = self.asset_ui.pick_worker.as_ref();
        let in_flight =
            worker.is_some_and(|worker| worker.busy()) || self.asset_ui.stabilized_job.is_some();
        let opacity_bytes: u64 = self.asset_ui.retained_pick_leases().values().sum();
        json!({
            "revision": self.session.revision,
            "history": self.session.history.counts(),
            "selected": self.selected,
            "active": self.asset_ui.active.is_some(),
            "pending": self.asset_ui.pending_pick.is_some(),
            "fifo": self.asset_ui.completed_picks.len(),
            "in_flight": in_flight,
            "retiring": (worker.is_some_and(|worker| worker.busy()) && self.asset_ui.pick_job.is_none())
                || self.asset_ui.stabilized_job.as_ref().is_some_and(|job| job.cancelled),
            "preparation": self.asset_view_state()["input"]["preparation"],
            "command_pending":self.asset_ui.pending_command.is_some(),
            "opacity_bytes": opacity_bytes,
            "preset_pending": self.asset_ui.preset_pending.is_some(),
            "preset_list_count": self.asset_ui.preset_list.len(),
            "preset_result": self.session.acceptance_preset_result,
            "raw_pending": !self.workspace.pending_input.is_empty()
                || self.workspace.paint_frame.as_ref().is_some_and(|frame| frame.pending()),
            "notice": self.workspace.notice,
        })
    }

    pub(super) fn publish_brush_input(&mut self) {
        if let Err(error) = self.session.reconcile_brush_tools() {
            self.workspace.notice = error;
        }
        use crate::session::brush_tools::BrushInputReservation;
        let epoch = self.session.brush_document_epoch();
        let origin = |origin| match origin {
            InputOrigin::Native => "native",
            InputOrigin::Injected => "injected",
        };
        let reservation = |target, phase, origin| BrushInputReservation {
            target,
            phase,
            origin,
            document_epoch: epoch,
            ..Default::default()
        };
        let mut reservations = Vec::new();
        if let Some(apply) = &self.asset_ui.polygon_apply {
            let mut retained = reservation(
                Some((apply.set, apply.layer)),
                "polygon_apply",
                origin(apply.origin),
            );
            retained.document_epoch = apply.tool.binding.document_epoch;
            if retained.document_epoch != epoch {
                retained.target = None;
            }
            reservations.push(retained);
        }
        if let Some(job) = &self.asset_ui.stabilized_job {
            let mut retained = reservation(
                (job.guard.binding.document_epoch == epoch)
                    .then_some(job.pending.layer.map(|layer| (job.pending.set, layer)))
                    .flatten(),
                if job.cancelled {
                    "retiring"
                } else {
                    "preparing"
                },
                origin(job.pending.origin),
            );
            retained.retiring = job.cancelled;
            retained.document_epoch = job.guard.binding.document_epoch;
            retained.request_id = Some(job.id.0);
            reservations.push(retained);
        }
        if !self.workspace.pending_input.is_empty()
            || self
                .workspace
                .paint_frame
                .as_ref()
                .is_some_and(|f| f.pending())
        {
            reservations.push(reservation(None, "queued_or_raw", "unbound"));
        }
        if let Some(active) = &self.asset_ui.active {
            reservations.push(reservation(
                Some((active.target.set, active.target.layer)),
                "active",
                origin(active.origin),
            ));
        }
        for (pick, phase) in self
            .asset_ui
            .pending_pick
            .iter()
            .map(|p| (p, "pending"))
            .chain(
                self.asset_ui
                    .completed_picks
                    .iter()
                    .map(|p| (p, "completed")),
            )
        {
            reservations.push(reservation(
                pick.layer.map(|l| (pick.set, l)),
                phase,
                origin(pick.origin),
            ));
        }
        if self.asset_ui.pick_worker.as_ref().is_some_and(|w| w.busy()) {
            if let Some((id, pick)) = &self.asset_ui.pick_job
                && self
                    .asset_ui
                    .pick_reservation
                    .as_ref()
                    .is_none_or(|r| r.request_id != Some(*id))
            {
                self.asset_ui.pick_reservation = Some(BrushInputReservation {
                    request_id: Some(*id),
                    ..reservation(
                        if pick.revision == self.session.revision {
                            pick.layer.map(|l| (pick.set, l))
                        } else {
                            None
                        },
                        "in_flight",
                        origin(pick.origin),
                    )
                });
            }
            let mut retained = self
                .asset_ui
                .pick_reservation
                .clone()
                .unwrap_or_else(|| reservation(None, "retiring", "unbound"));
            if self.asset_ui.pick_job.is_none() {
                retained.retiring = true;
                retained.phase = "retiring";
            }
            if retained.document_epoch != epoch {
                retained.target = None;
            }
            reservations.push(retained);
        } else {
            self.asset_ui.pick_reservation = None;
        }
        if let Some((_, set, layer, _, _)) = &self.asset_ui.polygon {
            reservations.push(reservation(Some((*set, *layer)), "polygon", "unbound"));
        }
        if self.asset_ui.pick_color {
            reservations.push(reservation(
                self.asset_ui.set.zip(self.selected),
                "colour",
                "unbound",
            ));
        }
        if let Some((_, tool, _)) = &self.asset_ui.color_observation {
            reservations.push(reservation(
                (tool.binding.document_epoch == epoch)
                    .then_some((tool.binding.texture_set_id, tool.binding.layer_id)),
                "colour_readback",
                "unbound",
            ));
        }
        self.session.publish_brush_input(reservations);
        let selection = (
            self.session.brush_document_epoch(),
            self.asset_ui.set,
            self.selected,
        );
        if selection != self.asset_ui.preset_selection {
            if let Some(next) = self.asset_ui.preset_selection_epoch.checked_add(1) {
                self.asset_ui.preset_selection_epoch = next;
            } else {
                self.asset_ui.preset_selection_exhausted = true;
                self.asset_ui.cancel_input();
                self.session.cancel_preset_io();
                self.workspace.notice = "Selection limit reached. Save and restart Seamstress to restore preset controls.".into();
            }
            self.asset_ui.preset_selection = selection;
            self.asset_ui.preset_request = None;
        }
        self.session
            .set_brush_selection_epoch(self.asset_ui.preset_selection_epoch);
    }

    pub(super) fn poll_brush_presets(&mut self) {
        if let Some((method, selection, receiver)) = &self.asset_ui.preset_pending {
            let result = match receiver.try_recv() {
                Ok(v) => Some(v),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(crate::bridge::SharedReply::from_owned(Err(
                        "Brush preset request ended".into(),
                    )))
                }
            };
            if let Some(result) = result {
                let method = method.clone();
                let current_selection = !self.asset_ui.preset_selection_exhausted
                    && *selection == self.asset_ui.preset_selection_epoch;
                self.asset_ui.preset_pending = None;
                if !current_selection {
                    return;
                }
                match result.success_fields() {
                    Some(value) if method == "asset.preset.list" => {
                        self.asset_ui.stack_presets.items =
                            value["assets"].as_array().cloned().unwrap_or_default();
                        if value["complete"] == false {
                            self.workspace.notice="Some preset packs could not be read. Inspect library errors or narrow the search.".into();
                        }
                    }
                    Some(value) if method == "asset.preset.get" => {
                        self.asset_ui.stack_presets.selected = Some(value.clone())
                    }
                    Some(value) if method == "asset.preset.save" => {
                        self.workspace.notice = "Stack preset saved".into();
                        self.request_brush_preset("asset.preset.get", json!({"id":value["id"]}));
                    }
                    Some(value) if method == "paint.preset.list" => {
                        self.asset_ui.preset_list =
                            value["assets"].as_array().cloned().unwrap_or_default();
                        if value["complete"] == false {
                            self.workspace.notice="Some preset packs could not be read. Narrow the search or inspect library errors.".into();
                        }
                    }
                    Some(value) if method == "paint.preset.get" => {
                        self.asset_ui.preset_selected = Some(value.clone())
                    }
                    Some(_) => self.workspace.notice = "Brush preset ready".into(),
                    None => {
                        self.workspace.notice = result
                            .error()
                            .unwrap_or("Brush preset request failed")
                            .to_owned()
                    }
                }
            }
        }
        if self.asset_ui.preset_request.is_some()
            && !self
                .workspace
                .paint_frame
                .as_ref()
                .is_some_and(|f| f.pending())
            && self.workspace.pending_input.is_empty()
        {
            let root = self
                .bridge
                .as_ref()
                .map(|b| b.session.workspace.clone())
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
            self.session
                .defer_preset(self.asset_ui.preset_request.take().unwrap(), root, true);
        }
    }

    fn request_brush_preset(&mut self, method: &str, mut params: Value) {
        self.publish_brush_input();
        if self.asset_ui.preset_selection_exhausted {
            self.workspace.notice = "Selection limit reached. Save and restart Seamstress to restore preset controls.".into();
            return;
        }
        if method == "paint.preset.apply" {
            let Some(id) = self.asset_ui.next_command_id.checked_add(1) else {
                self.workspace.notice = "Native command limit reached. Save and restart.".into();
                return;
            };
            self.asset_ui.next_command_id = id;
            params["session_id"] = json!(self.session.session_id);
            params["request_id"] = json!(format!("native-preset-{id}"));
        }
        let (reply, receiver) = crate::bridge::reply_channel();
        self.asset_ui.preset_pending = Some((
            method.into(),
            self.asset_ui.preset_selection_epoch,
            receiver,
        ));
        self.asset_ui.preset_request = Some(crate::bridge::Request {
            prepared_identity: None,
            method: method.into(),
            params,
            reply,
            expires_at: std::time::Instant::now() + Duration::from_secs(120),
        });
    }

    fn cancel_drawing_for_brush_change(&mut self) {
        let polygon = self.asset_ui.polygon.take();
        self.asset_ui.cancel_input();
        self.asset_ui.polygon = polygon;
    }

    fn brush_footprint_controls(&mut self, ui: &mut egui::Ui, set: u64, layer: u64) {
        let Ok(tool) = self.session.brush_tool_snapshot(set, layer) else {
            return;
        };
        let mut footprint = tool.settings.footprint;
        let sizing = match footprint {
            BrushFootprint::Legacy => BrushSizing::Object,
            BrushFootprint::Mesh { sizing, .. } => sizing,
        };
        let label = match footprint {
            BrushFootprint::Legacy => "Legacy tangent disc",
            BrushFootprint::Mesh {
                alignment: BrushAlignmentMode::TangentPlane,
                ..
            } => "Tangent plane",
            BrushFootprint::Mesh {
                alignment: BrushAlignmentMode::FixedPlane,
                ..
            } => "Fixed at stroke start",
            BrushFootprint::Mesh {
                alignment: BrushAlignmentMode::CameraPlane,
                ..
            } => "Camera-facing plane",
        };
        ui.label("Alignment");
        let alignment = egui::ComboBox::from_id_salt("brush-alignment")
            .selected_text(label)
            .show_ui(ui, |ui| {
                for (choice, label, id) in [
                    (BrushFootprint::Legacy, "Legacy tangent disc", "legacy"),
                    (
                        BrushFootprint::Mesh {
                            alignment: BrushAlignmentMode::TangentPlane,
                            sizing,
                        },
                        "Tangent plane",
                        "tangent",
                    ),
                    (
                        BrushFootprint::Mesh {
                            alignment: BrushAlignmentMode::FixedPlane,
                            sizing,
                        },
                        "Fixed at stroke start",
                        "fixed",
                    ),
                    (
                        BrushFootprint::Mesh {
                            alignment: BrushAlignmentMode::CameraPlane,
                            sizing,
                        },
                        "Camera-facing plane",
                        "camera",
                    ),
                ] {
                    let option = ui.selectable_value(&mut footprint, choice, label);
                    self.workspace
                        .regions
                        .insert(format!("asset-brush-alignment-{id}"), option.rect);
                }
            });
        self.workspace
            .regions
            .insert("asset-brush-alignment".into(), alignment.response.rect);
        if footprint != tool.settings.footprint {
            self.cancel_drawing_for_brush_change();
            if let Err(error) =
                self.session
                    .change_brush_footprint(tool.binding, tool.tool_generation, footprint)
            {
                self.workspace.notice = error;
            }
        }
        let Ok(current) = self.session.brush_tool_snapshot(set, layer) else {
            return;
        };
        if let BrushFootprint::Mesh { alignment, sizing } = current.settings.footprint {
            ui.label("Size units");
            let mut selected = sizing;
            let units = egui::ComboBox::from_id_salt("brush-size-units")
                .selected_text(match sizing {
                    BrushSizing::Object => "Object metres",
                    BrushSizing::Viewport => "Viewport pixels",
                    BrushSizing::Texture => "Texture texels",
                })
                .show_ui(ui, |ui| {
                    for (unit, label, id) in [
                        (BrushSizing::Object, "Object metres", "object"),
                        (BrushSizing::Viewport, "Viewport pixels", "viewport"),
                        (BrushSizing::Texture, "Texture texels", "texture"),
                    ] {
                        let response = ui.selectable_value(&mut selected, unit, label);
                        self.workspace
                            .regions
                            .insert(format!("asset-brush-size-units-{id}"), response.rect);
                    }
                });
            self.workspace
                .regions
                .insert("asset-brush-size-units".into(), units.response.rect);
            ui.small(match sizing {
                BrushSizing::Object => "Radius is measured in mesh metres.",
                BrushSizing::Viewport => "Logical pixels scale with captured camera depth. Oblique planes appear foreshortened.",
                BrushSizing::Texture => "Texel density uses the stroke's reference resolution. Choose Object or another plane if the UV metric is invalid.",
            });
            if selected != sizing {
                self.cancel_drawing_for_brush_change();
                if let Err(error) = self.session.change_brush_footprint(
                    current.binding,
                    current.tool_generation,
                    BrushFootprint::Mesh {
                        alignment,
                        sizing: selected,
                    },
                ) {
                    self.workspace.notice = error;
                }
            }
        } else {
            let units = ui.label("Size units: Reference texels");
            self.workspace
                .regions
                .insert("asset-brush-size-units".into(), units.rect);
        }
        let Ok(current) = self.session.brush_tool_snapshot(set, layer) else {
            return;
        };
        let reset = ui.button("Reset footprint");
        self.workspace
            .regions
            .insert("asset-brush-footprint-reset".into(), reset.rect);
        if reset.clicked() {
            self.cancel_drawing_for_brush_change();
            if let Err(error) = self
                .session
                .reset_brush_footprint(current.binding, current.tool_generation)
            {
                self.workspace.notice = error;
            }
        }
        if matches!(current.settings.footprint, BrushFootprint::Mesh { .. }) {
            ui.small("Plane alignment; not camera visibility or surface wrap.");
            if !self.asset_ui.mesh_view || self.asset_ui.polygon_tool {
                ui.label("Choose Legacy tangent disc to paint in UV or use a filled polygon.");
            }
        }
    }

    fn brush_stabilization_controls(&mut self, ui: &mut egui::Ui, set: u64, layer: u64) {
        use crate::asset::stabilization::FinishPolicy;
        let Ok(tool) = self.session.brush_tool_snapshot(set, layer) else {
            return;
        };
        let mut settings = tool.settings.clone();
        let intent = &mut settings.stabilization;
        ui.label("Stabilization");
        let mode = egui::ComboBox::from_id_salt("brush-stabilization")
            .selected_text(if intent.enabled { "Lazy mouse" } else { "Off" })
            .show_ui(ui, |ui| {
                for (enabled, label, id) in [(false, "Off", "off"), (true, "Lazy mouse", "lazy")] {
                    let choice = ui.selectable_value(&mut intent.enabled, enabled, label);
                    self.workspace
                        .regions
                        .insert(format!("asset-brush-stabilization-{id}"), choice.rect);
                }
            });
        self.workspace
            .regions
            .insert("asset-brush-stabilization".into(), mode.response.rect);
        if intent.enabled {
            let (distance, label, context) = if self.asset_ui.mesh_view {
                (
                    &mut intent.screen_distance,
                    "Trailing distance (logical px)",
                    "screen",
                )
            } else {
                (
                    &mut intent.uv_distance,
                    "Trailing distance (reference texels)",
                    "uv",
                )
            };
            let distance = ui.add(
                egui::Slider::new(distance, 0.25..=512.)
                    .clamping(egui::SliderClamping::Never)
                    .text(label),
            );
            self.workspace.regions.insert(
                format!("asset-brush-stabilization-distance-{context}"),
                distance.rect,
            );
            let mut finish = intent.finish == FinishPolicy::Cursor;
            let response = ui.checkbox(&mut finish, "Finish at cursor");
            self.workspace
                .regions
                .insert("asset-brush-stabilization-finish".into(), response.rect);
            intent.finish = if finish {
                FinishPolicy::Cursor
            } else {
                FinishPolicy::Stop
            };
            if finish {
                ui.small("The finishing tail runs straight to the cursor and can cut corners.");
            }
            if self.asset_ui.polygon_tool {
                ui.label("Choose Off to use a filled polygon.");
            }
        }
        let reset = ui.button("Reset stabilization");
        self.workspace
            .regions
            .insert("asset-brush-stabilization-reset".into(), reset.rect);
        if reset.clicked() {
            self.cancel_drawing_for_brush_change();
            if let Err(error) = self
                .session
                .reset_brush_stabilization(tool.binding, tool.tool_generation)
            {
                self.workspace.notice = error;
            }
        } else if settings != tool.settings {
            self.cancel_drawing_for_brush_change();
            if let Err(error) =
                self.session
                    .update_brush_tool(tool.binding, tool.tool_generation, settings)
            {
                self.workspace.notice = error;
            }
        }
    }

    fn draw_stabilization_tether(
        &mut self,
        ui: &mut egui::Ui,
        actions: &[PaintAction],
        intent: crate::asset::stabilization::StabilizationIntent,
        rect: egui::Rect,
        space: super::paint_tether::Space,
    ) -> bool {
        self.asset_ui
            .tether
            .bind_budget(self.session.stabilization_scratch_budget());
        match self.asset_ui.tether.update(actions, intent, rect, space) {
            Ok(Some(points)) => {
                ui.painter()
                    .line_segment(points, egui::Stroke::new(1.5_f32, Color32::LIGHT_BLUE));
                ui.painter().circle_stroke(
                    points[0],
                    3.0_f32,
                    egui::Stroke::new(1.0_f32, Color32::WHITE),
                );
                self.workspace.regions.insert(
                    "asset-stabilization-tether".into(),
                    egui::Rect::from_two_pos(points[0], points[1]),
                );
            }
            Ok(None) => {}
            Err(error) => {
                self.asset_ui.cancel_input();
                self.workspace.notice = error;
                return false;
            }
        }
        if self.asset_ui.tether.active() {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
        true
    }

    fn brush_preset_controls(&mut self, ui: &mut egui::Ui, set: u64, layer: u64) {
        if self.asset_ui.preset_selection_exhausted {
            ui.label("Selection limit reached. Save and restart Seamstress to restore preset controls.");
            return;
        }
        let Ok(tool) = self.session.brush_tool_snapshot(set, layer) else {
            return;
        };
        ui.label("Brush preset");
        ui.add(
            egui::TextEdit::singleline(&mut self.asset_ui.preset_query)
                .hint_text("Find brush presets"),
        );
        let mut selected = None;
        let choose = egui::ComboBox::from_id_salt("brush-preset-list")
            .selected_text(
                self.asset_ui
                    .preset_selected
                    .as_ref()
                    .and_then(|p| p["name"].as_str())
                    .unwrap_or("Choose a preset"),
            )
            .show_ui(ui, |ui| {
                self.workspace
                    .regions
                    .insert("asset-brush-preset-options-viewport".into(), ui.clip_rect());
                for (index, preset) in self.asset_ui.preset_list.iter().enumerate() {
                    let option = ui
                        .selectable_label(false, preset["name"].as_str().unwrap_or("Brush preset"));
                    self.workspace
                        .regions
                        .insert(format!("asset-brush-preset-option-{index}"), option.rect);
                    if option.clicked() {
                        selected = Some(preset["id"].clone());
                    }
                }
            });
        self.workspace
            .regions
            .insert("asset-brush-preset-choose".into(), choose.response.rect);
        if let Some(id) = selected {
            self.request_brush_preset("paint.preset.get", json!({"id":id}));
        }
        if let Some(preset) = &self.asset_ui.preset_selected {
            ui.small(if preset["alpha"].is_null() {
                "Round alpha"
            } else if preset["available"] == true {
                "Bitmap alpha available"
            } else {
                "Preset alpha missing; restore its pack or choose another preset"
            });
        }
        let busy = self.asset_ui.preset_pending.is_some();
        let refresh = ui.add_enabled(!busy, egui::Button::new("Refresh presets"));
        self.workspace
            .regions
            .insert("asset-brush-preset-refresh".into(), refresh.rect);
        if refresh.clicked() {
            let mut params = json!({"limit":100});
            if !self.asset_ui.preset_query.trim().is_empty() {
                params["query"] = json!(self.asset_ui.preset_query);
            }
            self.request_brush_preset("paint.preset.list", params);
        }
        let captured_input = self.asset_ui.active.is_some()
            || self.asset_ui.pending_pick.is_some()
            || !self.asset_ui.completed_picks.is_empty()
            || self.asset_ui.pick_worker.as_ref().is_some_and(|w| w.busy())
            || self.asset_ui.polygon.is_some()
            || self.asset_ui.pick_color
            || self.asset_ui.color_observation.is_some();
        let can_apply = !busy && self.asset_ui.preset_selected.is_some() && !captured_input;
        let apply = ui.add_enabled(can_apply, egui::Button::new("Apply preset"));
        self.workspace
            .regions
            .insert("asset-brush-preset-apply".into(), apply.rect);
        if apply.clicked() {
            let preset = self.asset_ui.preset_selected.as_ref().unwrap();
            self.request_brush_preset("paint.preset.apply",json!({"expected_revision":self.session.revision,"texture_set_id":set,"layer_id":layer,"id":preset["id"],"preset_sha256":preset["preset_sha256"],"expected_tool_generation":tool.tool_generation}));
        }
        if captured_input && let Err(error) = self.session.check_brush_input(set, layer) {
            ui.small(error);
        }
        let name = ui.text_edit_singleline(&mut self.asset_ui.preset_name);
        self.workspace
            .regions
            .insert("asset-brush-preset-name".into(), name.rect);
        let save = ui.add_enabled(
            !busy && !self.asset_ui.preset_name.trim().is_empty(),
            egui::Button::new("Save brush preset..."),
        );
        self.workspace
            .regions
            .insert("asset-brush-preset-save".into(), save.rect);
        if save.clicked() {
            self.request_brush_preset("paint.preset.save",json!({"expected_revision":self.session.revision,"texture_set_id":set,"layer_id":layer,"name":self.asset_ui.preset_name,"settings":tool.settings}));
        }
        if busy {
            ui.label("Preparing brush preset…");
            if ui.button("Cancel preset operation").clicked() {
                self.asset_ui.preset_request = None;
                self.session.cancel_preset_io();
            }
        }
        ui.small(match tool.settings.footprint {
            BrushFootprint::Legacy => format!(
                "Radius {:.1} px · Flow {:.0}%",
                tool.settings.brush.radius,
                100. * tool.settings.brush.flow
            ),
            BrushFootprint::Mesh { sizing, .. } => format!(
                "Radius {} {} · Flow {:.0}%",
                tool.settings.brush.radius,
                match sizing {
                    BrushSizing::Object => "m",
                    BrushSizing::Viewport => "logical px",
                    BrushSizing::Texture => "reference texels",
                },
                100. * tool.settings.brush.flow
            ),
        });
        if !tool.ready {
            ui.label("Alpha unavailable: reapply the preset or clear alpha");
            let clear = ui.button("Clear alpha");
            self.workspace
                .regions
                .insert("asset-brush-clear-alpha".into(), clear.rect);
            if clear.clicked() {
                let mut settings = tool.settings;
                settings.brush.alpha = None;
                if let Err(error) =
                    self.session
                        .update_brush_tool(tool.binding, tool.tool_generation, settings)
                {
                    self.workspace.notice = error;
                }
            }
        }
    }
    fn asset_paint_actions(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        enabled: bool,
    ) -> Vec<PaintAction> {
        let blocked = self.preferences.confirm_close
            || self.preferences.show_recovery
            || self.asset_ui.pending_command.is_some();
        if blocked {
            self.asset_ui.cancel_input();
        }
        let viewport = ui.ctx().viewport_id();
        let (events, overflow) = if let Some(frame) = &mut self.workspace.paint_frame {
            frame.take(viewport)
        } else {
            ui.input(|input| {
                let overflow = input.events.len() > super::paint_input::MAX_FRAME_EVENTS;
                (
                    if overflow {
                        vec![]
                    } else {
                        input
                            .events
                            .iter()
                            .cloned()
                            .map(|event| (InputOrigin::Native, event))
                            .collect()
                    },
                    overflow,
                )
            })
        };
        let actions = self.asset_ui.paint_actions(ui, rect, enabled && !blocked, &events, overflow);
        if actions.iter().any(|action| matches!(action, PaintAction::Begin(..))) {
            self.asset_ui.live_input_id = self.asset_ui.live_input_id.wrapping_add(1).max(1);
        }
        if !actions.is_empty() {
            self.asset_ui.live_input_sequence = self.asset_ui.live_input_sequence.wrapping_add(1).max(1);
        }
        actions
    }
    fn validate_mesh_bindings(&mut self, extra: Option<&PendingPick>) -> Result<(), String> {
        for pending in self
            .asset_ui
            .completed_picks
            .iter()
            .chain(self.asset_ui.pending_pick.iter())
            .chain(self.asset_ui.pick_job.iter().map(|(_, pending)| pending))
            .chain(
                self.asset_ui
                    .stabilized_job
                    .iter()
                    .filter(|job| !job.cancelled)
                    .map(|job| &job.pending),
            )
            .chain(extra)
        {
            if pending.revision != self.session.revision
                || pending.layer != self.selected
                || Some(pending.set) != self.asset_ui.set
                || pending.intent.paint_mask != self.asset_ui.paint_mask
                || pending.mode != self.asset_ui.mode
                || self.asset_ui.mesh_view != pending.mesh_view
                || self.asset_ui.pick_color
                || self.asset_ui.polygon_tool != pending.intent.polygon_tool
            {
                return Err("Pending surface input is stale. Read the current document and start a new stroke.".into());
            }
            if let Some(captured) = &pending.tool {
                let current = self.session.brush_tool_snapshot(
                    captured.binding.texture_set_id,
                    captured.binding.layer_id,
                )?;
                if current.binding != captured.binding
                    || current.tool_generation != captured.tool_generation
                {
                    return Err(
                        "Captured brush tool changed. Start a new stroke on the current draft."
                            .into(),
                    );
                }
            } else if pending.intent.painting
                && self
                    .session
                    .document
                    .asset
                    .as_ref()
                    .and_then(|project| {
                        pending
                            .layer
                            .and_then(|layer| project.layer(pending.set, layer).ok())
                    })
                    .is_some_and(|layer| matches!(layer.operation, MaterialOperation::Paint { .. }))
            {
                return Err(
                    "Missing captured brush tool. Start a new stroke on the current draft.".into(),
                );
            }
        }
        Ok(())
    }
    fn commit_mesh_output(
        &mut self,
        project: &crate::asset::AssetProject,
        mut pending: PendingPick,
        output: super::paint_pick::Output,
    ) -> Result<(), String> {
        self.validate_mesh_bindings(Some(&pending))?;
        if output.samples.is_empty() {
            return Ok(());
        }
        self.asset_ui.picked = output.picked;
        let stroke = pending.surface_stroke(project, output.samples)?;
        if self
            .session
            .requires_stabilized_preparation("paint.stroke", &json!({}))
            || stroke.mode.samples_material()
            || stroke.particles.is_some()
            || pending
                .tool
                .as_ref()
                .is_some_and(|tool| tool.quick_mask.is_active())
        {
            pending.baked = Some(stroke);
            self.asset_ui.completed_picks.push_front(pending);
            return Ok(());
        }
        let previous = self.session.revision;
        let root = self
            .bridge
            .as_ref()
            .map(|bridge| bridge.session.workspace.clone())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        self.asset_command_at("paint.stroke",json!({"texture_set_id":pending.set,"layer_id":pending.layer,"stroke":stroke,"mask":pending.intent.paint_mask}),&root)?;
        // Only this successful stroke commit may advance already captured input.
        // Geometry/opacity snapshots and source revisions remain frozen.
        let current = self.session.revision;
        for queued in self
            .asset_ui
            .completed_picks
            .iter_mut()
            .chain(self.asset_ui.pending_pick.iter_mut())
        {
            if queued.revision == previous {
                queued.revision = current;
            }
            if queued.snapshot.is_none()
                && queued.source_revision == pending.source_revision
                && queued.source_scene == pending.source_scene
            {
                queued.snapshot = pending.snapshot.clone();
            }
        }
        Ok(())
    }
    fn drive_mesh_picks(&mut self, project: &crate::asset::AssetProject) -> Result<(), String> {
        let result = (|| {
            self.validate_mesh_bindings(None)?;
            if let Some(completion) = self
                .asset_ui
                .pick_worker
                .as_mut()
                .and_then(|worker| worker.poll())
                && let Some((id, pending)) = self.asset_ui.pick_job.take()
            {
                if id != completion.id {
                    return Err("Surface picking result identity changed".into());
                }
                self.commit_mesh_output(project, pending, completion.result?)?;
            }
            if self.drive_stabilized_paint(project)? {
                return Ok(());
            }
            if self
                .asset_ui
                .pick_worker
                .as_ref()
                .is_some_and(|worker| worker.busy())
            {
                return Ok(());
            }
            if !self
                .asset_ui
                .completed_picks
                .front()
                .is_some_and(|pending| pending.snapshot.is_some())
            {
                return Ok(());
            }
            if self.asset_ui.pick_worker.is_none() {
                #[cfg(not(test))]
                let worker = super::paint_pick::PickWorker::new()?;
                #[cfg(test)]
                let worker = super::paint_pick::PickWorker::new_with_gate(
                    self.acceptance_pick_gate.clone(),
                )?;
                self.asset_ui.pick_worker = Some(worker);
            }
            let mut pending = self.asset_ui.completed_picks.pop_front().unwrap();
            let request = super::paint_pick::Request {
                snapshot: pending.snapshot.as_ref().unwrap().clone(),
                pixels: std::mem::take(&mut pending.pixels),
                material: project.texture_set(pending.set)?.material,
                size: pending.size,
                settings: pending.settings.clone(),
            };
            let id = self.asset_ui.pick_worker.as_mut().unwrap().start(request)?;
            self.asset_ui.pick_job = Some((id, pending));
            Ok(())
        })();
        if result.is_err() {
            self.asset_ui.cancel_input();
        }
        result
    }
    #[cfg(test)]
    fn drain_mesh_gestures(
        &mut self,
        project: &crate::asset::AssetProject,
        ready: impl Fn(&PendingPick) -> bool,
        mut pick: impl FnMut(
            &PendingPick,
            [f32; 2],
        ) -> Result<Option<crate::asset::mesh::SurfacePoint>, String>,
    ) -> Result<(), String> {
        let result = (|| {
            self.validate_mesh_bindings(None)?;
            while self.asset_ui.completed_picks.front().is_some_and(&ready) {
                let pending = self.asset_ui.completed_picks.pop_front().unwrap();
                let output = super::paint_pick::map_samples(
                    &pending.pixels,
                    project.texture_set(pending.set)?.material,
                    false,
                    |pixel| pick(&pending, pixel),
                    || false,
                )?;
                self.commit_mesh_output(project, pending, output)?;
            }
            Ok(())
        })();
        if result.is_err() {
            self.asset_ui.cancel_input();
        }
        result
    }
    pub(super) fn asset_view_state(&self) -> Value {
        let staged_points =
            self.asset_ui
                .polygon_apply
                .as_ref()
                .map_or(0, |apply| match &apply.stroke.path {
                    StrokePath::UvPolygon { points } => points.len(),
                    _ => 0,
                });
        let pending_points: usize = staged_points
            + self
                .asset_ui
                .completed_picks
                .iter()
                .chain(self.asset_ui.pending_pick.iter())
                .map(PendingPick::point_count)
                .sum::<usize>();
        let active_points =
            self.asset_ui
                .active
                .as_ref()
                .map_or(0, |gesture| match &gesture.stroke.path {
                    StrokePath::Uv { points } => points.len(),
                    _ => gesture
                        .stroke
                        .path
                        .surface_points()
                        .map_or(0, |points| points.len()),
                });
        let retained_pick_bytes = self
            .asset_ui
            .retained_pick_leases()
            .values()
            .fold(0u64, |sum, bytes| sum.saturating_add(*bytes));
        let input = json!({"contact_event_version":1,"text_event_version":1,"events_pending":self.workspace.pending_input.len()+self.workspace.pending_frame_events,"active":self.asset_ui.active.is_some() || self.asset_ui.pending_pick.as_ref().is_some_and(|pending|pending.intent.painting && !pending.released),
            "pending_gestures":usize::from(self.asset_ui.pending_pick.is_some()),"queued_gestures":self.asset_ui.completed_picks.len()+usize::from(self.asset_ui.polygon_apply.is_some()),
            "point_count":pending_points+active_points+self.asset_ui.pick_worker.as_ref().map_or(0,|worker|worker.point_count()),"pick_running":self.asset_ui.pick_worker.as_ref().is_some_and(|worker|worker.busy()),"retained_pick_bytes":retained_pick_bytes,"notice":self.workspace.notice});
        let mut input = input;
        input["command_pending"] = json!(self.asset_ui.pending_command.is_some());
        input["screen_selection"] = self.asset_ui.screen_selection.summary();
        input["resources"] = self.asset_ui.resources.summary();
        input["mesh_maps"] = self.asset_ui.mesh_maps.summary();
        input["preparation"] = self.asset_ui.stabilized_job.as_ref().map_or(Value::Null, |job| {
            json!({"id":job.id.0,"gesture_id":job.pending.gesture_id,"cancel_requested":job.cancelled,
                "status":self.session.native_preparation_status(job.id)})
        });
        input["point_count"] = json!(
            pending_points
                + active_points
                + self
                    .asset_ui
                    .pick_worker
                    .as_ref()
                    .map_or(0, |worker| worker.point_count())
                + self
                    .asset_ui
                    .stabilized_job
                    .as_ref()
                    .map_or(0, |job| job.points)
        );
        json!({"texture_set_id":self.asset_ui.set,"selected_layer":self.selected,"channel":self.asset_ui.channel,"display_ready":self.asset_view_ready(),"mesh_view":self.asset_ui.mesh_view,"view":self.asset_ui.view,"export_bit_depth":self.asset_ui.export_bit_depth,"export_options":self.asset_ui.export_dialog.as_ref().map(|draft| draft.request()),"input":input,"preset_pending":self.asset_ui.preset_pending.is_some(),"preset_selected":self.asset_ui.preset_selected.as_ref().and_then(|v|v["id"].as_str())})
    }
    pub(super) fn focus_asset_set(&mut self, set: Option<u64>) {
        if let Some(set) = set {
            self.asset_ui.set = Some(set);
        }
    }

    pub(super) fn asset_view_ready(&self) -> bool {
        if self.asset_ui.mesh_view {
            return self.asset_ui.scene_revision == Some(self.session.revision)
                && self.asset_renderer.as_ref().is_some_and(|renderer| {
                    renderer
                        .lock()
                        .is_ok_and(|renderer| renderer.native_is_ready())
                });
        }
        self.asset_ui
            .displayed
            .is_some_and(|(revision, set, channel)| {
                revision == self.session.revision
                    && Some(set) == self.asset_ui.set
                    && channel == self.asset_ui.channel
            })
    }
    fn asset_command_at(
        &mut self,
        method: &str,
        mut params: Value,
        root: &Path,
    ) -> Result<Value, String> {
        let previous = self.session.revision;
        params["expected_revision"] = json!(previous);
        let result = self.session.command(method, params, root)?;
        if method == "paint.stroke" {
            // The native stroke dispatcher may advance already accepted input;
            // unrelated/API mutations must leave its revision binding stale.
            for binding in [
                &mut self.workspace.pending_input_revision,
                &mut self.workspace.pending_frame_revision,
            ] {
                if *binding == Some(previous) {
                    *binding = Some(self.session.revision);
                }
            }
        }
        if let Some(id) = result["selected_layer"].as_u64() {
            self.selected = Some(id);
        }
        self.workspace.notice.clear();
        self.error = None;
        Ok(result)
    }

    fn asset_command(&mut self, method: &str, params: Value) {
        let root = self
            .bridge
            .as_ref()
            .map(|b| b.session.workspace.clone())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        let result = if self
            .session
            .requires_stabilized_preparation(method, &params)
        {
            self.defer_native_asset_command(method, params, root)
        } else {
            self.asset_command_at(method, params, &root).map(|_| ())
        };
        if let Err(error) = result {
            self.workspace.notice = error;
        }
    }

    pub(super) fn import_asset_file(&mut self, path: &Path) -> Result<(), String> {
        let root = path.parent().ok_or("Mesh needs a parent directory")?;
        self.asset_command_at(
            "asset.import",
            json!({"path":path,"resolution":[2048,2048]}),
            root,
        )?;
        self.asset_ui.reset_document_view();
        self.selected = None;
        self.workspace.project_path = None;
        self.workspace.saved = None;
        self.preferences_document_opened(None);
        Ok(())
    }

    pub(super) fn asset_workspace_ui(&mut self, ctx: &egui::Context) {
        if !ctx.input(|input| input.pointer.primary_down()) {
            self.asset_ui.live_property = None;
        }
        // input.send cannot enqueue focus events. A native loss still cancels
        // native packets when focus returned before this frame was processed.
        if ctx.input(|input| {
            !input.focused
                || input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::WindowFocused(false)))
        }) {
            self.asset_ui.cancel_native_input();
            ctx.stop_dragging();
        }
        if !self.asset_ui.codex_chat.has_input_focus(ctx)
            && ctx.input(|input| input.key_pressed(egui::Key::Escape))
        {
            self.asset_ui.cancel_input();
            ctx.stop_dragging();
        }
        self.session.poll_assets();
        if self.asset_view_ready()
            && let Some((revision, started)) = self.asset_ui.performance_edit.take()
            && revision == self.session.revision
        {
            crate::asset::runtime::performance_trace(
                "native_edit_ready",
                revision,
                started.elapsed(),
            );
        }
        if let Some(receiver) = &self.asset_ui.pick_observation
            && let Ok((snapshot, result)) = receiver.try_recv()
        {
            self.asset_ui.pick_observation = None;
            match result {
                Ok(maps) => {
                    if let Some(renderer) = &self.asset_renderer {
                        let ready = renderer.lock().ok().and_then(|mut renderer| {
                            renderer
                                .install_pick_maps(&snapshot, maps)
                                .then(|| renderer.pick_scene_epoch())
                                .flatten()
                                .map(|epoch| (snapshot.revision, epoch))
                        });
                        if ready.is_some() {
                            self.asset_ui.pick_ready_scene = ready;
                        }
                    }
                }
                Err(error) => {
                    self.workspace.notice = error;
                    self.asset_ui.pick_requested = None;
                }
            }
        }
        if let Some((revision, tool, job)) = &self.asset_ui.color_observation
            && let Some(result) = job.poll()
        {
            let (revision, tool) = (*revision, tool.clone());
            self.asset_ui.color_observation = None;
            match result {
                Ok(result)
                    if revision == self.session.revision
                        && Some(tool.binding.layer_id) == self.selected =>
                {
                    let values = &result.maps[&Channel::BaseColor].data;
                    let color = [values[0], values[1], values[2], values[3]];
                    let mut settings = tool.settings;
                    settings.brush.channels.insert(Channel::BaseColor, color);
                    if let Err(error) =
                        self.session
                            .update_brush_tool(tool.binding, tool.tool_generation, settings)
                    {
                        self.workspace.notice = error;
                    }
                    self.asset_ui.pick_color = false;
                }
                Err(error) => self.workspace.notice = error,
                _ => {}
            }
        }
        if self.asset_ui.pick_observation.is_some() || self.asset_ui.color_observation.is_some() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        self.workspace.regions.clear();
        let Some(project) = self.session.document.asset.clone() else {
            return;
        };
        if self.asset_ui.mesh_hash != project.mesh.sha256 {
            self.asset_ui.mesh_hash = project.mesh.sha256.clone();
            self.asset_ui.view = Some(ViewSettings::framed(&project.mesh));
            self.asset_ui.scene_revision = None;
        }
        if self.session.asset_rendered_revision == Some(self.session.revision)
            && self.asset_ui.scene_revision != Some(self.session.revision)
            && let Some(renderer) = &self.asset_renderer
        {
            let scene_started = std::time::Instant::now();
            match renderer
                .lock()
                .map_err(|_| "Mesh renderer lock was poisoned".to_string())
                .and_then(|mut renderer| {
                    if let Some(snapshot) = &self.session.asset_resident {
                        renderer.set_resident_scene(project.clone(), snapshot.clone())
                    } else if let Some(maps) = &self.session.asset_maps {
                        renderer.set_scene(project.clone(), maps.clone())
                    } else {
                        Err("Material evaluation is pending".into())
                    }
                }) {
                Ok(()) => self.asset_ui.scene_revision = Some(self.session.revision),
                Err(error) => self.workspace.notice = error,
            }
            crate::asset::runtime::performance_trace(
                "scene_upload",
                self.session.revision,
                scene_started.elapsed(),
            );
        }
        if !project
            .texture_sets
            .iter()
            .any(|set| Some(set.id) == self.asset_ui.set)
        {
            self.asset_ui.set = project.texture_sets.first().map(|set| set.id);
        }
        let Some(set_id) = self.asset_ui.set else {
            return;
        };
        let Ok(set) = project.texture_set(set_id) else {
            return;
        };
        if !set
            .layers
            .iter()
            .any(|layer| Some(layer.id) == self.selected)
        {
            self.selected = set.layers.last().map(|layer| layer.id);
        }
        if !self.asset_ui.codex_chat.has_input_focus(ctx)
            && ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::S))
        {
            self.choose_save(false);
        }
        if !ctx.wants_keyboard_input()
            && ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Z))
        {
            let method = if ctx.input(|i| i.modifiers.shift) {
                "history.redo"
            } else {
                "history.undo"
            };
            self.asset_command(method, json!({}));
        }
        egui::TopBottomPanel::top("asset-header").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading(&self.session.document.name);
                if ui.button("Import mesh").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("UV-ready mesh", &["obj", "gltf", "glb"])
                        .pick_file()
                {
                    let result = self.import_asset_file(&path);
                    self.ui_result(result);
                }
                if ui.button("Open").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("Workshop project", &["twproj", "json"])
                        .pick_file()
                {
                    let result = self.load_editor_file(path, true);
                    self.ui_result(result);
                }
                if ui.button("Save").clicked() {
                    self.choose_save(false);
                }
                if ui.button("Save as").clicked() {
                    self.choose_save(true);
                }
                let mut export_preset = None;
                self.blender_link_button(ui);
                let export = ui.menu_button("Export", |ui| {
                    let configure = ui.button("Choose sets and maps…");
                    self.workspace.regions.insert("asset-export-configure".into(), configure.rect);
                    if configure.clicked() {
                        self.asset_ui.export_dialog = Some(exporting::ExportDialog::new(&project, self.asset_ui.export_bit_depth));
                        ui.close();
                    }
                    ui.separator();
                    ui.label("PNG precision");
                    for (bits, label) in [(8, "8-bit — game textures"), (16, "16-bit — high precision")] {
                        let response = ui.selectable_value(&mut self.asset_ui.export_bit_depth, bits, label);
                        self.workspace.regions.insert(format!("asset-export-bits-{bits}"), response.rect);
                    }
                    ui.small("Height is always 16-bit. Texture sizes are preserved.");
                    ui.separator();
                    for (preset, label) in [("standard", "Standard PNG maps…"), ("unity_urp_lit", "Unity URP Lit…"), ("unity_urp_unlit", "Unity URP Unlit…")] {
                        let response = ui.button(label);
                        self.workspace.regions.insert(format!("asset-export-{preset}"), response.rect);
                        if response.clicked() {
                            export_preset = Some(preset);
                            ui.close();
                        }
                    }
                });
                self.workspace.regions.insert("asset-export-menu".into(), export.response.rect);
                if let Some(preset) = export_preset
                    && let Some(path) = rfd::FileDialog::new()
                        .set_file_name("TexturedAsset")
                        .save_file()
                {
                    let root = path.parent().unwrap_or(Path::new(".")).to_path_buf();
                    match self.asset_command_at(
                        "asset.export",
                        json!({"path":path,"preset":preset,"bit_depth":self.asset_ui.export_bit_depth}),
                        &root,
                    ) {
                        Ok(value) => self.last_job = value["job_id"].as_u64(),
                        Err(error) => self.workspace.notice = error,
                    }
                }
                if ui.button("Undo").clicked() {
                    self.asset_command("history.undo", json!({}));
                }
                if ui.button("Redo").clicked() {
                    self.asset_command("history.redo", json!({}));
                }
                let chat = ui.selectable_label(self.asset_ui.codex_chat.open, "Ask Codex");
                self.workspace.regions.insert("asset-ask-codex".into(), chat.rect);
                if chat.clicked() {
                    self.asset_ui.codex_chat.open = !self.asset_ui.codex_chat.open;
                }
                let settings=ui.button("Settings");
                self.workspace.regions.insert("action-settings".into(),settings.rect);
                if settings.clicked() {
                    self.open_settings();
                }
            });
        });
        self.asset_export_dialog(ctx);
        egui::TopBottomPanel::bottom("asset-status").show(ctx, |ui| {
            // Routine evaluation/notice changes must not resize a captured canvas.
            ui.set_min_height(ui.spacing().interact_size.y);
            ui.horizontal_wrapped(|ui| {
                if self.session.read_only {
                    ui.label("Read-only project");
                }
                if let Some(error) = &self.session.asset_error {
                    ui.colored_label(Color32::LIGHT_RED, error);
                } else if self.session.asset_rendered_revision != Some(self.session.revision) {
                    ui.spinner();
                    ui.label("Evaluating material");
                }
                if !self.workspace.notice.is_empty() {
                    ui.colored_label(Color32::LIGHT_YELLOW, &self.workspace.notice);
                }
                if let Some(id) = self.last_job
                    && let Ok(status) = self.session.jobs.status(id)
                {
                    ui.label(format!("Export {}", status.state));
                    if let Some(error) = status.error {
                        ui.colored_label(Color32::LIGHT_RED, error);
                    }
                    if status.state == "running" && ui.button("Cancel export").clicked() {
                        self.asset_command("job.cancel", json!({"id":id}));
                    }
                }
            });
        });
        egui::SidePanel::left("asset-stack")
            .default_width(250.)
            .show(ctx, |ui| {
                ui.heading("Texture sets");
                for texture_set in &project.texture_sets {
                    let response = ui.selectable_label(texture_set.id == set_id, &texture_set.name);
                    self.workspace.regions.insert(
                        format!("asset-texture-set-{}", texture_set.id),
                        response.rect,
                    );
                    if response.clicked() {
                        self.asset_ui.set = Some(texture_set.id);
                        self.selected = texture_set.layers.last().map(|layer| layer.id);
                    }
                }
                ui.separator();
                let add = ui.menu_button("Add Effect", |ui| {
                    for (label, operation) in [
                        ("Fill", json!(MaterialOperation::Fill)),
                        (
                            "Paint",
                            json!(MaterialOperation::Paint {
                                base: None,
                                strokes: vec![]
                            }),
                        ),
                        (
                            "Adjustment",
                            json!(MaterialOperation::Adjustment {
                                exposure: 0.,
                                saturation: 1.,
                            }),
                        ),
                        ("Group", json!(MaterialOperation::Group)),
                        ("Mesh maps", json!({"type":"mesh_maps"})),
                    ] {
                        let response = ui.button(label);
                        self.workspace.regions.insert(
                            format!("asset-add-{}", label.to_lowercase().replace(' ', "-")),
                            response.rect,
                        );
                        if response.clicked() {
                            self.asset_command(
                                "asset.layer.add",
                                json!({
                                    "texture_set_id": set_id,
                                    "name": label,
                                    "operation": operation,
                                }),
                            );
                            ui.close();
                        }
                    }
                    if ui.button("Image projection").clicked() {
                        self.add_asset_projection(set_id);
                        ui.close();
                    }
                    ui.separator();
                    let selected = self
                        .selected
                        .filter(|id| project.layer(set_id, *id).is_ok());
                    for (scope, label, key) in [
                        (
                            crate::asset::effects::EffectScope::Content,
                            "Content filters",
                            "content",
                        ),
                        (
                            crate::asset::effects::EffectScope::Mask,
                            "Mask filters",
                            "mask",
                        ),
                    ] {
                        let allowed = selected.is_some()
                            && (scope == crate::asset::effects::EffectScope::Mask
                                || self.asset_ui.channel != Channel::Normal);
                        let menu = ui
                            .add_enabled_ui(allowed, |ui| {
                                ui.menu_button(label, |ui| {
                                    for operation in
                                        crate::asset::effects::EffectOperation::defaults(scope)
                                    {
                                        let response = ui.button(operation.label());
                                        self.workspace.regions.insert(
                                            format!("asset-add-{}-{key}", operation.key()),
                                            response.rect,
                                        );
                                        if response.clicked() {
                                            self.add_owned_filter(
                                                set_id,
                                                selected.unwrap(),
                                                scope,
                                                operation,
                                            );
                                            ui.close();
                                        }
                                    }
                                })
                            })
                            .inner;
                        self.workspace
                            .regions
                            .insert(format!("asset-add-{key}-filters"), menu.response.rect);
                    }
                });
                self.workspace
                    .regions
                    .insert("asset-add-effect".into(), add.response.rect);
                ui.separator();
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for layer in set.layers.iter().rev() {
                        ui.horizontal(|ui| {
                            let mut enabled = layer.enabled;
                            let response = ui.checkbox(&mut enabled, "");
                            self.workspace
                                .regions
                                .insert(format!("asset-layer-enabled-{}", layer.id), response.rect);
                            if response.changed() {
                                let started = std::time::Instant::now();
                                let revision = self.session.revision;
                                self.asset_command(
                                    "asset.layer.update",
                                    json!({
                                        "texture_set_id": set_id,
                                        "layer_id": layer.id,
                                        "enabled": enabled,
                                    }),
                                );
                                if self.session.revision != revision
                                    && std::env::var_os("TEXTURE_WORKSHOP_PERF_TRACE").is_some()
                                {
                                    self.asset_ui.performance_edit =
                                        Some((self.session.revision, started));
                                }
                            }
                            let response =
                                ui.selectable_label(self.selected == Some(layer.id), &layer.name);
                            self.workspace
                                .regions
                                .insert(format!("asset-layer-{}", layer.id), response.rect);
                            if response.clicked() {
                                self.selected = Some(layer.id);
                            }
                        });
                    }
                });
                if let Some(layer_id) = self.selected {
                    ui.horizontal(|ui| {
                        for (label, method) in [
                            ("Duplicate", "asset.layer.duplicate"),
                            ("Remove", "asset.layer.remove"),
                        ] {
                            let response = ui.button(label);
                            self.workspace
                                .regions
                                .insert(format!("asset-{}", label.to_lowercase()), response.rect);
                            if response.clicked() {
                                self.asset_command(
                                    method,
                                    json!({
                                        "texture_set_id": set_id,
                                        "layer_id": layer_id,
                                    }),
                                );
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        if let Some(index) =
                            set.layers.iter().position(|layer| layer.id == layer_id)
                        {
                            for (label, destination) in [
                                ("Move up", (index + 1).min(set.layers.len() - 1)),
                                ("Move down", index.saturating_sub(1)),
                            ] {
                                let response = ui.button(label);
                                self.workspace.regions.insert(
                                    format!("asset-{}", label.to_lowercase().replace(' ', "-")),
                                    response.rect,
                                );
                                if response.clicked() {
                                    self.asset_command(
                                        "asset.layer.move",
                                        json!({
                                            "texture_set_id": set_id,
                                            "layer_id": layer_id,
                                            "destination": destination,
                                        }),
                                    );
                                }
                            }
                        }
                    });
                }
            });
        let reviewing_polygroups = self.asset_ui.mesh_view
            && self.asset_ui.view.as_ref().is_some_and(|view| view.mode == ViewMode::Polygroups);
        egui::SidePanel::right("asset-properties")
            .default_width(320.)
            .show(ctx, |ui| {
                if reviewing_polygroups {
                    self.asset_polygroup_legend(ui, &project);
                    return;
                }
                ui.heading("Layer Properties");
                let properties = egui::ScrollArea::vertical()
                    .show(ui, |ui| self.asset_layer_properties(ui, &project, set_id));
                self.workspace
                    .regions
                    .insert("asset-properties-viewport".into(), properties.inner_rect);
            });
        self.asset_codex_chat(ctx);
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                let mut enter_polygroups = false;
                let response = ui.selectable_label(self.asset_ui.mesh_view, "3D asset");
                self.workspace
                    .regions
                    .insert("asset-view-mesh".into(), response.rect);
                if response.clicked() {
                    self.asset_ui.mesh_view = true;
                }
                let response = ui.selectable_label(!self.asset_ui.mesh_view, "UV view");
                self.workspace
                    .regions
                    .insert("asset-view-uv".into(), response.rect);
                if response.clicked() {
                    self.asset_ui.mesh_view = false;
                    self.asset_ui.polygroup_split = None;
                }
                let previous_channel = self.asset_ui.channel;
                egui::ComboBox::from_id_salt("asset-channel")
                    .selected_text(channel_label(self.asset_ui.channel))
                    .show_ui(ui, |ui| {
                        for channel in Channel::ALL {
                            ui.selectable_value(
                                &mut self.asset_ui.channel,
                                channel,
                                channel_label(channel),
                            );
                        }
                    });
                if self.asset_ui.mesh_view {
                    if let Some(view) = &mut self.asset_ui.view {
                        if previous_channel != self.asset_ui.channel
                            && matches!(view.mode, ViewMode::Channel(_) | ViewMode::Unlit)
                        {
                            view.mode = ViewMode::Channel(self.asset_ui.channel);
                        }
                        let material = ui
                            .selectable_label(view.mode == ViewMode::Lit, "PBR material")
                            .on_hover_text("Preview the complete material with lighting, roughness, metallic and normals.");
                        self.workspace.regions.insert("asset-view-material".into(), material.rect);
                        if material.clicked() {
                            view.mode = ViewMode::Lit;
                            self.asset_ui.polygroup_split = None;
                        }
                        let channel = ui
                            .selectable_label(matches!(view.mode, ViewMode::Channel(_) | ViewMode::Unlit), "Show channel")
                            .on_hover_text("Inspect the selected channel without material lighting.");
                        self.workspace.regions.insert("asset-view-channel".into(), channel.rect);
                        if channel.clicked() {
                            view.mode = ViewMode::Channel(self.asset_ui.channel);
                            self.asset_ui.polygroup_split = None;
                        }
                        let polygroups = ui.selectable_label(view.mode == ViewMode::Polygroups, "Polygroups")
                            .on_hover_text("Review the named surface masks directly on the mesh.");
                        self.workspace.regions.insert("asset-view-polygroups".into(), polygroups.rect);
                        if polygroups.clicked() {
                            view.mode = ViewMode::Polygroups;
                            enter_polygroups = true;
                        }
                        if ui.button("Fit").clicked() {
                            view.camera = crate::asset::render::Camera::framed(&project.mesh);
                        }
                        ui.add(egui::Slider::new(&mut view.exposure, -4.0..=4.).text("Exposure"));
                    }
                } else {
                    ui.checkbox(&mut self.asset_ui.show_uv, "UV edges");
                }
                if enter_polygroups {
                    self.asset_ui.reset_document_drafts();
                }
                ui.label(format!("{} × {}", set.resolution[0], set.resolution[1]));
            });
            let target = GestureTarget {
                revision: self.session.revision,
                set: set_id,
                layer: self.selected.unwrap_or(0),
                mode: self.asset_ui.mode,
                paint_mask: self.asset_ui.paint_mask,
                mesh_view: self.asset_ui.mesh_view,
            };
            if self.asset_ui.cancel_changed_gesture(target) {
                self.workspace.notice =
                    "Stroke cancelled because its document, target or tool changed.".into();
            }
            if self.asset_ui.mesh_view {
                self.asset_mesh_canvas(ui, &project, set_id);
            } else {
                self.asset_uv_canvas(ui, &project, set_id);
            }
        });
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    fn asset_polygroup_legend(&mut self, ui: &mut egui::Ui, project: &crate::asset::AssetProject) {
        use crate::asset::polygroups::{OVERLAP, UNASSIGNED, color};
        ui.heading("Polygroups");
        if project.selections.is_empty() {
            ui.label("Create a named selection from the mesh or ask your agent to assign a region.");
        }
        let swatch = |ui: &mut egui::Ui, [r, g, b]: [u8; 3]| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(13.), Sense::hover());
            ui.painter().rect_filled(rect, 2., egui::Color32::from_rgb(r, g, b));
        };
        ui.horizontal(|ui| {
            swatch(ui, UNASSIGNED);
            ui.label("Unassigned");
            swatch(ui, OVERLAP);
            ui.label("Overlapping selections");
        });
        ui.separator();
        if self.polygroup_split_controls(ui, project) {
            return;
        }
        if self.asset_ui.polygroup_rename.as_ref().is_some_and(|(id, original, _)| {
            !project.selections.iter().any(|item| item.id == *id && item.name == *original)
        }) {
            self.asset_ui.polygroup_rename = None;
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            for group in &project.selections {
                ui.push_id(group.id, |ui| {
                    let mut rename = None;
                    ui.horizontal(|ui| {
                        swatch(ui, color(group.id));
                        let editing = self.asset_ui.polygroup_rename.as_mut()
                            .filter(|(id, _, _)| *id == group.id);
                        if let Some((_, original, draft)) = editing {
                            let input = ui.add(egui::TextEdit::singleline(draft).desired_width(116.).char_limit(120));
                            self.workspace.regions.insert("polygroup-name".into(), input.rect);
                            let save = ui.add_enabled(!draft.trim().is_empty() && draft.trim() != original, egui::Button::new("Save"));
                            self.workspace.regions.insert("polygroup-save-name".into(), save.rect);
                            if save.clicked() {
                                rename = Some(draft.trim().to_owned());
                            }
                            if ui.button("Cancel").clicked() {
                                self.asset_ui.polygroup_rename = None;
                            }
                        } else {
                            let button = ui.add_enabled(!self.session.read_only, egui::Button::new("Rename"));
                            self.workspace.regions.insert(format!("polygroup-rename-{}", group.id), button.rect);
                            if button.clicked() {
                                self.asset_ui.polygroup_rename = Some((group.id, group.name.clone(), group.name.clone()));
                            }
                            let split = ui.add_enabled(!self.session.read_only, egui::Button::new("Split"));
                            self.workspace.regions.insert(format!("polygroup-split-{}", group.id), split.rect);
                            if split.clicked() {
                                self.asset_ui.polygroup_split = Some(polygroup::SplitDraft::new(
                                    group, self.session.revision,
                                ));
                            }
                            let epoch = self.session.brush_document_epoch();
                            let focused = self.asset_ui.codex_chat.is_focused(epoch, group.id);
                            let name = ui.add(egui::Button::selectable(focused, &group.name).truncate())
                                .on_hover_text(format!("{} · Click to set or clear chat focus", group.name));
                            self.workspace.regions.insert(format!("polygroup-focus-{}", group.id), name.rect);
                            if name.clicked() {
                                self.asset_ui.codex_chat.focus(epoch, group.id);
                            }
                        }
                    });
                    if let Some(name) = rename {
                        self.asset_command("selection.update", json!({"selection_id":group.id,"name":name}));
                    }
                });
            }
        });
    }

    fn add_asset_projection(&mut self, set_id: u64) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Image", &["png", "jpg", "jpeg", "webp", "tif"])
            .pick_file()
        else {
            return;
        };
        let root = path.parent().unwrap_or(Path::new(".")).to_path_buf();
        if self
            .session
            .requires_stabilized_preparation("asset.image.import", &json!({"path":path}))
        {
            if let Err(error) = self.defer_native_asset_completion(
                "asset.image.import",
                json!({"path":path}),
                root.clone(),
                stabilized::CommandCompletion::Projection { set: set_id, root },
            ) {
                self.workspace.notice = error;
            }
            return;
        }
        match self.asset_command_at("asset.image.import", json!({"path": path}), &root) {
            Ok(resource) => self.asset_command(
                "asset.layer.add",
                projection_layer_params(set_id, resource["resource"].clone()),
            ),
            Err(error) => self.workspace.notice = error,
        }
    }

    fn asset_layer_properties(
        &mut self,
        ui: &mut egui::Ui,
        project: &crate::asset::AssetProject,
        set_id: u64,
    ) {
        if self.asset_ui.pending_command.is_some() {
            self.native_layer_pending_controls(ui);
            ui.label("Finishing layer change…");
            ui.disable();
        }
        let Some(layer_id) = self.selected else {
            self.asset_ui.polygon = None;
            ui.label("Add an effect to begin texturing.");
            return;
        };
        let Ok(layer) = project.layer(set_id, layer_id) else {
            return;
        };
        if self
            .asset_ui
            .polygon
            .as_ref()
            .is_some_and(|(revision, set, layer, _, _)| {
                *revision != self.session.revision || *set != set_id || *layer != layer_id
            })
        {
            self.asset_ui.polygon = None;
            self.workspace.notice =
                "The polygon draft was discarded because the document or selection changed.".into();
        }
        let mut changes = json!({"texture_set_id":set_id,"layer_id":layer_id});
        let mut changed = false;
        let mut name = layer.name.clone();
        let response = ui.text_edit_singleline(&mut name);
        self.workspace
            .regions
            .insert("asset-layer-name".into(), response.rect);
        if response.changed() {
            changes["name"] = json!(name);
            changed = true;
        }
        if matches!(layer.operation, MaterialOperation::MeshMaps(_)) {
            let mut parent = layer.parent;
            egui::ComboBox::from_id_salt("mesh-map-parent")
                .selected_text(
                    parent
                        .and_then(|id| project.layer(set_id, id).ok())
                        .map(|layer| layer.name.as_str())
                        .unwrap_or("Root stack"),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut parent, None, "Root stack");
                    for group in &project.texture_set(set_id).unwrap().layers {
                        if group.id != layer_id
                            && matches!(group.operation, MaterialOperation::Group)
                        {
                            ui.selectable_value(&mut parent, Some(group.id), &group.name);
                        }
                    }
                });
            if parent != layer.parent {
                changes["parent"] = json!(parent);
                changed = true;
            }
            if changed {
                self.asset_command("asset.layer.update", changes);
            }
            self.mesh_map_controls(ui, project, set_id, layer);
            return;
        }
        let mut opacity = layer.opacity;
        let response = ui.add(egui::Slider::new(&mut opacity, 0.0..=1.).text("Opacity"));
        self.workspace
            .regions
            .insert("asset-layer-opacity".into(), response.rect);
        if response.changed() {
            changes["opacity"] = json!(opacity);
            changed = true;
        }
        let mut blend = layer.blend;
        egui::ComboBox::from_id_salt("asset-blend")
            .selected_text(blend.label())
            .show_ui(ui, |ui| {
                for mode in BlendMode::ALL {
                    ui.selectable_value(&mut blend, mode, mode.label());
                }
            });
        if blend != layer.blend {
            changes["blend"] = json!(blend);
            changed = true;
        }
        if let Some(mixing) = self.asset_channel_mixing(ui, layer) {
            changes["channel_mixing"] = json!(mixing);
            changed = true;
        }
        self.asset_stack_preset_controls(ui, set_id, layer_id);
        let mut parent = layer.parent;
        egui::ComboBox::from_id_salt("asset-parent")
            .selected_text(
                parent
                    .and_then(|id| project.layer(set_id, id).ok())
                    .map(|l| l.name.as_str())
                    .unwrap_or("Root stack"),
            )
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut parent, None, "Root stack");
                for group in &project.texture_set(set_id).unwrap().layers {
                    if group.id != layer_id && matches!(group.operation, MaterialOperation::Group) {
                        ui.selectable_value(&mut parent, Some(group.id), &group.name);
                    }
                }
            });
        if parent != layer.parent {
            changes["parent"] = json!(parent);
            changed = true;
        }
        ui.separator();
        let mut channels = layer.channels.clone();
        let fill_values = matches!(layer.operation, MaterialOperation::Fill);
        if !fill_values {
            ui.label("Affected channels");
        }
        if channel_controls(ui, &mut channels, fill_values) {
            changes["channels"] = json!(channels);
            changed = true;
        }
        match &layer.operation {
            MaterialOperation::Paint { strokes, .. } => {
                let running = self
                    .asset_ui
                    .pick_worker
                    .as_ref()
                    .is_some_and(|worker| worker.busy());
                let pending = self.asset_ui.active.is_some()
                    || self.asset_ui.polygon_apply.is_some()
                    || self.asset_ui.stabilized_job.is_some()
                    || self.asset_ui.pending_pick.is_some()
                    || !self.asset_ui.completed_picks.is_empty()
                    || self.asset_ui.pick_job.is_some();
                if pending || running {
                    ui.label(if running && !pending {
                        "Cancelling stroke…"
                    } else {
                        "Finishing strokes…"
                    });
                    let cancel =
                        ui.add_enabled(pending, egui::Button::new("Cancel pending strokes"));
                    self.workspace
                        .regions
                        .insert("asset-cancel-strokes".into(), cancel.rect);
                    if cancel.clicked() {
                        self.asset_ui.cancel_input();
                        self.workspace.notice = "Pending strokes cancelled.".into();
                    }
                }

                ui.separator();
                let tool = egui::ComboBox::from_id_salt("paint-tool")
                    .selected_text(if self.asset_ui.polygon_tool {
                        "Filled UV polygon"
                    } else {
                        "Brush"
                    })
                    .show_ui(ui, |ui| {
                        let response =
                            ui.selectable_value(&mut self.asset_ui.polygon_tool, false, "Brush");
                        self.workspace
                            .regions
                            .insert("asset-brush-tool-option".into(), response.rect);
                        let response = ui
                            .add_enabled_ui(self.asset_ui.mode != PaintMode::Smudge, |ui| {
                                ui.selectable_value(
                                    &mut self.asset_ui.polygon_tool,
                                    true,
                                    "Filled UV polygon",
                                )
                            })
                            .inner;
                        self.workspace
                            .regions
                            .insert("asset-polygon-tool-option".into(), response.rect);
                    });
                self.workspace
                    .regions
                    .insert("asset-paint-tool".into(), tool.response.rect);
                self.brush_footprint_controls(ui, set_id, layer_id);
                self.brush_projector_controls(ui, project, set_id, layer_id);
                self.quick_mask_controls(ui, project, set_id, layer_id);
                self.geometry_exclusion_controls(ui, project, set_id, layer_id);
                self.brush_stabilization_controls(ui, set_id, layer_id);
                let mesh_only = self
                    .session
                    .brush_tool_snapshot(set_id, layer_id)
                    .is_ok_and(|tool| {
                        tool.settings.particles.is_some()
                            || tool.projector.enabled
                            || matches!(tool.settings.footprint, BrushFootprint::Mesh { .. })
                    });
                let stabilization_enabled = self
                    .session
                    .brush_tool_snapshot(set_id, layer_id)
                    .is_ok_and(|tool| tool.settings.stabilization.enabled);
                if self.asset_ui.polygon_tool {
                    ui.label("Click points on the UV canvas, then apply. Filled edges are hard; opacity and flow control coverage.");
                    let count = self
                        .asset_ui
                        .polygon
                        .as_ref()
                        .map_or(0, |(_, _, _, stroke, _)| match &stroke.path {
                            StrokePath::UvPolygon { points } => points.len(),
                            _ => 0,
                        });
                    ui.label(format!("{count} / 256 points"));
                    let mut apply = false;
                    ui.horizontal(|ui| {
                        let response = ui.add_enabled(
                            count >= 3 && !mesh_only && !stabilization_enabled,
                            egui::Button::new("Apply polygon"),
                        );
                        self.workspace
                            .regions
                            .insert("asset-polygon-apply".into(), response.rect);
                        apply = response.clicked();
                        let response = ui.button("Cancel polygon");
                        self.workspace
                            .regions
                            .insert("asset-polygon-cancel".into(), response.rect);
                        if response.clicked() {
                            self.asset_ui.polygon = None;
                        }
                    });
                    if apply
                        && !stabilization_enabled
                        && !mesh_only
                        && let Some((revision, set, target, stroke, mask)) =
                            self.asset_ui.polygon.clone()
                        && revision == self.session.revision
                        && set == set_id
                        && target == layer_id
                    {
                        let root = self
                            .bridge
                            .as_ref()
                            .map(|b| b.session.workspace.clone())
                            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
                        if self
                            .session
                            .requires_stabilized_preparation("paint.stroke", &json!({}))
                            || stroke.mode.samples_material()
                            || self
                                .session
                                .brush_tool_snapshot(set_id, layer_id)
                                .is_ok_and(|tool| tool.quick_mask.is_active())
                        {
                            let result = self
                                .queue_prepared_polygon(ui, revision, set, target, stroke, mask);
                            match result {
                                Ok(()) => self.asset_ui.polygon = None,
                                Err(error) => self.workspace.notice = error,
                            }
                        } else {
                            match self.asset_command_at("paint.stroke", json!({"texture_set_id":set,"layer_id":target,"stroke":stroke,"mask":mask}), &root) {
                                Ok(_) => self.asset_ui.polygon = None,
                                Err(error) => self.workspace.notice = error,
                            }
                        }
                    }
                } else {
                    self.asset_ui.polygon = None;
                }
                self.brush_preset_controls(ui, set_id, layer_id);
                let Ok(tool) = self.session.brush_tool_snapshot(set_id, layer_id) else {
                    return;
                };
                let mut draft = tool.settings.clone();
                let object_size = matches!(
                    draft.footprint,
                    BrushFootprint::Mesh {
                        sizing: BrushSizing::Object,
                        ..
                    }
                );
                let explicit_pixels = match draft.footprint {
                    BrushFootprint::Mesh {
                        sizing: BrushSizing::Viewport,
                        ..
                    } => Some("Radius (logical px)"),
                    BrushFootprint::Mesh {
                        sizing: BrushSizing::Texture,
                        ..
                    } => Some("Radius (reference texels)"),
                    _ => None,
                };
                let brush = &mut draft.brush;
                ui.label("Brush");
                if ui
                    .selectable_label(self.asset_ui.pick_color, "Pick color from asset")
                    .clicked()
                {
                    self.asset_ui.pick_color = !self.asset_ui.pick_color;
                }
                let radius = ui.add(if object_size {
                    egui::Slider::new(&mut brush.radius, 0.000001..=1000.)
                        .logarithmic(true)
                        .clamping(egui::SliderClamping::Never)
                        .custom_formatter(|value, _| {
                            let value = value as f32;
                            if value != 0. && (value.abs() < 0.00001 || value.abs() >= 1000.) {
                                format!("{value:.8e}")
                            } else {
                                value.to_string()
                            }
                        })
                        .text("Radius (m)")
                } else if let Some(label) = explicit_pixels {
                    egui::Slider::new(&mut brush.radius, 0.01..=8192.)
                        .logarithmic(true)
                        .clamping(egui::SliderClamping::Never)
                        .custom_formatter(|value, _| (value as f32).to_string())
                        .text(label)
                } else {
                    egui::Slider::new(&mut brush.radius, 0.5..=256.)
                        .logarithmic(true)
                        .clamping(egui::SliderClamping::Edits)
                        .text("Radius (px)")
                });
                self.workspace
                    .regions
                    .insert("asset-brush-radius".into(), radius.rect);
                ui.add(
                    egui::Slider::new(&mut brush.hardness, 0.0..=1.)
                        .clamping(egui::SliderClamping::Edits)
                        .text("Hardness"),
                );
                ui.add(
                    egui::Slider::new(&mut brush.flow, 0.0..=1.)
                        .clamping(egui::SliderClamping::Edits)
                        .text("Flow"),
                );
                ui.add(
                    egui::Slider::new(&mut brush.opacity, 0.0..=1.)
                        .clamping(egui::SliderClamping::Edits)
                        .text("Brush opacity"),
                );
                for (id, label, response) in [
                    (
                        "size",
                        "Pressure controls size",
                        &mut brush.dynamics.size_pressure,
                    ),
                    (
                        "flow",
                        "Pressure controls flow",
                        &mut brush.dynamics.flow_pressure,
                    ),
                ] {
                    let toggle = ui.checkbox(&mut response.enabled, label);
                    self.workspace
                        .regions
                        .insert(format!("asset-brush-pressure-{id}"), toggle.rect);
                    ui.add_enabled_ui(response.enabled, |ui| {
                        let minimum = ui.add(
                            egui::Slider::new(&mut response.minimum, 0.0..=1.)
                                .clamping(egui::SliderClamping::Edits)
                                .text(format!("Minimum {id}")),
                        );
                        self.workspace
                            .regions
                            .insert(format!("asset-brush-pressure-{id}-minimum"), minimum.rect);
                        let curve = ui.add(
                            egui::Slider::new(&mut response.exponent, 0.1..=8.)
                                .clamping(egui::SliderClamping::Edits)
                                .text(format!("{id} response")),
                        );
                        self.workspace
                            .regions
                            .insert(format!("asset-brush-pressure-{id}-response"), curve.rect);
                    });
                }
                let reach = &mut draft.surface_reach;
                ui.label("Surface reach (3D brush)");
                let connected =
                    ui.checkbox(&mut reach.same_component, "Limit to connected surface");
                self.workspace
                    .regions
                    .insert("asset-brush-surface-component".into(), connected.rect);
                let mut angle_limited = reach.normal_min_dot > -1.;
                let limit = ui.checkbox(&mut angle_limited, "Limit surface angle");
                self.workspace
                    .regions
                    .insert("asset-brush-surface-normal-limit".into(), limit.rect);
                if limit.changed() {
                    reach.normal_min_dot = if angle_limited { 0.1 } else { -1. };
                }
                if angle_limited {
                    let mut degrees = reach.normal_min_dot.acos().to_degrees();
                    let angle = ui.add(
                        egui::Slider::new(&mut degrees, 1.0..=179.9)
                            .clamping(egui::SliderClamping::Edits)
                            .clamping(egui::SliderClamping::Edits)
                            .text("Surface angle (degrees)"),
                    );
                    self.workspace
                        .regions
                        .insert("asset-brush-surface-angle".into(), angle.rect);
                    if angle.changed() {
                        reach.normal_min_dot = degrees.to_radians().cos();
                    }
                }
                let depth = ui.add(
                    egui::Slider::new(&mut reach.depth_radius, 0.0..=8.0)
                        .clamping(egui::SliderClamping::Edits)
                        .text("Depth / radius"),
                );
                self.workspace
                    .regions
                    .insert("asset-brush-surface-depth".into(), depth.rect);
                ui.small("Depth reaches both sides of the stamp plane; it does not use camera visibility.");
                let reset = ui.button("Reset surface reach");
                self.workspace
                    .regions
                    .insert("asset-brush-surface-reset".into(), reset.rect);
                if reset.clicked() {
                    *reach = SurfaceBrushReach::default();
                }
                channel_controls(ui, &mut brush.channels, true);
                let reset = ui.button("Reset dynamics");
                self.workspace
                    .regions
                    .insert("asset-brush-reset-dynamics".into(), reset.rect);
                if reset.clicked() {
                    brush.dynamics = Default::default();
                    if let Some((_, set, target, stroke, _)) = &mut self.asset_ui.polygon
                        && *set == set_id
                        && *target == layer_id
                    {
                        stroke.brush.dynamics = Default::default();
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    for (mode, label, id) in [
                        (PaintMode::Paint, "Paint", "paint"),
                        (PaintMode::Erase, "Erase", "erase"),
                        (PaintMode::Clone, "Clone", "clone"),
                        (PaintMode::CloneBelow, "Clone below", "clone-below"),
                        (PaintMode::Smudge, "Smudge", "smudge"),
                        (PaintMode::Blur, "Blur", "blur"),
                    ] {
                        let response = ui.selectable_value(&mut self.asset_ui.mode, mode, label);
                        self.workspace
                            .regions
                            .insert(format!("asset-brush-mode-{id}"), response.rect);
                    }
                });
                if matches!(self.asset_ui.mode, PaintMode::Clone | PaintMode::CloneBelow) {
                    ui.horizontal(|ui| {
                        ui.label("Source UV offset");
                        for value in &mut self.asset_ui.clone_offset {
                            ui.add(egui::DragValue::new(value).speed(0.005));
                        }
                    });
                }
                self.brush_sampling_controls(ui, set_id, layer_id);
                self.procedural_alpha_controls(ui, brush, set_id, layer_id);
                self.particle_controls(ui, &mut draft.particles);
                egui::CollapsingHeader::new("Advanced brush").show(ui, |ui| {
                    let follow = ui.checkbox(
                        &mut brush.dynamics.follow_direction,
                        "Follow stroke direction",
                    );
                    self.workspace
                        .regions
                        .insert("asset-brush-follow-direction".into(), follow.rect);
                    let flow = ui.add(
                        egui::Slider::new(&mut brush.dynamics.flow_jitter, 0.0..=1.)
                            .clamping(egui::SliderClamping::Edits)
                            .text("Flow variation"),
                    );
                    self.workspace
                        .regions
                        .insert("asset-brush-flow-variation".into(), flow.rect);
                    let position = ui.add(
                        egui::Slider::new(&mut brush.dynamics.position_jitter, 0.0..=1.)
                            .clamping(egui::SliderClamping::Edits)
                            .text("Position variation"),
                    );
                    self.workspace
                        .regions
                        .insert("asset-brush-position-variation".into(), position.rect);
                    ui.add(
                        egui::Slider::new(&mut brush.spacing, 0.01..=4.)
                            .clamping(egui::SliderClamping::Edits)
                            .text("Spacing"),
                    );
                    ui.add(
                        egui::Slider::new(
                            &mut brush.angle,
                            -std::f32::consts::PI..=std::f32::consts::PI,
                        )
                        .clamping(egui::SliderClamping::Edits)
                        .text("Angle"),
                    );
                    ui.add(
                        egui::Slider::new(&mut brush.size_jitter, 0.0..=1.)
                            .clamping(egui::SliderClamping::Edits)
                            .text("Size variation"),
                    );
                    ui.add(
                        egui::Slider::new(&mut brush.angle_jitter, 0.0..=1.)
                            .clamping(egui::SliderClamping::Edits)
                            .text("Rotation variation"),
                    );
                    ui.horizontal(|ui| {
                        ui.label("Seed");
                        ui.add(egui::DragValue::new(&mut brush.seed));
                    });
                    egui::ComboBox::from_id_salt("brush-alpha")
                        .selected_text(
                            brush
                                .alpha
                                .as_ref()
                                .and_then(|hash| project.resources.get(hash))
                                .map(|r| r.name.as_str())
                                .unwrap_or(if brush.alpha.is_some() {
                                    "Alpha unavailable"
                                } else {
                                    "Round alpha"
                                }),
                        )
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut brush.alpha, None, "Round alpha");
                            for (hash, resource) in
                                project.resources.iter().filter(|(_, resource)| {
                                    !resource.bytes.starts_with(crate::asset::sampling::MAGIC)
                                })
                            {
                                ui.selectable_value(
                                    &mut brush.alpha,
                                    Some(hash.clone()),
                                    &resource.name,
                                );
                            }
                        });
                });
                if draft != tool.settings {
                    self.cancel_drawing_for_brush_change();
                    if let Err(error) =
                        self.session
                            .update_brush_tool(tool.binding, tool.tool_generation, draft)
                    {
                        self.workspace.notice = error;
                    }
                }
                ui.label(format!("{} editable strokes", strokes.len()));
            }
            MaterialOperation::Projection { .. } => {
                if let Some(operation) =
                    self.material_projection_properties(ui, project, set_id, layer)
                {
                    changes["operation"] = json!(operation);
                    changed = true;
                }
            }
            MaterialOperation::Adjustment {
                exposure,
                saturation,
            } => {
                let mut exposure = *exposure;
                let mut saturation = *saturation;
                ui.add(egui::Slider::new(&mut exposure, -8.0..=8.).text("Exposure"));
                ui.add(egui::Slider::new(&mut saturation, 0.0..=4.).text("Saturation"));
                let operation = MaterialOperation::Adjustment {
                    exposure,
                    saturation,
                };
                if operation != layer.operation {
                    changes["operation"] = json!(operation);
                    changed = true;
                }
            }
            _ => {}
        }
        ui.separator();
        if self.layer_effect_controls(
            ui,
            set_id,
            layer,
            crate::asset::effects::EffectScope::Content,
        ) {
            return;
        }
        self.resource_controls(ui, project, set_id, layer.id);
        ui.label("Mask");
        self.screen_selection_controls(ui, project, set_id, layer.id);
        if let Some(hit) = self.asset_ui.picked.clone()
            && hit.mesh_hash == project.mesh.sha256
        {
            let part = &project.mesh.parts[hit.part as usize];
            if ui.button(format!("Create selection from {part}")).clicked() {
                self.asset_command(
                    "selection.create",
                    json!({"name":part,"mesh_hash":hit.mesh_hash,"kind":"part","target":hit.part}),
                );
            }
        }
        let mut selection = layer.mask.selection;
        egui::ComboBox::from_id_salt("mask-selection")
            .selected_text(
                selection
                    .and_then(|id| project.selections.iter().find(|s| s.id == id))
                    .map(|s| s.name.as_str())
                    .unwrap_or("All surfaces"),
            )
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut selection, None, "All surfaces");
                for selected in &project.selections {
                    ui.selectable_value(&mut selection, Some(selected.id), &selected.name);
                }
            });
        let mut image = layer.mask.image.clone();
        egui::ComboBox::from_id_salt("mask-image")
            .selected_text(
                image
                    .as_ref()
                    .and_then(|hash| project.resources.get(hash))
                    .map(|r| r.name.as_str())
                    .unwrap_or("No image mask"),
            )
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut image, None, "No image mask");
                for (hash, resource) in project.resources.iter().filter(|(_, resource)| {
                    !resource.bytes.starts_with(crate::asset::sampling::MAGIC)
                }) {
                    ui.selectable_value(&mut image, Some(hash.clone()), &resource.name);
                }
            });
        let mut inverted = layer.mask.inverted;
        let invert = ui.checkbox(&mut inverted, "Invert mask");
        self.workspace
            .regions
            .insert("asset-mask-inverted".into(), invert.rect);
        let paint_mask = ui.checkbox(&mut self.asset_ui.paint_mask, "Paint selected layer mask");
        self.workspace
            .regions
            .insert("asset-paint-mask".into(), paint_mask.rect);
        if self.layer_effect_controls(ui, set_id, layer, crate::asset::effects::EffectScope::Mask) {
            return;
        }
        if selection != layer.mask.selection
            || image != layer.mask.image
            || inverted != layer.mask.inverted
        {
            let settings = crate::session::stabilized_paint::NativeMaskSettings {
                selection,
                image,
                inverted,
            };
            if let Err(error) = self.defer_native_mask_command(changes, settings) {
                self.workspace.notice = error;
            }
        } else if changed {
            self.asset_command("asset.layer.update", changes);
        }
    }

    fn asset_mesh_canvas(
        &mut self,
        ui: &mut egui::Ui,
        project: &crate::asset::AssetProject,
        set_id: u64,
    ) {
        let Some(renderer) = self.asset_renderer.clone() else {
            ui.label("A hardware GPU is required for the mesh viewport.");
            return;
        };
        let Some(mut settings) = self.asset_ui.view.clone() else {
            return;
        };
        let (rect, response) = ui.allocate_exact_size(
            ui.available_size().max(Vec2::splat(1.)),
            Sense::click_and_drag(),
        );
        self.workspace
            .regions
            .insert("asset-mesh-canvas".into(), rect);
        let layer = self.selected.and_then(|id| project.layer(set_id, id).ok());
        let reviewing = settings.mode == ViewMode::Polygroups;
        let splitting = reviewing && self.asset_ui.polygroup_split.is_some();
        let placing = !reviewing && self.material_projection_handles_active(project, set_id);
        let selecting = !reviewing && self.screen_selection_active(project, set_id);
        let painting = !reviewing && !placing
            && !selecting
            && layer.is_some_and(|layer| {
                matches!(layer.operation, MaterialOperation::Paint { .. })
                    || self.asset_ui.paint_mask
            })
            && !self.asset_ui.pick_color
            && !(self.asset_ui.mode.samples_material()
                && (self.asset_ui.paint_mask
                    || (self.asset_ui.mode == PaintMode::Smudge && self.asset_ui.polygon_tool)))
            && layer.is_some_and(|l| {
                if self
                    .session
                    .brush_tool_snapshot(set_id, l.id)
                    .is_ok_and(|s| s.settings.particles.is_some())
                    && (self.asset_ui.polygon_tool
                        || !matches!(self.asset_ui.mode, PaintMode::Paint | PaintMode::Erase))
                {
                    return false;
                }
                !matches!(l.operation, MaterialOperation::Paint { .. })
                    || self
                        .session
                        .brush_tool_snapshot(set_id, l.id)
                        .is_ok_and(|s| s.ready)
            });
        let delta = ui.input(|input| input.pointer.delta());
        let mut eye = glam::Vec3::from(settings.camera.eye);
        let mut target = glam::Vec3::from(settings.camera.target);
        let offset = eye - target;
        let distance = offset.length();
        if response.dragged_by(egui::PointerButton::Secondary)
            || (!splitting
                && !placing
                && !painting
                && !selecting
                && response.dragged_by(egui::PointerButton::Primary))
        {
            let yaw = offset.x.atan2(offset.z) - delta.x * 0.008;
            let pitch = (offset.y / distance).asin().clamp(-1.5, 1.5) + delta.y * 0.008;
            let pitch = pitch.clamp(-1.5, 1.5);
            eye = target
                + glam::Vec3::new(
                    yaw.sin() * pitch.cos(),
                    pitch.sin(),
                    yaw.cos() * pitch.cos(),
                ) * distance;
        }
        if response.dragged_by(egui::PointerButton::Middle) {
            let direction = (target - eye).normalize();
            let right = direction
                .cross(glam::Vec3::from(settings.camera.up))
                .normalize();
            let up = right.cross(direction);
            let translation = (right * (-delta.x) + up * delta.y) * distance * 0.002;
            eye += translation;
            target += translation;
        }
        if response.hovered() {
            let scroll = ui.input(|input| input.raw_scroll_delta.y);
            if scroll != 0. {
                let next = (distance * (-scroll * 0.002).exp())
                    .clamp(settings.camera.near * 4., settings.camera.far * 0.8);
                eye = target + (eye - target).normalize() * next;
            }
        }
        settings.camera.eye = eye.to_array();
        settings.camera.target = target.to_array();
        self.asset_ui.view = Some(settings.clone());
        if self.asset_ui.scene_revision.is_some()
            && let Err(error) =
                super::asset_view::canvas(ui, rect, renderer.clone(), settings.clone())
        {
            self.workspace.notice = error;
        }
        if reviewing {
            if splitting {
                self.polygroup_split_canvas(ui, rect, &settings);
            }
            return;
        }
        self.draw_projector_overlay(ui, project, set_id, rect);
        if placing {
            self.material_projection_handles(ui, project, set_id, rect, &settings);
            return;
        }
        if selecting {
            self.screen_selection_canvas(ui, project, set_id, rect, &settings);
            return;
        }
        let size = [
            rect.width().round().max(1.) as u32,
            rect.height().round().max(1.) as u32,
        ];
        if let Err(error) =
            self.capture_prepared_polygon(rect, settings.clone(), true, ui.ctx().pixels_per_point())
        {
            self.asset_ui.cancel_input();
            self.workspace.notice = error;
            return;
        }
        if self
            .asset_ui
            .pending_pick
            .iter()
            .chain(self.asset_ui.completed_picks.iter())
            .chain(self.asset_ui.pick_job.iter().map(|(_, pending)| pending))
            .any(|pending| {
                !pending.matches_canvas(rect, size, &settings, ui.ctx().pixels_per_point())
            })
            || self.asset_ui.stabilized_job.as_ref().is_some_and(|job| {
                !job.cancelled
                    && !job.pending.matches_canvas(
                        rect,
                        size,
                        &settings,
                        ui.ctx().pixels_per_point(),
                    )
            })
        {
            self.asset_ui.cancel_input();
            self.workspace.notice = "Stroke cancelled because the canvas or camera changed.".into();
        }
        let mut actions =
            self.asset_paint_actions(ui, rect, painting && !self.asset_ui.polygon_tool);
        if actions.contains(&PaintAction::Cancel) {
            self.asset_ui.cancel_input();
            self.workspace.notice = "Stroke cancelled: input, canvas or focus changed, or the sample limit was reached. Start a new stroke.".into();
            return;
        }
        let source_scene = renderer
            .lock()
            .ok()
            .and_then(|renderer| renderer.pick_scene_epoch());
        let rejected_begin = self.asset_ui.filter_mesh_begins(
            &mut actions,
            source_scene.is_some() && self.asset_ui.scene_revision == Some(self.session.revision),
        );
        if self
            .asset_ui
            .completed_picks
            .iter()
            .chain(self.asset_ui.pending_pick.iter())
            .any(|pending| {
                pending.baked.is_none()
                    && pending.snapshot.is_none()
                    && Some(pending.source_scene) != source_scene
            })
        {
            self.asset_ui.cancel_input();
            self.workspace.notice="The mesh view changed before surface picking was ready. Start a new stroke on the current view.".into();
            return;
        }
        let resident_source = renderer
            .lock()
            .ok()
            .and_then(|renderer| renderer.pick_resident_source());
        // Observe opacity only for pointer interaction or a queued gesture. Keep the
        // exact accepted snapshot pinned until its observation can be installed.
        if self.asset_ui.pick_observation.is_none()
            && (response.hovered()
                || self.asset_ui.pending_pick.is_some()
                || !self.asset_ui.completed_picks.is_empty()
                || !actions.is_empty())
            && let (Some(snapshot), Some(readback)) =
                (resident_source.as_ref(), &self.session.asset_readback)
            && self.asset_ui.scene_revision == Some(snapshot.revision)
            && snapshot.sets.values().any(|set| set.transparent)
            && !self
                .asset_ui
                .pick_requested
                .as_ref()
                .is_some_and(|old| Arc::ptr_eq(old, snapshot))
        {
            let snapshot = snapshot.clone();
            let readback = readback.clone();
            let (sender, receiver) = mpsc::sync_channel(1);
            let observed = snapshot.clone();
            let result = std::thread::Builder::new()
                .name("native-pick-opacity".into())
                .spawn(move || {
                    let result = observed
                        .sets
                        .iter()
                        .map(|(&id, set)| {
                            let opacity = crate::asset::render::read_resident_channel(
                                &readback,
                                observed.clone(),
                                id,
                                Channel::Opacity,
                            )?;
                            Ok((
                                id,
                                Arc::new(EvaluatedSet {
                                    texture_set_id: id,
                                    resolution: set.resolution,
                                    maps: BTreeMap::from([(Channel::Opacity, opacity)]),
                                }),
                            ))
                        })
                        .collect::<Result<BTreeMap<_, _>, String>>()
                        .map(Arc::new);
                    let _ = sender.send((observed, result));
                });
            match result {
                Ok(_) => {
                    self.asset_ui.pick_requested = Some(snapshot);
                    self.asset_ui.pick_observation = Some(receiver);
                    ui.ctx().request_repaint();
                }
                Err(error) => self.workspace.notice = error.to_string(),
            }
        }
        let pick_ready = self.asset_ui.scene_revision == Some(self.session.revision)
            && (resident_source
                .as_ref()
                .is_none_or(|snapshot| snapshot.sets.values().all(|set| !set.transparent))
                || self
                    .asset_ui
                    .pick_ready_scene
                    .is_some_and(|(revision, epoch)| {
                        revision == self.session.revision && Some(epoch) == source_scene
                    }));
        if response.hovered() && !pick_ready {
            ui.painter().text(
                rect.left_top() + Vec2::splat(12.),
                egui::Align2::LEFT_TOP,
                "Preparing surface picking…",
                egui::FontId::proportional(14.),
                Color32::WHITE,
            );
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
        let intent = PickIntent {
            painting,
            paint_mask: self.asset_ui.paint_mask,
            pick_color: self.asset_ui.pick_color,
            polygon_tool: self.asset_ui.polygon_tool,
            mode: self.asset_ui.mode,
        };
        if self
            .asset_ui
            .pending_pick
            .as_ref()
            .is_some_and(|pending| !pending.matches_intent(intent))
        {
            self.asset_ui.pending_pick = None;
            self.workspace.notice =
                "Pending surface gesture cancelled because the tool changed.".into();
        }
        let captured_tool =
            layer.and_then(|layer| self.session.brush_tool_snapshot(set_id, layer.id).ok());
        let template = PendingPick {
            baked: None,
            mesh_view: true,
            gesture_id: 0,
            origin: InputOrigin::Native,
            intent,
            revision: self.session.revision,
            source_revision: self.session.revision,
            source_scene: source_scene.unwrap_or(0),
            snapshot: None,
            layer: self.selected,
            set: set_id,
            pixels: vec![],
            clicked: false,
            released: false,
            tool: captured_tool,
            mode: self.asset_ui.mode,
            clone_offset: self.asset_ui.clone_offset,
            size,
            settings: settings.clone(),
            rect,
            pixels_per_point: ui.ctx().pixels_per_point(),
        };
        if self.asset_ui.polygon_tool
            && (self.asset_ui.stabilized_job.is_some() || !self.asset_ui.completed_picks.is_empty())
            && let Err(error) = self
                .validate_mesh_bindings(None)
                .and_then(|()| self.drive_stabilized_paint(project))
        {
            self.asset_ui.cancel_input();
            self.workspace.notice = error;
        }
        if painting && !self.asset_ui.polygon_tool {
            let intent = template
                .tool
                .as_ref()
                .map(|tool| tool.settings.stabilization)
                .unwrap_or_default();
            let result = self
                .asset_ui
                .queue_mesh_actions(&actions, &template)
                .and_then(|()| {
                    if !self.draw_stabilization_tether(
                        ui,
                        &actions,
                        intent,
                        rect,
                        super::paint_tether::Space::Screen(size),
                    ) {
                        return Err(self.workspace.notice.clone());
                    }
                    if pick_ready
                        && self
                            .asset_ui
                            .completed_picks
                            .iter()
                            .chain(self.asset_ui.pending_pick.iter())
                            .any(|pending| {
                                pending.snapshot.is_none()
                                    && pending.source_revision == self.session.revision
                            })
                    {
                        let snapshot = renderer
                            .lock()
                            .map_err(|_| "Mesh renderer lock was poisoned".to_string())?
                            .pick_snapshot()?
                            .with_hidden_geometry(&settings.hidden_parts, &settings.hidden_faces)?;
                        self.asset_ui.bind_pick_snapshot(
                            snapshot,
                            self.session.revision,
                            128 * 1024 * 1024,
                        )?;
                    }
                    self.drive_mesh_picks(project)
                });
            if let Err(error) = result {
                self.asset_ui.cancel_input();
                self.workspace.notice = error;
            } else if rejected_begin {
                self.workspace.notice =
                    "Wait for the current mesh view, then start a new stroke.".into();
            }
            return;
        }
        let deferred_click = !pick_ready && response.clicked();
        if deferred_click
            && let Some(position) = response
                .interact_pointer_pos()
                .filter(|point| rect.contains(*point))
        {
            let mut pending = template;
            pending.pixels = vec![local_sample(
                PaintSample {
                    position,
                    pressure: 1.,
                },
                rect,
            )];
            pending.clicked = true;
            pending.released = true;
            self.asset_ui.pending_pick = Some(pending);
        }
        let pending_pick = if pick_ready {
            self.asset_ui.pending_pick.take().filter(|pending| {
                pending.revision == self.session.revision
                    && pending.layer == self.selected
                    && pending.set == set_id
                    && pending.matches_intent(PickIntent {
                        painting,
                        paint_mask: self.asset_ui.paint_mask,
                        pick_color: self.asset_ui.pick_color,
                        polygon_tool: self.asset_ui.polygon_tool,
                        mode: self.asset_ui.mode,
                    })
            })
        } else {
            None
        };
        let clicked = (response.clicked() && pick_ready)
            || pending_pick.as_ref().is_some_and(|pending| pending.clicked);
        let hit = if let Some(pending) = &pending_pick {
            renderer.lock().ok().and_then(|renderer| {
                pending.first_hit(|pixel| {
                    renderer
                        .pick(pixel, pending.size, &pending.settings)
                        .ok()
                        .flatten()
                })
            })
        } else {
            response
                .interact_pointer_pos()
                .filter(|point| rect.contains(*point) && pick_ready)
                .and_then(|point| {
                    renderer.lock().ok().and_then(|renderer| {
                        renderer
                            .pick(
                                [point.x - rect.left(), point.y - rect.top()],
                                size,
                                &settings,
                            )
                            .ok()
                            .flatten()
                    })
                })
        };
        if clicked {
            self.asset_ui.picked = hit.clone();
            if self.asset_ui.pick_color {
                if let (Some(hit), Some(layer), Some(snapshot), Some(readback)) = (
                    &hit,
                    layer,
                    &self.session.asset_resident,
                    &self.session.asset_readback,
                ) && self.asset_ui.scene_revision == Some(snapshot.revision)
                    && let Some(set) = project
                        .texture_sets
                        .iter()
                        .find(|set| set.material == hit.material)
                {
                    let size = snapshot.sets[&set.id].resolution;
                    let x = ((hit.uv[0] * size[0] as f32).floor() as u32).min(size[0] - 1);
                    let y = (((1. - hit.uv[1]) * size[1] as f32).floor() as u32).min(size[1] - 1);
                    match readback.request(
                        snapshot.clone(),
                        set.id,
                        &[Channel::BaseColor],
                        [x, y, x + 1, y + 1],
                    ) {
                        Ok(job) => {
                            let revision = snapshot.revision;
                            if let Ok(tool) = self.session.brush_tool_snapshot(set.id, layer.id) {
                                self.asset_ui.color_observation = Some((revision, tool, job));
                            }
                        }
                        Err(error) => self.workspace.notice = error,
                    }
                    ui.ctx().request_repaint();
                    return;
                }
                if let (Some(hit), Some(layer), Some(maps)) =
                    (&hit, layer, &self.session.asset_maps)
                    && let Some(set) = project
                        .texture_sets
                        .iter()
                        .find(|set| set.material == hit.material)
                    && let Ok(sample) = crate::asset::inspection::sample(maps, set.id, hit.uv)
                    && let Ok(color) =
                        serde_json::from_value(sample["channels"]["base_color"].clone())
                {
                    if let Ok(tool) = self.session.brush_tool_snapshot(set.id, layer.id) {
                        let mut settings = tool.settings;
                        settings.brush.channels.insert(Channel::BaseColor, color);
                        if let Err(error) = self.session.update_brush_tool(
                            tool.binding,
                            tool.tool_generation,
                            settings,
                        ) {
                            self.workspace.notice = error;
                        }
                    }
                    self.asset_ui.pick_color = false;
                }
            }
        }
    }

    fn asset_uv_canvas(
        &mut self,
        ui: &mut egui::Ui,
        project: &crate::asset::AssetProject,
        set_id: u64,
    ) {
        let set = project.texture_set(set_id).unwrap();
        let key = (self.session.revision, set_id, self.asset_ui.channel);
        if let Some(receiver) = &self.asset_ui.uv_observation
            && let Ok((observed, result)) = receiver.try_recv()
        {
            self.asset_ui.uv_observation = None;
            if observed == key {
                match result {
                    Ok(map) => {
                        self.presentation
                            .submit_with_limit(map.clone(), map, 0, false, 2048);
                        self.asset_ui.uv_presenting = Some(observed);
                    }
                    Err(error) => {
                        self.workspace.notice = error;
                        self.asset_ui.requested = None;
                    }
                }
            }
        }
        if self.session.asset_rendered_revision == Some(self.session.revision)
            && self.asset_ui.requested != Some(key)
            && self.asset_ui.uv_observation.is_none()
            && let (Some(snapshot), Some(readback)) =
                (&self.session.asset_resident, &self.session.asset_readback)
        {
            let snapshot = snapshot.clone();
            let readback = readback.clone();
            let (sender, receiver) = mpsc::sync_channel(1);
            match std::thread::Builder::new()
                .name("native-uv-observation".into())
                .spawn(move || {
                    let result = crate::asset::render::read_resident_channel(
                        &readback, snapshot, key.1, key.2,
                    );
                    let _ = sender.send((key, result));
                }) {
                Ok(_) => {
                    self.asset_ui.uv_observation = Some(receiver);
                    self.asset_ui.requested = Some(key);
                }
                Err(error) => self.workspace.notice = error.to_string(),
            }
        }
        if self.asset_ui.uv_observation.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
        if self.session.asset_rendered_revision == Some(self.session.revision)
            && self.asset_ui.requested != Some(key)
            && let Some(map) = self
                .session
                .asset_maps
                .as_ref()
                .and_then(|maps| maps.get(&set_id))
                .and_then(|set| set.maps.get(&self.asset_ui.channel))
        {
            self.presentation
                .submit_with_limit(map.clone(), map.clone(), 0, false, 2048);
            self.asset_ui.requested = Some(key);
            self.asset_ui.uv_presenting = Some(key);
        }
        if let Some(result) = self.presentation.poll()
            && result.generation == self.presentation.latest()
            && self.asset_ui.uv_presenting == Some(key)
        {
            match result.result {
                Ok((_, image)) => {
                    self.asset_ui.texture = Some(super::texture(ui.ctx(), "Asset UV", &image));
                    self.asset_ui.displayed = self.asset_ui.uv_presenting;
                }
                Err(error) => self.workspace.notice = error,
            }
        }
        let available = ui.available_size();
        let ratio = set.resolution[0] as f32 / set.resolution[1] as f32;
        let size = Vec2::new(
            available.x.min(available.y * ratio),
            available.y.min(available.x / ratio),
        )
        .max(Vec2::splat(1.));
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        self.workspace
            .regions
            .insert("asset-uv-canvas".into(), rect);
        ui.painter().rect_filled(rect, 0., Color32::from_gray(35));
        if let Some(texture) = &self.asset_ui.texture {
            ui.painter().image(
                texture.id(),
                rect,
                egui::Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(1., 1.)),
                Color32::WHITE,
            );
        }
        if self.asset_ui.show_uv {
            let point = |uv: [f32; 2]| {
                egui::pos2(
                    rect.left() + uv[0] * rect.width(),
                    rect.bottom() - uv[1] * rect.height(),
                )
            };
            for triangle in project
                .mesh
                .triangles
                .iter()
                .filter(|t| t.material == set.material)
            {
                let vertices = triangle
                    .vertices
                    .map(|i| point(project.mesh.vertices[i as usize].uv));
                for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                    ui.painter().line_segment(
                        [vertices[a], vertices[b]],
                        egui::Stroke::new(0.5_f32, Color32::from_white_alpha(50)),
                    );
                }
            }
        }
        if self.screen_selection_active(project, set_id) {
            self.asset_paint_actions(ui, rect, false);
            ui.painter().text(
                rect.left_top() + egui::vec2(12., 12.),
                egui::Align2::LEFT_TOP,
                "Screen selection is armed. Use 3D view or Cancel area to paint.",
                egui::FontId::proportional(14.),
                Color32::YELLOW,
            );
            return;
        }
        let pointer = response
            .interact_pointer_pos()
            .filter(|p| rect.contains(*p));
        let Some(layer_id) = self.selected else {
            return;
        };
        let Ok(layer) = project.layer(set_id, layer_id) else {
            return;
        };
        let paint_tool = matches!(layer.operation, MaterialOperation::Paint { .. })
            .then(|| self.session.brush_tool_snapshot(set_id, layer_id).ok())
            .flatten();
        let mesh_only = paint_tool.as_ref().is_some_and(|tool| {
            tool.settings.particles.is_some()
                || tool.projector.enabled
                || matches!(tool.settings.footprint, BrushFootprint::Mesh { .. })
        });
        let stabilization_enabled = paint_tool
            .as_ref()
            .is_some_and(|tool| tool.settings.stabilization.enabled);
        let sampling_blocked = self.asset_ui.mode.samples_material()
            && (self.asset_ui.paint_mask
                || (self.asset_ui.mode == PaintMode::Smudge && self.asset_ui.polygon_tool));
        let can_paint = !sampling_blocked
            && if matches!(layer.operation, MaterialOperation::Paint { .. }) {
                paint_tool.as_ref().is_some_and(|tool| tool.ready) && !mesh_only
            } else {
                self.asset_ui.paint_mask
            };
        if let Err(error) = self.capture_prepared_polygon(
            rect,
            ViewSettings::framed(&project.mesh),
            false,
            ui.ctx().pixels_per_point(),
        ) {
            self.asset_ui.cancel_input();
            self.workspace.notice = error;
            return;
        }
        if mesh_only {
            let message = if paint_tool
                .as_ref()
                .is_some_and(|tool| tool.projector.enabled)
            {
                "Camera stencil/projection needs 3D view. Switch to 3D or turn the projector Off."
            } else if paint_tool
                .as_ref()
                .is_some_and(|tool| tool.settings.particles.is_some())
            {
                procedural::PARTICLE_UV_NOTICE
            } else {
                "Choose Legacy tangent disc to paint in UV or use a filled polygon."
            };
            ui.painter().text(
                rect.left_top() + Vec2::splat(12.),
                egui::Align2::LEFT_TOP,
                message,
                egui::FontId::proportional(14.),
                Color32::WHITE,
            );
            if response.drag_started() || response.clicked() {
                self.workspace.notice = message.into();
            }
        }
        if self.asset_ui.polygon_tool && matches!(layer.operation, MaterialOperation::Paint { .. })
        {
            if (self.asset_ui.stabilized_job.is_some() || !self.asset_ui.completed_picks.is_empty())
                && let Err(error) =
                    self.drive_uv_prepared(project, rect, ui.ctx().pixels_per_point())
            {
                self.asset_ui.cancel_input();
                self.workspace.notice = error;
                return;
            }
            if response.clicked()
                && can_paint
                && !stabilization_enabled
                && let Some(position) = pointer
            {
                let point = [
                    (position.x - rect.left()) / rect.width(),
                    (rect.bottom() - position.y) / rect.height(),
                ];
                let draft = self.asset_ui.polygon.get_or_insert_with(|| {
                    (
                        self.session.revision,
                        set_id,
                        layer_id,
                        Stroke {
                            protection: None,
                            particles: None,
                            sampling: paint_tool
                                .as_ref()
                                .and_then(|tool| sampling::intent(tool, self.asset_ui.mode)),
                            projector: None,
                            evaluator_version: if self.asset_ui.mode.samples_material()
                                || paint_tool
                                    .as_ref()
                                    .is_some_and(|t| t.settings.brush.procedural_alpha.is_some())
                            {
                                2
                            } else {
                                1
                            },
                            reference_resolution: set.resolution,
                            mode: self.asset_ui.mode,
                            brush: self
                                .session
                                .brush_tool_snapshot(set_id, layer_id)
                                .map(|s| s.settings.brush)
                                .unwrap_or_default(),
                            path: StrokePath::UvPolygon { points: vec![] },
                            clone_offset: self.asset_ui.clone_offset,
                        },
                        self.asset_ui.paint_mask,
                    )
                });
                if let StrokePath::UvPolygon { points } = &mut draft.3.path
                    && points.len() < 256
                {
                    points.push(point);
                }
            }
            if let Some((_, _, _, stroke, _)) = &self.asset_ui.polygon
                && let StrokePath::UvPolygon { points } = &stroke.path
            {
                let screen = |p: [f32; 2]| {
                    egui::pos2(
                        rect.left() + p[0] * rect.width(),
                        rect.bottom() - p[1] * rect.height(),
                    )
                };
                for pair in points.windows(2) {
                    ui.painter().line_segment(
                        [screen(pair[0]), screen(pair[1])],
                        egui::Stroke::new(2_f32, Color32::LIGHT_BLUE),
                    );
                }
                if points.len() > 2 {
                    ui.painter().line_segment(
                        [screen(points[points.len() - 1]), screen(points[0])],
                        egui::Stroke::new(1_f32, Color32::LIGHT_BLUE),
                    );
                }
                for p in points {
                    ui.painter().circle_filled(screen(*p), 3., Color32::WHITE);
                }
            }
            return;
        }
        let actions = self.asset_paint_actions(ui, rect, can_paint && !self.asset_ui.pick_color);
        let intent = paint_tool
            .as_ref()
            .map(|tool| tool.settings.stabilization)
            .unwrap_or_default();
        if !stabilization_enabled
            && (self.asset_ui.stabilized_job.is_some()
                || self
                    .asset_ui
                    .completed_picks
                    .iter()
                    .any(|pending| !pending.mesh_view))
            && let Err(error) = self.drive_uv_prepared(project, rect, ui.ctx().pixels_per_point())
        {
            self.asset_ui.cancel_input();
            self.workspace.notice = error;
            return;
        }
        if stabilization_enabled {
            let settings = ViewSettings::framed(&project.mesh);
            let size = [
                rect.width().round().max(1.) as u32,
                rect.height().round().max(1.) as u32,
            ];
            let geometry_changed = self
                .asset_ui
                .pending_pick
                .iter()
                .chain(self.asset_ui.completed_picks.iter())
                .chain(
                    self.asset_ui
                        .stabilized_job
                        .iter()
                        .filter(|job| !job.cancelled)
                        .map(|job| &job.pending),
                )
                .any(|pending| {
                    !pending.matches_canvas(rect, size, &settings, ui.ctx().pixels_per_point())
                });
            if geometry_changed {
                self.asset_ui.cancel_input();
                self.workspace.notice =
                    "Stroke cancelled because the UV canvas changed. Start a new stroke.".into();
                return;
            }
            let template = PendingPick {
                baked: None,
                mesh_view: false,
                gesture_id: 0,
                origin: InputOrigin::Native,
                intent: PickIntent {
                    painting: true,
                    paint_mask: self.asset_ui.paint_mask,
                    pick_color: false,
                    polygon_tool: false,
                    mode: self.asset_ui.mode,
                },
                revision: self.session.revision,
                source_revision: self.session.revision,
                source_scene: 0,
                snapshot: None,
                layer: Some(layer_id),
                set: set_id,
                pixels: vec![],
                clicked: false,
                released: false,
                tool: paint_tool,
                mode: self.asset_ui.mode,
                clone_offset: self.asset_ui.clone_offset,
                size,
                settings,
                rect,
                pixels_per_point: ui.ctx().pixels_per_point(),
            };
            let result = self
                .asset_ui
                .queue_mesh_actions(&actions, &template)
                .and_then(|()| {
                    if self.draw_stabilization_tether(
                        ui,
                        &actions,
                        intent,
                        rect,
                        super::paint_tether::Space::Uv(set.resolution),
                    ) {
                        Ok(())
                    } else {
                        Err(self.workspace.notice.clone())
                    }
                })
                .and_then(|()| self.validate_mesh_bindings(None))
                .and_then(|()| self.drive_stabilized_paint(project));
            if let Err(error) = result {
                self.asset_ui.cancel_input();
                self.workspace.notice = error;
            }
            if self.asset_ui.stabilized_job.is_some() {
                ui.ctx().request_repaint_after(Duration::from_millis(16));
            }
            return;
        }
        for action in actions {
            match action {
                PaintAction::Begin(sample, origin) => {
                    let brush = self
                        .session
                        .brush_tool_snapshot(set_id, layer_id)
                        .map(|s| s.settings.brush)
                        .unwrap_or_default();
                    self.asset_ui.active = Some(StrokeGesture {
                        tool: paint_tool.clone(),
                        origin,
                        target: GestureTarget {
                            revision: self.session.revision,
                            set: set_id,
                            layer: layer_id,
                            mode: self.asset_ui.mode,
                            paint_mask: self.asset_ui.paint_mask,
                            mesh_view: false,
                        },
                        stroke: Stroke {
                            protection: None,
                            particles: None,
                            sampling: paint_tool
                                .as_ref()
                                .and_then(|tool| sampling::intent(tool, self.asset_ui.mode)),
                            projector: None,
                            evaluator_version: if brush.dynamics.is_legacy()
                                && !self.asset_ui.mode.samples_material()
                                && brush.procedural_alpha.is_none()
                            {
                                1
                            } else {
                                2
                            },
                            reference_resolution: set.resolution,
                            mode: self.asset_ui.mode,
                            brush,
                            path: StrokePath::Uv {
                                points: vec![uv_sample(sample, rect)],
                            },
                            clone_offset: self.asset_ui.clone_offset,
                        },
                    });
                }
                PaintAction::Sample(sample) => {
                    if let Some(gesture) = &mut self.asset_ui.active
                        && let StrokePath::Uv { points } = &mut gesture.stroke.path
                    {
                        let point = uv_sample(sample, rect);
                        if points.last() != Some(&point) {
                            points.push(point);
                        }
                        if points.len() > 1 {
                            let a = points[points.len() - 2];
                            ui.painter().line_segment(
                                [
                                    egui::pos2(
                                        rect.left() + a[0] * rect.width(),
                                        rect.bottom() - a[1] * rect.height(),
                                    ),
                                    sample.position,
                                ],
                                egui::Stroke::new(2_f32, Color32::LIGHT_BLUE),
                            );
                        }
                    }
                }
                PaintAction::End => {
                    if let Some(StrokeGesture {
                        target,
                        stroke,
                        origin,
                        tool,
                    }) = self.asset_ui.active.take()
                    {
                        if target.revision != self.session.revision {
                            self.workspace.notice = "The document changed during drawing. Repeat the stroke on the current layer.".into();
                        } else if matches!(&stroke.path,StrokePath::Uv {points} if !points.is_empty())
                        {
                            if self
                                .session
                                .requires_stabilized_preparation("paint.stroke", &json!({}))
                                || stroke.mode.samples_material()
                                || tool
                                    .as_ref()
                                    .is_some_and(|tool| tool.quick_mask.is_active())
                            {
                                let pending = PendingPick {
                                    baked: Some(stroke),
                                    mesh_view: false,
                                    gesture_id: 0,
                                    origin,
                                    intent: PickIntent {
                                        painting: true,
                                        paint_mask: target.paint_mask,
                                        pick_color: false,
                                        polygon_tool: false,
                                        mode: target.mode,
                                    },
                                    revision: target.revision,
                                    source_revision: target.revision,
                                    source_scene: 0,
                                    snapshot: None,
                                    layer: Some(target.layer),
                                    set: target.set,
                                    pixels: vec![],
                                    clicked: false,
                                    released: true,
                                    tool,
                                    mode: target.mode,
                                    clone_offset: self.asset_ui.clone_offset,
                                    size: [
                                        rect.width().round().max(1.) as u32,
                                        rect.height().round().max(1.) as u32,
                                    ],
                                    settings: ViewSettings::framed(&project.mesh),
                                    rect,
                                    pixels_per_point: ui.ctx().pixels_per_point(),
                                };
                                if let Err(error) = self.queue_baked_native(pending) {
                                    self.workspace.notice = error;
                                }
                            } else {
                                self.asset_command("paint.stroke",json!({"texture_set_id":target.set,"layer_id":target.layer,"stroke":stroke,"mask":target.paint_mask}));
                            }
                        }
                    }
                }
                PaintAction::Cancel => {
                    self.asset_ui.cancel_input();
                    self.workspace.notice = "Stroke cancelled: input, canvas or focus changed, or the sample limit was reached. Start a new stroke.".into();
                }
                PaintAction::CancelNative => self.asset_ui.cancel_native_input(),
            }
        }
        if let Some(position) = response.hover_pos()
            && can_paint
        {
            let radius = self
                .session
                .brush_tool_snapshot(set_id, layer_id)
                .ok()
                .map(|s| s.settings.brush.radius)
                .unwrap_or(16.)
                / set.resolution[0] as f32
                * rect.width();
            ui.painter().circle_stroke(
                position,
                radius,
                egui::Stroke::new(1.0_f32, Color32::WHITE),
            );
        }
    }
}

fn projection_layer_params(set: u64, resource: Value) -> Value {
    json!({"texture_set_id":set,"name":"Image projection",
        "channels":{"base_color":[1.,1.,1.,1.]},
        "operation":{"type":"projection","images":{"base_color":resource},
            "offset":[0.,0.],"scale":[1.,1.],"rotation":0.,"repeat":false}})
}

fn local_sample(sample: PaintSample, rect: egui::Rect) -> PaintSample {
    PaintSample {
        position: egui::pos2(
            sample.position.x - rect.left(),
            sample.position.y - rect.top(),
        ),
        pressure: sample.pressure,
    }
}

fn uv_sample(sample: PaintSample, rect: egui::Rect) -> [f32; 3] {
    [
        (sample.position.x - rect.left()) / rect.width(),
        (rect.bottom() - sample.position.y) / rect.height(),
        sample.pressure,
    ]
}

fn channel_label(channel: Channel) -> &'static str {
    match channel {
        Channel::BaseColor => "Base color",
        Channel::Roughness => "Roughness",
        Channel::Metallic => "Metallic",
        Channel::Normal => "Normal",
        Channel::Height => "Height (m)",
        Channel::Occlusion => "Ambient occlusion",
        Channel::Emission => "Emission",
        Channel::Opacity => "Opacity",
    }
}

fn channel_controls(
    ui: &mut egui::Ui,
    channels: &mut BTreeMap<Channel, [f32; 4]>,
    edit_values: bool,
) -> bool {
    let previous = channels.clone();
    for channel in Channel::ALL {
        ui.horizontal(|ui| {
            let mut enabled = channels.contains_key(&channel);
            if ui.checkbox(&mut enabled, channel_label(channel)).changed() {
                if enabled {
                    channels.insert(channel, channel.default_value());
                } else {
                    channels.remove(&channel);
                }
            }
            if !edit_values {
                return;
            }
            if let Some(value) = channels.get_mut(&channel) {
                if channel.is_color() {
                    let mut rgb = [value[0], value[1], value[2]].map(crate::pixels::linear);
                    if ui.color_edit_button_rgb(&mut rgb).changed() {
                        value[..3].copy_from_slice(&rgb.map(crate::pixels::srgb));
                    }
                } else if channel == Channel::Normal {
                    ui.collapsing("Direction", |ui| {
                        for component in &mut value[..3] {
                            ui.add(egui::DragValue::new(component).speed(0.01).range(-1.0..=1.));
                        }
                    });
                } else if channel == Channel::Height {
                    ui.add(
                        egui::DragValue::new(&mut value[0])
                            .speed(0.0001)
                            .range(-1.0..=1.),
                    );
                } else {
                    ui.add(egui::Slider::new(&mut value[0], 0.0..=1.).show_value(true));
                }
            }
        });
    }
    *channels != previous
}

#[cfg(test)]
mod deferred_pick_tests {
    use super::*;

    fn preset_guard_pack(app: &mut Workbench) -> (std::path::PathBuf, Value) {
        use crate::asset::brush_presets::{self, BrushToolSettings};
        let mut random = [0; 8];
        getrandom::fill(&mut random).unwrap();
        let root =
            std::env::temp_dir().join(format!("tw-native-preset-{:x}", u64::from_le_bytes(random)));
        std::fs::create_dir(&root).unwrap();
        let mut settings = BrushToolSettings::default();
        settings.brush.radius = 93.;
        let preset =
            brush_presets::save(&root, "Guard proof", &[], &settings, None, &|| false).unwrap();
        let tool = app.session.brush_tool_snapshot(1, 2).unwrap();
        let params = json!({"expected_revision":app.session.revision,"texture_set_id":1,"layer_id":2,
            "expected_tool_generation":tool.tool_generation,"id":preset["id"],"preset_sha256":preset["preset_sha256"]});
        (root, params)
    }

    fn assert_native_preset_rejected(
        app: &mut Workbench,
        root: &Path,
        params: &Value,
        message: &str,
    ) {
        app.publish_brush_input();
        let document = app.session.document.clone();
        let revision = app.session.revision;
        let history = app.session.history.counts();
        let draft = app.session.brush_tool_snapshot(1, 2).unwrap();
        let error = app
            .session
            .command("paint.preset.apply", params.clone(), root)
            .unwrap_err();
        assert!(error.contains(message), "{error}");
        assert!(app.session.document == document);
        assert_eq!(app.session.revision, revision);
        assert_eq!(app.session.history.counts(), history);
        let current = app.session.brush_tool_snapshot(1, 2).unwrap();
        assert_eq!(current.settings, draft.settings);
        assert_eq!(current.tool_generation, draft.tool_generation);
    }

    #[test]
    fn held_colour_readback_reserves_captured_target_until_owner_retirement() {
        let (mut app, _, _) = queued_fixture();
        let (root, mut params) = preset_guard_pack(&mut app);
        let captured = app.session.brush_tool_snapshot(1, 2).unwrap();
        let other = app.handle_agent("asset.layer.add", json!({"expected_revision":app.session.revision,"texture_set_id":1,"name":"Other","operation":{"type":"paint"}}), &root).unwrap()["selected_layer"].as_u64().unwrap();
        params["expected_revision"] = json!(app.session.revision);
        let (sender, receiver) = mpsc::channel();
        app.asset_ui.color_observation = Some((
            app.session.revision,
            captured,
            ReadbackJob::from_test_receiver(receiver),
        ));
        app.asset_ui.pick_color = false;
        app.selected = Some(other);
        assert_native_preset_rejected(&mut app, &root, &params, "Finish or cancel");
        sender.send(Err("Cancelled held readback".into())).unwrap();
        // Delivery alone cannot retire work owned by the main app.
        assert_native_preset_rejected(&mut app, &root, &params, "Finish or cancel");
        let ctx = egui::Context::default();
        unfocused_frame(&mut app, &ctx, Vec::new());
        assert!(app.asset_ui.color_observation.is_none());
        app.publish_brush_input();
        app.session
            .command("paint.preset.apply", params, &root)
            .unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn api_preset_alpha_import_keeps_native_selection_set_and_gesture_choices() {
        use crate::asset::brush_presets::{self, BrushToolSettings};
        use sha2::{Digest, Sha256};
        let (mut app, _, _) = queued_fixture();
        let (root, _) = preset_guard_pack(&mut app);
        let bytes = crate::pixels::Pixels::new(8, 8, 1, vec![1.; 64])
            .unwrap()
            .png()
            .unwrap();
        let key = format!("{:x}", Sha256::digest(&bytes));
        let resource = crate::asset::Resource {
            name: "coverage".into(),
            sha256: key.clone(),
            bytes: Arc::new(bytes),
            provenance: None,
        };
        let mut settings = BrushToolSettings::default();
        settings.brush.alpha = Some(key);
        let saved = brush_presets::save(
            &root,
            "Selection proof",
            &[],
            &settings,
            Some(&resource),
            &|| false,
        )
        .unwrap();
        let other=app.handle_agent("asset.layer.add",json!({"expected_revision":app.session.revision,"texture_set_id":1,"name":"Other","operation":{"type":"paint"}}),&root).unwrap()["selected_layer"].as_u64().unwrap();
        app.selected = Some(other);
        app.asset_ui.set = Some(99);
        app.asset_ui.mode = PaintMode::Clone;
        app.asset_ui.paint_mask = true;
        app.asset_ui.mesh_view = false;
        app.asset_ui.polygon_tool = true;
        let tool = app.session.brush_tool_snapshot(1, 2).unwrap();
        let response=app.handle_agent("paint.preset.apply",json!({"expected_revision":app.session.revision,"texture_set_id":1,"layer_id":2,"expected_tool_generation":tool.tool_generation,"id":saved["id"],"preset_sha256":saved["preset_sha256"]}),&root).unwrap();
        assert_eq!(response["resource_imported"], true);
        assert_eq!(app.selected, Some(other));
        assert_eq!(app.asset_ui.set, Some(99));
        assert_eq!(app.asset_ui.mode, PaintMode::Clone);
        assert!(app.asset_ui.paint_mask);
        assert!(!app.asset_ui.mesh_view);
        assert!(app.asset_ui.polygon_tool);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn preset_apply_guards_native_and_injected_uv_open_fifo_polygon_and_colour_intent() {
        for origin in [InputOrigin::Native, InputOrigin::Injected] {
            for phase in ["uv", "open", "fifo", "polygon", "colour"] {
                let (mut app, _, template) = queued_fixture();
                let (root, params) = preset_guard_pack(&mut app);
                let stroke = Stroke {
                    protection: None,
                    particles: None,
                    sampling: None,
                    projector: None,
                    evaluator_version: 1,
                    reference_resolution: [64, 32],
                    mode: PaintMode::Paint,
                    brush: Brush::default(),
                    path: StrokePath::Uv {
                        points: vec![[0.5, 0.5, 1.]],
                    },
                    clone_offset: [0.; 2],
                };
                match phase {
                    "uv" => {
                        app.asset_ui.active = Some(StrokeGesture {
                            tool: None,
                            origin,
                            target: GestureTarget {
                                revision: app.session.revision,
                                set: 1,
                                layer: 2,
                                mode: PaintMode::Paint,
                                paint_mask: false,
                                mesh_view: false,
                            },
                            stroke,
                        })
                    }
                    "open" | "fifo" => {
                        let mut actions = vec![PaintAction::Begin(
                            PaintSample {
                                position: egui::pos2(50., 50.),
                                pressure: 0.7,
                            },
                            origin,
                        )];
                        if phase == "fifo" {
                            actions.push(PaintAction::End);
                        }
                        app.asset_ui
                            .queue_mesh_actions(&actions, &template)
                            .unwrap();
                    }
                    "polygon" => {
                        app.asset_ui.polygon = Some((app.session.revision, 1, 2, stroke, false))
                    }
                    "colour" => app.asset_ui.pick_color = true,
                    _ => unreachable!(),
                }
                assert_native_preset_rejected(&mut app, &root, &params, "Finish or cancel");
                if phase == "open" {
                    assert_eq!(app.asset_ui.pending_pick.as_ref().unwrap().origin, origin);
                }
                if phase == "fifo" {
                    assert_eq!(app.asset_ui.completed_picks[0].origin, origin);
                }
                app.asset_ui.cancel_input();
                app.asset_ui.polygon = None;
                app.asset_ui.pick_color = false;
                app.publish_brush_input();
                let result = app
                    .session
                    .command("paint.preset.apply", params, &root)
                    .unwrap();
                assert_eq!(result["settings"]["brush"]["radius"], 93.);
                std::fs::remove_dir_all(root).unwrap();
            }
        }
    }

    #[test]
    fn preset_apply_waits_for_cancelled_worker_owner_retirement_and_retains_opacity_lease() {
        for origin in [InputOrigin::Native, InputOrigin::Injected] {
            let (mut app, project, mut template) = queued_fixture();
            let (root, params) = preset_guard_pack(&mut app);
            let (snapshot, weak) = {
                let pixels = Arc::new(crate::pixels::Pixels::new(8, 8, 4, vec![1.; 256]).unwrap());
                let weak = Arc::downgrade(&pixels);
                let maps = crate::asset::runtime::MaterialMaps::from([(
                    1,
                    Arc::new(EvaluatedSet {
                        texture_set_id: 1,
                        resolution: [8, 8],
                        maps: BTreeMap::from([(Channel::Opacity, pixels)]),
                    }),
                )]);
                (
                    crate::asset::render::PickSnapshot::from_scene(&project, &maps, false, 0)
                        .unwrap(),
                    weak,
                )
            };
            template.snapshot = Some(snapshot);
            let (release, gate) = mpsc::channel();
            let (started, waiting) = mpsc::channel();
            let (finished, finished_reply) = mpsc::channel();
            app.asset_ui.pick_worker = Some(
                super::super::paint_pick::PickWorker::spawn(move |request, cancel| {
                    started.send(()).unwrap();
                    gate.recv_timeout(Duration::from_secs(10))
                        .map_err(|e| e.to_string())?;
                    let result = super::super::paint_pick::process_request(request, cancel);
                    finished.send(()).unwrap();
                    result
                })
                .unwrap(),
            );
            app.asset_ui
                .queue_mesh_actions(
                    &[
                        PaintAction::Begin(
                            PaintSample {
                                position: egui::pos2(50., 60.),
                                pressure: 0.6,
                            },
                            origin,
                        ),
                        PaintAction::End,
                    ],
                    &template,
                )
                .unwrap();
            drop(template);
            app.drive_mesh_picks(&project).unwrap();
            waiting.recv_timeout(Duration::from_secs(10)).unwrap();
            assert!(app.asset_ui.pick_job.is_some());
            assert_native_preset_rejected(&mut app, &root, &params, "Finish or cancel");
            app.asset_ui.cancel_input();
            assert!(app.asset_ui.pick_job.is_none());
            assert!(app.asset_ui.pick_worker.as_ref().unwrap().busy());
            assert_native_preset_rejected(&mut app, &root, &params, "Wait for cancelled strokes");
            assert!(weak.upgrade().is_some());
            assert_eq!(app.asset_view_state()["input"]["retained_pick_bytes"], 1024);
            release.send(()).unwrap();
            finished_reply
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
            // Worker completion alone cannot release the owner reservation or opacity lease.
            assert_native_preset_rejected(&mut app, &root, &params, "Wait for cancelled strokes");
            assert!(weak.upgrade().is_some());
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while app.asset_ui.pick_worker.as_ref().unwrap().busy() {
                app.asset_ui.retire_cancelled_pick();
                assert!(std::time::Instant::now() < deadline);
                std::thread::yield_now();
            }
            app.publish_brush_input();
            assert!(weak.upgrade().is_none());
            app.session
                .command("paint.preset.apply", params, &root)
                .unwrap();
            assert_eq!(
                app.session
                    .brush_tool_snapshot(1, 2)
                    .unwrap()
                    .settings
                    .brush
                    .radius,
                93.
            );
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn preset_apply_cannot_overtake_queued_or_unconsumed_input_but_tombstone_is_idle() {
        for origin in [InputOrigin::Native, InputOrigin::Injected] {
            let (mut app, _, _) = queued_fixture();
            let (root, params) = preset_guard_pack(&mut app);
            let ctx = egui::Context::default();
            let events = vec![
                egui::Event::PointerMoved(egui::pos2(50., 50.)),
                egui::Event::PointerButton {
                    pos: egui::pos2(50., 50.),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ];
            let mut raw = egui::RawInput {
                focused: false,
                ..Default::default()
            };
            if origin == InputOrigin::Injected {
                send_egui_events(&mut app, &events);
                assert_native_preset_rejected(&mut app, &root, &params, "Finish or cancel");
            } else {
                raw.events = events;
            }
            eframe::App::raw_input_hook(&mut app, &ctx, &mut raw);
            assert!(app.workspace.pending_input.is_empty());
            assert_native_preset_rejected(&mut app, &root, &params, "Finish or cancel");
            let frame = app.workspace.paint_frame.as_mut().unwrap();
            let (captured, overflow) = frame.take(raw.viewport_id);
            assert!(!overflow);
            assert_eq!(captured.len(), 2);
            assert!(captured.iter().all(|(actual, _)| *actual == origin));
            assert!(
                frame.take(raw.viewport_id).0.is_empty(),
                "Consumed raw input cannot replay"
            );
            // This fixture deliberately discards the consumed Begin before any gesture is created.
            app.publish_brush_input();
            app.session
                .command("paint.preset.apply", params, &root)
                .unwrap();
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn native_preset_request_waits_for_raw_frame_consumption_before_dispatch() {
        let (mut app, _, _) = queued_fixture();
        let raw = egui::RawInput {
            events: vec![egui::Event::PointerMoved(egui::pos2(40., 40.))],
            ..Default::default()
        };
        app.workspace.paint_frame = Some(super::super::paint_input::Frame::capture(&raw, 0));
        app.request_brush_preset("paint.preset.list", json!({}));
        app.poll_brush_presets();
        assert!(app.asset_ui.preset_request.is_some());
        app.workspace
            .paint_frame
            .as_mut()
            .unwrap()
            .take(raw.viewport_id);
        app.publish_brush_input();
        app.poll_brush_presets();
        assert!(app.asset_ui.preset_request.is_none());
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while app.asset_ui.preset_pending.is_some() {
            app.session.poll_presets();
            app.poll_brush_presets();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
    }

    #[test]
    fn native_preset_apply_after_resolved_paint_keeps_strokes_and_configures_the_draft() {
        let (mut app, _, _) = queued_fixture();
        let (root, mut params) = preset_guard_pack(&mut app);
        app.start_bridge(&root, &root.join("session.json")).unwrap();
        app.defer_native_asset_command("paint.stabilized_stroke", json!({
            "texture_set_id":1,"layer_id":2,"request":{
                "reference_resolution":[64,32],"mode":"paint","brush":Brush::default(),
                "clone_offset":[0,0],"settings":{"algorithm":"lazy_mouse_v1","distance":2,"finish":"stop"},
                "input":{"space":"uv","points":[{"position":[0.2,0.5],"pressure":1},{"position":[0.8,0.5],"pressure":1}]}
            }}), root.clone()).unwrap();
        wait_native_commands(&mut app);
        assert_eq!(app.session.revision, 1, "{}", app.workspace.notice);
        params["expected_revision"] = json!(app.session.revision);
        let document = app.session.document.clone();
        let history = app.session.history.counts();
        app.request_brush_preset("paint.preset.apply", params);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while app.asset_ui.preset_pending.is_some() {
            app.session.poll_stabilized_paint();
            app.session.poll_presets();
            app.poll_brush_presets();
            assert!(
                std::time::Instant::now() < deadline,
                "{}",
                app.workspace.notice
            );
            std::thread::yield_now();
        }
        assert_eq!(
            app.session
                .brush_tool_snapshot(1, 2)
                .unwrap()
                .settings
                .brush
                .radius,
            93.,
            "{}",
            app.workspace.notice
        );
        assert_eq!(app.session.document, document);
        assert_eq!(app.session.revision, 1);
        assert_eq!(app.session.history.counts(), history);
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn agent_redo_restores_asset_after_undo_returns_to_a_legacy_document() {
        let (source, _, _) = queued_fixture();
        let recovered = source.session.document.clone();
        let mut app = Workbench::demo().unwrap();
        let original = app.session.document.clone();
        let root = std::env::current_dir().unwrap();
        app.session
            .edit(0, |document| {
                *document = recovered.clone();
                Ok(())
            })
            .unwrap();
        app.handle_agent("history.undo", json!({"expected_revision":1}), &root)
            .unwrap();
        assert_eq!(app.session.document, original);
        assert!(app.session.document.asset.is_none());
        let history = app.session.history.counts();
        assert!(
            app.handle_agent("history.redo", json!({"expected_revision":1}), &root)
                .is_err()
        );
        assert_eq!(app.session.document, original);
        assert_eq!(app.session.history.counts(), history);
        let response = app
            .handle_agent("history.redo", json!({"expected_revision":2}), &root)
            .expect("Redo must retain the shared asset history route across a legacy document");
        assert_eq!(response["revision"], 3);
        assert_eq!(app.session.document, recovered);
        assert_eq!(app.session.history.counts(), (1, 0));
    }
    #[test]
    fn routine_asset_status_transitions_preserve_canvas_layout_at_each_density() {
        for density in [1., 1.5, 2.] {
            let (mut app, _, _) = queued_fixture();
            let ctx = egui::Context::default();
            ctx.style_mut(|style| {
                style.spacing.item_spacing = egui::vec2(7., 6.);
                style.spacing.button_padding = egui::vec2(9., 5.);
            });
            let before = app.session.document.clone();
            let revision = app.session.revision;
            let history = app.session.history.counts();
            let mut baseline = None;
            for (ready, notice) in [
                (false, ""),
                (true, ""),
                (
                    true,
                    "Stroke cancelled because its document, target or tool changed.",
                ),
                (true, ""),
            ] {
                app.session.asset_rendered_revision = ready.then_some(revision);
                app.workspace.notice = notice.into();
                for _ in 0..3 {
                    let mut raw = egui::RawInput {
                        focused: false,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1400., 1000.),
                        )),
                        ..Default::default()
                    };
                    raw.viewports
                        .get_mut(&egui::ViewportId::ROOT)
                        .unwrap()
                        .native_pixels_per_point = Some(density);
                    eframe::App::raw_input_hook(&mut app, &ctx, &mut raw);
                    let _ = ctx.run(raw, |ctx| app.ui(ctx));
                }
                assert_eq!(ctx.pixels_per_point(), density);
                let geometry = (
                    ctx.available_rect(),
                    app.workspace.regions["asset-properties-viewport"],
                );
                if let Some(expected) = baseline {
                    assert_eq!(
                        geometry, expected,
                        "Routine status must preserve canvas geometry at density {density}, ready={ready}, notice={notice:?}"
                    );
                } else {
                    baseline = Some(geometry);
                }
                assert_eq!(app.session.document, before);
                assert_eq!(app.session.revision, revision);
                assert_eq!(app.session.history.counts(), history);
            }
        }
    }

    #[test]
    fn native_lazy_cancellation_retains_opacity_until_retirement_and_recovers() {
        let (mut app, project, mut template) = queued_fixture();
        let tool = app.session.brush_tool_snapshot(1, 2).unwrap();
        let mut settings = tool.settings;
        settings.stabilization.enabled = true;
        settings.brush.radius = 4.;
        template.tool = Some(
            app.session
                .update_brush_tool(tool.binding, tool.tool_generation, settings)
                .unwrap(),
        );
        app.publish_brush_input();
        let pixels = Arc::new(crate::pixels::Pixels::new(8, 8, 4, vec![1.; 256]).unwrap());
        let weak = Arc::downgrade(&pixels);
        let maps = BTreeMap::from([(
            1,
            Arc::new(EvaluatedSet {
                texture_set_id: 1,
                resolution: [8, 8],
                maps: BTreeMap::from([(Channel::Opacity, pixels)]),
            }),
        )]);
        template.snapshot = Some(
            crate::asset::render::PickSnapshot::from_scene(&project, &maps, false, 0).unwrap(),
        );
        drop(maps);
        let (pixel, _) = template
            .settings
            .camera
            .project_pixel([0.2, 0.2, 0.], template.size)
            .unwrap();
        let sample = PaintSample {
            position: egui::pos2(pixel[0], pixel[1]),
            pressure: 0.7,
        };
        let actions = [
            PaintAction::Begin(sample, InputOrigin::Injected),
            PaintAction::End,
        ];
        let document = app.session.document.clone();
        let revision = app.session.revision;
        let history = app.session.history.counts();
        app.asset_ui
            .queue_mesh_actions(&actions, &template)
            .unwrap();
        app.drive_mesh_picks(&project).unwrap();
        assert!(app.asset_ui.stabilized_job.is_some());
        template.snapshot = None;
        app.asset_ui.cancel_input();
        app.publish_brush_input();
        assert!(weak.upgrade().is_some());
        assert!(
            app.asset_view_state()["input"]["retained_pick_bytes"]
                .as_u64()
                .unwrap()
                > 0
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while app.asset_ui.stabilized_job.is_some() {
            app.poll_native_preparations();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(weak.upgrade().is_none());
        assert_eq!(app.session.document, document);
        assert_eq!(app.session.revision, revision);
        assert_eq!(app.session.history.counts(), history);
        template.snapshot = Some(
            crate::asset::render::PickSnapshot::from_scene(&project, &BTreeMap::new(), true, 0)
                .unwrap(),
        );
        app.asset_ui
            .queue_mesh_actions(&actions, &template)
            .unwrap();
        while app.session.revision == revision || app.asset_ui.stabilized_job.is_some() {
            app.drive_mesh_picks(&project).unwrap();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(app.session.revision, revision + 1);
    }

    #[test]
    fn native_lazy_mesh_fifo_preserves_source_for_legacy_and_all_nine_cells() {
        let mut footprints = vec![BrushFootprint::Legacy];
        for alignment in [
            BrushAlignmentMode::TangentPlane,
            BrushAlignmentMode::FixedPlane,
            BrushAlignmentMode::CameraPlane,
        ] {
            for sizing in [
                BrushSizing::Object,
                BrushSizing::Viewport,
                BrushSizing::Texture,
            ] {
                footprints.push(BrushFootprint::Mesh { alignment, sizing });
            }
        }
        for footprint in footprints {
            let (mut app, project, mut template) = queued_fixture();
            let tool = app.session.brush_tool_snapshot(1, 2).unwrap();
            let mut settings = tool.settings;
            settings.footprint = footprint;
            settings.stabilization.enabled = true;
            settings.brush.radius = if matches!(
                footprint,
                BrushFootprint::Mesh {
                    sizing: BrushSizing::Object,
                    ..
                }
            ) {
                0.05
            } else {
                4.
            };
            settings.brush.spacing = 0.5;
            template.tool = Some(
                app.session
                    .update_brush_tool(tool.binding, tool.tool_generation, settings)
                    .unwrap(),
            );
            app.publish_brush_input();
            template.snapshot = Some(
                crate::asset::render::PickSnapshot::from_scene(&project, &BTreeMap::new(), true, 0)
                    .unwrap(),
            );
            let original = template.snapshot.as_ref().unwrap().clone();
            let revision = app.session.revision;
            let history = app.session.history.counts();
            let sample = |x| {
                let (pixel, _) = template
                    .settings
                    .camera
                    .project_pixel([x, 0.2, 0.], template.size)
                    .unwrap();
                PaintSample {
                    position: egui::pos2(pixel[0], pixel[1]),
                    pressure: 0.6,
                }
            };
            app.asset_ui
                .queue_mesh_actions(
                    &[
                        PaintAction::Begin(sample(0.2), InputOrigin::Injected),
                        PaintAction::End,
                        PaintAction::Begin(sample(0.3), InputOrigin::Injected),
                        PaintAction::End,
                        PaintAction::Begin(sample(0.4), InputOrigin::Injected),
                    ],
                    &template,
                )
                .unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while app.session.revision < revision + 2 || app.asset_ui.stabilized_job.is_some() {
                app.drive_mesh_picks(&project).unwrap();
                assert!(std::time::Instant::now() < deadline, "{footprint:?}");
                std::thread::yield_now();
            }
            let ongoing = app.asset_ui.pending_pick.as_ref().unwrap();
            assert_eq!(ongoing.revision, revision + 2);
            assert_eq!(ongoing.source_revision, revision);
            assert!(Arc::ptr_eq(ongoing.snapshot.as_ref().unwrap(), &original));
            app.asset_ui
                .queue_mesh_actions(&[PaintAction::End], &template)
                .unwrap();
            while app.session.revision < revision + 3 || app.asset_ui.stabilized_job.is_some() {
                app.drive_mesh_picks(&project).unwrap();
                assert!(std::time::Instant::now() < deadline, "{footprint:?}");
                std::thread::yield_now();
            }
            assert_eq!(app.session.history.counts().0, history.0 + 3);
            assert!(app.asset_ui.pick_worker.is_none());
            let layer = app
                .session
                .document
                .asset
                .as_ref()
                .unwrap()
                .layer(1, 2)
                .unwrap();
            let MaterialOperation::Paint { strokes, .. } = &layer.operation else {
                panic!("Paint layer missing");
            };
            assert_eq!(strokes.len(), 3);
            for stroke in strokes {
                let StrokePath::SurfaceStabilized(path) = &stroke.path else {
                    panic!("Lazy mesh entered old pick output");
                };
                assert_eq!(path.view.camera, template.settings.camera);
                assert_eq!(path.view.viewport, template.size);
                assert_eq!(path.dabs.len(), 1);
                assert_eq!(path.dabs[0].point.pressure, 0.6);
                match (&path.footprint, footprint) {
                    (
                        crate::asset::stabilization::StabilizedFootprint::Legacy { .. },
                        BrushFootprint::Legacy,
                    ) => {}
                    (
                        crate::asset::stabilization::StabilizedFootprint::Explicit {
                            sizing, ..
                        },
                        BrushFootprint::Mesh {
                            sizing: expected, ..
                        },
                    ) => assert_eq!(*sizing, expected),
                    _ => panic!("Captured footprint differs"),
                }
            }
            if footprint == BrushFootprint::Legacy {
                let tool = app.session.brush_tool_snapshot(1, 2).unwrap();
                let mut settings = tool.settings;
                settings.stabilization.enabled = false;
                template.tool = Some(
                    app.session
                        .update_brush_tool(tool.binding, tool.tool_generation, settings)
                        .unwrap(),
                );
                template.revision = app.session.revision;
                template.source_revision = app.session.revision;
                let (pixel, _) = template
                    .settings
                    .camera
                    .project_pixel([0.2, 0.2, 0.], template.size)
                    .unwrap();
                app.asset_ui
                    .queue_mesh_actions(
                        &[
                            PaintAction::Begin(
                                PaintSample {
                                    position: egui::pos2(pixel[0], pixel[1]),
                                    pressure: 0.6,
                                },
                                InputOrigin::Injected,
                            ),
                            PaintAction::End,
                        ],
                        &template,
                    )
                    .unwrap();
                while app.session.revision < revision + 4 || app.asset_ui.stabilized_job.is_some() {
                    app.drive_mesh_picks(&project).unwrap();
                    assert!(std::time::Instant::now() < deadline);
                    std::thread::yield_now();
                }
                let layer = app
                    .session
                    .document
                    .asset
                    .as_ref()
                    .unwrap()
                    .layer(1, 2)
                    .unwrap();
                let MaterialOperation::Paint { strokes, .. } = &layer.operation else {
                    panic!("Paint missing");
                };
                assert_eq!(strokes.len(), 4);
                assert_eq!(strokes[3].evaluator_version, 1);
                let StrokePath::Surface {
                    radius_world,
                    points,
                    ..
                } = &strokes[3].path
                else {
                    panic!("Off mesh changed its saved path");
                };
                assert_eq!(*radius_world, 0.0625);
                assert_eq!(points.len(), 1);
                assert_eq!(points[0].pressure, 0.6);
                assert_eq!(app.session.history.counts().0, history.0 + 4);
            }
        }
    }

    #[test]
    fn native_lazy_uv_current_geometry_and_origin_guard_prepared_publication() {
        for case in ["native-focus", "injected-focus", "density", "rectangle"] {
            let (mut app, _, _) = queued_fixture();
            app.asset_ui.mesh_view = false;
            let tool = app.session.brush_tool_snapshot(1, 2).unwrap();
            let mut settings = tool.settings;
            settings.stabilization.enabled = true;
            settings.stabilization.uv_distance = 0.5;
            app.session
                .update_brush_tool(tool.binding, tool.tool_generation, settings)
                .unwrap();
            let ctx = egui::Context::default();
            let native = case == "native-focus";
            let frame = |app: &mut Workbench,
                         focused: bool,
                         density: f32,
                         width: f32,
                         events: Vec<egui::Event>| {
                if !native && !events.is_empty() {
                    send_egui_events(app, &events);
                }
                let mut raw = egui::RawInput {
                    focused,
                    events: if native { events } else { vec![] },
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 1000.),
                    )),
                    ..Default::default()
                };
                raw.viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(density);
                eframe::App::raw_input_hook(app, &ctx, &mut raw);
                let _ = ctx.run(raw, |ctx| app.ui(ctx));
            };
            let event = |position, pressed| {
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ]
            };
            for _ in 0..3 {
                frame(&mut app, true, 1., 1400., vec![]);
            }
            let position = app.workspace.regions["asset-uv-canvas"].center();
            let before = app.session.document.clone();
            let revision = app.session.revision;
            let history = app.session.history.counts();
            let mut hold = app.session.acceptance_stabilized_gate.arm();
            frame(&mut app, true, 1., 1400., event(position, true));
            frame(&mut app, true, 1., 1400., event(position, false));
            hold.wait_entered(Duration::from_secs(5)).unwrap();
            let density = if case == "density" { 1.5 } else { 1. };
            let width = if case == "rectangle" { 1440. } else { 1400. };
            let focused = !case.ends_with("focus");
            frame(&mut app, focused, density, width, vec![]);
            let cancelled = case != "injected-focus";
            assert_eq!(
                app.asset_ui.stabilized_job.as_ref().unwrap().cancelled,
                cancelled,
                "{case}"
            );
            assert_eq!(app.session.document, before);
            assert_eq!(app.session.revision, revision);
            hold.release();
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while app.asset_ui.stabilized_job.is_some() {
                frame(&mut app, focused, density, width, vec![]);
                assert!(
                    std::time::Instant::now() < deadline,
                    "{case}: {}",
                    app.workspace.notice
                );
                std::thread::yield_now();
            }
            if cancelled {
                assert_eq!(app.session.document, before);
                assert_eq!(app.session.revision, revision);
                assert_eq!(app.session.history.counts(), history);
            } else {
                assert_eq!(app.session.revision, revision + 1);
            }
            for _ in 0..3 {
                frame(&mut app, true, density, width, vec![]);
            }
            let next_revision = app.session.revision;
            let position = app.workspace.regions["asset-uv-canvas"].center();
            frame(&mut app, true, density, width, event(position, true));
            frame(&mut app, true, density, width, event(position, false));
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while app.session.revision == next_revision || app.asset_ui.stabilized_job.is_some() {
                frame(&mut app, true, density, width, vec![]);
                assert!(
                    std::time::Instant::now() < deadline,
                    "fresh {case}: {}",
                    app.workspace.notice
                );
                std::thread::yield_now();
            }
            assert_eq!(app.session.revision, next_revision + 1);
        }
    }

    #[test]
    fn native_add_effect_selects_mesh_maps_and_opens_its_properties() {
        let (mut app, _, _) = queued_fixture();
        app.asset_ui.mesh_view = false;
        let ctx = egui::Context::default();
        let revision = app.session.revision;
        let undo_count = app.session.history.counts().0;
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        for region in ["asset-add-effect", "asset-add-mesh-maps"] {
            let pos = app.workspace.regions[region].center();
            for pressed in [true, false] {
                send_egui_events(
                    &mut app,
                    &[
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
                unfocused_frame(&mut app, &ctx, vec![]);
            }
            for _ in 0..3 {
                unfocused_frame(&mut app, &ctx, vec![]);
            }
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while app.asset_ui.pending_command.is_some() {
            unfocused_frame(&mut app, &ctx, vec![]);
            assert!(
                std::time::Instant::now() < deadline,
                "{}",
                app.workspace.notice
            );
            std::thread::yield_now();
        }
        assert_eq!(
            app.session.revision,
            revision + 1,
            "{}",
            app.workspace.notice
        );
        assert_eq!(app.session.history.counts().0, undo_count + 1);
        let layer = app
            .session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, app.selected.unwrap())
            .unwrap();
        assert!(
            matches!(&layer.operation, MaterialOperation::MeshMaps(source) if source.bindings.is_empty())
        );
        assert!(layer.channels.is_empty());
        unfocused_frame(&mut app, &ctx, vec![]);
        assert!(
            app.workspace
                .regions
                .contains_key("asset-mesh-map-generate")
        );
    }

    #[test]
    fn native_lazy_uv_release_prepares_resolved_dabs_and_one_history_entry() {
        let (mut app, _, _) = queued_fixture();
        app.asset_ui.mesh_view = false;
        let tool = app.session.brush_tool_snapshot(1, 2).unwrap();
        let mut settings = tool.settings;
        settings.stabilization.enabled = true;
        settings.stabilization.uv_distance = 0.5;
        settings.brush.radius = 1.;
        app.session
            .update_brush_tool(tool.binding, tool.tool_generation, settings)
            .unwrap();
        let revision = app.session.revision;
        let history = app.session.history.counts();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        let rect = app.workspace.regions["asset-uv-canvas"];
        let start = egui::pos2(rect.left() + rect.width() * 0.2, rect.center().y);
        let end = egui::pos2(rect.left() + rect.width() * 0.8, rect.center().y);
        for (position, pressed) in [(start, true), (end, false)] {
            send_egui_events(
                &mut app,
                &[
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while app.asset_ui.stabilized_job.is_some() || app.session.revision == revision {
            unfocused_frame(&mut app, &ctx, vec![]);
            assert!(
                std::time::Instant::now() < deadline,
                "{}",
                app.workspace.notice
            );
            std::thread::yield_now();
        }
        assert_eq!(app.session.revision, revision + 1);
        assert_eq!(app.session.history.counts().0, history.0 + 1);
        let layer = app
            .session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 2)
            .unwrap();
        let MaterialOperation::Paint { strokes, .. } = &layer.operation else {
            panic!("Paint layer missing");
        };
        assert_eq!(strokes.len(), 1);
        assert_eq!(strokes[0].evaluator_version, 2);
        let StrokePath::UvStabilized(path) = &strokes[0].path else {
            panic!("Lazy input took the legacy UV path");
        };
        assert!(path.dabs.len() > 1);
        assert_eq!(path.settings.distance, 0.5);
        assert!(app.asset_ui.pick_worker.is_none());
        let tool = app.session.brush_tool_snapshot(1, 2).unwrap();
        let mut settings = tool.settings;
        settings.stabilization.enabled = false;
        app.session
            .update_brush_tool(tool.binding, tool.tool_generation, settings)
            .unwrap();
        // A draft control change can alter the properties panel's auto-fit width.
        // Capture the new canvas only after ordinary layout passes settle.
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        let rect = app.workspace.regions["asset-uv-canvas"];
        let start = egui::pos2(rect.left() + rect.width() * 0.2, rect.center().y);
        let end = egui::pos2(rect.left() + rect.width() * 0.8, rect.center().y);
        for (position, pressed) in [(start, true), (end, false)] {
            send_egui_events(
                &mut app,
                &[
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while app.session.revision < revision + 2 || app.asset_ui.stabilized_preparation_pending() {
            unfocused_frame(&mut app, &ctx, vec![]);
            assert!(
                std::time::Instant::now() < deadline,
                "{}",
                app.workspace.notice
            );
            std::thread::yield_now();
        }
        let layer = app
            .session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 2)
            .unwrap();
        let MaterialOperation::Paint { strokes, .. } = &layer.operation else {
            panic!("Paint missing");
        };
        assert_eq!(strokes.len(), 2);
        let StrokePath::Uv { points } = &strokes[1].path else {
            panic!("Off UV source changed its saved representation");
        };
        assert_eq!(
            points,
            &vec![
                uv_sample(
                    PaintSample {
                        position: start,
                        pressure: 1.
                    },
                    rect
                ),
                uv_sample(
                    PaintSample {
                        position: end,
                        pressure: 1.
                    },
                    rect
                )
            ]
        );
        assert_eq!(strokes[1].evaluator_version, 1);
        assert_eq!(app.session.history.counts().0, history.0 + 2);
        let click = |app: &mut Workbench, name: &str| {
            let pos = app.workspace.regions[name].center();
            for pressed in [true, false] {
                send_egui_events(
                    app,
                    &[
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
                unfocused_frame(app, &ctx, vec![]);
            }
            for _ in 0..3 {
                unfocused_frame(app, &ctx, vec![]);
            }
        };
        click(&mut app, "asset-paint-tool");
        click(&mut app, "asset-polygon-tool-option");
        assert!(app.asset_ui.polygon_tool);
        let rect = app.workspace.regions["asset-uv-canvas"];
        for uv in [[0.2, 0.2], [0.3, 0.2], [0.25, 0.3]] {
            let pos = egui::pos2(
                rect.left() + rect.width() * uv[0],
                rect.bottom() - rect.height() * uv[1],
            );
            for pressed in [true, false] {
                send_egui_events(
                    &mut app,
                    &[
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
                unfocused_frame(&mut app, &ctx, vec![]);
            }
        }
        assert!(
            matches!(&app.asset_ui.polygon,Some((_,_,_,Stroke {path:StrokePath::UvPolygon {points},..},_)) if points.len()==3),
            "Polygon source after clicks {:?}",
            app.asset_ui.polygon
        );
        // Properties render before the canvas records the third point.
        // Let the previously disabled Apply button become interactive.
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        assert!(
            app.workspace.regions["asset-properties-viewport"]
                .contains(app.workspace.regions["asset-polygon-apply"].center()),
            "Polygon Apply must be visible"
        );
        click(&mut app, "asset-polygon-apply");
        assert!(
            app.asset_ui.stabilized_preparation_pending() || app.session.revision == revision + 3,
            "Polygon apply did not enqueue {:?}",
            app.asset_ui.polygon
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while app.session.revision < revision + 3 || app.asset_ui.stabilized_preparation_pending() {
            unfocused_frame(&mut app, &ctx, vec![]);
            assert!(
                std::time::Instant::now() < deadline,
                "{}",
                app.workspace.notice
            );
            std::thread::yield_now();
        }
        let MaterialOperation::Paint { strokes, .. } = &app
            .session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 2)
            .unwrap()
            .operation
        else {
            panic!("Paint missing")
        };
        assert!(matches!(&strokes[2].path,StrokePath::UvPolygon {points} if points.len()==3));
        assert_eq!(strokes[2].evaluator_version, 1);
        assert_eq!(app.session.history.counts().0, history.0 + 3);
        click(&mut app, "asset-paint-tool");
        click(&mut app, "asset-brush-tool-option");
        click(&mut app, "asset-add-effect");
        click(&mut app, "asset-add-paint");
        while app.asset_ui.pending_command.is_some() {
            unfocused_frame(&mut app, &ctx, vec![]);
            assert!(
                std::time::Instant::now() < deadline,
                "{}",
                app.workspace.notice
            );
            std::thread::yield_now();
        }
        assert_ne!(app.selected, Some(2));
        assert_eq!(app.session.revision, revision + 4);
        assert!(matches!(
            app.session
                .document
                .asset
                .as_ref()
                .unwrap()
                .layer(1, app.selected.unwrap())
                .unwrap()
                .operation,
            MaterialOperation::Paint { .. }
        ));
        let count = app
            .session
            .document
            .asset
            .as_ref()
            .unwrap()
            .texture_set(1)
            .unwrap()
            .layers
            .len();
        let mut hold = app.session.acceptance_stabilized_gate.arm();
        click(&mut app, "asset-add-effect");
        click(&mut app, "asset-add-paint");
        hold.wait_entered(Duration::from_secs(2)).unwrap();
        assert_eq!(
            app.session
                .document
                .asset
                .as_ref()
                .unwrap()
                .texture_set(1)
                .unwrap()
                .layers
                .len(),
            count
        );
        click(&mut app, "asset-layer-2");
        assert_eq!(app.selected, Some(2));
        hold.release();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while app.asset_ui.pending_command.is_some() {
            unfocused_frame(&mut app, &ctx, vec![]);
            assert!(
                std::time::Instant::now() < deadline,
                "{}",
                app.workspace.notice
            );
            std::thread::yield_now();
        }
        assert_eq!(
            app.selected,
            Some(2),
            "Late Add Effect completion stole selection"
        );
        assert_eq!(
            app.session
                .document
                .asset
                .as_ref()
                .unwrap()
                .texture_set(1)
                .unwrap()
                .layers
                .len(),
            count + 1
        );
        let adjust_opacity = |app: &mut Workbench, fraction: f32| {
            for _ in 0..3 {
                unfocused_frame(app, &ctx, vec![]);
            }
            for _ in 0..12 {
                let rect = app.workspace.regions["asset-layer-opacity"];
                let clip = app.workspace.regions["asset-properties-viewport"];
                if clip.contains(rect.center()) {
                    break;
                }
                send_egui_events(
                    app,
                    &[
                        egui::Event::PointerMoved(clip.center()),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: egui::vec2(
                                0.,
                                if rect.center().y < clip.top() {
                                    400.
                                } else {
                                    -400.
                                },
                            ),
                            modifiers: Default::default(),
                        },
                    ],
                );
                for _ in 0..3 {
                    unfocused_frame(app, &ctx, vec![]);
                }
            }
            let rect = app.workspace.regions["asset-layer-opacity"];
            let pos = egui::pos2(rect.left() + rect.width() * fraction, rect.center().y);
            assert!(
                app.workspace.regions["asset-properties-viewport"].contains(pos),
                "Opacity point {pos:?}, control {rect:?}, viewport {:?}",
                app.workspace.regions["asset-properties-viewport"]
            );
            for pressed in [true, false] {
                send_egui_events(
                    app,
                    &[
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
                unfocused_frame(app, &ctx, vec![]);
            }
        };
        let mut hold = app.session.acceptance_stabilized_gate.arm();
        let before = app.session.document.clone();
        adjust_opacity(&mut app, 0.12);
        hold.wait_entered(Duration::from_secs(2)).unwrap();
        assert_eq!(app.session.document, before);
        hold.release();
        while app.asset_ui.pending_command.is_some() {
            unfocused_frame(&mut app, &ctx, vec![]);
            assert!(
                std::time::Instant::now() < deadline,
                "{}",
                app.workspace.notice
            );
            std::thread::yield_now();
        }
        assert!(
            app.session
                .document
                .asset
                .as_ref()
                .unwrap()
                .layer(1, 2)
                .unwrap()
                .opacity
                < 1.
        );
        let mut hold = app.session.acceptance_stabilized_gate.arm();
        adjust_opacity(&mut app, 0.3);
        hold.wait_entered(Duration::from_secs(2)).unwrap();
        app.handle_agent(
            "history.undo",
            json!({"expected_revision":app.session.revision}),
            &std::env::current_dir().unwrap(),
        )
        .unwrap();
        let after_undo = app.session.document.clone();
        let after_revision = app.session.revision;
        let after_history = app.session.history.counts();
        hold.release();
        while app.asset_ui.pending_command.is_some() {
            unfocused_frame(&mut app, &ctx, vec![]);
            assert!(
                std::time::Instant::now() < deadline,
                "{}",
                app.workspace.notice
            );
            std::thread::yield_now();
        }
        assert_eq!(
            app.session.document, after_undo,
            "Stale property preparation survived Undo"
        );
        assert_eq!(app.session.revision, after_revision);
        assert_eq!(app.session.history.counts(), after_history);
    }

    #[test]
    fn lazy_uv_tether_uses_worker_preview_and_clears_on_cancel() {
        let (mut app, _, _) = queued_fixture();
        app.asset_ui.mesh_view = false;
        let tool = app.session.brush_tool_snapshot(1, 2).unwrap();
        let mut settings = tool.settings;
        settings.stabilization.enabled = true;
        app.session
            .update_brush_tool(tool.binding, tool.tool_generation, settings)
            .unwrap();
        let document = app.session.document.clone();
        let revision = app.session.revision;
        let history = app.session.history.counts();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        let start = app.workspace.regions["asset-uv-canvas"].center();
        send_egui_events(
            &mut app,
            &[
                egui::Event::PointerMoved(start),
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                },
            ],
        );
        unfocused_frame(&mut app, &ctx, vec![]);
        send_egui_events(
            &mut app,
            &[egui::Event::PointerMoved(start + egui::vec2(100., 0.))],
        );
        unfocused_frame(&mut app, &ctx, vec![]);
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !app
            .workspace
            .regions
            .contains_key("asset-stabilization-tether")
            && std::time::Instant::now() < deadline
        {
            unfocused_frame(&mut app, &ctx, vec![]);
            std::thread::yield_now();
        }
        assert!(
            app.workspace
                .regions
                .contains_key("asset-stabilization-tether"),
            "Lazy gesture must draw a worker-produced tether"
        );
        let tether = app.workspace.regions["asset-stabilization-tether"];
        assert!(tether.width() > 0. && tether.is_finite());
        app.asset_ui.cancel_input();
        unfocused_frame(&mut app, &ctx, vec![]);
        assert!(
            !app.workspace
                .regions
                .contains_key("asset-stabilization-tether")
        );
        assert_eq!(app.session.document, document);
        assert_eq!(app.session.revision, revision);
        assert_eq!(app.session.history.counts(), history);
    }

    #[test]
    fn stabilization_controls_preserve_context_memories_and_reset_only_intent() {
        let (mut app, _, _) = queued_fixture();
        let initial = app.session.brush_tool_snapshot(1, 2).unwrap();
        let mut settings = initial.settings;
        settings.stabilization.uv_distance = 29.;
        settings.stabilization.screen_distance = 41.;
        settings.brush.radius = 23.;
        app.session
            .update_brush_tool(initial.binding, initial.tool_generation, settings)
            .unwrap();
        let before = app.session.document.clone();
        let revision = app.session.revision;
        let history = app.session.history.counts();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        assert!(
            app.workspace
                .regions
                .contains_key("asset-brush-stabilization"),
            "Missing primary stabilization control"
        );
        assert!(
            !app.workspace
                .regions
                .contains_key("asset-brush-follow-direction")
        );
        let click = |app: &mut Workbench, name: &str| {
            let position = app.workspace.regions[name].center();
            for pressed in [true, false] {
                send_egui_events(
                    app,
                    &[
                        egui::Event::PointerMoved(position),
                        egui::Event::PointerButton {
                            pos: position,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
                unfocused_frame(app, &ctx, vec![]);
            }
            for _ in 0..3 {
                unfocused_frame(app, &ctx, vec![]);
            }
        };
        click(&mut app, "asset-brush-stabilization");
        click(&mut app, "asset-brush-stabilization-lazy");
        let enabled = app.session.brush_tool_snapshot(1, 2).unwrap();
        assert!(enabled.settings.stabilization.enabled);
        assert_eq!(enabled.settings.stabilization.screen_distance, 41.);
        assert_eq!(enabled.settings.stabilization.uv_distance, 29.);
        assert!(
            app.workspace
                .regions
                .contains_key("asset-brush-stabilization-distance-screen")
        );
        assert!(
            app.workspace
                .regions
                .contains_key("asset-brush-stabilization-finish")
        );
        click(&mut app, "asset-brush-stabilization-finish");
        assert_eq!(
            app.session
                .brush_tool_snapshot(1, 2)
                .unwrap()
                .settings
                .stabilization
                .finish,
            crate::asset::stabilization::FinishPolicy::Cursor
        );
        app.asset_ui.mesh_view = false;
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        assert!(
            app.workspace
                .regions
                .contains_key("asset-brush-stabilization-distance-uv")
        );
        let unchanged = app.session.brush_tool_snapshot(1, 2).unwrap();
        assert_eq!(unchanged.settings.stabilization.uv_distance, 29.);
        assert_eq!(unchanged.settings.stabilization.screen_distance, 41.);
        click(&mut app, "asset-brush-stabilization-reset");
        let reset = app.session.brush_tool_snapshot(1, 2).unwrap();
        assert_eq!(reset.settings.stabilization, Default::default());
        assert_eq!(reset.settings.brush.radius, 23.);
        assert_eq!(reset.settings.footprint, unchanged.settings.footprint);
        assert!(reset.tool_generation > unchanged.tool_generation);
        assert_eq!(app.session.document, before);
        assert_eq!(app.session.revision, revision);
        assert_eq!(app.session.history.counts(), history);
    }

    #[test]
    fn explicit_size_units_menu_exposes_all_three_choices_with_advanced_closed() {
        let (mut app, _, _) = queued_fixture();
        let tool = app.session.brush_tool_snapshot(1, 2).unwrap();
        app.session
            .change_brush_footprint(
                tool.binding,
                tool.tool_generation,
                BrushFootprint::Mesh {
                    alignment: BrushAlignmentMode::TangentPlane,
                    sizing: crate::asset::BrushSizing::Object,
                },
            )
            .unwrap();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        let position = app.workspace.regions["asset-brush-size-units"].center();
        for pressed in [true, false] {
            send_egui_events(
                &mut app,
                &[
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        for unit in ["object", "viewport", "texture"] {
            assert!(
                app.workspace
                    .regions
                    .contains_key(&format!("asset-brush-size-units-{unit}")),
                "Missing visible {unit} unit choice"
            );
        }
        assert!(
            !app.workspace
                .regions
                .contains_key("asset-brush-follow-direction")
        );
    }

    #[test]
    fn frame_footprint_controls_preserve_precise_object_draft_when_drawn() {
        use crate::asset::brush_presets::{BrushAlignmentMode, BrushFootprint};
        let (mut app, _, _) = queued_fixture();
        let tool = app.session.brush_tool_snapshot(1, 2).unwrap();
        let tool = app
            .session
            .change_brush_footprint(
                tool.binding,
                tool.tool_generation,
                BrushFootprint::Mesh {
                    alignment: BrushAlignmentMode::CameraPlane,
                    sizing: crate::asset::BrushSizing::Object,
                },
            )
            .unwrap();
        let mut settings = tool.settings;
        settings.brush.radius = 0.000000001;
        app.session
            .update_brush_tool(tool.binding, tool.tool_generation, settings)
            .unwrap();
        let before = app.session.brush_tool_snapshot(1, 2).unwrap();
        let document = app.session.document.clone();
        let revision = app.session.revision;
        let history = app.session.history.counts();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        for region in [
            "asset-brush-alignment",
            "asset-brush-size-units",
            "asset-brush-footprint-reset",
        ] {
            assert!(
                app.workspace.regions.contains_key(region),
                "Missing {region}"
            );
        }
        let after = app.session.brush_tool_snapshot(1, 2).unwrap();
        assert_eq!(after.binding, before.binding);
        assert_eq!(after.tool_generation, before.tool_generation);
        assert_eq!(after.settings, before.settings);
        assert_eq!(after.ready, before.ready);
        assert_eq!(app.session.document, document);
        assert_eq!(app.session.revision, revision);
        assert_eq!(app.session.history.counts(), history);
    }

    #[test]
    fn projector_properties_preserve_precise_draft_and_reject_stale_import_binding() {
        let (mut app, _, _) = queued_fixture();
        let before = app.session.brush_tool_snapshot(1, 2).unwrap();
        let mut settings = before.projector;
        settings.offset = [0.12345679, -0.2345679];
        settings.scale = [-0.456789, 1.2345679];
        let before = app
            .session
            .update_brush_projector(before.binding, before.tool_generation, settings)
            .unwrap();
        let document = app.session.document.clone();
        let history = app.session.history.counts();
        let revision = app.session.revision;
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    egui::CollapsingHeader::new("Stencil and projection")
                        .id_salt("paint-projector")
                        .default_open(true)
                        .show(ui, |_| {});
                    app.brush_projector_controls(ui, document.asset.as_ref().unwrap(), 1, 2);
                });
            });
        }
        let after = app.session.brush_tool_snapshot(1, 2).unwrap();
        assert_eq!(after.projector, before.projector);
        assert_eq!(after.tool_generation, before.tool_generation);
        assert_eq!(app.session.document, document);
        assert_eq!(app.session.revision, revision);
        assert_eq!(app.session.history.counts(), history);
        let mut brush = after.settings;
        brush.brush.flow = 0.4;
        app.session
            .update_brush_tool(after.binding, after.tool_generation, brush)
            .unwrap();
        assert!(
            app.bind_projector_image(
                1,
                2,
                before.tool_generation,
                None,
                &json!({"resource":"a".repeat(64)})
            )
            .unwrap_err()
            .contains("brush changed")
        );
    }

    #[test]
    fn object_footprint_uv_input_preserves_document_and_explicit_draft() {
        let (mut app, _, _) = queued_fixture();
        app.asset_ui.mesh_view = false;
        let tool = app.session.brush_tool_snapshot(1, 2).unwrap();
        app.session
            .change_brush_footprint(
                tool.binding,
                tool.tool_generation,
                BrushFootprint::Mesh {
                    alignment: BrushAlignmentMode::FixedPlane,
                    sizing: crate::asset::BrushSizing::Object,
                },
            )
            .unwrap();
        let before = app.session.brush_tool_snapshot(1, 2).unwrap();
        let document = app.session.document.clone();
        let revision = app.session.revision;
        let history = app.session.history.counts();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        let canvas = app.workspace.regions["asset-uv-canvas"];
        for (fraction, pressed) in [(0.25, Some(true)), (0.5, None), (0.75, Some(false))] {
            let pos = egui::pos2(canvas.left() + canvas.width() * fraction, canvas.center().y);
            let mut events = vec![egui::Event::PointerMoved(pos)];
            if let Some(pressed) = pressed {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            send_egui_events(&mut app, &events);
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        assert!(
            app.session.document == document,
            "Object metres must never become UV texels"
        );
        assert_eq!(app.session.revision, revision);
        assert_eq!(app.session.history.counts(), history);
        let after = app.session.brush_tool_snapshot(1, 2).unwrap();
        assert_eq!(after.settings, before.settings);
        assert_eq!(after.tool_generation, before.tool_generation);
        assert!(app.asset_ui.active.is_none());
    }

    #[test]
    fn native_frame_commit_captures_all_unit_plane_contexts_and_reference_resolution() {
        use crate::asset::BrushSizing;
        for sizing in [
            BrushSizing::Object,
            BrushSizing::Viewport,
            BrushSizing::Texture,
        ] {
            for alignment in [
                BrushAlignmentMode::TangentPlane,
                BrushAlignmentMode::FixedPlane,
                BrushAlignmentMode::CameraPlane,
            ] {
                let (mut app, project, mut pending) = queued_fixture();
                let initial = app.session.brush_tool_snapshot(1, 2).unwrap();
                let tool = app
                    .session
                    .change_brush_footprint(
                        initial.binding,
                        initial.tool_generation,
                        BrushFootprint::Mesh { alignment, sizing },
                    )
                    .unwrap();
                let radius = tool.settings.brush.radius;
                pending.tool = Some(tool);
                let camera = pending.settings.camera.clone();
                let viewport = pending.size;
                let hit = project
                    .mesh
                    .surface_point(&project.mesh.sha256, 0, [0.5, 0.25, 0.25])
                    .unwrap();
                app.commit_mesh_output(
                    &project,
                    pending,
                    super::super::paint_pick::Output {
                        samples: vec![crate::asset::SurfaceSample {
                            triangle: 0,
                            barycentric: hit.barycentric,
                            pressure: 0.75,
                        }],
                        picked: Some(hit),
                    },
                )
                .unwrap();
                let layer = app
                    .session
                    .document
                    .asset
                    .as_ref()
                    .unwrap()
                    .layer(1, 2)
                    .unwrap();
                let MaterialOperation::Paint { strokes, .. } = &layer.operation else {
                    panic!("Paint layer required");
                };
                let stroke = &strokes[0];
                assert_eq!(stroke.reference_resolution, [64, 32]);
                assert_eq!(stroke.brush.radius, radius);
                let StrokePath::SurfaceBrushFrame(path) = &stroke.path else {
                    panic!("Frame path required");
                };
                assert_eq!(path.sizing, sizing);
                assert_eq!(
                    path.view.is_some(),
                    sizing == BrushSizing::Viewport || alignment == BrushAlignmentMode::CameraPlane
                );
                if let Some(view) = &path.view {
                    assert_eq!(view.camera, camera);
                    assert_eq!(view.viewport, viewport);
                }
            }
        }
    }

    #[test]
    fn native_frame_commit_rejects_external_resolution_changes_for_every_unit() {
        for sizing in [
            BrushSizing::Object,
            BrushSizing::Viewport,
            BrushSizing::Texture,
        ] {
            let (mut app, project, mut pending) = queued_fixture();
            let tool = app.session.brush_tool_snapshot(1, 2).unwrap();
            pending.tool = Some(
                app.session
                    .change_brush_footprint(
                        tool.binding,
                        tool.tool_generation,
                        BrushFootprint::Mesh {
                            alignment: BrushAlignmentMode::CameraPlane,
                            sizing,
                        },
                    )
                    .unwrap(),
            );
            app.handle_agent(
                "asset.resolution",
                json!({"expected_revision":app.session.revision,
                "texture_set_id":1,"resolution":[128,64]}),
                &std::env::current_dir().unwrap(),
            )
            .unwrap();
            let document = app.session.document.clone();
            let revision = app.session.revision;
            let history = app.session.history.counts();
            let hit = project
                .mesh
                .surface_point(&project.mesh.sha256, 0, [0.5, 0.25, 0.25])
                .unwrap();
            assert!(
                app.commit_mesh_output(
                    &project,
                    pending,
                    super::super::paint_pick::Output {
                        samples: vec![crate::asset::SurfaceSample {
                            triangle: 0,
                            barycentric: hit.barycentric,
                            pressure: 1.
                        }],
                        picked: Some(hit),
                    }
                )
                .is_err()
            );
            assert_eq!(app.session.document, document);
            assert_eq!(app.session.revision, revision);
            assert_eq!(app.session.history.counts(), history);
        }
    }

    #[test]
    fn native_frame_commit_keeps_captured_camera_and_object_radius() {
        let (mut app, project, mut pending) = queued_fixture();
        let initial = app.session.brush_tool_snapshot(1, 2).unwrap();
        let tool = app
            .session
            .change_brush_footprint(
                initial.binding,
                initial.tool_generation,
                BrushFootprint::Mesh {
                    alignment: BrushAlignmentMode::CameraPlane,
                    sizing: crate::asset::BrushSizing::Object,
                },
            )
            .unwrap();
        let radius = tool.settings.brush.radius;
        pending.tool = Some(tool);
        let camera = pending.settings.camera.clone();
        let viewport = pending.size;
        let hit = project
            .mesh
            .surface_point(&project.mesh.sha256, 0, [0.5, 0.25, 0.25])
            .unwrap();
        let sample = crate::asset::SurfaceSample {
            triangle: hit.triangle,
            barycentric: hit.barycentric,
            pressure: 0.75,
        };
        app.commit_mesh_output(
            &project,
            pending,
            super::super::paint_pick::Output {
                samples: vec![sample],
                picked: Some(hit),
            },
        )
        .unwrap();
        let layer = app
            .session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 2)
            .unwrap();
        let MaterialOperation::Paint { strokes, .. } = &layer.operation else {
            panic!("Paint layer required")
        };
        assert_eq!(strokes.len(), 1);
        assert_eq!(strokes[0].evaluator_version, 2);
        assert_eq!(strokes[0].brush.radius, radius);
        let StrokePath::SurfaceBrushFrame(path) = &strokes[0].path else {
            panic!("Explicit object footprint must record its frame context");
        };
        assert!(matches!(
            path.alignment,
            crate::asset::BrushAlignment::CameraPlane
        ));
        let view = path.view.as_ref().unwrap();
        assert_eq!(view.camera, camera);
        assert_eq!(view.viewport, viewport);
    }

    #[test]
    fn native_frame_commit_rejects_a_changed_captured_tool_generation_atomically() {
        let (mut app, project, mut pending) = queued_fixture();
        let initial = app.session.brush_tool_snapshot(1, 2).unwrap();
        let captured = app
            .session
            .change_brush_footprint(
                initial.binding,
                initial.tool_generation,
                BrushFootprint::Mesh {
                    alignment: BrushAlignmentMode::FixedPlane,
                    sizing: crate::asset::BrushSizing::Object,
                },
            )
            .unwrap();
        pending.tool = Some(captured.clone());
        app.session
            .change_brush_footprint(
                captured.binding,
                captured.tool_generation,
                BrushFootprint::Mesh {
                    alignment: BrushAlignmentMode::TangentPlane,
                    sizing: crate::asset::BrushSizing::Object,
                },
            )
            .unwrap();
        let document = app.session.document.clone();
        let revision = app.session.revision;
        let history = app.session.history.counts();
        let hit = project
            .mesh
            .surface_point(&project.mesh.sha256, 0, [0.5, 0.25, 0.25])
            .unwrap();
        let sample = crate::asset::SurfaceSample {
            triangle: hit.triangle,
            barycentric: hit.barycentric,
            pressure: 0.75,
        };
        assert!(
            app.commit_mesh_output(
                &project,
                pending,
                super::super::paint_pick::Output {
                    samples: vec![sample],
                    picked: Some(hit),
                }
            )
            .is_err(),
            "An old generation must never commit into a changed draft"
        );
        assert!(app.session.document == document);
        assert_eq!(app.session.revision, revision);
        assert_eq!(app.session.history.counts(), history);
    }

    #[test]
    fn native_frame_input_scales_logical_points_once_and_preserves_legacy_mapping() {
        let (mut app, _, mut template) = queued_fixture();
        template.rect = egui::Rect::from_min_size(egui::pos2(10., 20.), egui::vec2(99.6, 79.6));
        template.size = [100, 80];
        let sample = PaintSample {
            position: template.rect.center(),
            pressure: 0.375,
        };
        let legacy = template.clone();
        let tool = app.session.brush_tool_snapshot(1, 2).unwrap();
        template.tool = Some(
            app.session
                .change_brush_footprint(
                    tool.binding,
                    tool.tool_generation,
                    BrushFootprint::Mesh {
                        alignment: BrushAlignmentMode::TangentPlane,
                        sizing: crate::asset::BrushSizing::Object,
                    },
                )
                .unwrap(),
        );
        app.asset_ui
            .queue_mesh_actions(
                &[
                    PaintAction::Begin(sample, InputOrigin::Injected),
                    PaintAction::End,
                ],
                &template,
            )
            .unwrap();
        let actual = app.asset_ui.completed_picks.front().unwrap().pixels[0];
        assert!((actual.position.x - 50.).abs() < 0.00001);
        assert!((actual.position.y - 40.).abs() < 0.00001);
        assert_eq!(actual.pressure, sample.pressure);
        app.asset_ui.cancel_input();
        app.asset_ui
            .queue_mesh_actions(
                &[
                    PaintAction::Begin(sample, InputOrigin::Injected),
                    PaintAction::End,
                ],
                &legacy,
            )
            .unwrap();
        let actual = app.asset_ui.completed_picks.front().unwrap().pixels[0];
        let expected = sample.position - legacy.rect.min;
        assert_eq!(actual.position, egui::pos2(expected.x, expected.y));
        assert_eq!(actual.pressure, sample.pressure);
    }

    #[test]
    fn native_selection_capacity_exhaustion_refuses_new_ui_preset_requests() {
        let (mut app, _, _) = queued_fixture();
        app.publish_brush_input();
        app.asset_ui.preset_selection_epoch = u64::MAX;
        app.session.set_brush_selection_epoch(u64::MAX);
        app.selected = None;
        app.publish_brush_input();
        let document = app.session.document.clone();
        let revision = app.session.revision;
        let history = app.session.history.counts();
        app.request_brush_preset("paint.preset.list", json!({}));
        assert!(
            app.asset_ui.preset_request.is_none(),
            "An exhausted selection identity cannot bind another native request"
        );
        assert!(app.asset_ui.preset_pending.is_none());
        assert_eq!(app.asset_ui.preset_selection_epoch, u64::MAX);
        assert!(app.session.document == document);
        assert_eq!(app.session.revision, revision);
        assert_eq!(app.session.history.counts(), history);
    }

    #[test]
    fn preset_popup_clip_tracks_visible_rows_and_clears_without_authored_changes() {
        let (mut app, _, _) = queued_fixture();
        app.asset_ui.mesh_view = false;
        app.asset_ui.preset_list = (0..32)
            .map(|index| json!({"id":format!("fixture-{index}"),"name":format!("Preset {index}")}))
            .collect();
        let document = app.session.document.clone();
        let revision = app.session.revision;
        let history = app.session.history.counts();
        let tool = app.session.brush_tool_snapshot(1, 2).unwrap();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        assert!(
            !app.workspace
                .regions
                .contains_key("asset-brush-preset-options-viewport")
        );
        let position = app.workspace.regions["asset-brush-preset-choose"].center();
        for pressed in [true, false] {
            send_egui_events(
                &mut app,
                &[
                    egui::Event::PointerMoved(position),
                    egui::Event::PointerButton {
                        pos: position,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        let clip = *app
            .workspace
            .regions
            .get("asset-brush-preset-options-viewport")
            .expect("Open preset popup must publish its actual scroll clip");
        assert!(clip.is_positive() && clip.is_finite());
        assert!(clip.contains(app.workspace.regions["asset-brush-preset-option-0"].center()));
        assert!(!clip.contains(app.workspace.regions["asset-brush-preset-option-31"].center()));
        let before = app.workspace.regions["asset-brush-preset-option-31"];
        app.handle_agent(
            "input.send",
            json!({"expected_revision":revision,"events":[
            {"type":"move","x":before.center().x,"y":clip.center().y},
                {"type":"scroll","delta":-400}
            ]}),
            &std::env::current_dir().unwrap(),
        )
        .unwrap();
        for _ in 0..20 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        assert!(
            app.workspace.regions["asset-brush-preset-option-31"].top() < before.top(),
            "clip={clip:?}, before={before:?}, after={:?}",
            app.workspace.regions["asset-brush-preset-option-31"]
        );
        let outside = egui::pos2(20., 20.);
        for pressed in [true, false] {
            send_egui_events(
                &mut app,
                &[
                    egui::Event::PointerMoved(outside),
                    egui::Event::PointerButton {
                        pos: outside,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        unfocused_frame(&mut app, &ctx, vec![]);
        assert!(
            !app.workspace
                .regions
                .contains_key("asset-brush-preset-options-viewport")
        );
        assert_eq!(app.session.document, document);
        assert_eq!(app.session.revision, revision);
        assert_eq!(app.session.history.counts(), history);
        let after = app.session.brush_tool_snapshot(1, 2).unwrap();
        assert_eq!(after.settings, tool.settings);
        assert_eq!(after.tool_generation, tool.tool_generation);
    }

    #[test]
    fn clicked_blank_preset_refresh_lists_packs_without_mutating_document() {
        let (mut app, _, _) = queued_fixture();
        let (root, params) = preset_guard_pack(&mut app);
        app.start_bridge(&root, &root.join("session.json")).unwrap();
        app.asset_ui.mesh_view = false;
        let before = app.session.document.clone();
        let revision = app.session.revision;
        let ctx = egui::Context::default();
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        let clip = app.workspace.regions["asset-properties-viewport"];
        assert!(clip.is_positive());
        assert!(clip.contains(app.workspace.regions["asset-brush-preset-refresh"].center()));
        assert!(!clip.contains(app.workspace.regions["asset-view-uv"].center()));
        assert!(app.asset_ui.preset_query.is_empty());
        let pos = app.workspace.regions["asset-brush-preset-refresh"].center();
        for pressed in [true, false] {
            send_egui_events(
                &mut app,
                &[
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while app.asset_ui.preset_pending.is_some() {
            unfocused_frame(&mut app, &ctx, vec![]);
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(
            app.asset_ui
                .preset_list
                .iter()
                .any(|entry| entry["id"] == params["id"]),
            "{}",
            app.workspace.notice
        );
        assert_eq!(app.session.document, before);
        assert_eq!(app.session.revision, revision);
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn background_text_enters_clicked_native_preset_name_without_document_edits() {
        let (mut app, _, _) = queued_fixture();
        app.asset_ui.mesh_view = false;
        let ctx = egui::Context::default();
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        let pos = app.workspace.regions["asset-brush-preset-name"].center();
        let before = app.session.document.clone();
        let revision = app.session.revision;
        for pressed in [true, false] {
            send_egui_events(
                &mut app,
                &[
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        app.handle_agent(
            "input.send",
            json!({"expected_revision":revision,"events":[{"type":"text","text":"Native 笔刷"}]}),
            &std::env::current_dir().unwrap(),
        )
        .unwrap();
        unfocused_frame(&mut app, &ctx, vec![]);
        assert_eq!(app.asset_ui.preset_name, "Native 笔刷");
        assert_eq!(app.session.document, before);
        assert_eq!(app.session.revision, revision);
        assert!(!ctx.input(|i| i.focused));
    }

    #[test]
    fn drawing_native_properties_preserves_valid_values_outside_slider_ranges() {
        let (mut app, _, _) = queued_fixture();
        app.asset_ui.mesh_view = false;
        let tool = app.session.brush_tool_snapshot(1, 2).unwrap();
        let mut settings = tool.settings;
        settings.brush.radius = 600.;
        settings.brush.angle = 18.;
        settings.brush.seed = u64::MAX;
        settings.surface_reach.normal_min_dot = 0.9999;
        let edited = app
            .session
            .update_brush_tool(tool.binding, tool.tool_generation, settings)
            .unwrap();
        let document = app.session.document.clone();
        let history = app.session.history.counts();
        let revision = app.session.revision;
        let ctx = egui::Context::default();
        for _ in 0..4 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        let after = app.session.brush_tool_snapshot(1, 2).unwrap();
        assert_eq!(after.settings, edited.settings);
        assert_eq!(after.tool_generation, edited.tool_generation);
        assert_eq!(app.session.document, document);
        assert_eq!(app.session.history.counts(), history);
        assert_eq!(app.session.revision, revision);
    }
    fn send_egui_events(app: &mut Workbench, events: &[egui::Event]) {
        let events:Vec<Value>=events.iter().map(|event|match event {
            egui::Event::Touch {device_id,id,phase,pos,force} => json!({"type":"contact","device_id":device_id.0,"id":id.0,
                "phase":match phase {egui::TouchPhase::Start=>"start",egui::TouchPhase::Move=>"move",egui::TouchPhase::End=>"end",egui::TouchPhase::Cancel=>"cancel"},
                "x":pos.x,"y":pos.y,"force":force}),
            egui::Event::PointerMoved(pos)=>json!({"type":"move","x":pos.x,"y":pos.y}),
            egui::Event::PointerButton {pos,pressed,..}=>json!({"type":"button","button":"primary","pressed":pressed,"x":pos.x,"y":pos.y}),
            egui::Event::MouseWheel {unit:egui::MouseWheelUnit::Point,delta,..} if delta.x == 0. =>json!({"type":"scroll","delta":delta.y}),
            _=>panic!("unsupported test input"),
        }).collect();
        app.handle_agent(
            "input.send",
            json!({"expected_revision":app.session.revision,"events":events}),
            &std::env::current_dir().unwrap(),
        )
        .unwrap();
    }
    fn test_surface_samples(
        pending: &PendingPick,
        material: u32,
        has_points: bool,
        mut pick: impl FnMut([f32; 2]) -> Option<crate::asset::mesh::SurfacePoint>,
    ) -> Result<Vec<crate::asset::SurfaceSample>, String> {
        super::super::paint_pick::map_samples(
            &pending.pixels,
            material,
            has_points,
            |pixel| Ok(pick(pixel)),
            || false,
        )
        .map(|output| output.samples)
    }

    #[test]
    fn cancelled_worker_survives_colliding_document_import_and_retires_in_legacy_ui() {
        for legacy in [false, true] {
            let (mut app, project, mut template) = queued_fixture();
            let (snapshot, weak) = {
                let pixels = Arc::new(crate::pixels::Pixels::new(8, 8, 4, vec![1.; 256]).unwrap());
                let weak = Arc::downgrade(&pixels);
                let maps = crate::asset::runtime::MaterialMaps::from([(
                    1,
                    Arc::new(EvaluatedSet {
                        texture_set_id: 1,
                        resolution: [8, 8],
                        maps: BTreeMap::from([(Channel::Opacity, pixels)]),
                    }),
                )]);
                (
                    crate::asset::render::PickSnapshot::from_scene(&project, &maps, false, 0)
                        .unwrap(),
                    weak,
                )
            };
            template.snapshot = Some(snapshot);
            let (release, gate) = mpsc::channel();
            let (started, waiting) = mpsc::channel();
            app.asset_ui.pick_worker = Some(
                super::super::paint_pick::PickWorker::spawn(move |request, cancel| {
                    started.send(()).unwrap();
                    gate.recv_timeout(Duration::from_secs(3))
                        .map_err(|_| "test gate timed out".to_string())?;
                    super::super::paint_pick::process_request(request, cancel)
                })
                .unwrap(),
            );
            let sample = PaintSample {
                position: egui::pos2(50., 60.),
                pressure: 0.5,
            };
            app.asset_ui
                .queue_mesh_actions(
                    &[
                        PaintAction::Begin(sample, InputOrigin::Native),
                        PaintAction::End,
                    ],
                    &template,
                )
                .unwrap();
            drop(template);
            app.drive_mesh_picks(&project).unwrap();
            waiting.recv_timeout(Duration::from_secs(3)).unwrap();
            let path =
                std::env::temp_dir().join(format!("tw-pen-replace-{}.obj", std::process::id()));
            std::fs::write(
                &path,
                b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            )
            .unwrap();
            app.import_asset_file(&path).unwrap();
            std::fs::remove_file(&path).unwrap();
            assert!(app.asset_ui.pick_job.is_none());
            assert!(
                app.asset_ui.pick_worker.as_ref().unwrap().busy(),
                "import must preserve the one retiring worker"
            );
            assert_eq!(app.asset_view_state()["input"]["retained_pick_bytes"], 1024);
            assert!(
                weak.upgrade().is_some(),
                "actual allocation guard must outlive canceled work"
            );
            let revision = app.session.revision;
            app.handle_agent("asset.layer.add",json!({"expected_revision":revision,"texture_set_id":1,"name":"Replacement Paint","operation":{"type":"paint"}}),&std::env::current_dir().unwrap()).unwrap();
            assert_eq!(
                app.selected,
                Some(2),
                "replacement deliberately reuses the old layer identity"
            );
            let project_path = std::env::temp_dir().join(format!(
                "tw-pen-open-{}-{legacy}.twproj",
                std::process::id()
            ));
            crate::asset::archive::save_new(&project_path, &app.session.document).unwrap();
            app.load_editor_file(project_path.clone(), true).unwrap();
            wait_native_commands(&mut app);
            std::fs::remove_file(&project_path).unwrap();
            assert!(
                app.asset_ui
                    .pick_worker
                    .as_ref()
                    .is_some_and(|worker| worker.busy()),
                "opening a project must preserve the retiring worker and its leases"
            );
            assert_eq!(app.asset_view_state()["input"]["retained_pick_bytes"], 1024);
            if legacy {
                let revision = app.session.revision;
                app.session
                    .edit(revision, |doc| {
                        *doc = crate::document::Document::default();
                        Ok(())
                    })
                    .unwrap();
            } else {
                app.asset_ui.mesh_view = false;
            }

            let before = app.session.document.clone();
            let revision = app.session.revision;
            release.send(()).unwrap();
            let ctx = egui::Context::default();
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            while app.asset_ui.pick_worker.as_ref().unwrap().busy() {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1400., 1000.),
                        )),
                        ..Default::default()
                    },
                    |ctx| app.ui(ctx),
                );
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(app.session.document, before);
            assert_eq!(app.session.revision, revision);
            assert!(
                weak.upgrade().is_none(),
                "owner retirement releases the actual opacity guard"
            );
        }
    }

    #[test]
    fn undoing_asset_import_to_tile_cancels_inflight_without_an_import_reset_hook() {
        let mut app = Workbench::demo().unwrap();
        let path = std::env::temp_dir().join(format!("tw-pen-undo-{}.obj", std::process::id()));
        std::fs::write(
            &path,
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        )
        .unwrap();
        app.import_asset_file(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let revision = app.session.revision;
        let root = std::env::current_dir().unwrap();
        app.handle_agent("asset.layer.add",json!({"expected_revision":revision,"texture_set_id":1,"name":"Paint","operation":{"type":"paint"}}),&root).unwrap();
        let project = (**app.session.document.asset.as_ref().unwrap()).clone();
        let mut template = pending();
        template.pixels.clear();
        template.released = false;
        template.revision = app.session.revision;
        template.source_revision = app.session.revision;
        template.tool = Some(
            app.session
                .brush_tool_snapshot(template.set, template.layer.unwrap())
                .unwrap(),
        );
        template.snapshot = Some(
            crate::asset::render::PickSnapshot::from_scene(
                &project,
                &crate::asset::runtime::MaterialMaps::new(),
                true,
                0,
            )
            .unwrap(),
        );
        let (release, gate) = mpsc::channel();
        let (started, waiting) = mpsc::channel();
        app.asset_ui.pick_worker = Some(
            super::super::paint_pick::PickWorker::spawn(move |request, cancel| {
                started.send(()).unwrap();
                gate.recv_timeout(Duration::from_secs(3))
                    .map_err(|_| "test gate timed out".to_string())?;
                super::super::paint_pick::process_request(request, cancel)
            })
            .unwrap(),
        );
        let sample = PaintSample {
            position: egui::pos2(50., 60.),
            pressure: 0.5,
        };
        app.asset_ui
            .queue_mesh_actions(
                &[
                    PaintAction::Begin(sample, InputOrigin::Native),
                    PaintAction::End,
                ],
                &template,
            )
            .unwrap();
        app.drive_mesh_picks(&project).unwrap();
        waiting.recv_timeout(Duration::from_secs(3)).unwrap();
        for _ in 0..2 {
            app.handle_agent(
                "history.undo",
                json!({"expected_revision":app.session.revision}),
                &root,
            )
            .unwrap();
        }
        assert!(app.session.document.asset.is_none());
        assert!(
            app.asset_ui.pick_job.is_some(),
            "this route bypasses import/open draft reset"
        );
        let before = app.session.document.clone();
        let revision = app.session.revision;
        release.send(()).unwrap();
        let ctx = egui::Context::default();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while app.asset_ui.pick_worker.as_ref().unwrap().busy() {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1400., 1000.),
                    )),
                    ..Default::default()
                },
                |ctx| app.ui(ctx),
            );
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(app.asset_ui.pick_job.is_none());
        assert_eq!(app.session.document, before);
        assert_eq!(app.session.revision, revision);
    }
    #[test]
    fn an_ineligible_new_begin_does_not_drop_prior_own_revision_advanced_input() {
        for open in [true, false] {
            let (mut app, project, mut template) = queued_fixture();
            template.snapshot = Some(
                crate::asset::render::PickSnapshot::from_scene(
                    &project,
                    &crate::asset::runtime::MaterialMaps::new(),
                    true,
                    0,
                )
                .unwrap(),
            );
            app.asset_ui
                .queue_mesh_actions(
                    &[
                        PaintAction::Begin(screen(10., 0.2), InputOrigin::Native),
                        PaintAction::End,
                        PaintAction::Begin(screen(50., 0.3), InputOrigin::Native),
                    ],
                    &template,
                )
                .unwrap();
            if !open {
                app.asset_ui
                    .queue_mesh_actions(&[PaintAction::End], &template)
                    .unwrap();
            }
            app.drain_mesh_gestures(
                &project,
                |pending| pending.pixels[0].pressure == 0.2,
                queued_hit,
            )
            .unwrap();
            assert_eq!(app.session.revision, 1);
            let mut actions = if open {
                vec![PaintAction::Sample(screen(60., 0.4)), PaintAction::End]
            } else {
                vec![]
            };
            actions.extend([
                PaintAction::Begin(screen(80., 0.8), InputOrigin::Native),
                PaintAction::Sample(screen(90., 0.9)),
                PaintAction::End,
            ]);
            assert!(app.asset_ui.filter_mesh_begins(&mut actions, false));
            assert!(
                if open {
                    app.asset_ui.pending_pick.is_some()
                } else {
                    app.asset_ui.completed_picks.len() == 1
                },
                "reject only the new ineligible gesture"
            );
            app.asset_ui
                .queue_mesh_actions(&actions, &template)
                .unwrap();
            app.drain_mesh_gestures(&project, |_| true, queued_hit)
                .unwrap();
            assert_eq!(app.session.revision, 2);
            let MaterialOperation::Paint { strokes, .. } = &app
                .session
                .document
                .asset
                .as_ref()
                .unwrap()
                .layer(1, 2)
                .unwrap()
                .operation
            else {
                panic!()
            };
            assert_eq!(strokes.len(), 2);
            assert_eq!(strokes[1].path.surface_points().unwrap()[0].pressure, 0.3);
            assert_eq!(
                strokes[1].path.surface_points().unwrap().len(),
                if open { 2 } else { 1 }
            );
        }
    }
    #[test]
    fn waiting_packets_reject_a_different_scene_at_the_same_revision() {
        let (mut app, project, mut template) = queued_fixture();
        template.source_scene = 7;
        app.asset_ui
            .queue_mesh_actions(
                &[
                    PaintAction::Begin(screen(50., 0.5), InputOrigin::Native),
                    PaintAction::End,
                ],
                &template,
            )
            .unwrap();
        let later = crate::asset::render::PickSnapshot::from_scene(
            &project,
            &crate::asset::runtime::MaterialMaps::new(),
            true,
            8,
        )
        .unwrap();
        assert!(
            app.asset_ui
                .bind_pick_snapshot(later, app.session.revision, 128 * 1024 * 1024)
                .is_err()
        );
        assert!(app.asset_ui.completed_picks[0].snapshot.is_none());
        let original = crate::asset::render::PickSnapshot::from_scene(
            &project,
            &crate::asset::runtime::MaterialMaps::new(),
            true,
            7,
        )
        .unwrap();
        app.asset_ui
            .bind_pick_snapshot(original.clone(), app.session.revision, 128 * 1024 * 1024)
            .unwrap();
        let later = crate::asset::render::PickSnapshot::from_scene(
            &project,
            &crate::asset::runtime::MaterialMaps::new(),
            true,
            8,
        )
        .unwrap();
        app.asset_ui
            .bind_pick_snapshot(later, app.session.revision, 128 * 1024 * 1024)
            .unwrap();
        assert!(
            Arc::ptr_eq(
                app.asset_ui.completed_picks[0].snapshot.as_ref().unwrap(),
                &original
            ),
            "already pinned original snapshots stay authoritative"
        );
    }
    #[test]
    fn asynchronous_mesh_results_commit_only_when_polled_and_external_edits_discard_them() {
        let (mut app, project, mut template) = queued_fixture();
        template.snapshot = Some(
            crate::asset::render::PickSnapshot::from_scene(
                &project,
                &crate::asset::runtime::MaterialMaps::new(),
                true,
                0,
            )
            .unwrap(),
        );
        for pressure in [0.2, 0.8] {
            let sample = PaintSample {
                position: egui::pos2(50., 60.),
                pressure,
            };
            app.asset_ui
                .queue_mesh_actions(
                    &[
                        PaintAction::Begin(sample, InputOrigin::Native),
                        PaintAction::End,
                    ],
                    &template,
                )
                .unwrap();
        }
        app.drive_mesh_picks(&project).unwrap();
        assert!(
            app.asset_ui.pick_job.is_some(),
            "completed samples must run off the owner thread"
        );
        assert_eq!(
            app.session.revision, 0,
            "submitting work cannot author a stroke"
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while app.session.revision < 2 {
            app.drive_mesh_picks(&project).unwrap();
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        let MaterialOperation::Paint { strokes, .. } = &app
            .session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 2)
            .unwrap()
            .operation
        else {
            panic!()
        };
        assert_eq!(strokes.len(), 2);
        assert_eq!(strokes[0].path.surface_points().unwrap()[0].pressure, 0.2);
        assert_eq!(strokes[1].path.surface_points().unwrap()[0].pressure, 0.8);
        let (mut app, project, mut template) = queued_fixture();
        template.snapshot = Some(
            crate::asset::render::PickSnapshot::from_scene(
                &project,
                &crate::asset::runtime::MaterialMaps::new(),
                true,
                0,
            )
            .unwrap(),
        );
        let sample = PaintSample {
            position: egui::pos2(50., 60.),
            pressure: 0.5,
        };
        app.asset_ui
            .queue_mesh_actions(
                &[
                    PaintAction::Begin(sample, InputOrigin::Native),
                    PaintAction::End,
                ],
                &template,
            )
            .unwrap();
        app.drive_mesh_picks(&project).unwrap();
        app.session
            .edit(0, |doc| {
                doc.name = "outside edit".into();
                Ok(())
            })
            .unwrap();
        let before = app.session.document.clone();
        assert!(app.drive_mesh_picks(&project).is_err());
        assert!(app.asset_ui.pick_job.is_none());
        assert_eq!(app.session.revision, 1);
        assert_eq!(app.session.document, before);
    }
    #[test]
    fn foreground_area_blocks_contact_and_mouse_samples_before_authored_commit() {
        for injected in [false, true] {
            for contact in [true, false] {
                let (mut app, project, _) = queued_fixture();
                app.asset_ui.mesh_view = false;
                app.preferences.open = true;

                let ctx = egui::Context::default();
                let frame = |app: &mut Workbench, events: Vec<egui::Event>| {
                    let mut raw = egui::RawInput {
                        focused: !injected,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(400., 300.),
                        )),
                        ..Default::default()
                    };
                    if injected {
                        send_egui_events(app, &events);
                    } else {
                        raw.events = events;
                    }
                    eframe::App::raw_input_hook(app, &ctx, &mut raw);
                    let _ = ctx.run(raw, |ctx| {
                        egui::CentralPanel::default()
                            .show(ctx, |ui| app.asset_uv_canvas(ui, &project, 1));
                        egui::Area::new(egui::Id::new("paint-foreground-test"))
                            .order(egui::Order::Foreground)
                            .fixed_pos(egui::pos2(200., 0.))
                            .movable(false)
                            .show(ctx, |ui| {
                                ui.allocate_exact_size(
                                    egui::vec2(180., 200.),
                                    egui::Sense::click_and_drag(),
                                );
                            });
                    });
                };
                for _ in 0..3 {
                    frame(&mut app, vec![]);
                }
                let event = |phase, pos| egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(7),
                    phase,
                    pos,
                    force: Some(0.5),
                };
                let button = |pos, pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                };
                let start = egui::pos2(100., 40.);
                let covered = egui::pos2(220., 40.);
                frame(
                    &mut app,
                    if contact {
                        vec![event(egui::TouchPhase::Start, start)]
                    } else {
                        vec![egui::Event::PointerMoved(start), button(start, true)]
                    },
                );
                assert!(
                    app.asset_ui.active.is_some(),
                    "uncovered canvas owns its intentional begin: contact={contact}, layer={:?}, canvas={:?}",
                    ctx.layer_id_at(start),
                    app.workspace.regions["asset-uv-canvas"]
                );
                let before = app.session.document.clone();
                let revision = app.session.revision;
                frame(
                    &mut app,
                    if contact {
                        vec![
                            event(egui::TouchPhase::Move, covered),
                            event(egui::TouchPhase::End, covered),
                        ]
                    } else {
                        vec![egui::Event::PointerMoved(covered), button(covered, false)]
                    },
                );
                assert!(app.asset_ui.active.is_none());
                assert_eq!(app.session.document, before);
                assert_eq!(app.session.revision, revision);
                frame(
                    &mut app,
                    if contact {
                        vec![
                            event(egui::TouchPhase::Start, start),
                            event(egui::TouchPhase::End, start),
                        ]
                    } else {
                        vec![button(start, true), button(start, false)]
                    },
                );
                assert_eq!(
                    app.session.revision,
                    revision + 1,
                    "fresh uncovered gesture must recover: injected={injected}"
                );
                app.session.undo(app.session.revision).unwrap();
                assert_eq!(app.session.document, before);
            }
        }
    }
    fn density_frame(
        app: &mut Workbench,
        ctx: &egui::Context,
        template: &PendingPick,
        density: f32,
        events: &[egui::Event],
    ) {
        send_egui_events(app, events);
        let mut raw = egui::RawInput {
            focused: false,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(300., 200.),
            )),
            ..Default::default()
        };
        raw.viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(density);
        eframe::App::raw_input_hook(app, ctx, &mut raw);
        let _ = ctx.run(raw, |ctx| {
            assert_eq!(ctx.pixels_per_point(), density);
            egui::CentralPanel::default().show(ctx, |ui| {
                let actions = app.asset_paint_actions(ui, template.rect, true);
                app.asset_ui.queue_mesh_actions(&actions, template).unwrap();
            });
        });
    }

    #[test]
    fn density_change_consumes_same_frame_contact_end_or_cancel_for_each_origin() {
        fn frame(
            app: &mut Workbench,
            ctx: &egui::Context,
            origin: InputOrigin,
            density: f32,
            events: Vec<egui::Event>,
        ) -> Vec<PaintAction> {
            let mut raw = egui::RawInput {
                focused: origin == InputOrigin::Native,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(300., 200.),
                )),
                ..Default::default()
            };
            raw.viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(density);
            if origin == InputOrigin::Native {
                raw.events = events;
            } else {
                send_egui_events(app, &events);
            }
            eframe::App::raw_input_hook(app, ctx, &mut raw);
            let mut actions = Vec::new();
            let _ = ctx.run(raw, |ctx| {
                assert_eq!(ctx.pixels_per_point(), density);
                egui::CentralPanel::default().show(ctx, |ui| {
                    actions = app.asset_paint_actions(
                        ui,
                        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100., 100.)),
                        true,
                    );
                });
            });
            actions
        }
        for origin in [InputOrigin::Native, InputOrigin::Injected] {
            for ending in [egui::TouchPhase::End, egui::TouchPhase::Cancel] {
                let (mut app, _, _) = queued_fixture();
                let ctx = egui::Context::default();
                let event = |id, phase, pressure| egui::Event::Touch {
                    device_id: egui::TouchDeviceId(7),
                    id: egui::TouchId(id),
                    phase,
                    pos: egui::pos2(50., 60.),
                    force: Some(pressure),
                };
                let before = app.session.document.clone();
                let revision = app.session.revision;
                let history = app.session.history.counts();
                let begin = frame(
                    &mut app,
                    &ctx,
                    origin,
                    1.,
                    vec![event(1, egui::TouchPhase::Start, 0.2)],
                );
                assert!(
                    matches!(begin.as_slice(), [PaintAction::Begin(_, captured)] if *captured == origin)
                );
                let cancelled = frame(
                    &mut app,
                    &ctx,
                    origin,
                    2.,
                    vec![event(1, egui::TouchPhase::Move, 0.9), event(1, ending, 0.8)],
                );
                assert_eq!(cancelled, vec![PaintAction::Cancel]);
                let fresh = frame(
                    &mut app,
                    &ctx,
                    origin,
                    2.,
                    vec![event(2, egui::TouchPhase::Start, 0.6)],
                );
                assert!(
                    matches!(fresh.as_slice(), [PaintAction::Begin(sample, captured)] if *captured == origin && sample.pressure == 0.6),
                    "Fresh {origin:?} contact must recover after DPI + {ending:?} in the same frame, got {fresh:?}"
                );
                assert_eq!(app.session.document, before);
                assert_eq!(app.session.revision, revision);
                assert_eq!(app.session.history.counts(), history);
            }
        }
    }

    #[test]
    fn density_only_change_cancels_open_fifo_and_held_pick_until_retirement_then_recovers() {
        for sizing in [
            None,
            Some(BrushSizing::Object),
            Some(BrushSizing::Viewport),
            Some(BrushSizing::Texture),
        ] {
            density_retirement_case(sizing);
        }
    }

    fn density_retirement_case(sizing: Option<BrushSizing>) {
        let (mut app, project, mut template) = queued_fixture();
        if let Some(sizing) = sizing {
            let tool = app.session.brush_tool_snapshot(1, 2).unwrap();
            template.tool = Some(
                app.session
                    .change_brush_footprint(
                        tool.binding,
                        tool.tool_generation,
                        BrushFootprint::Mesh {
                            alignment: BrushAlignmentMode::CameraPlane,
                            sizing,
                        },
                    )
                    .unwrap(),
            );
        }
        let opacity = Arc::new(crate::pixels::Pixels::new(8, 8, 4, vec![1.; 256]).unwrap());
        let weak = Arc::downgrade(&opacity);
        let maps = BTreeMap::from([(
            1,
            Arc::new(EvaluatedSet {
                texture_set_id: 1,
                resolution: [8, 8],
                maps: BTreeMap::from([(Channel::Opacity, opacity)]),
            }),
        )]);
        template.snapshot = Some(
            crate::asset::render::PickSnapshot::from_scene(&project, &maps, false, 0).unwrap(),
        );
        drop(maps);
        let (release, gate) = mpsc::channel();
        let (started, waiting) = mpsc::channel();
        let mut first = true;
        app.asset_ui.pick_worker = Some(
            super::super::paint_pick::PickWorker::spawn(move |request, cancel| {
                if first {
                    first = false;
                    started.send(()).unwrap();
                    gate.recv_timeout(Duration::from_secs(5))
                        .map_err(|_| "DPI test gate timed out".to_string())?;
                }
                super::super::paint_pick::process_request(request, cancel)
            })
            .unwrap(),
        );
        let ctx = egui::Context::default();
        let button = |pressed| egui::Event::PointerButton {
            pos: egui::pos2(50., 60.),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        density_frame(
            &mut app,
            &ctx,
            &template,
            1.,
            &[button(true), button(false)],
        );
        app.drive_mesh_picks(&project).unwrap();
        waiting.recv_timeout(Duration::from_secs(3)).unwrap();
        density_frame(
            &mut app,
            &ctx,
            &template,
            1.,
            &[button(true), button(false), button(true)],
        );
        assert_eq!(app.asset_ui.completed_picks.len(), 1);
        assert!(app.asset_ui.pending_pick.is_some());
        let before = app.session.document.clone();
        let revision = app.session.revision;
        let history = app.session.history.counts();
        // Only pixel density changes. The same logical rectangle, camera and
        // template pass through the normal consumed raw-input path.
        density_frame(&mut app, &ctx, &template, 2., &[]);
        assert!(
            app.asset_ui.pending_pick.is_none(),
            "DPI must cancel the open gesture"
        );
        assert!(
            app.asset_ui.completed_picks.is_empty(),
            "DPI must cancel the FIFO"
        );
        assert!(
            app.asset_ui.pick_job.is_none(),
            "DPI must invalidate held delivery"
        );
        template.snapshot = None;
        assert!(
            weak.upgrade().is_some(),
            "worker retains actual opacity storage"
        );
        assert_eq!(app.asset_view_state()["input"]["retained_pick_bytes"], 1024);
        density_frame(&mut app, &ctx, &template, 2., &[button(false)]);
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while app.asset_ui.pick_worker.as_ref().unwrap().busy() {
            app.drive_mesh_picks(&project).unwrap();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(weak.upgrade().is_none());
        assert_eq!(app.session.document, before);
        assert_eq!(app.session.revision, revision);
        assert_eq!(app.session.history.counts(), history);
        template.snapshot = Some(
            crate::asset::render::PickSnapshot::from_scene(&project, &BTreeMap::new(), true, 0)
                .unwrap(),
        );
        template.pixels_per_point = 2.;
        density_frame(
            &mut app,
            &ctx,
            &template,
            2.,
            &[button(true), button(false)],
        );
        while !app.asset_ui.completed_picks.is_empty()
            || app.asset_ui.pick_worker.as_ref().unwrap().busy()
        {
            app.drive_mesh_picks(&project).unwrap();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(
            app.session.revision,
            revision + 1,
            "fresh gesture commits once"
        );
        assert_eq!(app.session.history.counts().0, history.0 + 1);
    }

    #[test]
    fn material_and_channel_controls_preserve_authored_material() {
        let (mut app, _, _) = queued_fixture();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        assert_eq!(app.asset_ui.view.as_ref().unwrap().mode, ViewMode::Lit);
        let document = app.session.document.clone();
        let revision = app.session.revision;
        let history = app.session.history.counts();
        for channel in [Channel::BaseColor, Channel::Roughness, Channel::Normal] {
            app.asset_ui.channel = channel;
            for (control, expected) in [
                ("asset-view-channel", ViewMode::Channel(channel)),
                ("asset-view-material", ViewMode::Lit),
            ] {
                let pos = app.workspace.regions[control].center();
                for pressed in [true, false] {
                    send_egui_events(
                        &mut app,
                        &[
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: Default::default(),
                            },
                        ],
                    );
                    unfocused_frame(&mut app, &ctx, vec![]);
                }
                assert_eq!(app.asset_ui.view.as_ref().unwrap().mode, expected);
                assert_eq!(app.session.document, document);
                assert_eq!(app.session.revision, revision);
                assert_eq!(app.session.history.counts(), history);
            }
        }
    }

    #[test]
    fn native_layer_cancel_ignores_stale_specific_request_markers() {
        for (image, selection, control) in [
            (Some("retired"), None, "asset-layer-cancel"),
            (None, Some("retired"), "asset-layer-cancel"),
            (Some("retired"), Some("retired"), "asset-layer-cancel"),
            (Some("current"), Some("retired"), "asset-resource-cancel"),
            (
                Some("retired"),
                Some("current"),
                "asset-selection-cancel-preparation",
            ),
        ] {
            let (mut app, _, _) = queued_fixture();
            let document = app.session.document.clone();
            let revision = app.session.revision;
            let history = app.session.history.counts();
            let mut hold = app.session.acceptance_stabilized_gate.arm();
            app.defer_native_asset_command(
                "asset.layer.update",
                json!({"texture_set_id":1,"layer_id":2,"name":"Must remain cancelled"}),
                std::env::current_dir().unwrap(),
            )
            .unwrap();
            hold.wait_entered(Duration::from_secs(5)).unwrap();
            let current = format!("native-layer-{}", app.asset_ui.next_command_id);
            let resolve = |marker: Option<&str>| {
                marker.map(|value| {
                    if value == "current" {
                        current.as_str()
                    } else {
                        "retired-layer-request"
                    }
                })
            };
            app.asset_ui.resources = resources::ResourceDraft::pending_fixture(resolve(image));
            app.asset_ui.screen_selection =
                selection::ScreenDraft::pending_fixture(resolve(selection));
            let ctx = egui::Context::default();
            for frame in 0..3 {
                let mut input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(500., 800.),
                    )),
                    ..Default::default()
                };
                if frame == 2 {
                    let pos = app.workspace.regions.get(control)
                        .unwrap_or_else(|| panic!("Wrong cancel owner for image={image:?}, selection={selection:?}; missing {control}"))
                        .center();
                    for other in [
                        "asset-layer-cancel",
                        "asset-resource-cancel",
                        "asset-selection-cancel-preparation",
                    ] {
                        if other != control {
                            assert!(
                                !app.workspace.regions.contains_key(other),
                                "Unrelated cancel control {other}"
                            );
                        }
                    }
                    input.events = vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: Default::default(),
                        },
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: false,
                            modifiers: Default::default(),
                        },
                    ];
                }
                let _ = ctx.run(input, |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| app.native_layer_pending_controls(ui));
                });
            }
            assert!(
                app.workspace.notice.contains("cancellation requested"),
                "{}",
                app.workspace.notice
            );
            assert!(app.asset_ui.pending_command.is_some());
            assert_eq!(app.session.document, document);
            hold.release();
            wait_native_commands(&mut app);
            assert_eq!(app.session.document, document);
            assert_eq!(app.session.revision, revision);
            assert_eq!(app.session.history.counts(), history);
        }
    }

    #[test]
    fn native_layer_cancel_keeps_pending_owner_until_retirement_and_retries() {
        let (mut app, project, _) = queued_fixture();
        let document = app.session.document.clone();
        let revision = app.session.revision;
        let history = app.session.history.counts();
        let mut hold = app.session.acceptance_stabilized_gate.arm();
        app.defer_native_asset_command(
            "asset.layer.update",
            json!({"texture_set_id":1,"layer_id":2,"name":"Cancelled change"}),
            std::env::current_dir().unwrap(),
        )
        .unwrap();
        hold.wait_entered(Duration::from_secs(5)).unwrap();
        let ctx = egui::Context::default();
        for frame in 0..3 {
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(500., 800.),
                )),
                ..Default::default()
            };
            if frame == 2 {
                let pos = app
                    .workspace
                    .regions
                    .get("asset-layer-cancel")
                    .expect("Pending native layer changes need a cancel control")
                    .center();
                input.events = vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ];
            }
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .show(ctx, |ui| app.asset_layer_properties(ui, &project, 1));
            });
        }
        assert!(
            app.workspace.notice.contains("cancellation requested"),
            "{}",
            app.workspace.notice
        );
        assert!(app.asset_ui.pending_command.is_some());
        assert_eq!(app.session.document, document);
        hold.release();
        wait_native_commands(&mut app);
        assert_eq!(app.session.document, document);
        assert_eq!(app.session.revision, revision);
        assert_eq!(app.session.history.counts(), history);
        app.defer_native_asset_command(
            "asset.layer.update",
            json!({"texture_set_id":1,"layer_id":2,"name":"Recovered change"}),
            std::env::current_dir().unwrap(),
        )
        .unwrap();
        wait_native_commands(&mut app);
        assert_eq!(
            app.session
                .document
                .asset
                .as_ref()
                .unwrap()
                .layer(1, 2)
                .unwrap()
                .name,
            "Recovered change"
        );
        assert_eq!(app.session.revision, revision + 1);
        assert_eq!(app.session.history.counts(), (history.0 + 1, 0));
    }

    fn queued_fixture() -> (Workbench, crate::asset::AssetProject, PendingPick) {
        let mesh = crate::asset::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "queue",
        )
        .unwrap();
        let mut project = crate::asset::AssetProject::new(mesh, [64, 32]).unwrap();
        project.texture_sets[0]
            .layers
            .push(crate::asset::MaterialLayer::new(
                2,
                "Paint",
                MaterialOperation::Paint {
                    base: None,
                    strokes: vec![],
                },
            ));
        let mut app = Workbench::demo().unwrap();
        let mut document = app.session.document.clone();
        document.set_asset(project.clone()).unwrap();
        app.session = crate::session::EditorSession::new(document);
        app.selected = Some(2);
        let mut template = pending();
        template.revision = app.session.revision;
        template.source_revision = app.session.revision;
        app.asset_ui.set = Some(1);
        template.tool = Some(app.session.brush_tool_snapshot(1, 2).unwrap());
        template.pixels.clear();
        template.released = false;
        (app, project, template)
    }
    fn unfocused_frame(app: &mut Workbench, ctx: &egui::Context, native: Vec<egui::Event>) {
        let mut raw = egui::RawInput {
            focused: false,
            events: native,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400., 1000.),
            )),
            ..Default::default()
        };
        eframe::App::raw_input_hook(app, ctx, &mut raw);
        let _ = ctx.run(raw, |ctx| app.ui(ctx));
        assert!(!ctx.input(|input| input.focused));
    }
    fn background_uv_stroke(contact: bool, mixed: bool) {
        let (mut app, _, _) = queued_fixture();
        app.asset_ui.mesh_view = false;
        let root = std::env::current_dir().unwrap();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        let rect = app.workspace.regions["asset-uv-canvas"];
        let before = app.session.document.clone();
        let revision = app.session.revision;
        let history = app.session.history.counts();
        for (index, x) in [0.2, 0.5, 0.8].into_iter().enumerate() {
            let pos = egui::pos2(rect.left() + rect.width() * x, rect.center().y);
            let event = if contact {
                json!({"type":"contact","device_id":1,"id":7,
                    "phase":(["start","move","end"][index]),
                    "x":pos.x,"y":pos.y,"force":([0.2,0.8,0.2][index])})
            } else if index == 1 {
                json!({"type":"move","x":pos.x,"y":pos.y})
            } else {
                json!({"type":"button","button":"primary","pressed":index==0,
                    "x":pos.x,"y":pos.y})
            };
            app.handle_agent(
                "input.send",
                json!({"expected_revision":app.session.revision,
                "events":[event]}),
                &root,
            )
            .unwrap();
            let native = if mixed {
                vec![
                    egui::Event::Touch {
                        device_id: egui::TouchDeviceId(1),
                        id: egui::TouchId(7),
                        phase: [
                            egui::TouchPhase::Start,
                            egui::TouchPhase::Move,
                            egui::TouchPhase::End,
                        ][index],
                        pos,
                        force: Some(1.),
                    },
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: index != 2,
                        modifiers: Default::default(),
                    },
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerGone,
                    egui::Event::WindowFocused(false),
                ]
            } else {
                vec![]
            };
            unfocused_frame(&mut app, &ctx, native);
            unfocused_frame(&mut app, &ctx, vec![]);
            if index != 2 {
                assert_eq!(app.session.document, before);
                assert_eq!(app.session.revision, revision);
            }
        }
        assert_eq!(
            app.session.revision,
            revision + 1,
            "explicit background gesture must commit once: contact={contact}, mixed={mixed}"
        );
        assert_eq!(app.session.history.counts(), (history.0 + 1, 0));
        let strokes = app
            .handle_agent(
                "paint.strokes",
                json!({"texture_set_id":1,"layer_id":2}),
                &root,
            )
            .unwrap();
        assert_eq!(strokes["total"], 1);
        let points: Vec<[f32; 3]> =
            serde_json::from_value(strokes["strokes"][0]["path"]["points"].clone()).unwrap();
        assert_eq!(points.len(), 3);
        for (index, point) in points.iter().enumerate() {
            assert!((point[0] - [0.2, 0.5, 0.8][index]).abs() < 1e-5);
            assert!((point[1] - 0.5).abs() < 1e-5);
            assert!((point[2] - if contact { [0.2, 0.8, 0.2][index] } else { 1. }).abs() < 1e-6);
        }
        let painted = app.session.document.clone();
        app.session.undo(app.session.revision).unwrap();
        assert_eq!(app.session.document, before);
        app.session.redo(app.session.revision).unwrap();
        assert_eq!(app.session.document, painted);
    }
    #[test]
    fn live_link_uv_preview_tracks_held_contact_then_cancels_without_history() {
        let (mut app, project, _) = queued_fixture();
        app.asset_ui.mesh_view = false;
        let ctx = egui::Context::default();
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        let rect = app.workspace.regions["asset-uv-canvas"];
        let mut previous = 0;
        let mut gesture = 0;
        let history = app.session.history.counts();
        for (phase, x, count) in [("start", 0.3, 1), ("move", 0.6, 2), ("cancel", 0.6, 0)] {
            let event = json!({"type":"contact","device_id":3,"id":4,"phase":phase,
                "x":rect.left()+x*rect.width(),"y":rect.center().y,"force":0.6});
            app.handle_agent("input.send", json!({"expected_revision":0,"events":[event]}), Path::new(".")).unwrap();
            unfocused_frame(&mut app, &ctx, vec![]);
            if count == 0 {
                assert_eq!(app.live_gesture_id(), 0);
                assert!(app.live_paint().is_none());
            } else {
                assert_ne!(app.live_gesture_key(), previous);
                previous = app.live_gesture_key();
                if count == 1 { gesture = app.live_gesture_id(); }
                assert_ne!(gesture, 0);
                assert_eq!(app.live_gesture_id(), gesture);
                let mut candidate = project.clone();
                app.live_paint().unwrap().apply(&mut candidate, &|| false).unwrap();
                let MaterialOperation::Paint {strokes, ..} = &candidate.layer(1, 2).unwrap().operation else { panic!() };
                let StrokePath::Uv {points} = &strokes[0].path else { panic!() };
                assert_eq!(points.len(), count);
                assert!((points.last().unwrap()[0] - x).abs() < 1e-5);
            }
            assert_eq!(app.session.revision, 0);
            assert_eq!(app.session.history.counts(), history);
            assert_eq!(*app.session.document.asset.as_ref().unwrap().as_ref(), project);
        }
    }

    #[test]
    fn live_link_surface_preview_matches_committed_surface_sample_and_footprint() {
        let (mut app, project, mut template) = queued_fixture();
        template.snapshot = Some(crate::asset::render::PickSnapshot::from_scene(
            &project, &BTreeMap::new(), true, 0).unwrap());
        let sample = PaintSample {position: egui::pos2(50., 60.), pressure: 0.7};
        app.asset_ui.queue_mesh_actions(&[PaintAction::Begin(sample, InputOrigin::Native)], &template).unwrap();
        let mut candidate = project.clone();
        app.live_paint().unwrap().apply(&mut candidate, &|| false).unwrap();
        assert_ne!(candidate, project);
        assert_eq!(app.session.revision, 0);
        app.asset_ui.queue_mesh_actions(&[PaintAction::End], &template).unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while app.session.revision == 0 {
            app.drive_mesh_picks(&project).unwrap();
            assert!(std::time::Instant::now() < until);
            std::thread::yield_now();
        }
        assert_eq!(*app.session.document.asset.as_ref().unwrap().as_ref(), candidate);
        assert!(app.live_paint().is_none());
    }

    #[test]
    fn unfocused_injected_legacy_mouse_commits_one_guarded_uv_stroke() {
        background_uv_stroke(false, false);
    }
    #[test]
    fn unfocused_injected_contact_keeps_ordered_pressure_and_history() {
        background_uv_stroke(true, false);
    }
    #[test]
    fn unfocused_mixed_raw_frame_never_promotes_matching_physical_input() {
        background_uv_stroke(false, true);
        background_uv_stroke(true, true);
    }
    #[test]
    fn unfocused_injected_binding_changes_reject_then_fresh_gesture_recovers() {
        for reason in ["target", "mode", "mask", "rect", "revision"] {
            let (mut app, _, _) = queued_fixture();
            let root = std::env::current_dir().unwrap();
            app.handle_agent(
                "asset.layer.add",
                json!({"expected_revision":app.session.revision,
                "texture_set_id":1,"name":"Other Paint","operation":{"type":"paint"}}),
                &root,
            )
            .unwrap();
            app.selected = Some(2);
            app.asset_ui.mesh_view = false;
            let ctx = egui::Context::default();
            let frame = |app: &mut Workbench, width| {
                let mut raw = egui::RawInput {
                    focused: false,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 1000.),
                    )),
                    ..Default::default()
                };
                eframe::App::raw_input_hook(app, &ctx, &mut raw);
                let _ = ctx.run(raw, |ctx| app.ui(ctx));
            };
            for _ in 0..3 {
                frame(&mut app, 1400.);
            }
            let start = app.workspace.regions["asset-uv-canvas"].center();
            let contact = |id, phase, pos: egui::Pos2| egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: egui::TouchId(id),
                phase,
                pos,
                force: Some(0.4),
            };
            send_egui_events(&mut app, &[contact(7, egui::TouchPhase::Start, start)]);
            frame(&mut app, 1400.);
            assert!(
                app.asset_ui.active.is_some(),
                "positive unfocused begin is required: {reason}"
            );
            let old_rect = app.workspace.regions["asset-uv-canvas"];
            let width = if reason == "rect" { 1600. } else { 1400. };
            match reason {
                "target" => app.selected = Some(3),
                "mode" => app.asset_ui.mode = PaintMode::Erase,
                "mask" => app.asset_ui.paint_mask = true,
                "revision" => {
                    app.handle_agent(
                        "asset.layer.update",
                        json!({"expected_revision":app.session.revision,
                    "texture_set_id":1,"layer_id":2,"name":"External edit"}),
                        &root,
                    )
                    .unwrap();
                }
                _ => {}
            }
            let before = app.session.document.clone();
            let revision = app.session.revision;
            let history = app.session.history.counts();
            send_egui_events(&mut app, &[contact(7, egui::TouchPhase::End, start)]);
            frame(&mut app, width);
            if reason == "rect" {
                assert_ne!(app.workspace.regions["asset-uv-canvas"], old_rect);
            }
            assert!(
                app.asset_ui.active.is_none(),
                "invalid binding must discard capture: {reason}"
            );
            assert_eq!(app.session.document, before, "{reason}");
            assert_eq!(app.session.revision, revision, "{reason}");
            assert_eq!(app.session.history.counts(), history, "{reason}");
            app.selected = Some(2);
            app.asset_ui.mode = PaintMode::Paint;
            app.asset_ui.paint_mask = false;
            frame(&mut app, 1400.);
            let pos = app.workspace.regions["asset-uv-canvas"].center();
            send_egui_events(
                &mut app,
                &[
                    contact(8, egui::TouchPhase::Start, pos),
                    contact(8, egui::TouchPhase::End, pos),
                ],
            );
            frame(&mut app, 1400.);
            assert_eq!(
                app.session.revision,
                revision + 1,
                "fresh binding recovers: {reason}"
            );
            assert_eq!(app.session.history.counts(), (history.0 + 1, 0));
            app.session.undo(app.session.revision).unwrap();
            assert_eq!(
                app.session.document, before,
                "fresh gesture has exact undo: {reason}"
            );
        }
    }
    fn capture_surface_injection(
        app: &mut Workbench,
        ctx: &egui::Context,
        events: Vec<Value>,
    ) -> egui::RawInput {
        app.handle_agent(
            "input.send",
            json!({"expected_revision":app.session.revision,"events":events}),
            &std::env::current_dir().unwrap(),
        )
        .unwrap();
        let mut raw = egui::RawInput {
            focused: false,
            ..Default::default()
        };
        eframe::App::raw_input_hook(app, ctx, &mut raw);
        raw
    }
    fn consume_surface_injection(app: &mut Workbench, template: &PendingPick) {
        let (events, overflow) = app
            .workspace
            .paint_frame
            .as_mut()
            .unwrap()
            .take(egui::ViewportId::ROOT);
        let actions = app.asset_ui.input.tagged_frame(
            egui::ViewportId::ROOT,
            &events,
            overflow,
            false,
            template.rect,
            true,
        );
        app.asset_ui.queue_mesh_actions(&actions, template).unwrap();
    }
    #[test]
    fn unfocused_deferred_injection_keeps_active_continuation_over_own_commit() {
        let (mut app, project, mut template) = queued_fixture();
        template.snapshot = Some(
            crate::asset::render::PickSnapshot::from_scene(
                &project,
                &crate::asset::runtime::MaterialMaps::new(),
                true,
                0,
            )
            .unwrap(),
        );
        let (release, gate) = mpsc::channel();
        let (started, waiting) = mpsc::channel();
        let mut first = true;
        app.asset_ui.pick_worker = Some(
            super::super::paint_pick::PickWorker::spawn(move |request, _| {
                if first {
                    first = false;
                    started.send(()).unwrap();
                    gate.recv_timeout(Duration::from_secs(3)).unwrap();
                }
                super::super::paint_pick::map_samples(
                    &request.pixels,
                    0,
                    false,
                    |pixel| queued_hit(&pending(), pixel),
                    || false,
                )
            })
            .unwrap(),
        );
        let contact = |id, phase, x, force| json!({"type":"contact","device_id":1,"id":id,"phase":phase,"x":x,"y":20,"force":force});
        let ctx = egui::Context::default();
        capture_surface_injection(
            &mut app,
            &ctx,
            vec![
                contact(7, "start", 10, 0.2),
                contact(7, "end", 20, 0.4),
                contact(8, "start", 50, 0.3),
            ],
        );
        consume_surface_injection(&mut app, &template);
        app.drive_mesh_picks(&project).unwrap();
        waiting.recv_timeout(Duration::from_secs(3)).unwrap();
        let before = app.session.document.clone();
        unfocused_frame(
            &mut app,
            &ctx,
            vec![egui::Event::PointerGone, egui::Event::WindowFocused(false)],
        );
        assert_eq!(app.session.document, before);
        assert_eq!(
            app.asset_ui.pending_pick.as_ref().unwrap().origin,
            InputOrigin::Injected
        );
        assert!(app.asset_ui.pick_job.is_some());
        capture_surface_injection(
            &mut app,
            &ctx,
            vec![contact(8, "move", 60, 0.6), contact(8, "end", 70, 0.8)],
        );
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while app.session.revision == 0 {
            app.drive_mesh_picks(&project).unwrap();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(app.session.revision, 1);
        assert_eq!(app.workspace.pending_frame_revision, Some(1));
        consume_surface_injection(&mut app, &template);
        while app.session.revision < 2 {
            app.drive_mesh_picks(&project).unwrap();
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(app.session.history.counts(), (2, 0));
        let MaterialOperation::Paint { strokes, .. } = &app
            .session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 2)
            .unwrap()
            .operation
        else {
            panic!()
        };
        assert_eq!(strokes.len(), 2);
        assert_eq!(
            strokes[0]
                .path
                .surface_points()
                .unwrap()
                .iter()
                .map(|p| p.pressure)
                .collect::<Vec<_>>(),
            [0.2, 0.4]
        );
        assert_eq!(
            strokes[1]
                .path
                .surface_points()
                .unwrap()
                .iter()
                .map(|p| p.pressure)
                .collect::<Vec<_>>(),
            [0.3, 0.6, 0.8]
        );
        app.session.undo(app.session.revision).unwrap();
        app.session.undo(app.session.revision).unwrap();
        assert_eq!(app.session.document, before);
    }
    #[test]
    fn unfocused_mixed_surface_queue_retires_only_native_work_and_its_lease() {
        for disappearance in [false, true] {
            for worker_origin in [InputOrigin::Native, InputOrigin::Injected] {
                let (mut app, project, mut template) = queued_fixture();
                let pixels = Arc::new(crate::pixels::Pixels::new(8, 8, 4, vec![1.; 256]).unwrap());
                let weak = Arc::downgrade(&pixels);
                let maps = BTreeMap::from([(
                    1,
                    Arc::new(EvaluatedSet {
                        texture_set_id: 1,
                        resolution: [8, 8],
                        maps: BTreeMap::from([(Channel::Opacity, pixels)]),
                    }),
                )]);
                template.snapshot = Some(
                    crate::asset::render::PickSnapshot::from_scene(&project, &maps, false, 0)
                        .unwrap(),
                );
                drop(maps);
                let (release, gate) = mpsc::channel();
                let (started, waiting) = mpsc::channel();
                let mut first = true;
                app.asset_ui.pick_worker = Some(
                    super::super::paint_pick::PickWorker::spawn(move |request, _| {
                        if first {
                            first = false;
                            started.send(()).unwrap();
                            gate.recv_timeout(Duration::from_secs(3)).unwrap();
                        }
                        super::super::paint_pick::map_samples(
                            &request.pixels,
                            0,
                            false,
                            |pixel| queued_hit(&pending(), pixel),
                            || false,
                        )
                    })
                    .unwrap(),
                );
                app.asset_ui
                    .queue_mesh_actions(
                        &[
                            PaintAction::Begin(screen(10., 0.2), worker_origin),
                            PaintAction::End,
                        ],
                        &template,
                    )
                    .unwrap();
                app.drive_mesh_picks(&project).unwrap();
                waiting.recv_timeout(Duration::from_secs(3)).unwrap();
                for (origin, x, force) in [
                    (InputOrigin::Native, 30., 0.3),
                    (InputOrigin::Injected, 40., 0.4),
                    (InputOrigin::Native, 50., 0.5),
                ] {
                    let mut actions = vec![PaintAction::Begin(screen(x, force), origin)];
                    if x != 50. {
                        actions.push(PaintAction::End);
                    }
                    app.asset_ui
                        .queue_mesh_actions(&actions, &template)
                        .unwrap();
                }
                drop(template);
                let before = app.session.document.clone();
                let ctx = egui::Context::default();
                if disappearance {
                    let mut raw = egui::RawInput {
                        events: vec![egui::Event::PointerGone],
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1400., 1000.),
                        )),
                        ..Default::default()
                    };
                    eframe::App::raw_input_hook(&mut app, &ctx, &mut raw);
                    let _ = ctx.run(raw, |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let template = pending();
                            let actions = app.asset_paint_actions(ui, template.rect, true);
                            app.asset_ui
                                .queue_mesh_actions(&actions, &template)
                                .unwrap();
                        });
                    });
                } else {
                    unfocused_frame(&mut app, &ctx, vec![]);
                }
                assert_eq!(app.session.document, before);
                assert!(app.asset_ui.pending_pick.is_none());
                assert_eq!(app.asset_ui.completed_picks.len(), 1);
                assert_eq!(
                    app.asset_ui.completed_picks[0].origin,
                    InputOrigin::Injected
                );
                assert_eq!(
                    app.asset_ui.pick_job.is_some(),
                    worker_origin == InputOrigin::Injected
                );
                assert!(app.asset_ui.pick_worker.as_ref().unwrap().busy());
                assert_eq!(app.asset_view_state()["input"]["retained_pick_bytes"], 1024);
                assert!(weak.upgrade().is_some());
                release.send(()).unwrap();
                let wanted = if worker_origin == InputOrigin::Injected {
                    2
                } else {
                    1
                };
                let deadline = std::time::Instant::now() + Duration::from_secs(3);
                while app.session.revision < wanted {
                    app.drive_mesh_picks(&project).unwrap();
                    assert!(std::time::Instant::now() < deadline);
                    std::thread::yield_now();
                }
                assert_eq!(app.session.history.counts(), (wanted as usize, 0));
                let MaterialOperation::Paint { strokes, .. } = &app
                    .session
                    .document
                    .asset
                    .as_ref()
                    .unwrap()
                    .layer(1, 2)
                    .unwrap()
                    .operation
                else {
                    panic!()
                };
                let actual: Vec<_> = strokes
                    .iter()
                    .map(|s| s.path.surface_points().unwrap()[0].pressure)
                    .collect();
                assert_eq!(
                    actual,
                    if worker_origin == InputOrigin::Injected {
                        vec![0.2, 0.4]
                    } else {
                        vec![0.4]
                    }
                );
                assert_eq!(app.asset_view_state()["input"]["retained_pick_bytes"], 0);
                assert!(weak.upgrade().is_none());
            }
        }
    }
    #[test]
    fn focus_loss_and_regain_in_one_frame_still_cancel_native_queued_work() {
        let (mut app, _, template) = queued_fixture();
        for origin in [InputOrigin::Native, InputOrigin::Injected] {
            app.asset_ui
                .queue_mesh_actions(
                    &[
                        PaintAction::Begin(screen(20., 0.4), origin),
                        PaintAction::End,
                    ],
                    &template,
                )
                .unwrap();
        }
        let before = app.session.document.clone();
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput {
            focused: true,
            events: vec![
                egui::Event::WindowFocused(false),
                egui::Event::WindowFocused(true),
            ],
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400., 1000.),
            )),
            ..Default::default()
        };
        eframe::App::raw_input_hook(&mut app, &ctx, &mut raw);
        let _ = ctx.run(raw, |ctx| app.ui(ctx));
        assert!(ctx.input(|input| input.focused));
        assert_eq!(app.session.document, before);
        assert_eq!(app.asset_ui.completed_picks.len(), 1);
        assert_eq!(
            app.asset_ui.completed_picks[0].origin,
            InputOrigin::Injected
        );
    }
    #[test]
    fn ineligible_mesh_begin_preserves_selective_cancellation_after_own_commit() {
        let (mut app, project, template) = queued_fixture();
        for (origin, pressure) in [
            (InputOrigin::Injected, 0.1),
            (InputOrigin::Native, 0.2),
            (InputOrigin::Injected, 0.3),
        ] {
            app.asset_ui
                .queue_mesh_actions(
                    &[
                        PaintAction::Begin(screen(20., pressure), origin),
                        PaintAction::End,
                    ],
                    &template,
                )
                .unwrap();
        }
        app.drain_mesh_gestures(&project, |p| p.pixels[0].pressure == 0.1, queued_hit)
            .unwrap();
        assert_eq!(app.session.revision, 1);
        app.asset_ui.scene_revision = Some(0);
        let before = app.session.document.clone();
        let mut actions = app.asset_ui.input.tagged_frame(
            egui::ViewportId::ROOT,
            &[
                (
                    InputOrigin::Native,
                    egui::Event::PointerButton {
                        pos: egui::pos2(10., 20.),
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                ),
                (InputOrigin::Native, egui::Event::PointerGone),
            ],
            false,
            true,
            template.rect,
            true,
        );
        let eligible = app.asset_ui.scene_revision == Some(app.session.revision);
        assert!(app.asset_ui.filter_mesh_begins(&mut actions, eligible));
        assert_eq!(app.session.document, before);
        assert_eq!(app.asset_ui.completed_picks.len(), 1);
        assert_eq!(
            app.asset_ui.completed_picks[0].origin,
            InputOrigin::Injected
        );
        app.drain_mesh_gestures(&project, |_| true, queued_hit)
            .unwrap();
        assert_eq!(app.session.revision, 2);
    }
    #[test]
    fn native_normal_release_tail_keeps_deferred_packets_and_injected_suffix() {
        let (mut app, project, template) = queued_fixture();
        let touch = |phase, x, force| egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(7),
            phase,
            pos: egui::pos2(x, 20.),
            force,
        };
        let native = vec![
            touch(egui::TouchPhase::Start, 10., Some(0.2)),
            touch(egui::TouchPhase::End, 20., Some(0.4)),
            egui::Event::PointerButton {
                pos: egui::pos2(20., 20.),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            },
            egui::Event::PointerGone,
        ];
        send_egui_events(
            &mut app,
            &[
                touch(egui::TouchPhase::Start, 60., Some(0.6)),
                touch(egui::TouchPhase::End, 70., Some(0.8)),
            ],
        );
        let ctx = egui::Context::default();
        let mut raw = egui::RawInput {
            events: native,
            ..Default::default()
        };
        eframe::App::raw_input_hook(&mut app, &ctx, &mut raw);
        let (events, overflow) = app
            .workspace
            .paint_frame
            .as_mut()
            .unwrap()
            .take(egui::ViewportId::ROOT);
        let actions = app.asset_ui.input.tagged_frame(
            egui::ViewportId::ROOT,
            &events,
            overflow,
            true,
            template.rect,
            true,
        );
        assert!(!actions.contains(&PaintAction::CancelNative));
        app.asset_ui
            .queue_mesh_actions(&actions, &template)
            .unwrap();
        assert_eq!(app.asset_ui.completed_picks.len(), 2);
        assert_eq!(
            app.asset_ui
                .completed_picks
                .iter()
                .map(|p| p.origin)
                .collect::<Vec<_>>(),
            [InputOrigin::Native, InputOrigin::Injected]
        );
        app.drain_mesh_gestures(&project, |_| true, queued_hit)
            .unwrap();
        assert_eq!(app.session.history.counts(), (2, 0));
    }
    #[test]
    fn queued_contact_continuation_survives_a_known_own_stroke_commit() {
        for staged in [false, true] {
            let (mut app, project, template) = queued_fixture();
            let root = std::env::current_dir().unwrap();
            let ctx = egui::Context::default();
            app.asset_ui
                .queue_mesh_actions(
                    &[
                        PaintAction::Begin(screen(10., 0.2), InputOrigin::Native),
                        PaintAction::End,
                    ],
                    &template,
                )
                .unwrap();
            let contact = |phase, x, force| json!({"type":"contact","device_id":1,"id":7,"phase":phase,"x":x,"y":20,"force":force});
            app.handle_agent(
            "input.send",
            json!({"expected_revision":app.session.revision,"events":[contact("start",50,0.3)]}),
            &root,
        )
        .unwrap();
            let mut raw = egui::RawInput::default();
            eframe::App::raw_input_hook(&mut app, &ctx, &mut raw);
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100., 100.));
            let actions =
                app.asset_ui
                    .input
                    .frame(egui::ViewportId::ROOT, &raw.events, true, rect, true);
            app.asset_ui
                .queue_mesh_actions(&actions, &template)
                .unwrap();
            app.handle_agent("input.send",json!({"expected_revision":app.session.revision,"events":[contact("move",60,0.6),contact("end",70,0.8)]}),&root).unwrap();
            let mut continuation = egui::RawInput::default();
            if staged {
                eframe::App::raw_input_hook(&mut app, &ctx, &mut continuation);
            }
            app.drain_mesh_gestures(
                &project,
                |pending| pending.pixels[0].pressure == 0.2,
                queued_hit,
            )
            .unwrap();
            assert_eq!(app.session.revision, 1);
            if !staged {
                eframe::App::raw_input_hook(&mut app, &ctx, &mut continuation);
            }
            assert_eq!(app.workspace.pending_frame_revision, Some(1));
            let raw = continuation;
            assert_eq!(
                raw.events.len(),
                2,
                "known own commit must advance acknowledged continuation binding"
            );
            let actions =
                app.asset_ui
                    .input
                    .frame(egui::ViewportId::ROOT, &raw.events, true, rect, true);
            app.asset_ui
                .queue_mesh_actions(&actions, &template)
                .unwrap();
            app.drain_mesh_gestures(&project, |_| true, queued_hit)
                .unwrap();
            assert_eq!(app.session.revision, 2);
            assert_eq!(app.session.history.counts(), (2, 0));
            let MaterialOperation::Paint { strokes, .. } = &app
                .session
                .document
                .asset
                .as_ref()
                .unwrap()
                .layer(1, 2)
                .unwrap()
                .operation
            else {
                panic!()
            };
            assert_eq!(strokes.len(), 2);
            let points = strokes[1].path.surface_points().unwrap();
            assert_eq!(
                points
                    .iter()
                    .map(|point| point.pressure)
                    .collect::<Vec<_>>(),
                vec![0.3, 0.6, 0.8]
            );
        }
    }
    fn injected_frame_focus(app: &mut Workbench, ctx: &egui::Context, focused: bool) {
        let mut raw = egui::RawInput {
            focused,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400., 1000.),
            )),
            ..Default::default()
        };
        eframe::App::raw_input_hook(app, ctx, &mut raw);
        let _ = ctx.run(raw, |ctx| app.ui(ctx));
    }
    fn injected_contacts(app: &Workbench) -> Value {
        let pos = app.workspace.regions["asset-uv-canvas"].center();
        json!({"expected_revision":app.session.revision,"events":[
            {"type":"contact","device_id":1,"id":7,"phase":"start","x":pos.x,"y":pos.y,"force":0.2},
            {"type":"contact","device_id":1,"id":7,"phase":"end","x":pos.x,"y":pos.y,"force":0.8}
        ]})
    }
    fn replacement_files(
        label: &str,
        document: &crate::document::Document,
    ) -> (std::path::PathBuf, std::path::PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "tw-input-binding-{}-{label}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let project = root.join("replacement.twproj");
        let mut document = document.clone();
        document.name = "Replacement with colliding IDs".into();
        crate::asset::archive::save_new(&project, &document).unwrap();
        std::fs::write(
            root.join("replacement.obj"),
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
        )
        .unwrap();
        (root, project)
    }
    #[test]
    #[ignore = "Writes an explicitly named fresh native recovery fixture"]
    fn seed_native_stabilization_recovery_fixture() {
        use crate::asset::stabilization::{
            InputPoint, LazyMouseSettings, RawStrokeInput, StabilizedStrokeRequest,
        };
        use sha2::{Digest, Sha256};
        let root = std::path::PathBuf::from(
            std::env::var_os("TEXTURE_WORKSHOP_ACCEPTANCE_RECOVERY_FIXTURE")
                .expect("Set the fresh absolute recovery fixture output directory"),
        );
        assert!(
            root.is_absolute() && !root.exists(),
            "Fixture output must be a fresh absolute directory"
        );
        std::fs::create_dir(&root).unwrap();
        let (mut app, _, _) = queued_fixture();
        let request = StabilizedStrokeRequest {
            protection: None,
            particles: None,
            sampling: None,
            projector: None,
            reference_resolution: [64, 32],
            mode: PaintMode::Paint,
            brush: Brush {
                radius: 0.01,
                spacing: 0.4,
                ..Default::default()
            },
            clone_offset: [0.; 2],
            settings: LazyMouseSettings {
                distance: 0.5,
                ..Default::default()
            },
            input: RawStrokeInput::Uv {
                points: vec![
                    InputPoint {
                        position: [0.2, 0.5],
                        pressure: 1.,
                    },
                    InputPoint {
                        position: [0.8, 0.5],
                        pressure: 1.,
                    },
                ],
            },
        };
        app.defer_native_asset_command(
            "paint.stabilized_stroke",
            json!({"texture_set_id":1,"layer_id":2,"request":request}),
            root.clone(),
        )
        .unwrap();
        wait_native_commands(&mut app);
        assert_eq!(app.session.revision, 1, "{}", app.workspace.notice);
        let MaterialOperation::Paint { strokes, .. } = &app
            .session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 2)
            .unwrap()
            .operation
        else {
            panic!("Missing paint")
        };
        let StrokePath::UvStabilized(path) = &strokes[0].path else {
            panic!("Missing resolved dabs")
        };
        let metadata = json!({"name":app.session.document.name,"texture_set_id":1,"layer_id":2,
            "recovered_revision":17,"dab_count":path.dabs.len(),
            "stroke_sha256":format!("{:x}",Sha256::digest(serde_json::to_vec(&strokes[0]).unwrap()))});
        assert!(path.dabs.len() > 9000 && path.dabs.len() < 10000);
        crate::asset::archive::save_new(&root.join("material.twproj"), &app.session.document)
            .unwrap();
        let mut manager = crate::recovery::RecoveryManager::new(&root.join("recovery")).unwrap();
        manager
            .request(
                &app.session.document,
                Some(&root.join("source-only-hint.twproj")),
                17,
                2,
            )
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while manager.busy() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        manager.poll().unwrap().unwrap();
        drop(manager);
        assert_eq!(
            crate::recovery::candidates(&root.join("recovery"))
                .unwrap()
                .len(),
            1
        );
        std::fs::write(
            root.join("fixture.json"),
            serde_json::to_vec_pretty(&metadata).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn native_cached_page_retry_after_undo_keeps_shared_queued_ownership() {
        let (mut app, _, _) = queued_fixture();
        let legacy = app.session.document.clone();
        let (root, _) = replacement_files("native-cached-page", &legacy);
        app.start_bridge(&root, &root.join("session.json")).unwrap();
        let (requests, receive) = mpsc::channel();
        app.bridge.as_mut().unwrap().requests = receive;
        let brush = Brush {
            radius: 0.01,
            spacing: 0.01,
            ..Default::default()
        };
        app.defer_native_asset_command(
            "paint.stabilized_stroke",
            json!({
            "texture_set_id":1,"layer_id":2,"request":{
                "reference_resolution":[1,1],"mode":"paint",
                "brush":brush,"clone_offset":[0,0],
                "settings":{"algorithm":"lazy_mouse_v1","distance":0.25,"finish":"stop"},
                "input":{"space":"uv","points":[
                    {"position":[0,0],"pressure":1},{"position":[0.5,0],"pressure":1}]}
            }}),
            root.clone(),
        )
        .unwrap();
        wait_native_commands(&mut app);
        assert_eq!(app.session.history.counts(), (1, 0));
        let params = json!({"session_id":app.session.session_id,"request_id":"000-native-page",
            "texture_set_id":1,"layer_id":2});
        let dispatch = || {
            let (reply, receiver) = crate::bridge::reply_channel();
            requests
                .send(crate::bridge::Request {
                    prepared_identity: Some(
                        crate::session::EditorSession::prepared_request_identity(
                            "paint.strokes",
                            &params,
                        )
                        .unwrap(),
                    ),
                    method: "paint.strokes".into(),
                    params: params.clone(),
                    reply,
                    expires_at: std::time::Instant::now() + Duration::from_secs(30),
                })
                .unwrap();
            receiver
        };
        let first = dispatch();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let original = loop {
            app.poll_agents();
            if let Ok(reply) = first.try_recv() {
                break reply;
            }
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        };
        assert!(original.error().is_none(), "{:?}", original.error());
        assert_eq!(original.success_fields().unwrap()["total"], 1);
        let charge = original.retained_bytes();
        assert!(charge > 100_000);
        let budget = app.session.stabilization_scratch_budget();
        assert!(app.session.undo(app.session.revision).unwrap());
        assert_eq!(app.session.document, legacy);
        let revision = app.session.revision;
        let history = app.session.history.counts();
        let retained = budget.retained_bytes();
        let replay = dispatch();
        app.poll_agents();
        wait_native_commands(&mut app);
        let checked = replay.try_recv().unwrap();
        assert!(
            original.ptr_eq(&checked),
            "Native retry copied the cached page after Undo"
        );
        assert_eq!(budget.retained_bytes(), retained);
        drop(checked);
        // Leave another actual transport reply queued while normal receipt
        // insertions evict its cache owner. Only the queue will retain it.
        let queued = dispatch();
        app.poll_agents();
        wait_native_commands(&mut app);
        let pointer = original.success_fields().unwrap() as *const Value;
        drop(original);
        for index in 0..512 {
            let reply = app.session.command_shared(
                "project.get",
                json!({
                "session_id":app.session.session_id,"request_id":format!("z-evict-{index:04}")}),
                &root,
            );
            assert!(reply.error().is_none(), "{:?}", reply.error());
        }
        assert!(budget.retained_bytes() >= charge);
        let reply = queued.try_recv().unwrap();
        assert!(std::ptr::eq(pointer, reply.success_fields().unwrap()));
        assert_eq!(reply.retained_bytes(), charge);
        assert_eq!(reply.success_fields().unwrap()["total"], 1);
        assert_eq!(app.session.document, legacy);
        assert_eq!(app.session.revision, revision);
        assert_eq!(app.session.history.counts(), history);
        drop(reply);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while budget.retained_bytes() != 0 {
            app.poll_agents();
            assert!(
                std::time::Instant::now() < deadline,
                "Reply charge did not retire"
            );
            std::thread::yield_now();
        }
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn native_mask_settings_preserve_large_resolved_mask_and_commit_once() {
        use crate::asset::stabilization::{
            FinishPolicy, InputPoint, LazyMouseSettings, RawStrokeInput, StabilizedStrokeRequest,
        };
        let (mut app, _, _) = queued_fixture();
        app.asset_ui.mesh_view = false;
        let request = StabilizedStrokeRequest {
            protection: None,
            particles: None,
            sampling: None,
            projector: None,
            reference_resolution: [1000, 1000],
            mode: PaintMode::Paint,
            brush: Brush {
                radius: 0.01,
                spacing: 1.,
                ..Default::default()
            },
            clone_offset: [0.; 2],
            settings: LazyMouseSettings {
                distance: 16.,
                finish: FinishPolicy::Cursor,
                ..Default::default()
            },
            input: RawStrokeInput::Uv {
                points: vec![
                    InputPoint {
                        position: [0., 0.5],
                        pressure: 1.,
                    },
                    InputPoint {
                        position: [0.99999, 0.5],
                        pressure: 1.,
                    },
                ],
            },
        };
        app.defer_native_asset_command(
            "paint.stabilized_stroke",
            json!({"texture_set_id":1,"layer_id":2,"mask":true,"request":request}),
            std::env::current_dir().unwrap(),
        )
        .unwrap();
        wait_native_commands(&mut app);
        let before = app.session.document.clone();
        let mask = &before.asset.as_ref().unwrap().layer(1, 2).unwrap().mask;
        let StrokePath::UvStabilized(path) = &mask.strokes[0].path else {
            panic!("Expected resolved mask")
        };
        assert_eq!(path.dabs.len(), 100_000);
        assert!(!mask.inverted);
        let revision = app.session.revision;
        let history = app.session.history.counts();
        let ctx = egui::Context::default();
        for _ in 0..3 {
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        assert!(
            !app.workspace
                .regions
                .contains_key("asset-brush-follow-direction")
        );
        for _ in 0..20 {
            let rect = app.workspace.regions["asset-mask-inverted"];
            let clip = app.workspace.regions["asset-properties-viewport"];
            if clip.contains(rect.center()) {
                break;
            }
            send_egui_events(
                &mut app,
                &[
                    egui::Event::PointerMoved(clip.center()),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(
                            0.,
                            if rect.center().y < clip.top() {
                                400.
                            } else {
                                -400.
                            },
                        ),
                        modifiers: Default::default(),
                    },
                ],
            );
            for _ in 0..3 {
                unfocused_frame(&mut app, &ctx, vec![]);
            }
        }
        let pos = app.workspace.regions["asset-mask-inverted"].center();
        assert!(app.workspace.regions["asset-properties-viewport"].contains(pos));
        let mut hold = app.session.acceptance_stabilized_gate.arm();
        for pressed in [true, false] {
            send_egui_events(
                &mut app,
                &[
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
            unfocused_frame(&mut app, &ctx, vec![]);
        }
        hold.wait_entered(Duration::from_secs(5))
            .unwrap_or_else(|error| {
                panic!(
                    "Mask settings never reached worker: {error}; {}",
                    app.workspace.notice
                )
            });
        assert_eq!(app.session.document, before);
        assert_eq!(app.session.revision, revision);
        assert_eq!(app.session.history.counts(), history);
        hold.release();
        wait_native_commands(&mut app);
        let actual = &app
            .session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 2)
            .unwrap()
            .mask;
        assert!(actual.inverted, "{}", app.workspace.notice);
        assert_eq!(actual.strokes, mask.strokes);
        assert_eq!(actual.selection, mask.selection);
        assert_eq!(actual.image, mask.image);
        assert_eq!(app.session.revision, revision + 1);
        assert_eq!(app.session.history.counts(), (history.0 + 1, 0));
        assert!(app.session.undo(app.session.revision).unwrap());
        assert_eq!(app.session.document, before);
    }

    #[test]
    fn native_recovery_prepares_fallback_and_preserves_stale_cancelled_or_failed_state() {
        use crate::asset::stabilization::{
            InputPoint, LazyMouseSettings, RawStrokeInput, StabilizedStrokeRequest,
        };
        let (mut source, _, _) = queued_fixture();
        let (root, _) = replacement_files("native-recovery", &source.session.document);
        let request = StabilizedStrokeRequest {
            protection: None,
            particles: None,
            sampling: None,
            projector: None,
            reference_resolution: [64, 32],
            mode: PaintMode::Paint,
            brush: Brush::default(),
            clone_offset: [0.; 2],
            settings: LazyMouseSettings {
                distance: 0.5,
                ..Default::default()
            },
            input: RawStrokeInput::Uv {
                points: vec![InputPoint {
                    position: [0.2, 0.2],
                    pressure: 1.,
                }],
            },
        };
        source
            .defer_native_asset_command(
                "paint.stabilized_stroke",
                json!({"texture_set_id":1,"layer_id":2,"request":request}),
                root.clone(),
            )
            .unwrap();
        wait_native_commands(&mut source);
        assert_eq!(source.session.revision, 1, "{}", source.workspace.notice);
        let recovered = source.session.document.clone();
        let recovery_root = root.join("recovery");
        let hint = root.join("source-hint.twproj");
        let mut manager = crate::recovery::RecoveryManager::new(&recovery_root).unwrap();
        for revision in [7, 8] {
            manager
                .request(&recovered, Some(&hint), revision, 2)
                .unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while manager.busy() {
                assert!(std::time::Instant::now() < deadline);
                std::thread::yield_now();
            }
            manager.poll().unwrap().unwrap();
        }
        drop(manager);
        let candidate = crate::recovery::candidates(&recovery_root)
            .unwrap()
            .into_iter()
            .find(|candidate| candidate.revision == 8)
            .unwrap();
        let mut damaged: Value =
            serde_json::from_slice(&std::fs::read(&candidate.path).unwrap()).unwrap();
        damaged["asset_archive"] = json!("invalid-archive");
        std::fs::write(&candidate.path, serde_json::to_vec(&damaged).unwrap()).unwrap();

        for case in ["success", "stale", "cancel", "invalid"] {
            if case == "invalid" {
                for entry in std::fs::read_dir(candidate.path.parent().unwrap()).unwrap() {
                    let path = entry.unwrap().path();
                    if path
                        .extension()
                        .is_some_and(|extension| extension == "json")
                    {
                        let mut value: Value =
                            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
                        if value["revision"] == 7 {
                            value["asset_archive"] = json!("invalid-archive");
                            std::fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
                        }
                    }
                }
            }
            let (mut app, _, _) = queued_fixture();
            let original = app.session.document.clone();
            let original_path = root.join("existing-hint.twproj");
            app.workspace.project_path = Some(original_path.clone());
            app.workspace.saved = Some(original.clone());
            app.preferences.candidates = vec![candidate.clone()];
            app.preferences.show_recovery = true;
            let ctx = egui::Context::default();
            for _ in 0..3 {
                unfocused_frame(&mut app, &ctx, vec![]);
            }
            let click = |app: &mut Workbench, name: &str| {
                let pos = app.workspace.regions[name].center();
                for pressed in [true, false] {
                    send_egui_events(
                        app,
                        &[
                            egui::Event::PointerMoved(pos),
                            egui::Event::PointerButton {
                                pos,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: Default::default(),
                            },
                        ],
                    );
                    unfocused_frame(app, &ctx, vec![]);
                }
                for _ in 0..3 {
                    unfocused_frame(app, &ctx, vec![]);
                }
            };
            let mut hold = app.session.acceptance_stabilized_gate.arm();
            click(&mut app, "recovery-prepare-0");
            assert!(
                app.preferences.pending_recovery.is_some(),
                "{case}: {}",
                app.preferences.message
            );
            hold.wait_entered(Duration::from_secs(5)).unwrap();
            assert_eq!(app.session.document, original);
            assert_eq!(app.workspace.saved.as_ref(), Some(&original));
            if case == "stale" {
                // Controlled external session edit exercises the publication guard.
                // A second prepared API edit is correctly Busy while recovery is held.
                app.session
                    .edit(app.session.revision, |document| {
                        Arc::make_mut(document.asset.as_mut().unwrap())
                            .layer_mut(1, 2)?
                            .name = "Newer authored layer".into();
                        Ok(())
                    })
                    .unwrap();
            } else if case == "cancel" {
                click(&mut app, "recovery-cancel-preparation");
                let id = app.preferences.pending_recovery.as_ref().unwrap().id;
                assert!(
                    app.session
                        .native_preparation_status(id)
                        .unwrap()
                        .cancel_requested
                );
            }
            let expected_document = app.session.document.clone();
            let revision = app.session.revision;
            let history = app.session.history.counts();
            hold.release();
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while app.preferences.pending_recovery.is_some() {
                unfocused_frame(&mut app, &ctx, vec![]);
                assert!(
                    std::time::Instant::now() < deadline,
                    "{case}: {}",
                    app.preferences.message
                );
                std::thread::yield_now();
            }
            if case == "success" {
                assert_eq!(app.session.document, recovered);
                assert_eq!(app.session.revision, revision + 1);
                assert_eq!(app.session.history.counts().0, history.0 + 1);
                assert!(app.workspace.saved.is_none());
                assert_eq!(app.workspace.project_path.as_ref(), Some(&hint));
                assert_eq!(
                    app.preferences
                        .recovered_source
                        .as_ref()
                        .map(|item| &item.path),
                    Some(&candidate.path)
                );
                assert!(
                    app.preferences.message.contains("Recovered revision 7"),
                    "{}",
                    app.preferences.message
                );
                assert_eq!(app.recovery_view_state()["source_revision"], 7);
                assert!(!app.preferences.show_recovery);
                assert!(
                    !hint.exists(),
                    "Recovery hint must not become a saved project"
                );
                app.handle_agent(
                    "history.undo",
                    json!({"expected_revision":app.session.revision}),
                    &root,
                )
                .unwrap();
                assert_eq!(app.session.document, original);
            } else {
                assert_eq!(app.session.document, expected_document, "{case}");
                assert_eq!(app.session.revision, revision, "{case}");
                assert_eq!(app.session.history.counts(), history, "{case}");
                assert_eq!(app.workspace.project_path.as_ref(), Some(&original_path));
                assert_eq!(app.workspace.saved.as_ref(), Some(&original));
                assert!(app.preferences.recovered_source.is_none());
            }
        }
        drop(source);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn native_prepared_projection_import_reuses_resource_then_adds_requested_layer() {
        use crate::asset::stabilization::{
            InputPoint, LazyMouseSettings, RawStrokeInput, StabilizedStrokeRequest,
        };
        let (mut app, _, _) = queued_fixture();
        let (root, _) = replacement_files("prepared-projection", &app.session.document);
        let request = StabilizedStrokeRequest {
            protection: None,
            particles: None,
            sampling: None,
            projector: None,
            reference_resolution: [64, 32],
            mode: PaintMode::Paint,
            brush: Brush::default(),
            clone_offset: [0.; 2],
            settings: LazyMouseSettings {
                distance: 0.5,
                ..Default::default()
            },
            input: RawStrokeInput::Uv {
                points: vec![InputPoint {
                    position: [0.2, 0.2],
                    pressure: 1.,
                }],
            },
        };
        app.defer_native_asset_command(
            "paint.stabilized_stroke",
            json!({"texture_set_id":1,"layer_id":2,"request":request}),
            root.clone(),
        )
        .unwrap();
        wait_native_commands(&mut app);
        assert_eq!(app.session.revision, 1, "{}", app.workspace.notice);
        let path = root.join("projection.png");
        image::RgbaImage::from_pixel(16, 16, image::Rgba([190, 80, 30, 255]))
            .save(&path)
            .unwrap();
        let params = json!({"path":path});
        assert!(
            app.session
                .requires_stabilized_preparation("asset.image.import", &params),
            "Resolved documents must import projection resources off owner"
        );
        assert!(
            app.session
                .requires_stabilized_preparation("library.import", &json!({})),
            "Resolved documents must import library resources off owner"
        );
        app.defer_native_asset_command("asset.image.import", params.clone(), root.clone())
            .unwrap();
        wait_native_commands(&mut app);
        let resources = app.session.document.asset.as_ref().unwrap().resources.len();
        assert_eq!(resources, 1, "{}", app.workspace.notice);
        let revision = app.session.revision;
        let history = app.session.history.counts();
        let layers = app
            .session
            .document
            .asset
            .as_ref()
            .unwrap()
            .texture_set(1)
            .unwrap()
            .layers
            .len();
        app.defer_native_asset_completion(
            "asset.image.import",
            params,
            root.clone(),
            stabilized::CommandCompletion::Projection {
                set: 1,
                root: root.clone(),
            },
        )
        .unwrap();
        wait_native_commands(&mut app);
        assert_eq!(
            app.session.revision,
            revision + 1,
            "Existing image must still create a projection layer: {}",
            app.workspace.notice
        );
        assert_eq!(app.session.history.counts().0, history.0 + 1);
        let project = app.session.document.asset.as_ref().unwrap();
        assert_eq!(project.resources.len(), resources);
        assert_eq!(project.texture_set(1).unwrap().layers.len(), layers + 1);
        assert!(matches!(
            project.layer(1, app.selected.unwrap()).unwrap().operation,
            MaterialOperation::Projection { .. }
        ));
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn native_prepared_archive_callbacks_preserve_success_failure_and_stale_state() {
        for bridge_alias in [false, true] {
            let (mut app, _, _) = queued_fixture();
            let (root, path) = replacement_files("prepared-open", &app.session.document);
            let original = app.session.document.clone();
            let revision = app.session.revision;
            let epoch = app.session.brush_document_epoch();
            let mut hold = app.session.acceptance_stabilized_gate.arm();
            let reply =
                if bridge_alias {
                    let (sender, receiver) = mpsc::channel();
                    app.defer_agent_asset_command(crate::bridge::Request {
                    prepared_identity: None,
                    method: "project.load".into(),
                    params: json!({"path":"replacement.twproj","expected_revision":revision}),
                    reply: sender.into(),
                    expires_at: std::time::Instant::now() + Duration::from_secs(120),
                }, root.clone());
                    Some(receiver)
                } else {
                    app.load_editor_file(path.clone(), true).unwrap();
                    None
                };
            hold.wait_entered(Duration::from_secs(5)).unwrap();
            app.poll_native_preparations();
            assert_eq!(app.session.document, original);
            assert_eq!(app.session.revision, revision);
            assert!(app.workspace.project_path.is_none());
            hold.release();
            wait_native_commands(&mut app);
            if let Some(reply) = reply {
                assert_eq!(reply.try_recv().unwrap().unwrap()["revision"], revision + 1);
            }
            assert_eq!(app.session.document.name, "Replacement with colliding IDs");
            assert_eq!(app.session.revision, revision + 1);
            assert_eq!(app.session.brush_document_epoch(), epoch + 1);
            assert_eq!(app.session.history.counts(), (0, 0));
            assert_eq!(app.workspace.project_path.as_ref(), Some(&path));
            assert_eq!(app.workspace.saved.as_ref(), Some(&app.session.document));
            assert!(app.selected.is_none());

            let loaded = app.session.document.clone();
            let revision = app.session.revision;
            let bad = root.join("invalid.twproj");
            std::fs::write(&bad, b"invalid archive").unwrap();
            app.load_editor_file(bad, true).unwrap();
            wait_native_commands(&mut app);
            assert_eq!(app.session.document, loaded);
            assert_eq!(app.session.revision, revision);
            assert_eq!(app.workspace.project_path.as_ref(), Some(&path));
            assert_eq!(app.workspace.saved.as_ref(), Some(&loaded));
            assert!(!app.workspace.notice.is_empty());

            let mut hold = app.session.acceptance_stabilized_gate.arm();
            app.load_editor_file(path.clone(), true).unwrap();
            hold.wait_entered(Duration::from_secs(5)).unwrap();
            app.handle_agent(
                "asset.layer.update",
                json!({"expected_revision":revision,
                "texture_set_id":1,"layer_id":2,"name":"Kept newer edit"}),
                &root,
            )
            .unwrap();
            let edited = app.session.document.clone();
            let edited_revision = app.session.revision;
            let history = app.session.history.counts();
            hold.release();
            wait_native_commands(&mut app);
            assert_eq!(app.session.document, edited);
            assert_eq!(app.session.revision, edited_revision);
            assert_eq!(app.session.history.counts(), history);
            assert_eq!(app.workspace.saved.as_ref(), Some(&loaded));
            assert_eq!(app.workspace.project_path.as_ref(), Some(&path));
            drop(app);
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    fn wait_native_commands(app: &mut Workbench) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while app.asset_ui.pending_command.is_some() || !app.asset_ui.prepared_replies.is_empty() {
            app.poll_native_preparations();
            assert!(
                std::time::Instant::now() < deadline,
                "{}",
                app.workspace.notice
            );
            std::thread::yield_now();
        }
    }

    #[test]
    fn acknowledged_input_does_not_cross_open_load_import_or_external_revision() {
        for focused in [true, false] {
            for fresh_before_raw in [false, true] {
                for route in [
                    "project.open",
                    "project.load",
                    "asset.import",
                    "native.open",
                    "native.import",
                    "external.edit",
                ] {
                    let (mut app, _, _) = queued_fixture();
                    app.asset_ui.mesh_view = false;
                    let ctx = egui::Context::default();
                    for _ in 0..3 {
                        injected_frame_focus(&mut app, &ctx, focused);
                    }
                    let (root, project) = replacement_files(route, &app.session.document);
                    app.handle_agent("input.send", injected_contacts(&app), &root)
                        .unwrap();
                    let revision = app.session.revision;
                    match route {
                        "native.open" => app.load_editor_file(project.clone(), true).unwrap(),
                        "native.import" => app
                            .load_editor_file(root.join("replacement.obj"), false)
                            .unwrap(),
                        "asset.import" => {
                            app.handle_agent(route, json!({"expected_revision":revision,"path":"replacement.obj","resolution":[64,32]}), &root).unwrap();
                        }
                        "external.edit" => {
                            app.handle_agent("asset.layer.update",json!({"expected_revision":revision,"texture_set_id":1,"layer_id":2,"name":"External edit"}),&root).unwrap();
                        }
                        _ => {
                            app.handle_agent(
                                route,
                                json!({"expected_revision":revision,"path":"replacement.twproj"}),
                                &root,
                            )
                            .unwrap();
                        }
                    }
                    wait_native_commands(&mut app);
                    if route.ends_with("import") {
                        app.handle_agent("asset.layer.add",json!({"expected_revision":app.session.revision,"texture_set_id":1,"name":"Replacement Paint","operation":{"type":"paint"}}),&root).unwrap();
                    }
                    app.selected = Some(2);
                    app.asset_ui.mesh_view = false;
                    let before = app.session.document.clone();
                    let revision = app.session.revision;
                    let history = app.session.history.counts();
                    if fresh_before_raw {
                        app.handle_agent("input.send", injected_contacts(&app), &root)
                            .unwrap();
                    }
                    injected_frame_focus(&mut app, &ctx, focused);
                    if !fresh_before_raw {
                        assert_eq!(
                            app.session.revision, revision,
                            "old acknowledged input crossed {route}"
                        );
                        assert_eq!(app.session.document, before, "{route}");
                        assert_eq!(app.session.history.counts(), history, "{route}");
                        assert!(app.asset_ui.active.is_none());
                        app.handle_agent("input.send", injected_contacts(&app), &root)
                            .unwrap();
                        injected_frame_focus(&mut app, &ctx, focused);
                    }
                    assert_eq!(app.session.revision, revision + 1, "fresh {route} input");
                    assert_eq!(app.session.history.counts(), (history.0 + 1, 0));
                    assert!(app.session.undo(app.session.revision).unwrap());
                    assert_eq!(
                        app.session.document, before,
                        "one fresh stroke has one undo after {route}"
                    );
                }
            }
        }
    }
    #[test]
    fn poll_agents_discards_staged_pointer_state_but_keeps_new_revision_input() {
        for focused in [true, false] {
            for route in [
                "project.open",
                "project.load",
                "asset.import",
                "asset.layer.update",
            ] {
                let (mut app, _, _) = queued_fixture();
                app.asset_ui.mesh_view = false;
                let ctx = egui::Context::default();
                for _ in 0..3 {
                    injected_frame_focus(&mut app, &ctx, focused);
                }
                let (root, _) = replacement_files(route, &app.session.document);
                let mut old = injected_contacts(&app);
                let pos = app.workspace.regions["asset-uv-canvas"].center();
                let settings = app.workspace.regions["action-settings"].center();
                old["events"].as_array_mut().unwrap().extend([
                json!({"type":"move","x":settings.x,"y":settings.y}),
                json!({"type":"button","button":"primary","pressed":true,"x":settings.x,"y":settings.y}),
                json!({"type":"button","button":"primary","pressed":false,"x":settings.x,"y":settings.y}),
                json!({"type":"contact","device_id":1,"id":8,"phase":"start","x":pos.x,"y":pos.y}),
            ]);
                app.handle_agent("input.send", old, &root).unwrap();
                let mut raw = egui::RawInput {
                    focused,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1400., 1000.),
                    )),
                    ..Default::default()
                };
                eframe::App::raw_input_hook(&mut app, &ctx, &mut raw);
                app.start_bridge(&root, &root.join("session.json")).unwrap();
                // A controlled bridge mailbox establishes exact polling order without sleeps/socket races.
                let (send, receive) = mpsc::channel();
                app.bridge.as_mut().unwrap().requests = receive;
                let (reply, replies) = mpsc::channel();
                let revision = app.session.revision;
                let params = if route == "asset.layer.update" {
                    json!({"expected_revision":revision,"texture_set_id":1,"layer_id":2,"name":"External edit"})
                } else if route == "asset.import" {
                    json!({"expected_revision":revision,"path":"replacement.obj","resolution":[64,32]})
                } else {
                    json!({"expected_revision":revision,"path":"replacement.twproj"})
                };
                send.send(crate::bridge::Request {
                    prepared_identity: None,
                    method: route.into(),
                    params,
                    reply: reply.clone().into(),
                    expires_at: std::time::Instant::now() + Duration::from_secs(10),
                })
                .unwrap();
                let current = if route == "asset.import" {
                    send.send(crate::bridge::Request {
                    prepared_identity: None,
                    method: "asset.layer.add".into(),
                    params:json!({"expected_revision":revision+1,"texture_set_id":1,"name":"Replacement Paint","operation":{"type":"paint"}}),
                    reply:reply.clone().into(),expires_at:std::time::Instant::now()+Duration::from_secs(10),
                }).unwrap();
                    revision + 2
                } else {
                    revision + 1
                };
                // Archive decoding now completes on the shared worker. Keep
                // the old raw frame staged while polling its real completion,
                // then submit fresh input against the acknowledged revision.
                app.poll_agents();
                wait_native_commands(&mut app);
                assert_eq!(app.session.revision, current, "{route}");
                // Replacement completion resets view selection. This input
                // regression exercises the UV route on the replacement Paint.
                app.asset_ui.mesh_view = false;
                app.asset_ui.set = Some(1);
                app.selected = Some(2);
                let mut fresh = injected_contacts(&app);
                fresh["expected_revision"] = json!(current);
                send.send(crate::bridge::Request {
                    prepared_identity: None,
                    method: "input.send".into(),
                    params: fresh,
                    reply: reply.into(),
                    expires_at: std::time::Instant::now() + Duration::from_secs(10),
                })
                .unwrap();
                let _ = ctx.run(raw, |ctx| app.ui(ctx));
                replies.try_recv().unwrap().unwrap();
                if route == "asset.import" {
                    replies.try_recv().unwrap().unwrap();
                }
                assert_eq!(replies.try_recv().unwrap().unwrap()["queued"], 2);
                assert_eq!(
                    app.session.revision, current,
                    "staged old input painted after {route}"
                );
                assert!(
                    !ctx.input(|input| input.pointer.any_down()
                        || input.pointer.any_pressed()
                        || input.any_touches()),
                    "stale derived pointer/touch state survived {route}"
                );
                assert!(ctx.input(|input| input.events.is_empty() && input.raw.events.is_empty()));
                assert!(
                    !app.preferences.open,
                    "precomputed stale Settings click must not reach replacement widgets"
                );
                assert!(app.asset_ui.active.is_none());
                assert_eq!(app.asset_view_state()["input"]["events_pending"], 2);
                let before = app.session.document.clone();
                let history = app.session.history.counts();
                injected_frame_focus(&mut app, &ctx, focused);
                assert_eq!(
                    app.session.revision,
                    current + 1,
                    "fresh next-frame input survived {route}"
                );
                assert_eq!(app.session.history.counts(), (history.0 + 1, 0));
                assert!(app.session.undo(app.session.revision).unwrap());
                assert_eq!(app.session.document, before);
            }
        }
    }
    fn screen(x: f32, pressure: f32) -> PaintSample {
        PaintSample {
            position: egui::pos2(x, 20.),
            pressure,
        }
    }
    fn queued_hit(
        _: &PendingPick,
        pixel: [f32; 2],
    ) -> Result<Option<crate::asset::mesh::SurfacePoint>, String> {
        Ok(Some(crate::asset::mesh::SurfacePoint {
            mesh_hash: "unused".into(),
            triangle: 0,
            barycentric: [1. - pixel[0] / 100., pixel[0] / 100., 0.],
            position: [0.; 3],
            normal: [0., 0., 1.],
            uv: [0.; 2],
            material: 0,
            part: 0,
        }))
    }
    #[test]
    fn mesh_queue_preserves_prior_and_same_frame_gestures_and_history() {
        for prior in [false, true] {
            let (mut app, project, template) = queued_fixture();
            let before = app.session.document.clone();
            let revision = app.session.revision;
            let mut actions = vec![PaintAction::Begin(screen(10., 0.2), InputOrigin::Native)];
            if prior {
                app.asset_ui
                    .queue_mesh_actions(&actions, &template)
                    .unwrap();
                actions.clear();
            }
            actions.extend([
                PaintAction::Sample(screen(20., 0.4)),
                PaintAction::End,
                PaintAction::Begin(screen(70., 0.7), InputOrigin::Native),
                PaintAction::Sample(screen(80., 0.8)),
                PaintAction::End,
            ]);
            app.asset_ui
                .queue_mesh_actions(&actions, &template)
                .unwrap();
            assert_eq!(app.asset_ui.completed_picks.len(), 2);
            app.drain_mesh_gestures(&project, |_| true, queued_hit)
                .unwrap();
            assert_eq!(app.session.revision, revision + 2);
            let MaterialOperation::Paint { strokes, .. } = &app
                .session
                .document
                .asset
                .as_ref()
                .unwrap()
                .layer(1, 2)
                .unwrap()
                .operation
            else {
                panic!()
            };
            assert_eq!(strokes.len(), 2);
            for (stroke, want) in strokes.iter().zip([[0.2, 0.4], [0.7, 0.8]]) {
                assert_eq!(
                    stroke
                        .path
                        .surface_points()
                        .unwrap()
                        .iter()
                        .map(|point| point.pressure)
                        .collect::<Vec<_>>(),
                    want
                );
            }
            assert_eq!(
                strokes[0].path.surface_points().unwrap()[0].barycentric,
                [0.9, 0.1, 0.]
            );
            let b = strokes[1].path.surface_points().unwrap()[0].barycentric;
            assert!((b[0] - 0.3).abs() < 1e-6 && (b[1] - 0.7).abs() < 1e-6 && b[2] == 0.);
            app.session.undo(app.session.revision).unwrap();
            let MaterialOperation::Paint { strokes, .. } = &app
                .session
                .document
                .asset
                .as_ref()
                .unwrap()
                .layer(1, 2)
                .unwrap()
                .operation
            else {
                panic!()
            };
            assert_eq!(strokes.len(), 1);
            app.session.undo(app.session.revision).unwrap();
            assert_eq!(app.session.document, before);
        }
    }
    #[test]
    fn deferred_queue_keeps_completed_strokes_and_external_conflicts_do_not_author() {
        let (mut app, project, template) = queued_fixture();
        for (x, p) in [(10., 0.2), (70., 0.7)] {
            app.asset_ui
                .queue_mesh_actions(
                    &[
                        PaintAction::Begin(screen(x, p), InputOrigin::Native),
                        PaintAction::End,
                    ],
                    &template,
                )
                .unwrap();
        }
        app.drain_mesh_gestures(&project, |_| false, queued_hit)
            .unwrap();
        assert_eq!(app.asset_ui.completed_picks.len(), 2);
        let revision = app.session.revision;
        app.session
            .edit(revision, |doc| {
                doc.name = "external edit".into();
                Ok(())
            })
            .unwrap();
        let before = app.session.document.clone();
        assert!(
            app.drain_mesh_gestures(&project, |_| true, queued_hit)
                .is_err()
        );
        assert!(
            app.asset_ui.completed_picks.is_empty() && app.asset_ui.pending_pick.is_none(),
            "stale input must not revive after a later reconciliation"
        );
        assert_eq!(app.session.document, before);
        assert_eq!(app.session.revision, revision + 1);
        let (mut app, project, template) = queued_fixture();
        for (x, p) in [(10., 0.2), (70., 0.7)] {
            app.asset_ui
                .queue_mesh_actions(
                    &[
                        PaintAction::Begin(screen(x, p), InputOrigin::Native),
                        PaintAction::End,
                    ],
                    &template,
                )
                .unwrap();
        }
        app.drain_mesh_gestures(&project, |_| true, queued_hit)
            .unwrap();
        assert_eq!(app.session.revision, 2);
    }
    #[test]
    fn queued_gesture_capacity_rejects_without_authored_edits() {
        let (mut app, _, template) = queued_fixture();
        for _ in 0..64 {
            app.asset_ui
                .queue_mesh_actions(
                    &[
                        PaintAction::Begin(screen(10., 0.2), InputOrigin::Native),
                        PaintAction::End,
                    ],
                    &template,
                )
                .unwrap();
        }
        assert!(
            app.asset_ui
                .queue_mesh_actions(
                    &[
                        PaintAction::Begin(screen(10., 0.2), InputOrigin::Native),
                        PaintAction::End
                    ],
                    &template
                )
                .is_err()
        );
        assert_eq!(app.session.revision, 0);
        let (mut app, _, template) = queued_fixture();
        app.asset_ui
            .queue_mesh_actions(
                &[
                    PaintAction::Begin(screen(10., 0.2), InputOrigin::Native),
                    PaintAction::End,
                ],
                &template,
            )
            .unwrap();
        app.asset_ui
            .queue_mesh_actions(
                &[PaintAction::Begin(screen(70., 0.7), InputOrigin::Native)],
                &template,
            )
            .unwrap();
        let more = vec![PaintAction::Sample(screen(71., 0.8)); 99_999];
        assert!(app.asset_ui.queue_mesh_actions(&more, &template).is_err());
        assert!(app.asset_ui.completed_picks.is_empty() && app.asset_ui.pending_pick.is_none());
        assert_eq!(app.session.revision, 0);
    }
    #[test]
    fn queued_opacity_leases_share_storage_and_reject_extra_context_before_binding() {
        let (mut app, project, mut template) = queued_fixture();
        for _ in 0..2 {
            app.asset_ui
                .queue_mesh_actions(
                    &[
                        PaintAction::Begin(screen(10., 0.2), InputOrigin::Native),
                        PaintAction::End,
                    ],
                    &template,
                )
                .unwrap();
        }
        let maps = |value| {
            crate::asset::runtime::MaterialMaps::from([(
                1,
                Arc::new(EvaluatedSet {
                    texture_set_id: 1,
                    resolution: [8, 8],
                    maps: BTreeMap::from([(
                        Channel::Opacity,
                        Arc::new(crate::pixels::Pixels::new(8, 8, 4, vec![value; 256]).unwrap()),
                    )]),
                }),
            )])
        };
        let first =
            crate::asset::render::PickSnapshot::from_scene(&project, &maps(1.), false, 0).unwrap();
        app.asset_ui.bind_pick_snapshot(first, 0, 1024).unwrap();
        assert!(Arc::ptr_eq(
            app.asset_ui.completed_picks[0].snapshot.as_ref().unwrap(),
            app.asset_ui.completed_picks[1].snapshot.as_ref().unwrap()
        ));
        let input = app.asset_view_state()["input"].clone();
        let expected = json!({"contact_event_version":1,"text_event_version":1,"events_pending":0,"active":false,"pending_gestures":0,"queued_gestures":2,"point_count":2,"pick_running":false,"retained_pick_bytes":1024,"notice":"","command_pending":false,"preparation":null});
        // Preserve every input/storage invariant while allowing additive tool metadata.
        for (field, value) in expected.as_object().unwrap() {
            assert_eq!(&input[field], value, "{field}");
        }
        template.source_revision = 1;
        app.asset_ui
            .queue_mesh_actions(
                &[
                    PaintAction::Begin(screen(70., 0.7), InputOrigin::Native),
                    PaintAction::End,
                ],
                &template,
            )
            .unwrap();
        let next =
            crate::asset::render::PickSnapshot::from_scene(&project, &maps(0.5), false, 0).unwrap();
        assert!(app.asset_ui.bind_pick_snapshot(next, 1, 1024).is_err());
        assert!(app.asset_ui.completed_picks[2].snapshot.is_none());
        assert_eq!(app.session.revision, 0);
    }
    #[test]
    fn pending_positions_keep_canvas_origin_size_and_camera_but_not_lighting_binding() {
        let pending = pending();
        assert!(pending.matches_canvas(pending.rect, pending.size, &pending.settings, 1.));
        assert!(!pending.matches_canvas(
            pending.rect.translate(egui::vec2(5., 0.)),
            pending.size,
            &pending.settings,
            1.
        ));
        assert!(!pending.matches_canvas(pending.rect, pending.size, &pending.settings, 2.));
        assert!(!pending.matches_canvas(pending.rect, [120, 100], &pending.settings, 1.));
        let mut settings = pending.settings.clone();
        settings.exposure += 1.;
        settings.light_intensity += 1.;
        assert!(pending.matches_canvas(pending.rect, pending.size, &settings, 1.));
        settings.camera.eye[0] += 1.;
        assert!(!pending.matches_canvas(pending.rect, pending.size, &settings, 1.));
    }
    #[test]
    fn deferred_surface_samples_keep_position_force_pairs_and_reject_gaps() {
        let pending = pending();
        let hit = |pixel: [f32; 2]| {
            Some(crate::asset::mesh::SurfacePoint {
                mesh_hash: "mesh".into(),
                triangle: pixel[0] as u32,
                barycentric: [1., 0., 0.],
                position: [0.; 3],
                normal: [0., 0., 1.],
                uv: pixel,
                material: 0,
                part: 0,
            })
        };
        let samples = test_surface_samples(&pending, 0, false, hit).unwrap();
        assert_eq!(
            samples
                .iter()
                .map(|sample| (sample.triangle, sample.pressure))
                .collect::<Vec<_>>(),
            vec![(0, 0.2), (1, 0.8)]
        );
        assert!(
            test_surface_samples(&pending, 0, false, |pixel| if pixel[0] == 0. {
                hit(pixel)
            } else {
                None
            })
            .is_err()
        );
        assert!(test_surface_samples(&pending, 1, false, hit).is_err());
    }
    #[test]
    fn uv_canvas_records_ordered_contact_force_without_mouse_emulation() {
        let mut app = Workbench::demo().unwrap();
        let mesh = crate::asset::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "pressure",
        )
        .unwrap();
        let mut project = crate::asset::AssetProject::new(mesh, [64, 32]).unwrap();
        project.texture_sets[0]
            .layers
            .push(crate::asset::MaterialLayer::new(
                2,
                "Paint",
                MaterialOperation::Paint {
                    base: None,
                    strokes: vec![],
                },
            ));
        let mut document = app.session.document.clone();
        document.set_asset(project.clone()).unwrap();
        app.session = crate::session::EditorSession::new(document);
        app.selected = Some(2);
        let ctx = egui::Context::default();
        let frame = |app: &mut Workbench, events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400., 300.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| app.asset_uv_canvas(ui, &project, 1));
                },
            );
        };
        frame(&mut app, vec![]);
        let rect = app.workspace.regions["asset-uv-canvas"];
        let at = |x, y| {
            egui::pos2(
                rect.left() + rect.width() * x,
                rect.top() + rect.height() * y,
            )
        };
        frame(
            &mut app,
            vec![
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(7),
                    phase: egui::TouchPhase::Start,
                    pos: at(0.2, 0.3),
                    force: Some(0.2),
                },
                egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(7),
                    phase: egui::TouchPhase::Move,
                    pos: at(0.8, 0.7),
                    force: Some(0.8),
                },
            ],
        );
        let active = app
            .asset_ui
            .active
            .as_ref()
            .expect("native contact starts a paint gesture");
        let StrokePath::Uv { points } = &active.stroke.path else {
            panic!("UV stroke expected")
        };
        assert_eq!(points.len(), 2);
        for (actual, want) in points.iter().zip([[0.2, 0.7, 0.2], [0.8, 0.3, 0.8]]) {
            for (a, b) in actual.iter().zip(want) {
                assert!((a - b).abs() < 1e-6);
            }
        }
        let before = app.session.document.clone();
        let revision = app.session.revision;
        frame(
            &mut app,
            vec![egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: egui::TouchId(7),
                phase: egui::TouchPhase::Cancel,
                pos: at(0.8, 0.7),
                force: None,
            }],
        );
        assert!(app.asset_ui.active.is_none());
        assert_eq!(app.session.document, before);
        assert_eq!(app.session.revision, revision);
        for phase in [egui::TouchPhase::Start, egui::TouchPhase::End] {
            frame(
                &mut app,
                vec![egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(8),
                    phase,
                    pos: at(0.5, 0.5),
                    force: Some(0.4),
                }],
            );
        }
        assert_eq!(app.session.revision, revision + 1);
        let result = app
            .session
            .command(
                "paint.strokes",
                json!({"texture_set_id":1,"layer_id":2}),
                &std::env::current_dir().unwrap(),
            )
            .unwrap();
        assert_eq!(result["total"], 1);
        let recorded: Vec<[f32; 3]> =
            serde_json::from_value(result["strokes"][0]["path"]["points"].clone()).unwrap();
        assert_eq!(recorded, vec![[0.5, 0.5, 0.4]]);
        app.session.undo(app.session.revision).unwrap();
        assert_eq!(app.session.document, before);
        app.session.redo(app.session.revision).unwrap();
        app.asset_ui.paint_mask = true;
        for phase in [egui::TouchPhase::Start, egui::TouchPhase::End] {
            frame(
                &mut app,
                vec![egui::Event::Touch {
                    device_id: egui::TouchDeviceId(1),
                    id: egui::TouchId(9),
                    phase,
                    pos: at(0.5, 0.5),
                    force: Some(0.2),
                }],
            );
        }
        let layer = app
            .session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 2)
            .unwrap();
        assert_eq!(layer.mask.strokes.len(), 1);
        assert!(
            matches!(&layer.mask.strokes[0].path,StrokePath::Uv {points} if points == &vec![[0.5,0.5,0.2]])
        );
    }
    #[test]
    fn pending_gesture_cancels_before_picking_when_target_or_view_changes() {
        let target = GestureTarget {
            revision: 1,
            set: 1,
            layer: 2,
            mode: PaintMode::Paint,
            paint_mask: false,
            mesh_view: true,
        };
        for changed in [
            GestureTarget {
                mesh_view: false,
                ..target
            },
            GestureTarget { layer: 3, ..target },
            GestureTarget { set: 2, ..target },
            GestureTarget {
                revision: 2,
                ..target
            },
            GestureTarget {
                paint_mask: true,
                ..target
            },
            GestureTarget {
                mode: PaintMode::Erase,
                ..target
            },
        ] {
            let mut ui = AssetUi {
                pending_pick: Some(pending()),
                ..Default::default()
            };
            assert!(ui.cancel_changed_gesture(changed));
            assert!(ui.pending_pick.is_none());
            assert!(
                !ui.cancel_changed_gesture(target),
                "returning to original context cannot revive cancelled input"
            );
        }
        let mut ui = AssetUi {
            pending_pick: Some(pending()),
            pick_color: true,
            ..Default::default()
        };
        ui.pending_pick.as_mut().unwrap().intent.pick_color = true;
        assert!(
            !ui.cancel_changed_gesture(target),
            "a deliberate deferred color pick remains valid"
        );
        assert!(ui.pending_pick.is_some());
        ui.pick_color = false;
        assert!(ui.cancel_changed_gesture(target));
        assert!(ui.pending_pick.is_none());
    }
    #[test]
    fn replacing_documents_clears_gestures_but_preserves_view_preferences() {
        let mut ui = AssetUi {
            mesh_view: false,
            ..Default::default()
        };
        ui.pending_pick = Some(pending());
        ui.reset_document_drafts();
        assert!(!ui.mesh_view);
        assert!(ui.pending_pick.is_none());
        assert!(ui.active.is_none());
        assert!(ui.polygon.is_none());
    }
    #[test]
    fn active_gesture_cannot_finish_into_a_changed_mask_layer_or_view() {
        let target = GestureTarget {
            revision: 1,
            set: 1,
            layer: 2,
            mode: PaintMode::Paint,
            paint_mask: false,
            mesh_view: true,
        };
        let mut ui = AssetUi::default();
        let make = || StrokeGesture {
            tool: None,
            origin: InputOrigin::Native,
            target,
            stroke: Stroke {
                protection: None,
                particles: None,
                sampling: None,
                projector: None,
                evaluator_version: 1,
                reference_resolution: [16, 16],
                mode: PaintMode::Paint,
                brush: Brush::default(),
                path: StrokePath::Surface {
                    mesh_hash: "mesh".into(),
                    points: vec![],
                    radius_world: 1.,
                },
                clone_offset: [0.; 2],
            },
        };
        ui.active = Some(make());
        assert!(!ui.cancel_changed_gesture(target));
        for changed in [
            GestureTarget {
                paint_mask: true,
                ..target
            },
            GestureTarget { layer: 3, ..target },
            GestureTarget {
                mesh_view: false,
                ..target
            },
            GestureTarget {
                mode: PaintMode::Erase,
                ..target
            },
            GestureTarget {
                revision: 2,
                ..target
            },
        ] {
            ui.active = Some(make());
            assert!(ui.cancel_changed_gesture(changed));
            assert!(ui.active.is_none());
        }
    }
    fn pending() -> PendingPick {
        let mesh = crate::asset::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "pending",
        )
        .unwrap();
        PendingPick {
            baked: None,
            mesh_view: true,
            gesture_id: 0,
            origin: InputOrigin::Native,
            intent: PickIntent {
                painting: true,
                paint_mask: false,
                pick_color: false,
                polygon_tool: false,
                mode: PaintMode::Paint,
            },
            revision: 1,
            source_revision: 1,
            source_scene: 0,
            snapshot: None,
            layer: Some(2),
            set: 1,
            pixels: vec![
                PaintSample {
                    position: egui::pos2(0., 0.),
                    pressure: 0.2,
                },
                PaintSample {
                    position: egui::pos2(1., 0.),
                    pressure: 0.8,
                },
            ],
            clicked: false,
            released: true,
            tool: None,
            mode: PaintMode::Paint,
            clone_offset: [0.; 2],
            size: [100, 100],
            settings: ViewSettings::framed(&mesh),
            rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100., 100.)),
            pixels_per_point: 1.,
        }
    }
    #[test]
    fn deferred_stroke_uses_first_hit_when_crossing_materials() {
        let pending = pending();
        let hit = pending
            .first_hit(|pixel| {
                Some(crate::asset::mesh::SurfacePoint {
                    mesh_hash: "mesh".into(),
                    triangle: pixel[0] as u32,
                    barycentric: [1., 0., 0.],
                    position: [0.; 3],
                    normal: [0., 0., 1.],
                    uv: pixel,
                    material: pixel[0] as u32,
                    part: 0,
                })
            })
            .unwrap();
        assert_eq!(
            hit.material, 0,
            "crossing into another material must preserve the initial stroke target"
        );
        assert_eq!(
            pending
                .pixels
                .iter()
                .map(|sample| [sample.position.x, sample.position.y])
                .collect::<Vec<_>>(),
            vec![[0., 0.], [1., 0.]],
            "buffered sample order stays authored order"
        );
    }
    #[test]
    fn deferred_gesture_rejects_changed_tool_or_mask_intent() {
        let pending = pending();
        assert!(pending.matches_intent(pending.intent));
        for intent in [
            PickIntent {
                paint_mask: true,
                ..pending.intent
            },
            PickIntent {
                pick_color: true,
                ..pending.intent
            },
            PickIntent {
                painting: false,
                ..pending.intent
            },
            PickIntent {
                polygon_tool: true,
                ..pending.intent
            },
            PickIntent {
                mode: PaintMode::Erase,
                ..pending.intent
            },
        ] {
            assert!(
                !pending.matches_intent(intent),
                "pending gesture must not be reinterpreted after an intent change"
            );
        }
    }
}
