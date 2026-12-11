use super::*;
use crate::asset::stabilization::{
    InputPoint, LazyMouseSettings, RawStrokeInput, StabilizationAlgorithm,
    StabilizedFootprintIntent, StabilizedStrokeRequest,
};
use crate::session::stabilized_paint::{NativePreparationGuard, PreparationId};

pub(super) struct NativeJob {
    pub pending: PendingPick,
    pub id: PreparationId,
    pub guard: NativePreparationGuard,
    pub points: usize,
    pub cancelled: bool,
    acknowledged: bool,
}

pub(super) struct PolygonApply {
    pub revision: u64,
    pub set: u64,
    pub layer: u64,
    pub stroke: Stroke,
    pub mask: bool,
    pub origin: InputOrigin,
    pub tool: crate::session::brush_tools::BrushToolSnapshot,
}

pub(super) struct PendingCommand {
    pub reply: mpsc::Receiver<crate::bridge::SharedReply>,
    request_id: Option<String>,
    epoch: u64,
    revision: u64,
    selection: (Option<u64>, Option<u64>),
    selection_epoch: u64,
    completion: CommandCompletion,
}

pub(super) struct PreparedReply {
    pending: PendingCommand,
    reply: crate::bridge::ReplySender,
}

pub(in crate::app) enum CommandCompletion {
    Layer,
    ConvertToPaint,
    MeshMaps,
    Resource(super::resources::ResourceResult),
    Open(std::path::PathBuf),
    ImportMesh,
    Projection {
        set: u64,
        root: std::path::PathBuf,
    },
    ProjectorImage {
        set: u64,
        layer: u64,
        generation: u64,
        channel: Option<Channel>,
    },
    MaterialImage {
        set: u64,
        layer: u64,
        revision: u64,
        channel: Channel,
        draft: Box<MaterialOperation>,
    },
}

impl PendingPick {
    pub(super) fn stabilized_request(&mut self, project: &crate::asset::AssetProject) -> Result<StabilizedStrokeRequest, String> {
        let tool = self
            .tool
            .as_ref()
            .ok_or("Missing captured stabilization draft")?;
        let settings = &tool.settings;
        let resolution = project.texture_set(self.set)?.resolution;
        let points = std::mem::take(&mut self.pixels)
            .into_iter()
            .map(|sample| InputPoint {
                position: [sample.position.x, sample.position.y],
                pressure: sample.pressure,
            })
            .collect();
        let input = if self.mesh_view {
            let footprint = match settings.footprint {
                BrushFootprint::Legacy => {
                    let (low, high) = project.mesh.bounds();
                    let extent = (glam::Vec3::from(high) - glam::Vec3::from(low)).max_element();
                    StabilizedFootprintIntent::Legacy {
                        radius_world: settings.brush.radius
                            / resolution[0].max(resolution[1]) as f32
                            * extent,
                        reach: settings.surface_reach,
                    }
                }
                BrushFootprint::Mesh { alignment, sizing } => StabilizedFootprintIntent::Explicit {
                    alignment,
                    sizing,
                    reach: settings.surface_reach,
                },
            };
            RawStrokeInput::Screen {
                points,
                mesh_hash: project.mesh.sha256.clone(),
                view: crate::asset::CapturedBrushView {
                    camera: self.settings.camera.clone(),
                    viewport: self.size,
                },
                footprint,
            }
        } else {
            RawStrokeInput::Uv { points }
        };
        Ok(StabilizedStrokeRequest {
            protection: None,
            particles: settings
                .particles
                .clone()
                .map(crate::asset::particles::ParticleStroke::intent),
            sampling: sampling::intent(tool, self.mode),
            projector: if self.mesh_view {
                tool.projector.capture(
                    &project.mesh.sha256,
                    crate::asset::CapturedBrushView {
                        camera: self.settings.camera.clone(),
                        viewport: self.size,
                    },
                )?
            } else {
                None
            },
            reference_resolution: resolution,
            mode: self.mode,
            brush: settings.brush.clone(),
            clone_offset: self.clone_offset,
            settings: LazyMouseSettings {
                algorithm: StabilizationAlgorithm::LazyMouseV1,
                distance: if self.mesh_view {
                    settings.stabilization.screen_distance
                } else {
                    settings.stabilization.uv_distance
                },
                finish: settings.stabilization.finish,
            },
            input,
        })
    }
}

impl Workbench {
    pub(super) fn native_layer_pending_controls(&mut self, ui: &mut egui::Ui) {
        let Some(request) = self
            .asset_ui
            .pending_command
            .as_ref()
            .and_then(|pending| pending.request_id.clone())
        else {
            return;
        };
        if self.screen_selection_pending_controls(ui, &request)
            || self.resource_pending_controls(ui, &request)
            || self.mesh_map_pending_controls(ui, &request)
        {
            return;
        }
        if self
            .asset_ui
            .pending_command
            .as_ref()
            .is_some_and(|pending| matches!(pending.completion, CommandCompletion::ConvertToPaint))
        {
            ui.label("Converting texture to Paint…");
        }
        let button = ui.button("Cancel layer change");
        self.workspace
            .regions
            .insert("asset-layer-cancel".into(), button.rect);
        if button.clicked() {
            match self.session.command("paint.preparation.cancel",
                json!({"expected_revision":self.session.revision,"session_id":self.session.session_id,
                    "target_request_id":request}), &std::env::current_dir().unwrap_or_default()) {
                Ok(_) => self.workspace.notice = "Layer change cancellation requested; waiting for the worker.".into(),
                Err(error) => self.workspace.notice = error,
            }
        }
    }

    pub(super) fn queue_baked_native(&mut self, pending: PendingPick) -> Result<(), String> {
        let count = self.asset_ui.completed_picks.len()
            + usize::from(self.asset_ui.pending_pick.is_some())
            + usize::from(self.asset_ui.stabilized_job.is_some())
            + 1;
        let points = pending.point_count()
            + self
                .asset_ui
                .completed_picks
                .iter()
                .chain(self.asset_ui.pending_pick.iter())
                .map(PendingPick::point_count)
                .sum::<usize>()
            + self
                .asset_ui
                .stabilized_job
                .as_ref()
                .map_or(0, |job| job.points);
        if count > 64 || points > 100_000 {
            self.asset_ui.cancel_input();
            return Err("Pending input exceeds 64 gestures or 100000 samples. Finish the pending strokes and retry.".into());
        }
        self.asset_ui.completed_picks.push_back(pending);
        Ok(())
    }
    pub(super) fn queue_prepared_polygon(
        &mut self,
        ui: &egui::Ui,
        revision: u64,
        set: u64,
        layer: u64,
        stroke: Stroke,
        mask: bool,
    ) -> Result<(), String> {
        if self.asset_ui.polygon_apply.is_some() {
            return Err(
                "A polygon is already waiting to finish. Wait or cancel before applying another."
                    .into(),
            );
        }
        let origin = ui
            .ctx()
            .pointer_interact_pos()
            .and_then(|position| {
                self.workspace
                    .paint_frame
                    .as_ref()
                    .and_then(|frame| frame.released_pointer_origin(position))
            })
            .unwrap_or(InputOrigin::Native);
        self.asset_ui.polygon_apply = Some(PolygonApply {
            revision,
            set,
            layer,
            stroke,
            mask,
            origin,
            tool: self.session.brush_tool_snapshot(set, layer)?,
        });
        Ok(())
    }

    pub(super) fn capture_prepared_polygon(
        &mut self,
        rect: egui::Rect,
        settings: ViewSettings,
        mesh_view: bool,
        pixels_per_point: f32,
    ) -> Result<(), String> {
        let Some(apply) = self.asset_ui.polygon_apply.take() else {
            return Ok(());
        };
        let mode = apply.stroke.mode;
        let clone_offset = apply.stroke.clone_offset;
        let pending = PendingPick {
            baked: Some(apply.stroke),
            mesh_view,
            gesture_id: 0,
            origin: apply.origin,
            intent: PickIntent {
                painting: true,
                paint_mask: apply.mask,
                pick_color: false,
                polygon_tool: true,
                mode,
            },
            revision: apply.revision,
            source_revision: apply.revision,
            source_scene: 0,
            snapshot: None,
            layer: Some(apply.layer),
            set: apply.set,
            pixels: vec![],
            clicked: false,
            released: true,
            tool: Some(apply.tool),
            mode,
            clone_offset,
            size: [
                rect.width().round().max(1.) as u32,
                rect.height().round().max(1.) as u32,
            ],
            settings,
            rect,
            pixels_per_point,
        };
        self.queue_baked_native(pending)
    }
    pub(super) fn drive_uv_prepared(
        &mut self,
        project: &crate::asset::AssetProject,
        rect: egui::Rect,
        density: f32,
    ) -> Result<(), String> {
        let size = [
            rect.width().round().max(1.) as u32,
            rect.height().round().max(1.) as u32,
        ];
        let settings = ViewSettings::framed(&project.mesh);
        let changed = self
            .asset_ui
            .completed_picks
            .iter()
            .chain(
                self.asset_ui
                    .stabilized_job
                    .iter()
                    .filter(|job| !job.cancelled)
                    .map(|job| &job.pending),
            )
            .any(|pending| !pending.matches_canvas(rect, size, &settings, density));
        if changed {
            return Err("Canvas changed during stroke preparation. Start a new stroke.".into());
        }
        self.validate_mesh_bindings(None)?;
        self.drive_stabilized_paint(project)?;
        Ok(())
    }
    pub(super) fn defer_native_asset_command(
        &mut self,
        method: &str,
        params: Value,
        root: std::path::PathBuf,
    ) -> Result<(), String> {
        self.defer_native_asset_completion(method, params, root, CommandCompletion::Layer)
    }

    pub(in crate::app) fn defer_native_asset_completion(
        &mut self,
        method: &str,
        params: Value,
        root: std::path::PathBuf,
        completion: CommandCompletion,
    ) -> Result<(), String> {
        self.begin_native_asset_completion(method, params, root, completion, None)
    }

    pub(super) fn defer_native_mask_command(
        &mut self,
        params: Value,
        settings: crate::session::stabilized_paint::NativeMaskSettings,
    ) -> Result<(), String> {
        let root = self
            .bridge
            .as_ref()
            .map(|bridge| bridge.session.workspace.clone())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        self.begin_native_asset_completion(
            "asset.layer.update",
            params,
            root,
            CommandCompletion::Layer,
            Some(settings),
        )
    }

    fn begin_native_asset_completion(
        &mut self,
        method: &str,
        mut params: Value,
        root: std::path::PathBuf,
        completion: CommandCompletion,
        mask_settings: Option<crate::session::stabilized_paint::NativeMaskSettings>,
    ) -> Result<(), String> {
        if self.asset_ui.pending_command.is_some() || self.asset_ui.stabilized_job.is_some() {
            return Err(
                "A layer change is finishing. Wait for it, then repeat this action.".into(),
            );
        }
        self.asset_ui.next_command_id = self
            .asset_ui
            .next_command_id
            .checked_add(1)
            .ok_or("Native command limit reached. Save and restart.")?;
        params["expected_revision"] = json!(self.session.revision);
        params["session_id"] = json!(self.session.session_id);
        params["request_id"] = json!(format!("native-layer-{}", self.asset_ui.next_command_id));
        let (reply, receiver) = crate::bridge::reply_channel();
        self.asset_ui.pending_command = Some(PendingCommand {
            reply: receiver,
            request_id: params["request_id"].as_str().map(str::to_owned),
            epoch: self.session.brush_document_epoch(),
            revision: self.session.revision,
            selection: (self.asset_ui.set, self.selected),
            selection_epoch: self.asset_ui.preset_selection_epoch,
            completion,
        });
        let request = crate::bridge::Request {
            prepared_identity: None,
            method: method.into(),
            params,
            reply,
            expires_at: std::time::Instant::now() + Duration::from_secs(120),
        };
        if let Some(settings) = mask_settings {
            self.session
                .defer_native_mask_settings(request, settings, root);
        } else {
            self.session.defer_stabilized_paint(request, root);
        }
        self.poll_native_asset_command();
        Ok(())
    }

    pub(in crate::app) fn defer_agent_asset_command(
        &mut self,
        mut request: crate::bridge::Request,
        root: std::path::PathBuf,
    ) {
        if self.asset_ui.prepared_replies.len() >= 64 {
            let _ = request.reply.send(Err(
                "Native prepared reply capacity reached. Wait for pending requests and retry."
                    .into(),
            ));
            return;
        }
        let completion = match request.method.as_str() {
            "project.open" | "project.load" => CommandCompletion::Open(
                root.join(request.params["path"].as_str().unwrap_or_default()),
            ),
            "asset.import" => CommandCompletion::ImportMesh,
            "asset.layer.convert_to_paint" => CommandCompletion::ConvertToPaint,
            _ => CommandCompletion::Layer,
        };
        let (reply, receiver) = crate::bridge::reply_channel();
        let external = std::mem::replace(&mut request.reply, reply);
        self.asset_ui.prepared_replies.push(PreparedReply {
            pending: PendingCommand {
                reply: receiver,
                request_id: request.params["request_id"].as_str().map(str::to_owned),
                epoch: self.session.brush_document_epoch(),
                revision: self.session.revision,
                selection: (self.asset_ui.set, self.selected),
                selection_epoch: self.asset_ui.preset_selection_epoch,
                completion,
            },
            reply: external,
        });
        self.session.defer_stabilized_paint(request, root);
    }

    fn apply_prepared_completion(&mut self, pending: &PendingCommand, value: &Value) {
        let replacement = matches!(
            pending.completion,
            CommandCompletion::Open(_) | CommandCompletion::ImportMesh
        );
        let epoch = if replacement {
            pending.epoch.checked_add(1)
        } else {
            Some(pending.epoch)
        };
        let revision_matches = pending.revision.checked_add(1) == Some(self.session.revision)
            || (matches!(
                pending.completion,
                CommandCompletion::Projection { .. }
                    | CommandCompletion::ProjectorImage { .. }
                    | CommandCompletion::MaterialImage { .. }
                    | CommandCompletion::Resource(_)
                    | CommandCompletion::MeshMaps
            ) && pending.revision == self.session.revision);
        if epoch != Some(self.session.brush_document_epoch())
            || value["revision"].as_u64() != Some(self.session.revision)
            || !revision_matches
        {
            return;
        }
        let selection_current = pending.selection == (self.asset_ui.set, self.selected)
            && pending.selection_epoch == self.asset_ui.preset_selection_epoch;
        match &pending.completion {
            CommandCompletion::MeshMaps if selection_current => {
                self.asset_ui.mesh_maps.accept(value);
                self.workspace.notice.clear();
                self.error = None;
                return;
            }
            CommandCompletion::Resource(kind) if selection_current => {
                self.asset_ui.resources.accept(*kind, value);
                self.workspace.notice = if value.get("replaced_uses").is_some() {
                    format!(
                        "Updated {} recorded image uses. Next-stroke tool images are configured separately.",
                        value["replaced_uses"].as_u64().unwrap_or(0)
                    )
                } else {
                    String::new()
                };
                self.error = None;
                return;
            }
            CommandCompletion::Open(path) => {
                self.asset_ui.reset_document_view();
                self.selected = None;
                self.evaluation = None;
                self.reset_reconstruction_runtime();
                self.workspace.project_path = Some(path.clone());
                self.workspace.saved = Some(self.session.document.clone());
                self.preferences_document_opened(Some(path));
                if self.session.document.asset.is_none() {
                    self.dirty_at = Some(std::time::Instant::now());
                }
            }
            CommandCompletion::ImportMesh => {
                self.asset_ui.reset_document_view();
                self.selected = None;
                self.workspace.project_path = None;
                self.workspace.saved = None;
                self.preferences_document_opened(None);
            }
            CommandCompletion::Layer if selection_current => {
                if let Some(layer) = value["selected_layer"].as_u64() {
                    self.selected = Some(layer);
                }
            }
            CommandCompletion::ConvertToPaint
                if selection_current && value["selected_layer"].as_u64() == self.selected =>
            {
                self.workspace.notice = "Texture converted. Paint or erase on this layer. Undo restores its projection placement.".into();
                self.error = None;
                return;
            }
            CommandCompletion::Projection { set, root } if selection_current => {
                let params = projection_layer_params(*set, value["resource"].clone());
                if let Err(error) =
                    self.defer_native_asset_command("asset.layer.add", params, root.clone())
                {
                    self.workspace.notice = error;
                    return;
                }
            }
            CommandCompletion::ProjectorImage {
                set,
                layer,
                generation,
                channel,
            } if selection_current => {
                if let Err(error) =
                    self.bind_projector_image(*set, *layer, *generation, *channel, value)
                {
                    self.workspace.notice = error;
                    return;
                }
            }
            CommandCompletion::MaterialImage {
                set,
                layer,
                revision,
                channel,
                draft,
            } if selection_current => {
                if let Err(error) = self
                    .bind_material_projection_image(*set, *layer, *revision, *channel, draft, value)
                {
                    self.workspace.notice = error;
                    return;
                }
            }
            _ => return,
        }
        self.workspace.notice.clear();
        self.error = None;
    }

    fn poll_native_asset_command(&mut self) {
        let mut waiting = Vec::new();
        for pending in std::mem::take(&mut self.asset_ui.prepared_replies) {
            match pending.pending.reply.try_recv() {
                Ok(result) => {
                    if let Some(value) = result.success_fields() {
                        self.apply_prepared_completion(&pending.pending, value);
                    }
                    let _ = pending.reply.send_shared(result);
                }
                Err(mpsc::TryRecvError::Empty) => waiting.push(pending),
                Err(mpsc::TryRecvError::Disconnected) => {
                    let _ = pending
                        .reply
                        .send(Err("Prepared command worker disconnected".into()));
                }
            }
        }
        self.asset_ui.prepared_replies.extend(waiting);
        let Some(pending) = &self.asset_ui.pending_command else {
            return;
        };
        let result = match pending.reply.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => crate::bridge::SharedReply::from_owned(Err(
                "Layer change worker disconnected. Inspect the document and retry.".into(),
            )),
        };
        let pending = self.asset_ui.pending_command.take().unwrap();
        if let Some(value) = result.success_fields() {
            self.apply_prepared_completion(&pending, value);
        } else if pending.epoch == self.session.brush_document_epoch()
            && let Some(error) = result.error()
        {
            self.workspace.notice = error.to_owned();
        }
    }

    pub(in crate::app) fn poll_native_preparations(&mut self) {
        self.session.poll_stabilized_paint();
        self.poll_native_recovery();
        self.poll_native_asset_command();
        let Some(mut job) = self.asset_ui.stabilized_job.take() else {
            return;
        };
        if job.cancelled {
            self.session.cancel_native_preparation(job.id);
        }
        if let Some(status) = self.session.native_preparation_status(job.id) {
            if let Some(revision) = status.committed_revision
                && !job.acknowledged
            {
                self.acknowledge_stabilized_revision(&job.pending, revision);
                job.pending.revision = revision;
                job.acknowledged = true;
            }
            if job.cancelled && status.state.is_terminal() {
                return;
            }
        }
        self.asset_ui.stabilized_job = Some(job);
    }

    fn acknowledge_stabilized_revision(&mut self, source: &PendingPick, revision: u64) {
        if let Some((draft_revision, ..)) = &mut self.asset_ui.polygon
            && *draft_revision == source.revision
        {
            *draft_revision = revision;
        }
        if let Some(active) = &mut self.asset_ui.active
            && active.target.revision == source.revision
        {
            active.target.revision = revision;
        }
        for binding in [
            &mut self.workspace.pending_input_revision,
            &mut self.workspace.pending_frame_revision,
        ] {
            if *binding == Some(source.revision) {
                *binding = Some(revision);
            }
        }
        for queued in self
            .asset_ui
            .completed_picks
            .iter_mut()
            .chain(self.asset_ui.pending_pick.iter_mut())
        {
            if queued.revision == source.revision {
                queued.revision = revision;
            }
            if queued.snapshot.is_none()
                && queued.source_revision == source.source_revision
                && queued.source_scene == source.source_scene
            {
                queued.snapshot = source.snapshot.clone();
            }
        }
    }

    pub(super) fn drive_stabilized_paint(
        &mut self,
        project: &crate::asset::AssetProject,
    ) -> Result<bool, String> {
        self.poll_native_preparations();
        if let Some(job) = &self.asset_ui.stabilized_job {
            if job.cancelled {
                return Ok(true);
            }
            let id = job.id;
            let mut guard = job.guard.clone();
            guard.canvas_epoch = self.asset_ui.canvas_epoch;
            guard.selection_epoch = self.asset_ui.preset_selection_epoch;
            if job.pending.tool.is_some() {
                let tool = self
                    .session
                    .brush_tool_snapshot(guard.binding.texture_set_id, guard.binding.layer_id)?;
                guard.binding = tool.binding;
                guard.tool_generation = tool.tool_generation;
            }
            let result = self.session.finalize_native_preparation(id, &guard);
            self.poll_native_preparations();
            match result {
                Ok(Some(_)) => {
                    self.asset_ui.stabilized_job = None;
                }
                Ok(None) => return Ok(true),
                Err(error) => {
                    if let Some(job) = &mut self.asset_ui.stabilized_job {
                        job.cancelled = true;
                    }
                    return Err(error);
                }
            }
        }
        let enabled = self
            .asset_ui
            .completed_picks
            .front()
            .is_some_and(|pending| {
                pending.baked.is_some()
                    || pending
                        .tool
                        .as_ref()
                        .is_some_and(|tool| tool.settings.stabilization.enabled)
            });
        if !enabled {
            return Ok(false);
        }
        if self
            .asset_ui
            .pick_worker
            .as_ref()
            .is_some_and(|worker| worker.busy())
        {
            return Ok(true);
        }
        let front = self.asset_ui.completed_picks.front().unwrap();
        if front.mesh_view && front.snapshot.is_none() && front.baked.is_none() {
            return Ok(true);
        }
        let mut pending = self.asset_ui.completed_picks.pop_front().unwrap();
        if let Some(stroke) = pending.baked.take() {
            if self.asset_ui.canvas_exhausted {
                return Err("Input identity limit reached. Save and restart.".into());
            }
            let points = match &stroke.path {
                StrokePath::Uv { points } => points.len(),
                StrokePath::UvPolygon { points } => points.len(),
                path => path.surface_points().map_or(0, |points| points.len()),
            };
            self.asset_ui.next_gesture_id = self
                .asset_ui
                .next_gesture_id
                .checked_add(1)
                .ok_or("Gesture identity limit reached. Save and restart.")?;
            pending.gesture_id = self.asset_ui.next_gesture_id;
            let binding = crate::session::brush_tools::BrushToolBinding {
                document_epoch: self.session.brush_document_epoch(),
                texture_set_id: pending.set,
                layer_id: pending.layer.ok_or("Missing native paint target")?,
            };
            let guard = NativePreparationGuard {
                quick_mask: pending
                    .tool
                    .as_ref()
                    .map(|tool| tool.quick_mask.clone())
                    .unwrap_or_default(),
                binding,
                tool_generation: pending.tool.as_ref().map_or(0, |tool| tool.tool_generation),
                selection_epoch: self.asset_ui.preset_selection_epoch,
                gesture_id: pending.gesture_id,
                canvas_epoch: self.asset_ui.canvas_epoch,
            };
            let id = self.session.submit_native_prepared_stroke(
                pending.revision,
                pending.intent.paint_mask,
                stroke,
                guard.clone(),
            )?;
            self.asset_ui.stabilized_job = Some(NativeJob {
                pending,
                id,
                guard,
                points,
                cancelled: false,
                acknowledged: false,
            });
            return Ok(true);
        }
        let count = pending.pixels.len();
        let request = pending.stabilized_request(project)?;
        let tool = pending.tool.as_ref().ok_or("Missing captured stabilization draft")?;
        let guard = NativePreparationGuard {
            quick_mask: tool.quick_mask.clone(),
            binding: tool.binding,
            tool_generation: tool.tool_generation,
            selection_epoch: self.asset_ui.preset_selection_epoch,
            gesture_id: pending.gesture_id,
            canvas_epoch: self.asset_ui.canvas_epoch,
        };
        let id = self.session.submit_native_stabilized_stroke(
            pending.revision,
            pending.intent.paint_mask,
            request,
            pending.snapshot.clone(),
            pending.source_revision,
            guard.clone(),
        )?;
        self.asset_ui.stabilized_job = Some(NativeJob {
            pending,
            id,
            guard,
            points: count,
            cancelled: false,
            acknowledged: false,
        });
        Ok(true)
    }
}

#[cfg(test)]
mod shared_reply_tests {
    use super::*;

    #[test]
    fn native_deferred_relay_retains_shared_payload_identity() {
        let mut app = Workbench::demo().unwrap();
        let document = app.session.document.clone();
        for reply in [
            crate::bridge::SharedReply::from_owned(Ok(json!({"records":vec![17_u32;100_000]}))),
            crate::bridge::SharedReply::from_owned(Err("Prepared request rejected".into())),
        ] {
            let (sender, receiver) = crate::bridge::reply_channel();
            let (external, received) = crate::bridge::reply_channel();
            app.asset_ui.prepared_replies.push(PreparedReply {
                pending: PendingCommand {
                    reply: receiver,
                    request_id: None,
                    epoch: app.session.brush_document_epoch(),
                    revision: app.session.revision,
                    selection: (app.asset_ui.set, app.selected),
                    selection_epoch: app.asset_ui.preset_selection_epoch,
                    completion: CommandCompletion::Layer,
                },
                reply: external,
            });
            sender.send_shared(reply.clone()).unwrap();
            app.poll_native_asset_command();
            let forwarded = received.try_recv().unwrap();
            assert!(reply.ptr_eq(&forwarded), "Native relay copied the payload");
            assert!(app.asset_ui.prepared_replies.is_empty());
            assert_eq!(app.session.document, document);
        }
    }
}
