//! Bounded off-owner authoring preparation with guarded owner publication.
use super::brush_tools::BrushToolBinding;
pub(super) mod api;
pub(super) mod budget;
use serde::{Deserialize, Serialize};

/// Bounded native Layer Properties patch. Saved mask strokes stay in the
/// captured document and are copied only by the worker's authored candidate.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct NativeMaskSettings {
    pub selection: Option<u64>,
    pub image: Option<String>,
    pub inverted: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NativePreparationGuard {
    pub quick_mask: crate::asset::protection::QuickMaskSettings,
    pub binding: BrushToolBinding,
    pub tool_generation: u64,
    pub selection_epoch: u64,
    pub gesture_id: u64,
    pub canvas_epoch: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PreparationId(pub u64);
#[derive(Clone, Debug, PartialEq)]
pub struct NativePreparationOutcome {
    pub revision: u64,
    pub selected_layer: u64,
    pub stroke_count: usize,
    pub no_hit: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreparationState {
    Preparing,
    ReadyToCommit,
    Retiring,
    Complete,
    Error,
    Cancelled,
    Conflict,
}
impl PreparationState {
    fn phase(self) -> &'static str {
        match self {
            Self::Preparing => "preparing",
            Self::ReadyToCommit => "ready_to_commit",
            Self::Retiring => "retiring",
            Self::Complete => "complete",
            Self::Error => "error",
            Self::Cancelled => "cancelled",
            Self::Conflict => "conflict",
        }
    }
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Complete | Self::Error | Self::Cancelled | Self::Conflict
        )
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct PreparationProgress {
    pub phase: String,
    pub input_records: usize,
    pub canonical_operations: usize,
    pub rays: usize,
    pub validated_dabs: usize,
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PreparationStatus {
    pub state: PreparationState,
    pub cancel_requested: bool,
    pub committed_revision: Option<u64>,
    pub progress: PreparationProgress,
    pub error: Option<String>,
}

use super::EditorSession;
use crate::asset::stabilization::control::{Counters, ScratchBudget, WorkControl};
use crate::bridge::SharedReply;
use crate::{
    asset::{
        self, MaterialOperation, Stroke, StrokePath,
        picking::PickSnapshot,
        stabilization::{RawStrokeInput, StabilizedStrokeRequest},
    },
    document::Document,
    history::History,
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

struct Prepared {
    draft: Option<api::PreparedDraft>,
    resolved: bool,
    document: Document,
    history: History,
    changed: bool,
    outcome: NativePreparationOutcome,
    response: Option<serde_json::Value>,
    response_retirement: Option<crate::bridge::disposal::Ticket>,
    response_capacity: Option<(asset::stabilization::control::ScratchPermit, usize)>,
    generated: Option<api::Generated>,
    open: Option<api::ProjectOpen>,
}
struct Retirement {
    document: Option<Document>,
    history: Option<History>,
    _lease: Option<asset::archive::ProjectLease>,
    _discarded: Option<Box<Prepared>>,
    recovery_lease: Option<crate::storage::DirectoryLease>,
}
impl Retirement {
    fn release(self) {
        drop(self.document);
        drop(self.history);
        drop(self._lease);
        drop(self._discarded);
        drop(self.recovery_lease);
    }
    fn empty() -> Self {
        Self {
            document: None,
            history: None,
            _lease: None,
            _discarded: None,
            recovery_lease: None,
        }
    }
    fn discard(prepared: Prepared) -> Self {
        Self {
            _discarded: Some(Box::new(prepared)),
            ..Self::empty()
        }
    }
}
struct Pending {
    id: PreparationId,
    api: Option<api::ApiPending>,
    counters: Arc<Counters>,
    source_revision: u64,
    history_generation: u64,
    guard: NativePreparationGuard,
    tool_required: bool,
    cancel: Arc<AtomicBool>,
    deadline: Instant,
    receiver: mpsc::Receiver<Result<Prepared, SharedReply>>,
    ready: Option<Result<Prepared, SharedReply>>,
    retire: Option<mpsc::SyncSender<Retirement>>,
    retired: mpsc::Receiver<()>,
    join: Option<thread::JoinHandle<()>>,
    status: PreparationStatus,
    outcome: Option<Result<NativePreparationOutcome, SharedReply>>,
    failure: Option<SharedReply>,
    error_fallback: SharedReply,
}
#[derive(Default)]
pub(super) struct PreparationQueue {
    next_id: u64,
    resolved_assets: BTreeMap<usize, (std::sync::Weak<asset::AssetProject>, bool)>,
    scratch: ScratchBudget,
    summaries: BTreeMap<String, api::Summary>,
    generated: std::collections::VecDeque<api::Generated>,
    pending: Option<Pending>,
    terminal: BTreeMap<
        PreparationId,
        (
            PreparationStatus,
            Result<NativePreparationOutcome, SharedReply>,
        ),
    >,
}
impl PreparationQueue {
    pub(super) fn remember_document(&mut self, document: &Document, resolved: bool) {
        self.resolved_assets
            .retain(|_, (project, _)| project.strong_count() != 0);
        if let Some(project) = &document.asset {
            self.resolved_assets.insert(
                Arc::as_ptr(project) as usize,
                (Arc::downgrade(project), resolved),
            );
        }
    }
    fn document_requires_preparation(&self, document: &Document) -> bool {
        document.asset.as_ref().is_some_and(|project| {
            self.resolved_assets
                .get(&(Arc::as_ptr(project) as usize))
                .filter(|(known, _)| known.ptr_eq(&Arc::downgrade(project)))
                .is_none_or(|(_, resolved)| *resolved)
        })
    }
    pub(super) fn reserved_target(&self) -> Option<(u64, u64, bool)> {
        self.pending.as_ref().map(|pending| {
            (
                pending.guard.binding.texture_set_id,
                pending.guard.binding.layer_id,
                pending.status.state == PreparationState::Retiring,
            )
        })
    }
}
impl Drop for PreparationQueue {
    fn drop(&mut self) {
        if let Some(mut pending) = self.pending.take() {
            pending.cancel.store(true, Ordering::Release);
            let ready = if pending.outcome.is_none() {
                pending
                    .ready
                    .take()
                    .or_else(|| pending.receiver.recv().ok())
                    .and_then(Result::ok)
            } else {
                None
            };
            if let Some(sender) = pending.retire.take() {
                let garbage = match ready {
                    Some(prepared) => Retirement::discard(prepared),
                    None => Retirement::empty(),
                };
                let _ = sender.send(garbage);
            }
            if let Some(join) = pending.join.take() {
                let _ = join.join();
            }
        }
    }
}
struct StrokePreparationContext<'a> {
    base: Document,
    history: History,
    expected_revision: u64,
    mask: bool,
    replacement: Option<usize>,
    source: Option<Arc<PickSnapshot>>,
    guard: &'a NativePreparationGuard,
    gpu: Option<crate::gpu::GpuContext>,
}
fn run_native(
    context: StrokePreparationContext<'_>,
    request: StabilizedStrokeRequest,
    cancel: &dyn Fn() -> bool,
    control: &mut WorkControl,
) -> Result<Prepared, String> {
    let StrokePreparationContext {
        base,
        history,
        expected_revision,
        mask,
        replacement,
        source,
        guard,
        gpu,
    } = context;
    if cancel() {
        return Err("Stroke preparation cancelled".into());
    }
    let project = base.asset.as_ref().ok_or("Import a mesh before painting")?;
    let stroke = resolve_stabilized_path(project, guard.binding.texture_set_id, request, source.as_deref(), cancel, control)?;
    prepare_stroke_candidate(
        base,
        history,
        expected_revision,
        mask,
        replacement,
        stroke,
        true,
        guard,
        cancel,
        control,
        gpu.as_ref(),
    )
}
pub(crate) fn resolve_stabilized_path(
    project: &asset::AssetProject, set: u64, request: StabilizedStrokeRequest,
    source: Option<&PickSnapshot>, cancel: &dyn Fn() -> bool, control: &mut WorkControl,
) -> Result<Option<Stroke>, String> {
    if let Some(protection) = &request.protection
        && matches!(request.input, RawStrokeInput::Uv { .. })
    {
        protection.validate_cancellable(project, cancel)?;
        control.charge(protection.heap_bytes().saturating_mul(2))?;
    }
    if let Some(projector) = &request.projector
        && matches!(request.input, RawStrokeInput::Uv { .. })
    {
        projector.validate(project)?;
        control.charge(
            projector
                .mesh_hash
                .capacity()
                .saturating_add(projector.settings.heap_bytes()),
        )?;
    }
    control.charge(
        asset::stabilization::control::json::tree_storage::<asset::Channel, [f32; 4]>(
            request.brush.channels.len(),
        )
        .saturating_add(request.brush.alpha.as_ref().map_or(0, String::capacity)),
    )?;
    if let RawStrokeInput::Screen { mesh_hash, .. } = &request.input {
        control.charge(mesh_hash.capacity())?;
    }
    Ok(match &request.input {
        RawStrokeInput::Uv { .. } => {
            let StabilizedStrokeRequest {
                protection,
                particles,
                sampling,
                projector,
                reference_resolution,
                mode,
                brush,
                clone_offset,
                settings,
                input,
            } = request;
            let RawStrokeInput::Uv { points } = input else {
                unreachable!()
            };
            let path = asset::stabilization::prepare_uv_controlled(
                settings,
                points,
                reference_resolution,
                &brush,
                cancel,
                control,
            )?;
            Some(Stroke {
                protection,
                particles,
                sampling,
                projector,
                evaluator_version: 2,
                reference_resolution,
                mode,
                brush,
                clone_offset,
                path: StrokePath::UvStabilized(path),
            })
        }
        RawStrokeInput::Screen { .. } => asset::stabilization::screen::prepare_screen_controlled(
            project,
            set,
            request,
            source
                .ok_or("Surface stabilization is awaiting captured opacity")?,
            cancel,
            control,
        )?,
    })
}
#[allow(clippy::too_many_arguments)]
fn prepare_stroke_candidate(
    base: Document,
    mut history: History,
    expected_revision: u64,
    mask: bool,
    replacement: Option<usize>,
    stroke: Option<Stroke>,
    generated_here: bool,
    guard: &NativePreparationGuard,
    cancel: &dyn Fn() -> bool,
    control: &mut WorkControl,
    gpu: Option<&crate::gpu::GpuContext>,
) -> Result<Prepared, String> {
    let mut stroke = stroke;
    let project = base.asset.as_ref().ok_or("Import a mesh before painting")?;
    let target = project.layer(guard.binding.texture_set_id, guard.binding.layer_id)?;
    let original_count = if mask {
        target.mask.strokes.len()
    } else {
        let MaterialOperation::Paint { strokes, .. } = &target.operation else {
            return Err("Select a Paint layer before drawing".into());
        };
        strokes.len()
    };
    let existing_bytes = if stroke.is_some() {
        budget::project_clone_bytes(project, cancel)?
    } else {
        0
    };
    if guard.quick_mask.is_active()
        && let Some(stroke) = &mut stroke
    {
        let faces = guard
            .quick_mask
            .selection
            .and_then(|id| project.selections.iter().find(|s| s.id == id))
            .map_or(0, |s| s.triangles.len());
        let excluded = guard
            .quick_mask
            .excluded_selection
            .and_then(|id| project.selections.iter().find(|s| s.id == id))
            .map_or(0, |s| s.triangles.len());
        control.charge(
            faces
                .saturating_add(excluded)
                .saturating_add(guard.quick_mask.excluded_parts.len())
                .saturating_mul(4)
                .saturating_add(1024),
        )?;
        if cancel() {
            return Err("Stroke preparation cancelled".into());
        }
        stroke.protection = guard.quick_mask.capture_cancellable(project, cancel)?;
        stroke.evaluator_version = 2;
    }
    let added_bytes = stroke
        .as_ref()
        .map(|stroke| budget::stroke_storage(std::slice::from_ref(stroke), 1, cancel))
        .transpose()?
        .unwrap_or(0);
    if existing_bytes
        .checked_add(added_bytes)
        .is_none_or(|bytes| bytes > asset::stabilization::PREPARATION_BYTES)
    {
        return Err(
            "Preparation scratch budget exceeded; shorten input or reduce the batch".into(),
        );
    }
    control
        .charge(existing_bytes.saturating_add(budget::document_metadata_bytes(&base, cancel)?))?;
    let mut candidate = base.clone();
    if let Some(stroke) = &mut stroke {
        asset::particles::prepare(
            project,
            guard.binding.texture_set_id,
            stroke,
            cancel,
            control,
        )?;
    }
    if let Some(stroke) = &mut stroke
        && stroke.mode.samples_material()
    {
        if mask {
            return Err(
                "Material sampling tools paint content; turn Paint selected layer mask Off".into(),
            );
        }
        control.charge(existing_bytes)?;
        let resources = asset::sampling::prepare(
            project,
            guard.binding.texture_set_id,
            guard.binding.layer_id,
            expected_revision,
            stroke,
            gpu.ok_or("Material sampling needs a GPU authoring session")?,
            cancel,
            control,
        )?;
        Arc::make_mut(candidate.asset.as_mut().unwrap())
            .resources
            .extend(resources);
    }
    let generated = if generated_here {
        stroke
            .as_ref()
            .map(|stroke| {
                api::Generated::new(
                    guard.binding.texture_set_id,
                    guard.binding.layer_id,
                    mask,
                    stroke,
                )
            })
            .transpose()?
    } else {
        None
    };
    if stroke.is_some() && replacement.is_none() {
        control.charge(
            original_count
                .max(2)
                .saturating_mul(2 * std::mem::size_of::<Stroke>()),
        )?;
    }
    if generated.is_some() {
        control.charge(std::mem::size_of::<api::Generated>() + 64)?;
    }
    let changed = stroke.is_some();
    if let Some(stroke) = stroke {
        candidate
            .asset
            .as_ref()
            .unwrap()
            .validate_strokes_with_work(std::slice::from_ref(&stroke), cancel, &control.counters)?;
        let layer = Arc::make_mut(
            candidate
                .asset
                .as_mut()
                .ok_or("Import a mesh before painting")?,
        )
        .layer_mut(guard.binding.texture_set_id, guard.binding.layer_id)?;
        let strokes = if mask {
            &mut layer.mask.strokes
        } else {
            let MaterialOperation::Paint { strokes, .. } = &mut layer.operation else {
                return Err("Select a Paint layer before drawing".into());
            };
            strokes
        };
        if let Some(index) = replacement {
            *strokes
                .get_mut(index)
                .ok_or("Unknown replacement stroke index")? = stroke;
        } else {
            strokes.push(stroke);
        }
        candidate.validate_with_work(cancel, &control.counters, &control.scratch)?;
        if cancel() {
            return Err("Stroke preparation cancelled".into());
        }
        history.record_prepared(base, cancel, control)?;
    }
    let revision = if changed {
        expected_revision
            .checked_add(1)
            .ok_or("Revision limit reached")?
    } else {
        expected_revision
    };

    Ok(Prepared {
        draft: None,
        resolved: false,
        document: candidate,
        history,
        changed,
        outcome: NativePreparationOutcome {
            revision,
            selected_layer: guard.binding.layer_id,
            stroke_count: original_count + usize::from(changed && replacement.is_none()),
            no_hit: !changed,
        },
        response: None,
        response_retirement: None,
        response_capacity: None,
        generated,
        open: None,
    })
}
enum NativeWork {
    Recovery(crate::recovery::RecoveryCandidate),
    Stabilized {
        mask: bool,
        request: StabilizedStrokeRequest,
    },
    Baked {
        mask: bool,
        stroke: Stroke,
    },
}
impl EditorSession {
    pub fn stabilization_scratch_budget(&self) -> ScratchBudget {
        self.stabilized_paint.scratch.clone()
    }
    pub(crate) fn submit_native_stabilized_stroke(
        &mut self,
        expected_revision: u64,
        mask: bool,
        request: StabilizedStrokeRequest,
        source: Option<Arc<PickSnapshot>>,
        source_revision: u64,
        guard: NativePreparationGuard,
    ) -> Result<PreparationId, String> {
        if source_revision > expected_revision {
            return Err("Captured source revision is newer than the target".into());
        }
        self.submit_native_work(
            expected_revision,
            NativeWork::Stabilized { mask, request },
            source,
            guard,
        )
    }
    pub(crate) fn submit_native_prepared_stroke(
        &mut self,
        expected_revision: u64,
        mask: bool,
        stroke: Stroke,
        guard: NativePreparationGuard,
    ) -> Result<PreparationId, String> {
        self.submit_native_work(
            expected_revision,
            NativeWork::Baked { mask, stroke },
            None,
            guard,
        )
    }
    pub(crate) fn defer_native_recovery(
        &mut self,
        expected_revision: u64,
        expected_document_epoch: u64,
        candidate: crate::recovery::RecoveryCandidate,
    ) -> Result<(PreparationId, mpsc::Receiver<crate::bridge::SharedReply>), String> {
        if expected_document_epoch != self.brush_document_epoch() {
            return Err("Recovery document binding became stale".into());
        }
        let guard = NativePreparationGuard {
            quick_mask: Default::default(),
            binding: BrushToolBinding {
                document_epoch: expected_document_epoch,
                texture_set_id: 0,
                layer_id: 0,
            },
            tool_generation: 0,
            selection_epoch: self.brush_selection_epoch,
            gesture_id: 0,
            canvas_epoch: 0,
        };
        let id = self.submit_native_work(
            expected_revision,
            NativeWork::Recovery(candidate),
            None,
            guard,
        )?;
        let (sender, receiver) = crate::bridge::reply_channel();
        self.stabilized_paint.pending.as_mut().unwrap().api =
            Some(api::ApiPending::native_recovery(id, sender));
        Ok((id, receiver))
    }
    fn submit_native_work(
        &mut self,
        expected_revision: u64,
        work: NativeWork,
        source: Option<Arc<PickSnapshot>>,
        guard: NativePreparationGuard,
    ) -> Result<PreparationId, String> {
        self.poll_stabilized_paint();
        if self.stabilized_paint.pending.is_some() {
            return Err("Stroke preparation is busy through worker retirement".into());
        }
        self.check_revision(expected_revision)?;
        let recovering = matches!(work, NativeWork::Recovery(_));
        if self.read_only && !recovering {
            return Err("Project is open read-only".into());
        }
        self.check_brush_epoch_capacity()?;
        let non_paint_mask = matches!(&work, NativeWork::Baked { mask: true, .. })
            && !matches!(
                self.asset()?
                    .layer(guard.binding.texture_set_id, guard.binding.layer_id)?
                    .operation,
                MaterialOperation::Paint { .. }
            );
        let tool_required = !non_paint_mask && !recovering;
        if !recovering {
            self.check_native_preparation_guard(&guard, tool_required)?;
        }
        let error_fallback = api::shared_result(
            Err("Preparation scratch budget exceeded; shorten input or reduce the batch".into()),
            &self.stabilized_paint.scratch,
            &|| false,
        )?;
        let worker_fallback = error_fallback.clone();
        let (history_generation, history) = self.history.preparation_snapshot()?;
        let id = PreparationId(
            self.stabilized_paint
                .next_id
                .checked_add(1)
                .ok_or("Preparation identity limit reached")?,
        );
        let source_capacity = self.stabilized_paint.scratch.reserve(
            budget::document_metadata_bytes(&self.document, &|| false)?
                .saturating_add(guard.quick_mask.heap_bytes().saturating_mul(2)),
        )?;
        let base = self.document.clone();
        let sampling_gpu = self.gpu.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let deadline = Instant::now() + Duration::from_secs(120);
        let (sender, receiver) = mpsc::sync_channel(1);
        let (retire, retirement) = mpsc::sync_channel::<Retirement>(1);
        let (retired_sender, retired) = mpsc::sync_channel(1);
        let worker_guard = guard.clone();
        let counters = Arc::new(Counters::default());
        let mut control = WorkControl::new(self.stabilized_paint.scratch.clone(), counters.clone());
        control.retain(source_capacity);
        #[cfg(test)]
        let delivery_gate = self.acceptance_stabilized_gate.clone();
        #[cfg(test)]
        let retirement_gate = self.acceptance_stabilized_retirement_gate.clone();
        #[cfg(test)]
        let force_panic = self.acceptance_stabilized_panic;
        #[cfg(test)]
        let disconnect = self.acceptance_stabilized_disconnect;
        let join = thread::Builder::new()
            .name("stabilized-paint".into())
            .spawn(move || {
                let retained_source = source.clone();
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    #[cfg(test)]
                    if force_panic {panic!("Injected preparation worker panic")}
                    let cancel = || worker_cancel.load(Ordering::Acquire) || Instant::now() >= deadline;
                    match work {
                        NativeWork::Recovery(candidate) => {
                            let (document,recovered_revision,lease) = crate::recovery::load_prepared_work(&candidate,&cancel,&mut control)?;
                            let changed = !document.same_authored_cancellable(&base,&cancel)?;
                            let revision = if changed {expected_revision.checked_add(1).ok_or("Revision limit reached")?} else {expected_revision};
                            let mut history = history;
                            if changed {history.record_prepared(base,&cancel,&mut control)?;}

                            Ok(Prepared {draft:None,resolved:false,document,history,changed,generated:None,
                                response_retirement:None,response_capacity:None,response:Some(serde_json::json!({"revision":revision,"recovered_revision":recovered_revision})),
                                outcome:NativePreparationOutcome {revision,selected_layer:0,stroke_count:0,no_hit:false},
                                open:Some(api::ProjectOpen {lease:None,reuse_path:None,saved_hash:String::new(),read_only:false,recovery_lease:Some(lease)})})
                        }
                        NativeWork::Stabilized { mask, request } => run_native(
                            StrokePreparationContext {
                                gpu:sampling_gpu,
                                base,
                                history,
                                expected_revision,
                                mask,
                                replacement: None,
                                source,
                                guard: &worker_guard,
                            },
                            request,
                            &cancel,
                            &mut control,
                        ),
                        NativeWork::Baked { mask, stroke } => {
                            control.charge(budget::stroke_storage(std::slice::from_ref(&stroke),1,&cancel)?)?;
                            prepare_stroke_candidate(base,history,expected_revision,mask,None,Some(stroke),false,&worker_guard,&cancel,&mut control,sampling_gpu.as_ref())
                        }
                    }
                }))
                .unwrap_or_else(|_| Err("Stroke preparation worker panicked".into()))
                .and_then(|prepared| api::admit_response(prepared,&control.scratch))
                .map_err(|error| api::shared_error(error,&control.scratch,&worker_fallback));
                #[cfg(test)]
                delivery_gate.pause();
                #[cfg(test)]
                if disconnect {drop(result);drop(sender);drop(retained_source);drop(control);let _=retired_sender.send(());return;}
                if sender.send(result).is_ok()
                    && let Ok(retired) = retirement.recv()
                {
                    #[cfg(test)]
                    retirement_gate.pause();
                    retired.release();
                }
                drop(retained_source);
                drop(control);
                let _ = retired_sender.send(());
            })
            .map_err(|error| error.to_string())?;
        self.stabilized_paint.next_id = id.0;
        self.stabilized_paint.pending = Some(Pending {
            id,
            api: None,
            counters,
            source_revision: expected_revision,
            history_generation,
            guard,
            tool_required,
            cancel,
            deadline,
            receiver,
            ready: None,
            retire: Some(retire),
            retired,
            join: Some(join),
            status: PreparationStatus {
                state: PreparationState::Preparing,
                cancel_requested: false,
                committed_revision: None,
                progress: PreparationProgress {
                    phase: "preparing".into(),
                    ..Default::default()
                },
                error: None,
            },
            outcome: None,
            failure: None,
            error_fallback,
        });
        Ok(id)
    }
    fn check_native_preparation_guard(
        &mut self,
        guard: &NativePreparationGuard,
        tool_required: bool,
    ) -> Result<(), String> {
        if !tool_required {
            let layer = self
                .asset()?
                .layer(guard.binding.texture_set_id, guard.binding.layer_id)?;
            if guard.tool_generation != 0
                || guard.binding.document_epoch != self.brush_document_epoch()
                || self.brush_selection_epoch != guard.selection_epoch
                || matches!(layer.operation, MaterialOperation::Paint { .. })
            {
                return Err("Native mask target became stale".into());
            }
            return Ok(());
        }
        let current =
            self.brush_tool_snapshot(guard.binding.texture_set_id, guard.binding.layer_id)?;
        if current.binding != guard.binding
            || current.tool_generation != guard.tool_generation
            || self.brush_selection_epoch != guard.selection_epoch
        {
            return Err("Native stroke target or tool became stale".into());
        }
        Ok(())
    }
    pub(crate) fn native_preparation_status(&self, id: PreparationId) -> Option<PreparationStatus> {
        self.stabilized_paint
            .pending
            .as_ref()
            .filter(|pending| pending.id == id)
            .map(|pending| {
                let mut status = pending.status.clone();
                status.error = pending
                    .failure
                    .as_ref()
                    .and_then(SharedReply::error)
                    .map(str::to_owned);
                status
            })
            .or_else(|| {
                self.stabilized_paint
                    .terminal
                    .get(&id)
                    .map(|(status, outcome)| {
                        let mut status = status.clone();
                        status.error = outcome
                            .as_ref()
                            .err()
                            .and_then(SharedReply::error)
                            .map(str::to_owned);
                        status
                    })
            })
    }
    pub(super) fn cancel_prepared_preset(&mut self) {
        if let Some(id) = self
            .stabilized_paint
            .pending
            .as_ref()
            .filter(|pending| pending.api.as_ref().is_some_and(|api| api.is_preset()))
            .map(|pending| pending.id)
        {
            self.cancel_native_preparation(id);
        }
    }
    pub(crate) fn cancel_native_preparation(&mut self, id: PreparationId) {
        if let Some(pending) = self
            .stabilized_paint
            .pending
            .as_mut()
            .filter(|pending| pending.id == id && pending.status.committed_revision.is_none())
        {
            pending.cancel.store(true, Ordering::Release);
            pending.status.cancel_requested = true;
            pending.status.state = PreparationState::Retiring;
        }
    }
    pub fn poll_stabilized_paint(&mut self) {
        let Some(pending) = &mut self.stabilized_paint.pending else {
            return;
        };
        let [input_records, canonical_operations, rays, validated_dabs] =
            pending.counters.snapshot();
        pending.status.progress = PreparationProgress {
            phase: pending.status.state.phase().into(),
            input_records,
            canonical_operations,
            rays,
            validated_dabs,
        };
        if let Some(api) = &mut pending.api
            && api.expire_waiters()
            && pending.status.committed_revision.is_none()
        {
            pending.cancel.store(true, Ordering::Release);
            pending.status.cancel_requested = true;
            pending.failure = Some(api::shared_error(
                "Unidentified project-open RPC expired before publication".into(),
                &self.stabilized_paint.scratch,
                &pending.error_fallback,
            ));
        }
        if pending.status.committed_revision.is_none() && Instant::now() >= pending.deadline {
            pending.cancel.store(true, Ordering::Release);
            pending.status.cancel_requested = true;
            pending.status.state = PreparationState::Retiring;
        }
        if pending.ready.is_none() && pending.outcome.is_none() {
            match pending.receiver.try_recv() {
                Ok(result) => {
                    pending.ready = Some(result);
                    if !pending.status.cancel_requested {
                        pending.status.state = PreparationState::ReadyToCommit;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    pending.ready = Some(Err(api::shared_error(
                        "Stroke preparation worker disconnected".into(),
                        &self.stabilized_paint.scratch,
                        &pending.error_fallback,
                    )));
                }
            }
        }
        let failure = if pending.status.cancel_requested && pending.ready.is_some() {
            Some(pending.failure.clone().unwrap_or_else(|| {
                api::shared_error(
                    "Stroke preparation cancelled or operation deadline exceeded".into(),
                    &self.stabilized_paint.scratch,
                    &pending.error_fallback,
                )
            }))
        } else {
            pending
                .ready
                .as_ref()
                .and_then(|result| result.as_ref().err().cloned())
        };
        if let Some(error) = failure {
            let ready = pending.ready.take();
            if let Some(sender) = pending.retire.take() {
                let garbage = ready.and_then(Result::ok);
                let _ = sender.send(match garbage {
                    Some(prepared) => Retirement::discard(prepared),
                    None => Retirement::empty(),
                });
            }
            pending.status.state = PreparationState::Retiring;
            pending.failure = Some(error.clone());
            pending.outcome = Some(Err(error));
        }
        if pending.outcome.is_some()
            && !matches!(pending.retired.try_recv(), Err(mpsc::TryRecvError::Empty))
        {
            let mut pending = self.stabilized_paint.pending.take().unwrap();
            if let Some(join) = pending.join.take() {
                let _ = join.join();
            }
            let outcome = pending.outcome.take().unwrap();
            pending.status.state = if pending.status.committed_revision.is_some() || outcome.is_ok()
            {
                PreparationState::Complete
            } else if pending
                .failure
                .as_ref()
                .and_then(SharedReply::error)
                .is_some_and(|error| error.starts_with("Project revision conflict"))
            {
                PreparationState::Conflict
            } else if pending.status.cancel_requested {
                PreparationState::Cancelled
            } else {
                PreparationState::Error
            };
            pending.status.progress.phase = pending.status.state.phase().into();
            if self.stabilized_paint.terminal.len() >= 64 {
                self.stabilized_paint.terminal.pop_first();
            }
            let native_terminal = pending
                .api
                .as_ref()
                .is_none_or(api::ApiPending::is_native_recovery);
            if let Some(api) = pending.api.take() {
                self.finish_preparation_receipt(
                    api,
                    pending.source_revision,
                    pending.status.clone(),
                    outcome.clone(),
                );
            }
            if native_terminal {
                self.stabilized_paint
                    .terminal
                    .insert(pending.id, (pending.status, outcome));
            }
        }
        let api_ready = self
            .stabilized_paint
            .pending
            .as_ref()
            .filter(|pending| {
                pending.api.is_some() && pending.status.state == PreparationState::ReadyToCommit
            })
            .map(|pending| pending.id);
        if let Some(id) = api_ready {
            let _ = self.finalize_preparation(id, None);
        }
    }
    pub(crate) fn finalize_native_preparation(
        &mut self,
        id: PreparationId,
        current: &NativePreparationGuard,
    ) -> Result<Option<NativePreparationOutcome>, String> {
        self.poll_stabilized_paint();
        self.finalize_preparation(id, Some(current))
    }
    fn finalize_preparation(
        &mut self,
        id: PreparationId,
        current: Option<&NativePreparationGuard>,
    ) -> Result<Option<NativePreparationOutcome>, String> {
        if let Some((_, outcome)) = self.stabilized_paint.terminal.get(&id) {
            return outcome
                .clone()
                .map(Some)
                .map_err(|error| error.error().unwrap().to_owned());
        }
        let pending = self
            .stabilized_paint
            .pending
            .as_ref()
            .filter(|pending| pending.id == id)
            .ok_or("Unknown native preparation identity")?;
        if pending.status.committed_revision.is_some() || pending.outcome.is_some() {
            return Ok(None);
        }
        let guard_result = if pending.guard.binding.document_epoch != self.brush_document_epoch() {
            Err("Project revision conflict: document binding changed during preparation".into())
        } else if current.is_some_and(|current| pending.guard != *current) {
            Err("Native canvas changed during preparation".into())
        } else {
            self.check_revision(pending.source_revision).and_then(|_| {
                if self.read_only && !pending.api.as_ref().is_some_and(|api| api.is_read_only()) {
                    Err("Project is open read-only".into())
                } else {
                    Ok(())
                }
            })
        };
        let guard_result = guard_result.and_then(|_| {
            if let Some(Ok(prepared)) = &pending.ready
                && let Some(open) = &prepared.open
                && open
                    .reuse_path
                    .as_ref()
                    .is_some_and(|path| self.lease.as_ref().is_none_or(|lease| &lease.path != path))
            {
                return Err("Project ownership changed during preparation".into());
            }
            Ok(())
        });
        let guard_result = guard_result.and_then(|_| {
            if let Some(Ok(prepared)) = &pending.ready
                && let Some(draft) = &prepared.draft
            {
                let key = (
                    draft.snapshot.binding.texture_set_id,
                    draft.snapshot.binding.layer_id,
                );
                if self
                    .brush_tools
                    .entries
                    .get(&key)
                    .is_none_or(|(generation, _, _)| *generation != draft.snapshot.tool_generation)
                    || draft
                        .selection
                        .is_some_and(|selection| selection != self.brush_selection_epoch)
                {
                    return Err("Preset target or draft changed; inspect and reconcile".into());
                }
                if draft.settings != draft.snapshot.settings
                    && self.brush_tools.generation == u64::MAX
                {
                    return Err("Brush generation limit reached".into());
                }
            }
            Ok(())
        });
        let tool_required = pending.tool_required;
        let guard_result = guard_result
            .and_then(|_| {
                if let Some(current) = current {
                    self.check_native_preparation_guard(current, tool_required)
                } else {
                    Ok(())
                }
            })
            .and_then(|_| self.check_brush_epoch_capacity());
        if let Err(error) = guard_result {
            self.cancel_native_preparation(id);
            if let Some(pending) = &mut self.stabilized_paint.pending {
                pending.failure = Some(api::shared_error(
                    error,
                    &self.stabilized_paint.scratch,
                    &pending.error_fallback,
                ));
            }
            self.poll_stabilized_paint();
            return Ok(None);
        }
        let pending = self.stabilized_paint.pending.as_mut().unwrap();
        if !self.history.preparation_matches(pending.history_generation) {
            pending.cancel.store(true, Ordering::Release);
            pending.status.cancel_requested = true;
            pending.failure = Some(api::shared_error(
                "History changed during preparation; inspect and reconcile".into(),
                &self.stabilized_paint.scratch,
                &pending.error_fallback,
            ));
            return Ok(None);
        }
        let Some(result) = pending.ready.take() else {
            return Ok(None);
        };
        let mut prepared = result.map_err(|error| error.error().unwrap().to_owned())?;
        if let Some(draft) = prepared.draft.take() {
            let generation = if draft.settings != draft.snapshot.settings {
                self.brush_tools.generation + 1
            } else {
                draft.snapshot.tool_generation
            };
            self.brush_tools.generation = self.brush_tools.generation.max(generation);
            let key = (
                draft.snapshot.binding.texture_set_id,
                draft.snapshot.binding.layer_id,
            );
            let mut radii = self.brush_tools.entries[&key].2.clone();
            radii.record(&draft.settings);
            self.brush_tools
                .entries
                .insert(key, (generation, draft.settings, radii));
            if let Some(response) = &mut prepared.response {
                response["tool_generation"] = serde_json::json!(generation);
            }
        }
        self.stabilized_paint
            .resolved_assets
            .retain(|_, (project, _)| project.strong_count() != 0);
        if let Some(project) = &prepared.document.asset {
            self.stabilized_paint.resolved_assets.insert(
                Arc::as_ptr(project) as usize,
                (Arc::downgrade(project), prepared.resolved),
            );
        }
        let outcome = prepared.outcome.clone();
        if let Some(api) = &mut pending.api {
            api.result = prepared.response.take().map(|value| {
                let (capacity, bytes) = prepared
                    .response_capacity
                    .take()
                    .expect("Worker admitted response capacity");
                crate::bridge::SharedReply::charged(
                    Ok(value),
                    capacity,
                    bytes,
                    prepared
                        .response_retirement
                        .take()
                        .expect("Worker reserved response retirement"),
                )
            });
        }
        if let Some(generated) = prepared.generated {
            if self.stabilized_paint.generated.len() >= 4096 {
                self.stabilized_paint.generated.pop_front();
            }
            self.stabilized_paint.generated.push_back(generated);
        }
        let opening = prepared.open.is_some();
        let retirement = if prepared.changed || opening {
            let old_history = self
                .history
                .replace_prepared(pending.history_generation, prepared.history)?;
            let previous = std::mem::replace(&mut self.document, prepared.document);
            let mut old_lease = None;
            let mut recovery_lease = None;
            if let Some(open) = prepared.open {
                recovery_lease = open.recovery_lease;
                if open.reuse_path.is_none() {
                    old_lease = std::mem::replace(&mut self.lease, open.lease);
                }
                if let Some(lease) = &mut self.lease {
                    lease.saved_hash = open.saved_hash;
                }
                self.read_only = open.read_only;
            }
            self.revision = outcome.revision;
            pending.status.committed_revision = Some(self.revision);
            Retirement {
                document: Some(previous),
                history: Some(old_history),
                _lease: old_lease,
                _discarded: None,
                recovery_lease,
            }
        } else {
            Retirement {
                document: Some(prepared.document),
                history: Some(prepared.history),
                ..Retirement::empty()
            }
        };
        pending.status.state = PreparationState::Retiring;
        pending.outcome = Some(Ok(outcome));
        if let Some(sender) = pending.retire.take() {
            let _ = sender.send(retirement);
        }
        if opening {
            self.stabilized_paint.generated.clear();
            self.reset_brush_tools()?;
        } else {
            self.reconcile_brush_tools()?;
        }
        self.queue_asset();
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset::{
        AssetProject, MaterialLayer, mesh,
        stabilization::{InputPoint, LazyMouseSettings},
    };
    pub(super) fn fixture() -> (
        EditorSession,
        NativePreparationGuard,
        StabilizedStrokeRequest,
    ) {
        let mesh = mesh::from_obj(
            b"v 0 0 0\nv 2 0 0\nv 0 2 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "prepared",
        )
        .unwrap();
        let mut project = AssetProject::new(mesh, [128, 128]).unwrap();
        project.texture_sets[0].layers.push(MaterialLayer::new(
            3,
            "Paint",
            MaterialOperation::Paint {
                base: None,
                strokes: vec![],
            },
        ));
        let mut document = Document::default();
        document.set_asset(project).unwrap();
        let mut session = EditorSession::new(document);
        let snapshot = session.brush_tool_snapshot(1, 3).unwrap();
        let guard = NativePreparationGuard {
            quick_mask: Default::default(),
            binding: snapshot.binding,
            tool_generation: snapshot.tool_generation,
            selection_epoch: 0,
            gesture_id: 1,
            canvas_epoch: 1,
        };
        let request = StabilizedStrokeRequest {
            protection: None,
            particles: None,
            sampling: None,
            projector: None,
            reference_resolution: [128, 128],
            mode: asset::PaintMode::Paint,
            brush: asset::Brush::default(),
            clone_offset: [0.; 2],
            settings: LazyMouseSettings {
                distance: 2.,
                ..Default::default()
            },
            input: RawStrokeInput::Uv {
                points: vec![
                    InputPoint {
                        position: [0.1, 0.1],
                        pressure: 1.,
                    },
                    InputPoint {
                        position: [0.8, 0.1],
                        pressure: 1.,
                    },
                ],
            },
        };
        (session, guard, request)
    }
    fn wait(session: &mut EditorSession, id: PreparationId, state: PreparationState) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            session.poll_stabilized_paint();
            if session
                .native_preparation_status(id)
                .is_some_and(|status| status.state == state)
            {
                return;
            }
            assert!(Instant::now() < deadline, "waiting for {state:?}");
            thread::yield_now();
        }
    }
    #[test]
    fn native_ready_stages_until_current_canvas_guard_then_publishes_once() {
        let (mut session, guard, request) = fixture();
        let before = session.document.clone();
        let id = session
            .submit_native_stabilized_stroke(0, false, request, None, 0, guard.clone())
            .unwrap();
        wait(&mut session, id, PreparationState::ReadyToCommit);
        assert_eq!(session.document, before);
        assert_eq!(session.revision, 0);
        assert_eq!(session.history.counts(), (0, 0));
        assert!(session.check_brush_input(1, 3).is_err());
        assert!(
            session
                .finalize_native_preparation(id, &guard)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            session
                .native_preparation_status(id)
                .unwrap()
                .committed_revision,
            Some(1)
        );
        assert_eq!(session.revision, 1);
        assert_eq!(session.history.counts(), (1, 0));
        session.cancel_native_preparation(id);
        wait(&mut session, id, PreparationState::Complete);
        assert_eq!(
            session
                .native_preparation_status(id)
                .unwrap()
                .progress
                .phase,
            "complete"
        );
        let outcome = session
            .finalize_native_preparation(id, &guard)
            .unwrap()
            .unwrap();
        assert_eq!(outcome.revision, 1);
        assert_eq!(outcome.stroke_count, 1);
        assert!(!outcome.no_hit);
        assert!(session.check_brush_input(1, 3).is_ok());
        assert_eq!(session.history.counts(), (1, 0));
    }
    #[test]
    fn quick_mask_is_captured_by_worker_and_survives_clearing_the_draft() {
        let (mut session, mut guard, request) = fixture();
        let settings = asset::protection::QuickMaskSettings {
            enabled: true,
            inverted: true,
            ..Default::default()
        };
        let current = session
            .update_quick_mask(guard.binding, guard.tool_generation, settings.clone())
            .unwrap();
        guard.tool_generation = current.tool_generation;
        guard.quick_mask = settings;
        let id = session
            .submit_native_stabilized_stroke(0, false, request, None, 0, guard.clone())
            .unwrap();
        wait(&mut session, id, PreparationState::ReadyToCommit);
        assert_eq!(session.revision, 0);
        session.finalize_native_preparation(id, &guard).unwrap();
        wait(&mut session, id, PreparationState::Complete);
        session.finalize_native_preparation(id, &guard).unwrap();
        let current = session.brush_tool_snapshot(1, 3).unwrap();
        session
            .update_quick_mask(current.binding, current.tool_generation, Default::default())
            .unwrap();
        let layer = session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 3)
            .unwrap();
        let MaterialOperation::Paint { strokes, .. } = &layer.operation else {
            panic!("paint")
        };
        assert!(strokes[0].protection.as_ref().unwrap().inverted);
        assert_eq!(session.revision, 1);
        assert_eq!(session.history.counts(), (1, 0));
        let bytes = asset::archive::encode(&session.document).unwrap();
        let reopened = asset::archive::decode(&bytes).unwrap();
        assert_eq!(reopened, session.document);
    }
    #[test]
    fn cancel_and_invalid_canvas_win_before_ready_publication() {
        for invalidate in [false, true] {
            let (mut session, mut guard, request) = fixture();
            let before = session.document.clone();
            let id = session
                .submit_native_stabilized_stroke(0, false, request, None, 0, guard.clone())
                .unwrap();
            wait(&mut session, id, PreparationState::ReadyToCommit);
            if invalidate {
                guard.canvas_epoch += 1;
                assert!(
                    session
                        .finalize_native_preparation(id, &guard)
                        .unwrap()
                        .is_none()
                );
            } else {
                session.cancel_native_preparation(id);
            }
            wait(&mut session, id, PreparationState::Cancelled);
            assert!(session.finalize_native_preparation(id, &guard).is_err());
            assert_eq!(session.document, before);
            assert_eq!(session.revision, 0);
            assert_eq!(session.history.counts(), (0, 0));
        }
    }
    #[test]
    fn stabilized_api_schema_accepts_raw_request_and_recovery_commands() {
        let (session, _, request) = fixture();
        let params = serde_json::json!({"session_id":session.session_id,"request_id":"raw-1",
            "expected_revision":0,"texture_set_id":1,"layer_id":3,"request":request});
        super::super::schema::validate_parameters("paint.stabilized_stroke", &params, false)
            .unwrap();
        super::super::schema::validate_parameters(
            "paint.preparation.status",
            &serde_json::json!({"session_id":session.session_id,"target_request_id":"raw-1"}),
            false,
        )
        .unwrap();
        super::super::schema::validate_parameters("paint.preparation.cancel",
            &serde_json::json!({"session_id":session.session_id,"target_request_id":"raw-1","expected_revision":0}), false).unwrap();
    }
}

#[cfg(test)]
#[path = "stabilized_paint/acceptance_tests.rs"]
mod acceptance_tests;
