//! Explicit request identities and worker-owned authored candidates.
use super::*;
use crate::{asset::inspection::MaterialObservation, bridge::Request};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

struct CapturedPreparation {
    revision: u64,
    history_generation: u64,
    history: History,
    guard: NativePreparationGuard,
    material: Option<MaterialObservation>,
    replacement: Option<usize>,
}

pub(super) struct ApiPending {
    request_id: String,
    recoverable: bool,
    signature: String,
    method: String,
    waiters: Vec<Request>,
    pub(super) result: Option<crate::bridge::SharedReply>,
}
impl ApiPending {
    pub(super) fn native_recovery(id: PreparationId, reply: crate::bridge::ReplySender) -> Self {
        Self {
            request_id: format!("native-recovery-{}", id.0),
            recoverable: true,
            signature: format!("native-recovery-{}", id.0),
            method: "native.recovery".into(),
            waiters: vec![Request {
                prepared_identity: None,
                method: "native.recovery".into(),
                params: Value::Null,
                reply,
                expires_at: Instant::now() + Duration::from_secs(120),
            }],
            result: None,
        }
    }

    #[cfg(test)]
    pub(super) fn expire_all_waiters_for_test(&mut self) {
        for waiter in &mut self.waiters {
            waiter.expires_at = Instant::now();
        }
    }
    #[cfg(test)]
    pub(super) fn waiter_count_for_test(&self) -> usize {
        self.waiters.len()
    }
    #[cfg(test)]
    pub(super) fn has_waiter_payloads_for_test(&self) -> bool {
        self.waiters.iter().any(|waiter| !waiter.params.is_null())
    }
    pub(super) fn is_native_recovery(&self) -> bool {
        self.method == "native.recovery"
    }
    pub(super) fn is_preset(&self) -> bool {
        self.method == "paint.preset.apply"
    }
    pub(super) fn is_read_only(&self) -> bool {
        matches!(
            self.method.as_str(),
            "paint.strokes"
                | "transaction.validate"
                | "project.open"
                | "native.recovery"
                | "asset.resource.uses"
                | "asset.resource.list"
                | "asset.resource.source.check"
                | "asset.mesh_map.inspect"
        )
    }
    pub(super) fn expire_waiters(&mut self) -> bool {
        self.waiters.retain(|waiter| {
            if waiter.is_current() {
                return true;
            }
            let _ = waiter.reply.send(Err(
                "Preparation RPC deadline exceeded; recover using the same request identity".into(),
            ));
            false
        });
        !self.recoverable && self.waiters.is_empty()
    }
}
#[derive(Clone)]
pub(in crate::session) struct ReceiptMetadata {
    method: String,
    revision: u64,
    status: PreparationStatus,
}
pub(super) struct Summary {
    signature: String,
    method: String,
    revision: u64,
    status: PreparationStatus,
    sequence: u64,
}
pub(super) struct PresetPreparation {
    snapshot: super::super::brush_tools::BrushToolSnapshot,
    selection: Option<u64>,
}
pub(super) struct PreparedDraft {
    pub snapshot: super::super::brush_tools::BrushToolSnapshot,
    pub selection: Option<u64>,
    pub settings: asset::brush_presets::BrushToolSettings,
}
pub(super) struct ProjectOpen {
    pub recovery_lease: Option<crate::storage::DirectoryLease>,
    pub lease: Option<asset::archive::ProjectLease>,
    pub reuse_path: Option<PathBuf>,
    pub saved_hash: String,
    pub read_only: bool,
}
#[derive(Clone, PartialEq, Eq)]
pub(in crate::session) struct Generated {
    set: u64,
    layer: u64,
    mask: bool,
    digest: String,
}
pub(crate) fn stroke_digest(stroke: &Stroke) -> Result<String, String> {
    super::super::commands::serialized_digest(stroke, usize::MAX)
}
impl Generated {
    pub(super) fn new(set: u64, layer: u64, mask: bool, stroke: &Stroke) -> Result<Self, String> {
        Ok(Self {
            set,
            layer,
            mask,
            digest: stroke_digest(stroke)?,
        })
    }
}
impl PreparationQueue {
    pub(in crate::session) fn pending_signature(&self, id: &str) -> Option<&str> {
        self.pending
            .as_ref()
            .and_then(|pending| pending.api.as_ref())
            .filter(|api| api.request_id == id)
            .map(|api| api.signature.as_str())
    }
    pub(in crate::session) fn generated_sources(&self) -> &std::collections::VecDeque<Generated> {
        &self.generated
    }
    pub(in crate::session) fn known_signature(&self, id: &str) -> Option<&str> {
        self.summaries
            .get(id)
            .map(|summary| summary.signature.as_str())
    }
    pub(in crate::session) fn clear_provenance(&mut self) {
        self.generated.clear();
    }
}
pub(in crate::session) fn contains_resolved(value: &Value) -> bool {
    if matches!(value["type"].as_str(), Some("mesh_maps" | "mesh_generator"))
        || matches!(
            value["method"].as_str(),
            Some(
                "asset.resource.replace"
                    | "asset.resource.source.remove"
                    | "asset.mesh_map.generate"
                    | "asset.mesh_map.import"
                    | "asset.mesh_map.inspect"
                    | "selection.split"
            )
        )
        || value.get("screen").is_some_and(|v| !v.is_null())
        || value.get("polygon_loop").is_some_and(|v| !v.is_null())
        || value.get("protection").is_some_and(|v| !v.is_null())
        || value
            .get("protection_settings")
            .is_some_and(|v| !v.is_null())
        || value
            .get("protection_settings")
            .is_some_and(|v| !v.is_null())
        || value.get("particles").is_some_and(|v| !v.is_null())
        || value["space"] == "uv_stabilized"
        || value["space"] == "surface_stabilized"
        || matches!(
            value["mode"].as_str(),
            Some("clone_below" | "smudge" | "blur")
        )
    {
        return true;
    }
    // Only schema-owned container edges can contain strokes. Raw coordinates,
    // dabs and arbitrary strings never require recursive routing inspection.
    [
        "path",
        "stroke",
        "operation",
        "mask",
        "layer",
        "params",
        "source",
        "generator",
    ]
    .iter()
    .any(|key| value.get(key).is_some_and(contains_resolved))
        || ["strokes", "commands", "effects"].iter().any(|key| {
            value
                .get(key)
                .and_then(Value::as_array)
                .is_some_and(|values| values.iter().any(contains_resolved))
        })
}

fn authored(method: &str) -> bool {
    matches!(
        method,
        "asset.layer.add"
            | "asset.preset.apply"
            | "asset.effect.add"
            | "asset.effect.update"
            | "asset.effect.remove"
            | "asset.effect.move"
            | "asset.effect.duplicate"
            | "asset.resource.replace"
            | "asset.resource.source.remove"
            | "asset.layer.update"
            | "asset.layer.mask.update"
            | "asset.layer.remove"
            | "asset.layer.duplicate"
            | "asset.layer.move"
            | "asset.resolution"
            | "paint.stroke"
            | "paint.remove_stroke"
            | "selection.create"
            | "selection.split"
            | "selection.update"
            | "selection.remove"
            | "transaction.apply"
            | "transaction.validate"
    )
}
pub(in crate::session) fn resolved_document(document: &Document) -> bool {
    document.asset.as_ref().is_some_and(|project| {
        if asset::mesh_maps::uses_project(project) || asset::mesh_generators::uses_project(project)
        {
            return true;
        }
        project
            .texture_sets
            .iter()
            .flat_map(|set| &set.layers)
            .any(|layer| {
                let painted = match &layer.operation {
                    MaterialOperation::Paint { strokes, .. } => strokes.as_slice(),
                    _ => &[],
                };
                painted.iter().chain(&layer.mask.strokes).any(|stroke| {
                    stroke.particles.is_some()
                        || stroke.protection.is_some()
                        || stroke.mode.samples_material()
                        || matches!(
                            stroke.path,
                            StrokePath::UvStabilized(_) | StrokePath::SurfaceStabilized(_)
                        )
                })
            })
    })
}
fn unsigned(params: &Value, key: &str) -> Result<u64, String> {
    params[key].as_u64().ok_or_else(|| format!("Missing {key}"))
}
fn target_strokes<'a>(document: &'a Document, params: &Value) -> Result<&'a [Stroke], String> {
    let layer = document
        .asset
        .as_ref()
        .ok_or("Import a mesh first")?
        .layer(
            unsigned(params, "texture_set_id")?,
            unsigned(params, "layer_id")?,
        )?;
    if params["mask"] == true {
        return Ok(&layer.mask.strokes);
    }
    let MaterialOperation::Paint { strokes, .. } = &layer.operation else {
        return Err("Select a Paint layer".into());
    };
    Ok(strokes)
}
pub(in crate::session) fn page(
    document: &Document,
    params: &Value,
    revision: u64,
    generated: &std::collections::VecDeque<Generated>,
) -> Result<Value, String> {
    // Owned convenience result for the existing synchronous read path.
    page_controlled(
        document,
        params,
        revision,
        generated,
        &Default::default(),
        &|| false,
    )
    .map(|(value, _)| value)
}
fn page_controlled(
    document: &Document,
    params: &Value,
    revision: u64,
    generated: &std::collections::VecDeque<Generated>,
    budget: &asset::stabilization::control::ScratchBudget,
    cancel: &dyn Fn() -> bool,
) -> Result<(Value, asset::stabilization::control::ScratchPermit), String> {
    let strokes = target_strokes(document, params)?;
    let offset = params["offset"]
        .as_u64()
        .unwrap_or(0)
        .min(strokes.len() as u64) as usize;
    let limit = params["limit"].as_u64().unwrap_or(16).min(128) as usize;
    let selected = &strokes[offset..offset.saturating_add(limit).min(strokes.len())];
    let _digest_capacity = budget.reserve(selected.len() * (std::mem::size_of::<String>() + 64))?;
    let mut digests = Vec::with_capacity(selected.len());
    for stroke in selected {
        if cancel() {
            return Err("Preparation cancelled while inspecting strokes".into());
        }
        digests.push(stroke_digest(stroke)?);
    }
    #[derive(Serialize)]
    struct Page<'a, T: Serialize> {
        revision: u64,
        total: usize,
        offset: usize,
        result_format: &'static str,
        strokes: T,
        stroke_sha256: &'a [String],
    }
    if params["summary_only"] == true {
        #[derive(Serialize)]
        struct Entry {
            index: usize,
            evaluator_version: u32,
            mode: asset::PaintMode,
            space: &'static str,
            reference_resolution: [u32; 2],
            input_records: usize,
            dab_records: usize,
            source_reprepare_available: bool,
        }
        let _entry_capacity = budget.reserve(selected.len() * std::mem::size_of::<Entry>())?;
        let set = unsigned(params, "texture_set_id")?;
        let layer = unsigned(params, "layer_id")?;
        let mut entries = Vec::with_capacity(selected.len());
        for (index, (stroke, digest)) in selected.iter().zip(&digests).enumerate() {
            let (space, input_records, dab_records) = match &stroke.path {
                StrokePath::Uv { points } => ("uv", points.len(), 0),
                StrokePath::UvPolygon { points } => ("uv_polygon", points.len(), 0),
                StrokePath::Surface { points, .. } => ("surface", points.len(), 0),
                StrokePath::SurfaceBrush(path) => ("surface_brush", path.points.len(), 0),
                StrokePath::SurfaceBrushFrame(path) => {
                    ("surface_brush_frame", path.points.len(), 0)
                }
                StrokePath::UvStabilized(path) => {
                    ("uv_stabilized", path.input.len(), path.dabs.len())
                }
                StrokePath::SurfaceStabilized(path) => {
                    ("surface_stabilized", path.input.len(), path.dabs.len())
                }
            };
            let dab_records = stroke
                .particles
                .as_ref()
                .and_then(|particles| particles.capture.as_ref())
                .map_or(dab_records, |capture| capture.dabs.len());
            let available = generated.iter().any(|source| {
                source.set == set
                    && source.layer == layer
                    && source.mask == (params["mask"] == true)
                    && source.digest == *digest
            });
            entries.push(Entry {
                index: offset + index,
                evaluator_version: stroke.evaluator_version,
                mode: stroke.mode,
                space,
                reference_resolution: stroke.reference_resolution,
                input_records,
                dab_records,
                source_reprepare_available: available,
            });
        }
        return super::budget::serialized_value(
            &Page {
                revision,
                total: strokes.len(),
                offset,
                result_format: "summary",
                strokes: &entries,
                stroke_sha256: &digests,
            },
            3_500_000,
            budget,
            cancel,
        );
    }
    let response = Page {
        revision,
        total: strokes.len(),
        offset,
        result_format: "full",
        strokes: selected,
        stroke_sha256: &digests,
    };
    super::super::commands::serialized_digest(&response, 3_500_000).map_err(|_| {
        "Stroke page exceeds response limit; request fewer strokes or summary_only:true".to_string()
    })?;
    super::budget::serialized_value(&response, 3_500_000, budget, cancel)
}

impl EditorSession {
    pub fn requires_stabilized_request(&self, request: &crate::bridge::Request) -> bool {
        self.requires_preparation(
            &request.method,
            &request.params,
            request
                .prepared_identity
                .as_ref()
                .map(|identity| identity.resolved),
        )
    }
    pub fn requires_stabilized_preparation(&self, method: &str, params: &Value) -> bool {
        self.requires_preparation(method, params, None)
    }
    fn requires_preparation(&self, method: &str, params: &Value, resolved: Option<bool>) -> bool {
        // Receipt ownership survives Undo and document routing changes.
        if params["request_id"].as_str().is_some_and(|id| {
            self.receipts
                .get(id)
                .is_some_and(|(_, _, metadata)| metadata.is_some())
                || self.stabilized_paint.summaries.contains_key(id)
        }) {
            return true;
        }
        (matches!(method, "project.open" | "project.load")
            && (self.document.asset.is_some()
                || params["path"].as_str().is_some_and(|path| {
                    Path::new(path)
                        .extension()
                        .and_then(|extension| extension.to_str())
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("twproj"))
                })))
            || method == "paint.stabilized_stroke"
            || method == "asset.preset.apply"
            || method == "asset.layer.convert_to_paint"
            || method == "selection.split"
            || method.starts_with("asset.resource.")
            || method.starts_with("asset.mesh_map.")
            || (method == "paint.stroke_file"
                && (params["prepare"] == true
                    || params.get("protection_settings").is_some()
                    || self
                        .stabilized_paint
                        .document_requires_preparation(&self.document)))
            || (method == "paint.strokes"
                && params["limit"] != 0
                && (params["summary_only"] == true
                    || self
                        .stabilized_paint
                        .document_requires_preparation(&self.document)))
            || (matches!(
                method,
                "asset.image.import" | "library.import" | "paint.preset.apply"
            ) && self
                .stabilized_paint
                .document_requires_preparation(&self.document))
            || (authored(method)
                && (self
                    .stabilized_paint
                    .document_requires_preparation(&self.document)
                    || resolved.unwrap_or_else(|| contains_resolved(params))))
    }
    pub fn defer_stabilized_paint(&mut self, request: Request, root: PathBuf) {
        self.defer_prepared_request(request, root, false, false);
    }
    pub(crate) fn defer_native_mask_settings(
        &mut self,
        mut request: Request,
        settings: NativeMaskSettings,
        root: PathBuf,
    ) {
        if request.method != "asset.layer.update" {
            let _ = request
                .reply
                .send(Err("Native mask settings require a layer update".into()));
            return;
        }
        request.params["mask"] =
            serde_json::to_value(&settings).expect("Mask settings contain finite scalar fields");
        let identity = super::super::commands::serialized_digest(
            &("native.mask.settings", &request.params),
            4_000_000,
        );
        request.prepared_identity = match identity {
            Ok(signature) => Some(super::super::PreparedIdentity {
                signature,
                resolved: true,
                disposal: None,
            }),
            Err(error) => {
                let _ = request.reply.send(Err(error));
                return;
            }
        };
        self.defer_prepared_request(request, root, false, true);
    }
    pub(in crate::session) fn defer_prepared_request(
        &mut self,
        mut request: Request,
        root: PathBuf,
        native_preset: bool,
        native_mask: bool,
    ) {
        if !request.is_current() {
            return;
        }
        self.poll_stabilized_paint();
        if request.method == "project.load" {
            request.method = "project.open".into();
        }
        let recoverable = request.params.get("request_id").is_some();
        if matches!(request.method.as_str(), "paint.strokes" | "project.open") && !recoverable {
            // Optional-ID transport requests retain their original wire identity.
            // Their checked internal ID is not a recoverable caller identity.
            if request.params.get("session_id").is_none() {
                request.params["session_id"] = json!(self.session_id);
            }
            request.params["request_id"] = json!(format!(
                "read-preparation-{}",
                self.stabilized_paint.next_id.saturating_add(1)
            ));
        }
        let prepared = self.prepare_command_shallow(
            &request.method,
            &request.params,
            request.prepared_identity.as_ref(),
        );
        let (id, signature, receipt) = match prepared {
            Ok(value) => value,
            Err(error) => {
                let _ = request.reply.send(Err(error));
                return;
            }
        };
        if let Some(receipt) = receipt {
            let _ = request.reply.send_shared(receipt);
            return;
        }
        let Some(id) = id else {
            let _ = request.reply.send(Err(
                "Prepared commands require session_id and request_id".into()
            ));
            return;
        };
        if let Some(summary) = self.stabilized_paint.summaries.get(&id) {
            let error = if summary.signature == signature {
                "Preparation receipt was evicted; inspect the current project before issuing a new guarded request"
            } else {
                "request_id was already used for a different command"
            };
            let _ = request.reply.send(Err(error.into()));
            return;
        }
        if let Some(pending) = &mut self.stabilized_paint.pending {
            if let Some(api) = &mut pending.api
                && api.request_id == id
                && api.signature == signature
                && api.waiters.len() < 32
            {
                request.discard_params();
                api.waiters.push(request);
            } else {
                let _ = request.reply.send(Err(
                    "Stroke preparation is busy through worker retirement".into(),
                ));
            }
            return;
        }
        let error_fallback = match shared_result(
            Err("Preparation scratch budget exceeded; shorten input or reduce the batch".into()),
            &self.stabilized_paint.scratch,
            &|| false,
        ) {
            Ok(reply) => reply,
            Err(error) => {
                let _ = request.reply.send(Err(error));
                return;
            }
        };
        let worker_fallback = error_fallback.clone();
        let admission = self.capture_api_preparation(&request.method, &request.params);
        let CapturedPreparation {
            revision,
            history_generation,
            history,
            guard,
            material,
            replacement,
        } = match admission {
            Ok(value) => value,
            Err(error) => {
                self.remember_command(Some(id), signature, Err(error.clone()));
                let _ = request.reply.send(Err(error));
                return;
            }
        };
        let preset = if request.method == "paint.preset.apply" {
            let result = self
                .brush_tool_snapshot(guard.binding.texture_set_id, guard.binding.layer_id)
                .and_then(|snapshot| {
                    if request.params["expected_tool_generation"].as_u64()
                        != Some(snapshot.tool_generation)
                    {
                        return Err("Brush tool changed; inspect and reconcile".into());
                    }
                    self.check_brush_input(
                        snapshot.binding.texture_set_id,
                        snapshot.binding.layer_id,
                    )?;
                    Ok(PresetPreparation {
                        snapshot,
                        selection: native_preset.then_some(self.brush_selection_epoch),
                    })
                });
            match result {
                Ok(preset) => Some(preset),
                Err(error) => {
                    let _ = request.reply.send(Err(error));
                    return;
                }
            }
        } else {
            None
        };
        let next_id = match self.stabilized_paint.next_id.checked_add(1) {
            Some(id) => PreparationId(id),
            None => {
                let _ = request
                    .reply
                    .send(Err("Preparation identity limit reached".into()));
                return;
            }
        };
        let source_capacity =
            match super::budget::document_metadata_bytes(&self.document, &|| false)
                .and_then(|bytes| self.stabilized_paint.scratch.reserve(bytes))
            {
                Ok(capacity) => capacity,
                Err(error) => {
                    let _ = request.reply.send(Err(error));
                    return;
                }
            };
        let provenance_capacity =
            if request.method == "paint.strokes" && request.params["summary_only"] == true {
                let bytes = self
                    .stabilized_paint
                    .generated
                    .len()
                    .saturating_mul(std::mem::size_of::<Generated>() + 64);
                match self.stabilized_paint.scratch.reserve(bytes) {
                    Ok(capacity) => Some(capacity),
                    Err(error) => {
                        let _ = request.reply.send(Err(error));
                        return;
                    }
                }
            } else {
                None
            };
        let base = self.document.clone();
        let sampling_gpu = self.gpu.clone();
        let reuse_path = self.lease.as_ref().map(|lease| lease.path.clone());
        let generated =
            if request.method == "paint.strokes" && request.params["summary_only"] == true {
                self.stabilized_paint.generated.clone()
            } else {
                Default::default()
            };
        let params = request.take_worker_params();
        let method = request.method.clone();
        let worker_guard = guard.clone();
        let counters = Arc::new(Counters::default());
        let mut control = WorkControl::new(self.stabilized_paint.scratch.clone(), counters.clone());
        control.retain(source_capacity);
        if let Some(capacity) = provenance_capacity {
            control.retain(capacity);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let deadline = Instant::now() + Duration::from_secs(120);
        let (sender, receiver) = mpsc::sync_channel(1);
        let (retire, retirement) = mpsc::sync_channel::<Retirement>(1);
        let (retired_sender, retired) = mpsc::sync_channel(1);
        #[cfg(test)]
        let delivery_gate = self.acceptance_stabilized_gate.clone();
        #[cfg(test)]
        let retirement_gate = self.acceptance_stabilized_retirement_gate.clone();
        #[cfg(test)]
        let force_panic = self.acceptance_stabilized_panic;
        #[cfg(test)]
        let disconnect = self.acceptance_stabilized_disconnect;
        let join = thread::Builder::new()
            .name("prepared-authoring".into())
            .spawn(move || {
                let retained_material = material.clone();
                let params = params.into_value();
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    #[cfg(test)]
                    if force_panic {
                        panic!("Injected preparation worker panic")
                    }
                    run_api(
                        base,
                        history,
                        revision,
                        &method,
                        params,
                        &root,
                        &worker_guard,
                        material,
                        replacement,
                        &|| worker_cancel.load(Ordering::Acquire) || Instant::now() >= deadline,
                        &mut control,
                        reuse_path,
                        preset,
                        generated,
                        native_mask,
                        sampling_gpu,
                    )
                }))
                .unwrap_or_else(|_| Err("Stroke preparation worker panicked".into()))
                .and_then(|prepared| admit_response(prepared, &control.scratch))
                .map_err(|error| shared_error(error, &control.scratch, &worker_fallback));
                #[cfg(test)]
                delivery_gate.pause();
                #[cfg(test)]
                if disconnect {
                    drop(result);
                    drop(sender);
                    drop(retained_material);
                    drop(control);
                    let _ = retired_sender.send(());
                    return;
                }
                if sender.send(result).is_ok()
                    && let Ok(retired) = retirement.recv()
                {
                    #[cfg(test)]
                    retirement_gate.pause();
                    retired.release();
                }
                drop(retained_material);
                drop(control);
                let _ = retired_sender.send(());
            });
        let join = match join {
            Ok(join) => join,
            Err(error) => {
                let _ = request.reply.send(Err(error.to_string()));
                return;
            }
        };
        self.stabilized_paint.next_id = next_id.0;
        self.stabilized_paint.pending = Some(Pending {
            id: next_id,
            counters,
            source_revision: revision,
            history_generation,
            guard,
            tool_required: false,
            cancel,
            deadline,
            receiver,
            ready: None,
            retire: Some(retire),
            retired,
            join: Some(join),
            outcome: None,
            failure: None,
            error_fallback,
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
            api: Some(ApiPending {
                request_id: id,
                recoverable,
                signature,
                method: request.method.clone(),
                waiters: vec![request],
                result: None,
            }),
        });
    }
    fn capture_api_preparation(
        &mut self,
        method: &str,
        params: &Value,
    ) -> Result<CapturedPreparation, String> {
        let revision = if method == "paint.strokes" {
            self.revision
        } else {
            unsigned(params, "expected_revision")?
        };
        self.check_revision(revision)?;
        if self.read_only
            && !matches!(
                method,
                "paint.strokes"
                    | "transaction.validate"
                    | "project.open"
                    | "asset.resource.uses"
                    | "asset.resource.list"
                    | "asset.resource.source.check"
            )
        {
            return Err("Project is open read-only".into());
        }
        self.check_brush_epoch_capacity()?;
        let (generation, history) = self.history.preparation_snapshot()?;
        let set = params["texture_set_id"].as_u64().unwrap_or(0);
        let layer = params["layer_id"].as_u64().unwrap_or(0);
        let guard = NativePreparationGuard {
            quick_mask: Default::default(),
            binding: BrushToolBinding {
                document_epoch: self.brush_document_epoch(),
                texture_set_id: set,
                layer_id: layer,
            },
            tool_generation: 0,
            selection_epoch: 0,
            gesture_id: 0,
            canvas_epoch: 0,
        };
        let mut material = None;
        let mut replacement = None;
        if method == "paint.stabilized_stroke" {
            self.check_brush_input(set, layer)?;
            target_strokes(&self.document, params)?;
            if params["request"]["input"]["space"] == "screen" {
                if self.asset_rendered_revision != Some(revision) {
                    return Err(
                        "Wait for current material evaluation before preparing a mesh stroke"
                            .into(),
                    );
                }
                material = Some(self.observation_material()?);
            }
            if let Some(index) = params.get("replace_index") {
                let index = index.as_u64().ok_or("Invalid replace_index")? as usize;
                let digest = params["replace_stroke_sha256"]
                    .as_str()
                    .ok_or("replace_index requires replace_stroke_sha256")?;
                let generated = Generated {
                    set,
                    layer,
                    mask: params["mask"] == true,
                    digest: digest.into(),
                };
                if !self.stabilized_paint.generated.contains(&generated) {
                    return Err("Generated stroke provenance is unavailable or evicted; imported source cannot be reprepared".into());
                }
                if target_strokes(&self.document, params)?.get(index).is_none() {
                    return Err("Unknown replacement stroke index".into());
                }
                replacement = Some(index);
            } else if params.get("replace_stroke_sha256").is_some() {
                return Err("replace_stroke_sha256 requires replace_index".into());
            }
        }
        if method == "paint.stroke_file" {
            if params["prepare"] != true {
                return Err(
                    "Use prepare:true and stroke_sha256 for resolved stroke files or documents"
                        .into(),
                );
            }
            checksum(
                params["stroke_sha256"]
                    .as_str()
                    .ok_or("prepare:true requires stroke_sha256")?,
            )?;
        }
        Ok(CapturedPreparation {
            revision,
            history_generation: generation,
            history,
            guard,
            material,
            replacement,
        })
    }
    pub(super) fn finish_preparation_receipt(
        &mut self,
        api: ApiPending,
        revision: u64,
        mut status: PreparationStatus,
        outcome: Result<NativePreparationOutcome, SharedReply>,
    ) {
        let result = match outcome {
            Ok(_) => api
                .result
                .expect("Successful preparation admitted its response"),
            Err(error) => error,
        };
        status.progress.phase = serde_json::to_value(status.state)
            .unwrap()
            .as_str()
            .unwrap()
            .into();
        self.remember_shared_command(
            Some(api.request_id.clone()),
            api.signature.clone(),
            result.clone(),
        );
        let mut receipt_status = status.clone();
        receipt_status.error = None;
        if let Some(receipt) = self.receipts.get_mut(&api.request_id) {
            receipt.2 = Some(ReceiptMetadata {
                method: api.method.clone(),
                revision,
                status: receipt_status,
            });
        }
        for waiter in api.waiters {
            if waiter.is_current() {
                let _ = waiter.reply.send_shared(result.clone());
            }
        }
        if self.stabilized_paint.summaries.len() >= 64
            && let Some(oldest) = self
                .stabilized_paint
                .summaries
                .iter()
                .min_by_key(|(_, summary)| summary.sequence)
                .map(|(id, _)| id.clone())
        {
            self.stabilized_paint.summaries.remove(&oldest);
        }
        // Full errors/results live in the command receipt cache alone.
        status.error = None;
        self.stabilized_paint.summaries.insert(
            api.request_id,
            Summary {
                signature: api.signature,
                method: api.method,
                revision,
                status,
                sequence: self.stabilized_paint.next_id,
            },
        );
    }
    pub(in crate::session) fn preparation_command(
        &mut self,
        method: &str,
        params: &Value,
    ) -> Result<Value, String> {
        self.preparation_command_shared(method, params)?
            .to_owned_result()
    }
    pub(in crate::session) fn preparation_command_shared(
        &mut self,
        method: &str,
        params: &Value,
    ) -> Result<crate::bridge::SharedReply, String> {
        self.poll_stabilized_paint();
        let id = params["target_request_id"]
            .as_str()
            .ok_or("Missing target_request_id")?;
        if method == "paint.preparation.cancel" {
            self.check_revision(unsigned(params, "expected_revision")?)?;
            if params["request_id"].as_str() == Some(id) {
                return Err("Cancellation request_id must differ from target_request_id".into());
            }
            if let Some(pending) = self
                .stabilized_paint
                .pending
                .as_ref()
                .filter(|pending| pending.api.as_ref().is_some_and(|api| api.request_id == id))
            {
                self.cancel_native_preparation(pending.id);
            }
        }
        let known = self
            .stabilized_paint
            .pending
            .as_ref()
            .and_then(|pending| {
                pending
                    .api
                    .as_ref()
                    .filter(|api| api.request_id == id)
                    .map(|api| {
                        (
                            api.method.as_str(),
                            pending.source_revision,
                            &pending.status,
                        )
                    })
            })
            .or_else(|| {
                self.stabilized_paint
                    .summaries
                    .get(id)
                    .map(|summary| (summary.method.as_str(), summary.revision, &summary.status))
            })
            .or_else(|| {
                self.receipts
                    .get(id)
                    .and_then(|(_, _, metadata)| metadata.as_ref())
                    .map(|metadata| {
                        (
                            metadata.method.as_str(),
                            metadata.revision,
                            &metadata.status,
                        )
                    })
            });
        let receipt = self
            .receipts
            .get(id)
            .filter(|(_, _, metadata)| metadata.is_some())
            .map(|(_, result, _)| result);
        // Schema bounds identities to 128 bytes and all other fields are fixed
        // scalar metadata. Admit its map/string allocation before construction.
        let mut capacity = self.stabilized_paint.scratch.reserve(16 * 1024)?;
        let mut value = json!({"session_id":self.session_id,"target_request_id":id,"receipt_available":receipt.is_some(),"receipt_evicted":false});
        if let Some((method, revision, status)) = known {
            value["method"] = json!(method);
            value["source_revision"] = json!(revision);
            value["state"] = json!(status.state);
            value["cancel_requested"] = json!(status.cancel_requested);
            value["progress"] = json!(status.progress);
            if let Some(committed) = status.committed_revision {
                value["committed_revision"] = json!(committed);
            }
            value["receipt_evicted"] = json!(status.state.is_terminal() && receipt.is_none());
        } else {
            value["state"] = json!(if receipt.is_some() {
                "complete"
            } else {
                "unknown"
            });
        }
        if known.is_none() && receipt.is_some_and(|reply| reply.error().is_some()) {
            value["state"] = json!("error");
        }
        let bytes = crate::bridge::SharedReply::allocation_bytes(super::budget::json_heap(
            &value,
            &|| false,
        )?);
        capacity.resize(bytes)?;
        crate::bridge::SharedReply::status(value, receipt.cloned(), capacity, bytes)
    }
}

pub(super) fn admit_response(
    mut prepared: Prepared,
    scratch: &asset::stabilization::control::ScratchBudget,
) -> Result<Prepared, String> {
    prepared.resolved = resolved_document(&prepared.document);
    if prepared.response_capacity.is_none()
        && let Some(value) = &prepared.response
    {
        let bytes =
            crate::bridge::SharedReply::allocation_bytes(super::budget::json_heap(value, &|| {
                false
            })?);
        prepared.response_capacity = Some((scratch.reserve(bytes)?, bytes));
    }
    if prepared.response.is_some() {
        prepared.response_retirement = Some(crate::bridge::disposal::Ticket::new()?);
    }
    Ok(prepared)
}

pub(super) fn shared_error(
    error: String,
    scratch: &ScratchBudget,
    fallback: &SharedReply,
) -> SharedReply {
    shared_result(Err(error), scratch, &|| false).unwrap_or_else(|_| fallback.clone())
}

pub(super) fn shared_result(
    result: Result<Value, String>,
    scratch: &asset::stabilization::control::ScratchBudget,
    cancel: &dyn Fn() -> bool,
) -> Result<crate::bridge::SharedReply, String> {
    let bytes = crate::bridge::SharedReply::allocation_bytes(match &result {
        Ok(value) => super::budget::json_heap(value, cancel)?,
        Err(error) => error.capacity(),
    });
    let capacity = scratch.reserve(bytes)?;
    let retirement = crate::bridge::disposal::Ticket::new()?;
    Ok(crate::bridge::SharedReply::charged(
        result, capacity, bytes, retirement,
    ))
}

fn checksum(value: &str) -> Result<(), String> {
    if value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        Ok(())
    } else {
        Err("stroke_sha256 must contain 64 lowercase hexadecimal characters".into())
    }
}
fn admit_protection_decode(
    container: &Value,
    cloned: bool,
    cancel: &dyn Fn() -> bool,
    control: &mut WorkControl,
) -> Result<(), String> {
    let Some(value) = container.get("protection").filter(|value| !value.is_null()) else {
        return Ok(());
    };
    let words = ["triangles", "excluded_parts", "excluded_faces"]
        .into_iter()
        .map(|field| value[field].as_array().map_or(0, Vec::len))
        .sum::<usize>();
    let strings = ["mesh_hash", "image"]
        .into_iter()
        .map(|field| value[field].as_str().map_or(0, str::len))
        .sum::<usize>();
    let typed = words
        .saturating_mul(4)
        .saturating_add(strings)
        .saturating_add(1024);
    let json = if cloned {
        super::budget::json_heap(value, cancel)?
    } else {
        0
    };
    control.charge(typed.saturating_add(json))?;
    Ok(())
}
fn capture_protection_settings(
    document: &Document,
    params: &mut Value,
    field: &str,
    cancel: &dyn Fn() -> bool,
    control: &mut WorkControl,
) -> Result<(), String> {
    let Some(value) = params.get("protection_settings") else {
        return Ok(());
    };
    let settings: asset::protection::QuickMaskSettings =
        serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
    if params[field]
        .get("protection")
        .is_some_and(|v| !v.is_null())
    {
        return Err("Specify protection_settings or captured protection, not both".into());
    }
    if field == "stroke" && settings.is_active() && params[field]["evaluator_version"] != 2 {
        return Err("Paint protection requires evaluator version 2".into());
    }
    let project = document
        .asset
        .as_ref()
        .ok_or("Import a mesh before painting")?;
    settings.validate(project)?;
    let _typed_capacity = control.scratch.reserve(settings.capture_bytes(project))?;
    if let Some(protection) = settings.capture_cancellable(project, cancel)? {
        let (value, capacity) = super::budget::serialized_value(
            &protection,
            32 * 1024 * 1024,
            &control.scratch,
            cancel,
        )?;
        params[field]["protection"] = value;
        control.retain(capacity);
    }
    params
        .as_object_mut()
        .ok_or("Paint parameters must be an object")?
        .remove("protection_settings");
    Ok(())
}
#[allow(clippy::too_many_arguments)]
fn prepare_authored_stroke(
    document: &mut Document,
    method: &str,
    params: &mut Value,
    revision: u64,
    gpu: Option<&crate::gpu::GpuContext>,
    cancel: &dyn Fn() -> bool,
    control: &mut WorkControl,
) -> Result<(), String> {
    if method == "selection.create"
        && (params.get("screen").is_some() || params.get("polygon_loop").is_some())
    {
        return super::super::screen_selection::prepare(document, params, gpu, cancel, control);
    }
    if method == "paint.stroke" {
        capture_protection_settings(document, params, "stroke", cancel, control)?;
    }
    if method != "paint.stroke" || !contains_resolved(&params["stroke"]) {
        return Ok(());
    }
    admit_protection_decode(&params["stroke"], true, cancel, control)?;
    let mut stroke: Stroke =
        serde_json::from_value(params["stroke"].clone()).map_err(|error| error.to_string())?;
    if !stroke.mode.samples_material() && stroke.particles.is_none() {
        return Ok(());
    }
    let project = document
        .asset
        .as_ref()
        .ok_or("Import a mesh before painting")?;
    control.charge(super::budget::project_clone_bytes(project, cancel)?)?;
    asset::particles::prepare(
        project,
        unsigned(params, "texture_set_id")?,
        &mut stroke,
        cancel,
        control,
    )?;
    if stroke.mode.samples_material() {
        if params["mask"] == true {
            return Err("Material sampling tools require Paint selected layer mask Off".into());
        }
        let resources = asset::sampling::prepare(
            project,
            unsigned(params, "texture_set_id")?,
            unsigned(params, "layer_id")?,
            revision,
            &mut stroke,
            gpu.ok_or("A hardware GPU is required for material source capture")?,
            cancel,
            control,
        )?;
        Arc::make_mut(document.asset.as_mut().unwrap())
            .resources
            .extend(resources);
    }
    control.charge(
        super::budget::stroke_storage(std::slice::from_ref(&stroke), 1, cancel)?.saturating_mul(4),
    )?;
    params["stroke"] = serde_json::to_value(stroke).map_err(|error| error.to_string())?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_api(
    base: Document,
    mut history: History,
    revision: u64,
    method: &str,
    mut params: Value,
    root: &Path,
    guard: &NativePreparationGuard,
    material: Option<MaterialObservation>,
    replacement: Option<usize>,
    cancel: &dyn Fn() -> bool,
    control: &mut WorkControl,
    reuse_path: Option<PathBuf>,
    preset: Option<PresetPreparation>,
    generated: std::collections::VecDeque<Generated>,
    native_mask: bool,
    gpu: Option<crate::gpu::GpuContext>,
) -> Result<Prepared, String> {
    if cancel() {
        return Err("Stroke preparation cancelled".into());
    }
    let mut parameter_capacity = control
        .scratch
        .reserve(std::mem::size_of::<Value>() + super::budget::json_heap(&params, cancel)?)?;
    super::super::schema::validate_parameters(
        method,
        &params,
        method == "paint.stroke" && params.get("expected_revision").is_none(),
    )?;
    if method == "project.open" {
        let path = crate::bridge::resolve_path(
            root,
            params["path"].as_str().ok_or("Missing path")?,
            true,
        )?;
        let read_only = params["read_only"].as_bool().unwrap_or(false);
        let reuse_path = reuse_path.filter(|existing| *existing == path && !read_only);
        let lease = if read_only || reuse_path.is_some() {
            None
        } else {
            Some(asset::archive::ProjectLease::acquire_for_load(&path)?)
        };
        let (mut document, saved_hash) =
            asset::archive::load_with_hash_prepared(&path, cancel, control)?;
        document.extensions.enabled.clear();
        let next = revision.checked_add(1).ok_or("Revision limit reached")?;
        let mut response_capacity = control
            .scratch
            .reserve(super::budget::project_summary_bound(&document, cancel)?)?;
        let response = super::super::commands::project_summary_for(
            &document,
            next,
            read_only,
            params["session_id"].as_str().ok_or("Missing session_id")?,
        );

        #[derive(Serialize)]
        struct Envelope<'a> {
            ok: bool,
            result: &'a Value,
        }
        super::super::commands::serialized_digest(
            &Envelope {
                ok: true,
                result: &response,
            },
            3_999_999,
        )
        .map_err(|_| "Project summary exceeds wire response limit")?;
        let response_bytes =
            SharedReply::allocation_bytes(super::budget::json_heap(&response, cancel)?);
        response_capacity.resize(response_bytes)?;
        return Ok(Prepared {
            draft: None,
            resolved: false,
            document,
            history: History::default(),
            changed: true,
            response: Some(response),
            response_capacity: Some((response_capacity, response_bytes)),
            response_retirement: None,
            generated: None,
            outcome: NativePreparationOutcome {
                revision: next,
                selected_layer: 0,
                stroke_count: 0,
                no_hit: false,
            },
            open: Some(ProjectOpen {
                lease,
                reuse_path,
                saved_hash,
                read_only,
                recovery_lease: None,
            }),
        });
    }
    if method == "paint.stabilized_stroke" {
        capture_protection_settings(&base, &mut params, "request", cancel, control)?;
        admit_protection_decode(&params["request"], false, cancel, control)?;
        let input_count = params["request"]["input"]["points"]
            .as_array()
            .ok_or("Missing raw input points")?
            .len();
        if input_count > asset::stabilization::MAX_INPUTS {
            return Err("Stabilization raw input limit reached".into());
        }
        control.reserve_input(
            input_count
                .checked_mul(std::mem::size_of::<asset::stabilization::InputPoint>())
                .ok_or("Preparation size overflow")?,
        )?;
        let request: StabilizedStrokeRequest =
            serde_json::from_value(params["request"].take()).map_err(|error| error.to_string())?;
        parameter_capacity
            .resize(std::mem::size_of::<Value>() + super::budget::json_heap(&params, cancel)?)?;
        let source = if let Some(material) = material {
            let project = base.asset.as_ref().ok_or("Import a mesh first")?;
            // Admit snapshot maps and the resident readback's temporary map
            // headers. Retained mesh/opacity payload Arcs keep their own ledger.
            let bound =
                std::mem::size_of::<PickSnapshot>() + 4096 * project.texture_sets.len() + 128;
            let mut capacity = control.scratch.reserve(bound)?;
            let source = material.pick_snapshot(project, revision, cancel)?;
            capacity.resize(source.metadata_bytes())?;
            control.retain(capacity);
            Some(source)
        } else {
            None
        };
        if let Some(index) = replacement {
            let stroke = target_strokes(&base, &params)?
                .get(index)
                .ok_or("Unknown replacement stroke index")?;
            if params["replace_stroke_sha256"].as_str() != Some(stroke_digest(stroke)?.as_str()) {
                return Err("Replacement stroke digest changed; inspect and reconcile".into());
            }
        }
        let mut prepared = run_native(
            StrokePreparationContext {
                gpu,
                base,
                history,
                expected_revision: revision,
                mask: params["mask"] == true,
                replacement,
                source,
                guard,
            },
            request,
            cancel,
            control,
        )?;
        let outcome = &prepared.outcome;
        let mut response_capacity = control.scratch.reserve(4096)?;
        let mut value = json!({"revision":outcome.revision,"selected_layer":outcome.selected_layer,"stroke_count":outcome.stroke_count,"no_hit":outcome.no_hit,"generated_in_this_session":!outcome.no_hit});
        if let Some(index) = replacement {
            value["replaced_index"] = json!(index);
        }
        let bytes = SharedReply::allocation_bytes(super::budget::json_heap(&value, cancel)?);
        response_capacity.resize(bytes)?;
        prepared.response_capacity = Some((response_capacity, bytes));
        prepared.response = Some(value);
        return Ok(prepared);
    }
    if method == "paint.strokes" {
        let (response, mut capacity) = page_controlled(
            &base,
            &params,
            revision,
            &generated,
            &control.scratch,
            cancel,
        )?;
        let bytes = SharedReply::allocation_bytes(super::budget::json_heap(&response, cancel)?);
        capacity.resize(bytes)?;
        return Ok(Prepared {
            draft: None,
            resolved: false,
            document: base,
            history,
            changed: false,
            response: Some(response),
            response_capacity: Some((capacity, bytes)),
            response_retirement: None,
            generated: None,
            open: None,
            outcome: NativePreparationOutcome {
                revision,
                selected_layer: guard.binding.layer_id,
                stroke_count: 0,
                no_hit: false,
            },
        });
    }
    if super::super::resource_updates::is_read(method) {
        let bound = if method == "asset.resource.list" {
            2 * 1024 * 1024 + params["limit"].as_u64().unwrap_or(128).min(512) as usize * 2048
        } else if method == "asset.resource.uses" {
            8192 + params["limit"].as_u64().unwrap_or(128).min(512) as usize * 1024
        } else {
            8192 + 16 * 32 * 1024
        };
        let mut capacity = control.scratch.reserve(bound)?;
        let response =
            super::super::resource_updates::read(&base, method, &params, root, revision, cancel)?;
        let bytes = SharedReply::allocation_bytes(super::budget::json_heap(&response, cancel)?);
        capacity.resize(bytes)?;
        return Ok(Prepared {
            draft: None,
            resolved: false,
            document: base,
            history,
            changed: false,
            response: Some(response),
            response_capacity: Some((capacity, bytes)),
            response_retirement: None,
            generated: None,
            open: None,
            outcome: NativePreparationOutcome {
                revision,
                selected_layer: guard.binding.layer_id,
                stroke_count: 0,
                no_hit: false,
            },
        });
    }
    if method == "asset.mesh_map.inspect" {
        let mut capacity = control.scratch.reserve(512 * 1024)?;
        let mut response = super::super::mesh_maps::inspect(&base, &params, cancel)?;
        response["revision"] = json!(revision);
        let bytes = SharedReply::allocation_bytes(super::budget::json_heap(&response, cancel)?);
        capacity.resize(bytes)?;
        return Ok(Prepared {
            draft: None,
            resolved: false,
            document: base,
            history,
            changed: false,
            response: Some(response),
            response_capacity: Some((capacity, bytes)),
            response_retirement: None,
            generated: None,
            open: None,
            outcome: NativePreparationOutcome {
                revision,
                selected_layer: guard.binding.layer_id,
                stroke_count: 0,
                no_hit: false,
            },
        });
    }
    let mut candidate_capacity = Some(super::budget::CandidateBudget::new(
        &base,
        &control.scratch,
        cancel,
    )?);
    let mut candidate = base.clone();
    let mut file_json_capacity = None;
    let mut draft = None;
    let response_bound = if matches!(method, "transaction.apply" | "transaction.validate") {
        let count = params["commands"].as_array().map_or(0, Vec::len).min(64);
        // Alias values coexist with the returned per-command scalar summaries.
        control.charge(count.saturating_mul(4096))?;
        4096 + count * 4096
    } else if method == "paint.preset.apply" {
        16384
    } else {
        4096
    };
    let mut response_capacity = Some((control.scratch.reserve(response_bound)?, response_bound));
    let mut response = if matches!(method, "asset.mesh_map.generate" | "asset.mesh_map.import") {
        candidate_capacity
            .as_mut()
            .unwrap()
            .before_command(&candidate, method, &params, cancel)?;
        super::super::mesh_maps::apply(
            &mut candidate,
            method,
            &params,
            root,
            revision,
            cancel,
            control,
        )?
    } else if method == "asset.layer.convert_to_paint" {
        let set_id = unsigned(&params, "texture_set_id")?;
        let layer_id = unsigned(&params, "layer_id")?;
        let project = candidate.asset.as_ref().ok_or("Import a mesh first")?;
        let resolution = project.texture_set(set_id)?.resolution;
        let base = asset::PaintBase::capture(project.layer(set_id, layer_id)?, resolution)?;
        candidate_capacity
            .as_mut()
            .unwrap()
            .before_command(&candidate, method, &params, cancel)?;
        Arc::make_mut(candidate.asset.as_mut().unwrap())
            .layer_mut(set_id, layer_id)?
            .operation = asset::MaterialOperation::Paint {
            strokes: Vec::new(),
            base: Some(base),
        };
        json!({"texture_set_id":set_id,"selected_layer":layer_id,"base_resolution":resolution,"stroke_count":0})
    } else if method == "paint.preset.apply" {
        candidate_capacity
            .as_mut()
            .unwrap()
            .before_command(&candidate, method, &params, cancel)?;
        let capture = preset.ok_or("Missing preset preparation binding")?;
        let mut preset = asset::brush_presets::prepare_apply(root, &params, cancel)?;
        if !preset.settings.stabilization.enabled {
            preset.settings.stabilization = capture.snapshot.settings.stabilization;
            preset.settings.stabilization.enabled = false;
        }
        preset.settings.validate()?;
        let resource_key = preset
            .resource
            .as_ref()
            .map(|resource| resource.sha256.clone());
        let project = candidate.asset.as_ref().ok_or("Import a mesh first")?;
        let imported = resource_key
            .as_ref()
            .is_some_and(|key| !project.resources.contains_key(key));
        if let Some(resource) = &preset.resource
            && let Some(existing) = project.resources.get(&resource.sha256)
            && (existing.sha256 != resource.sha256 || existing.bytes != resource.bytes)
        {
            return Err(
                "Existing alpha resource identity differs from verified preset bytes".into(),
            );
        }
        if imported {
            let resource = preset.resource.unwrap();
            Arc::make_mut(candidate.asset.as_mut().unwrap())
                .resources
                .insert(resource.sha256.clone(), Arc::new(resource));
        }
        let response = json!({"revision":revision,"texture_set_id":capture.snapshot.binding.texture_set_id,
            "layer_id":capture.snapshot.binding.layer_id,"tool_generation":capture.snapshot.tool_generation,
            "settings":preset.settings,"preset_sha256":preset.preset_sha256,"resource":resource_key,"resource_imported":imported,"ready":true});
        draft = Some(PreparedDraft {
            snapshot: capture.snapshot,
            selection: capture.selection,
            settings: preset.settings,
        });
        response
    } else if matches!(
        method,
        "asset.resource.source.track" | "asset.resource.source.update"
    ) {
        candidate_capacity
            .as_mut()
            .unwrap()
            .before_command(&candidate, method, &params, cancel)?;
        super::super::resource_updates::prepare_source(
            &mut candidate,
            method,
            &params,
            root,
            cancel,
        )?
    } else if method == "asset.preset.apply" {
        let mut peak = 0usize;
        let prepared =
            asset::stack_presets::prepare_apply_admitted(root, &params, cancel, &mut |size| {
                control.charge(size.saturating_sub(peak))?;
                peak = peak.max(size);
                Ok(())
            })?;
        candidate_capacity
            .as_mut()
            .unwrap()
            .before_command(&candidate, method, &params, cancel)?;
        let mut result = asset::stack_presets::apply(&mut candidate, prepared, &params)?;
        result["revision"] = json!(revision);
        result["ready"] = json!(true);
        result
    } else if matches!(method, "asset.image.import" | "library.import") {
        candidate_capacity
            .as_mut()
            .unwrap()
            .before_command(&candidate, method, &params, cancel)?;
        let resource = super::super::commands::imported_resource(root, method, &params, cancel)?;
        let hash = resource.sha256.clone();
        Arc::make_mut(candidate.asset.as_mut().ok_or("Import a mesh first")?)
            .resources
            .insert(hash.clone(), Arc::new(resource));
        json!({"revision":revision,"resource":hash})
    } else if matches!(method, "transaction.apply" | "transaction.validate") {
        let counters = control.counters.clone();
        let mut results = super::super::commands::apply_transaction_cancellable(
            &mut candidate,
            &params,
            cancel,
            &counters,
            candidate_capacity.as_mut().unwrap(),
            &mut |document, method, params| {
                prepare_authored_stroke(
                    document,
                    method,
                    params,
                    revision,
                    gpu.as_ref(),
                    cancel,
                    control,
                )
            },
        )?;
        if method == "transaction.validate" {
            for result in &mut results {
                result["provisional"] = json!(true);
            }
            json!({"valid":true,"revision":revision,"provisional":true,"results":results})
        } else {
            json!({"revision":revision,"results":results})
        }
    } else {
        let method = if method == "paint.stroke_file" {
            let path = crate::bridge::resolve_path(
                root,
                params["path"].as_str().ok_or("Missing path")?,
                true,
            )?;
            let mut file_capacity = control.scratch.reserve(0)?;
            let bytes = asset::brush_presets::read_prepared(
                &path,
                32 * 1024 * 1024,
                cancel,
                &mut |capacity| file_capacity.resize(capacity),
            )?;
            if format!("{:x}", Sha256::digest(&bytes))
                != params["stroke_sha256"]
                    .as_str()
                    .ok_or("Missing stroke_sha256")?
            {
                return Err("Stroke file checksum mismatch".into());
            }
            let (value, capacity) = super::budget::parse_json(&bytes, &control.scratch, cancel)?;
            params["stroke"] = value;
            file_json_capacity = Some(capacity);
            control.retain_file(bytes, file_capacity);
            for field in ["path", "prepare", "stroke_sha256"] {
                params.as_object_mut().unwrap().remove(field);
            }
            super::super::schema::validate_parameters("paint.stroke", &params, false)?;
            "paint.stroke"
        } else {
            method
        };
        prepare_authored_stroke(
            &mut candidate,
            method,
            &mut params,
            revision,
            gpu.as_ref(),
            cancel,
            control,
        )?;
        let mask_patch = if native_mask {
            params.as_object_mut().unwrap().remove("mask")
        } else {
            None
        };
        let response = super::super::commands::apply_authored_with_work(
            &mut candidate,
            method,
            &params,
            cancel,
            &control.counters,
            candidate_capacity.as_mut(),
        )?;
        if let Some(patch) = mask_patch {
            let layer = Arc::make_mut(candidate.asset.as_mut().ok_or("Import a mesh first")?)
                .layer_mut(
                    unsigned(&params, "texture_set_id")?,
                    unsigned(&params, "layer_id")?,
                )?;
            super::super::commands::update_mask_metadata(&mut layer.mask, &patch)?;
            candidate_capacity
                .as_mut()
                .unwrap()
                .after_command(&candidate, cancel)?;
        }
        response
    };
    if matches!(
        method,
        "paint.preset.apply"
            | "asset.layer.convert_to_paint"
            | "asset.mesh_map.generate"
            | "asset.mesh_map.import"
            | "asset.preset.apply"
            | "asset.image.import"
            | "library.import"
            | "asset.resource.source.track"
            | "asset.resource.source.update"
    ) {
        candidate_capacity
            .as_mut()
            .unwrap()
            .after_command(&candidate, cancel)?;
    }
    if cancel() {
        return Err("Stroke preparation cancelled".into());
    }
    candidate.validate_with_work(cancel, &control.counters, &control.scratch)?;
    let changed = method != "transaction.validate"
        && method != "paint.strokes"
        && !candidate.same_authored_cancellable(&base, cancel)?;
    let next = if changed {
        revision.checked_add(1).ok_or("Revision limit reached")?
    } else {
        revision
    };
    response["revision"] = json!(next);
    if let Some((capacity, bytes)) = &mut response_capacity {
        *bytes = SharedReply::allocation_bytes(super::budget::json_heap(&response, cancel)?);
        capacity.resize(*bytes)?;
    }
    if changed {
        history.record_prepared(base, cancel, control)?;
    }
    if cancel() {
        return Err("Stroke preparation cancelled".into());
    }

    drop(params);
    drop(file_json_capacity);
    if let Some(capacity) = candidate_capacity {
        control.retain(capacity.into_permit());
    }
    let outcome = NativePreparationOutcome {
        revision: next,
        selected_layer: response["selected_layer"]
            .as_u64()
            .unwrap_or(guard.binding.layer_id),
        stroke_count: response["stroke_count"].as_u64().unwrap_or(0) as usize,
        no_hit: false,
    };
    Ok(Prepared {
        draft,
        resolved: false,
        document: candidate,
        history,
        changed,
        response: Some(response),
        response_capacity,
        response_retirement: None,
        generated: None,
        open: None,
        outcome,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (EditorSession, Value) {
        let (session, _, request) = super::super::tests::fixture();
        let params = json!({"session_id":session.session_id,"request_id":"raw-1","expected_revision":0,
            "texture_set_id":1,"layer_id":3,"request":request});
        (session, params)
    }
    fn submit(
        session: &mut EditorSession,
        method: &str,
        params: Value,
        duration: Duration,
    ) -> mpsc::Receiver<Result<Value, String>> {
        let (reply, receiver) = mpsc::channel();
        session.defer_stabilized_paint(
            Request {
                prepared_identity: None,
                method: method.into(),
                params,
                reply: reply.into(),
                expires_at: Instant::now() + duration,
            },
            std::env::current_dir().unwrap(),
        );
        receiver
    }
    fn finish(
        session: &mut EditorSession,
        receiver: &mpsc::Receiver<Result<Value, String>>,
    ) -> Result<Value, String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            session.poll_stabilized_paint();
            if let Ok(result) = receiver.try_recv() {
                return result;
            }
            assert!(Instant::now() < deadline, "preparation did not retire");
            thread::yield_now();
        }
    }
    fn status(session: &mut EditorSession, id: &str) -> Value {
        session
            .preparation_command("paint.preparation.status", &json!({"target_request_id":id}))
            .unwrap()
    }

    fn particle_intent(session: &EditorSession) -> Value {
        json!({"evaluator_version":2,"reference_resolution":[128,128],"mode":"paint",
            "brush":asset::Brush::default(),"clone_offset":[0,0],
            "path":{"space":"surface","mesh_hash":session.document.asset.as_ref().unwrap().mesh.sha256,"radius_world":0.02,
                "points":[{"triangle":0,"barycentric":[0.5,0.25,0.25],"pressure":0.8}]},
            "particles":{"settings":{"count":2,"steps":8,"initial_speed":0,"spread_world":0}}})
    }
    #[test]
    fn particle_preflight_aliases_commit_one_undo_and_rollback_late_failures() {
        let (mut session, _) = fixture();
        let root = std::env::current_dir().unwrap();
        let before = session.document.clone();
        let commands = json!([
            {"method":"asset.layer.add","as":"target","params":{"texture_set_id":1,"name":"Particles","operation":{"type":"paint"}}},
            {"method":"paint.stroke","params":{"texture_set_id":1,"layer_id":{"$ref":"target.selected_layer"},"stroke":particle_intent(&session)}}
        ]);
        let request = |id: &str, revision: u64| json!({"session_id":session.session_id,"request_id":id,"expected_revision":revision,"commands":commands});
        let validation = request("particles-validate", 0);
        let apply = request("particles-apply", 0);
        session
            .command("transaction.validate", validation, &root)
            .unwrap();
        assert_eq!(session.document, before);
        assert_eq!(session.history.counts(), (0, 0));
        let result = session.command("transaction.apply", apply, &root).unwrap();
        let target = result["results"][0]["selected_layer"].as_u64().unwrap();
        let project = session.document.asset.as_ref().unwrap();
        let MaterialOperation::Paint { strokes, .. } = &project.layer(1, target).unwrap().operation
        else {
            panic!()
        };
        assert_eq!(
            strokes[0]
                .particles
                .as_ref()
                .unwrap()
                .capture
                .as_ref()
                .unwrap()
                .dabs
                .len(),
            18
        );
        let summary = session
            .command(
                "paint.strokes",
                json!({"texture_set_id":1,"layer_id":target,"summary_only":true}),
                &root,
            )
            .unwrap();
        assert_eq!(summary["strokes"][0]["dab_records"], 18);
        let after = session.document.clone();
        assert_eq!(session.history.counts(), (1, 0));
        session.undo(1).unwrap();
        assert_eq!(session.document, before);
        session.redo(2).unwrap();
        assert_eq!(session.document, after);
        let mut invalid = commands.as_array().unwrap().clone();
        invalid.push(
            json!({"method":"asset.layer.remove","params":{"texture_set_id":1,"layer_id":999}}),
        );
        let params = json!({"session_id":session.session_id,"request_id":"particles-rollback","expected_revision":3,"commands":invalid});
        assert!(session.command("transaction.apply", params, &root).is_err());
        assert_eq!(session.document, after);
        assert_eq!(session.revision, 3);
    }
    #[test]
    fn particles_reject_stale_delivery_cancellation_and_invalid_settings_atomically() {
        let (mut session, _) = fixture();
        let before = session.document.clone();
        let root = std::env::current_dir().unwrap();
        let params = json!({"session_id":session.session_id,"request_id":"particles-late","expected_revision":0,"texture_set_id":1,"layer_id":3,"stroke":particle_intent(&session)});
        let mut gate = session.acceptance_stabilized_gate.arm();
        let receiver = submit(
            &mut session,
            "paint.stroke",
            params,
            Duration::from_secs(30),
        );
        gate.wait_entered(Duration::from_secs(10)).unwrap();
        session.revision = 1;
        gate.release();
        assert!(finish(&mut session, &receiver).is_err());
        assert_eq!(session.document, before);
        assert_eq!(session.history.counts(), (0, 0));
        let params = json!({"session_id":session.session_id,"request_id":"particles-cancel","expected_revision":1,"texture_set_id":1,"layer_id":3,"stroke":particle_intent(&session)});
        let mut gate = session.acceptance_stabilized_gate.arm();
        let receiver = submit(
            &mut session,
            "paint.stroke",
            params,
            Duration::from_secs(30),
        );
        gate.wait_entered(Duration::from_secs(10)).unwrap();
        session
            .preparation_command(
                "paint.preparation.cancel",
                &json!({"target_request_id":"particles-cancel","expected_revision":1}),
            )
            .unwrap();
        gate.release();
        assert!(finish(&mut session, &receiver).is_err());
        assert_eq!(session.document, before);
        let mut stroke = particle_intent(&session);
        stroke["particles"]["settings"]["count"] = json!(4294967295u32);
        let params = json!({"session_id":session.session_id,"request_id":"particles-invalid","expected_revision":1,"texture_set_id":1,"layer_id":3,"stroke":stroke});
        assert!(session.command("paint.stroke", params, &root).is_err());
        assert_eq!(session.document, before);
    }
    #[test]
    fn complete_tool_set_is_transient_guarded_and_target_local() {
        let (mut session, _) = fixture();
        let root = std::env::current_dir().unwrap();
        let before = session.document.clone();
        let tool = session.brush_tool_snapshot(1, 3).unwrap();
        let mut settings = tool.settings.clone();
        settings.brush.procedural_alpha = Some(asset::procedural_alpha::AlphaGraph::grain(77));
        settings.particles = Some(Default::default());
        let params = json!({"texture_set_id":1,"layer_id":3,"expected_revision":0,"expected_tool_generation":tool.tool_generation,"settings":settings});
        let result = session
            .command("paint.tool.set", params.clone(), &root)
            .unwrap();
        assert_ne!(result["tool_generation"], tool.tool_generation);
        assert_eq!(session.document, before);
        assert_eq!(session.history.counts(), (0, 0));
        assert_eq!(session.revision, 0);
        assert!(session.command("paint.tool.set", params, &root).is_err());
        assert_eq!(
            session.brush_tool_snapshot(1, 3).unwrap().settings,
            settings
        );
        let mut invalid = settings.clone();
        invalid.particles.as_mut().unwrap().steps = 0;
        let params = json!({"texture_set_id":1,"layer_id":3,"expected_revision":0,"expected_tool_generation":result["tool_generation"],"settings":invalid});
        assert!(session.command("paint.tool.set", params, &root).is_err());
        assert_eq!(
            session.brush_tool_snapshot(1, 3).unwrap().settings,
            settings
        );
        session.read_only = true;
        let params = json!({"texture_set_id":1,"layer_id":3,"expected_revision":0,"expected_tool_generation":result["tool_generation"],"settings":settings});
        assert!(session.command("paint.tool.set", params, &root).is_err());
        assert_eq!(session.document, before);
    }

    #[test]
    fn sampled_strokes_capture_in_atomic_alias_transactions_and_reject_stale_results() {
        let (mut session, _) = fixture();
        session.gpu = Some(crate::gpu::GpuContext::headless().unwrap());
        let root = std::env::current_dir().unwrap();
        let initial = session.document.clone();
        let stroke = json!({"evaluator_version":2,"reference_resolution":[128,128],"mode":"blur",
            "brush":asset::Brush::default(),"clone_offset":[0,0],"path":{"space":"uv","points":[[0.5,0.5,1]]},
            "sampling":{"settings":{"blur_radius_texels":2}}});
        let commands = json!([
            {"method":"asset.layer.add","as":"target","params":{"texture_set_id":1,"name":"sampled","operation":{"type":"paint"}}},
            {"method":"paint.stroke","params":{"texture_set_id":1,"layer_id":{"$ref":"target.selected_layer"},"stroke":stroke}}
        ]);
        let request = |id: &str, revision: u64| json!({"session_id":session.session_id,"request_id":id,"expected_revision":revision,"commands":commands});
        let validation = request("sampling-validation", 0);
        let apply = request("sampling-apply", 0);
        session
            .command("transaction.validate", validation, &root)
            .unwrap();
        assert_eq!(session.document, initial);
        assert_eq!(session.history.counts(), (0, 0));
        let result = session.command("transaction.apply", apply, &root).unwrap();
        let target = result["results"][0]["selected_layer"].as_u64().unwrap();
        let committed = session.document.clone();
        assert_eq!(session.history.counts(), (1, 0));
        let project = committed.asset.as_ref().unwrap();
        let MaterialOperation::Paint { strokes, .. } = &project.layer(1, target).unwrap().operation
        else {
            panic!()
        };
        assert!(strokes[0].sampling.as_ref().unwrap().capture.is_some());
        assert!(!project.resources.is_empty());
        session.undo(1).unwrap();
        assert_eq!(session.document, initial);
        session.redo(2).unwrap();
        assert_eq!(session.document, committed);
        for (id, revision, mask) in [("stale", 2, false), ("mask", 3, true)] {
            let params = json!({"session_id":session.session_id,"request_id":id,"expected_revision":revision,"texture_set_id":1,"layer_id":target,"mask":mask,"stroke":stroke});
            assert!(session.command("paint.stroke", params, &root).is_err());
            assert_eq!(session.document, committed);
            assert_eq!(session.history.counts(), (1, 0));
        }
        let params = json!({"session_id":session.session_id,"request_id":"sampling-late","expected_revision":3,"texture_set_id":1,"layer_id":target,"stroke":stroke});
        let mut gate = session.acceptance_stabilized_gate.arm();
        let receiver = submit(
            &mut session,
            "paint.stroke",
            params,
            Duration::from_secs(30),
        );
        gate.wait_entered(Duration::from_secs(30)).unwrap();
        session.revision = 4; // Simulate a newer accepted document while worker delivery is held.
        gate.release();
        assert!(finish(&mut session, &receiver).is_err());
        assert_eq!(session.document, committed);
        assert_eq!(session.history.counts(), (1, 0));
    }

    #[test]
    fn public_mask_metadata_keeps_cap_level_dabs_and_supports_atomic_transactions() {
        let (mut session, mut params) = fixture();
        let root = std::env::current_dir().unwrap();
        params["mask"] = json!(true);
        session
            .command("paint.stabilized_stroke", params, &root)
            .unwrap();
        let bytes = crate::pixels::Pixels::new(16, 16, 1, vec![0.75; 256])
            .unwrap()
            .png()
            .unwrap();
        let hash = format!("{:x}", Sha256::digest(&bytes));
        session
            .edit(1, |document| {
                let project = Arc::make_mut(document.asset.as_mut().unwrap());
                project.resources.insert(
                    hash.clone(),
                    Arc::new(asset::Resource {
                        name: "mask".into(),
                        sha256: hash.clone(),
                        provenance: None,
                        bytes: Arc::new(bytes),
                    }),
                );
                project.selections.push(asset::Selection {
                    id: 7,
                    name: "selected".into(),
                    mesh_hash: project.mesh.sha256.clone(),
                    triangles: vec![0],
                });
                let mask = &mut project.layer_mut(1, 3)?.mask;
                let StrokePath::UvStabilized(path) = &mut mask.strokes[0].path else {
                    unreachable!()
                };
                path.dabs.resize(100_000, path.dabs[0].clone());
                mask.selection = Some(7);
                mask.image = Some(hash.clone());
                document.next_id = 8;
                Ok(())
            })
            .unwrap();
        let original = session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 3)
            .unwrap()
            .mask
            .strokes
            .clone();
        let request = json!({"session_id":session.session_id,"request_id":"public-mask","expected_revision":2,
            "texture_set_id":1,"layer_id":3,"inverted":true});
        assert!(serde_json::to_vec(&request).unwrap().len() < 512);
        let result = session
            .command("asset.layer.mask.update", request, &root)
            .unwrap();
        assert_eq!(result, json!({"revision":3,"selected_layer":3}));
        let mask = &session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 3)
            .unwrap()
            .mask;
        assert!(mask.inverted);
        assert_eq!(mask.selection, Some(7));
        assert_eq!(mask.image.as_deref(), Some(hash.as_str()));
        assert!(mask.strokes == original);
        assert_eq!(session.history.counts(), (3, 0));
        session.command("asset.layer.mask.update",json!({"session_id":session.session_id,"request_id":"mask-clear","expected_revision":3,
            "texture_set_id":1,"layer_id":3,"selection":null,"image":null}),&root).unwrap();
        let mask = &session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 3)
            .unwrap()
            .mask;
        assert!(mask.inverted);
        assert_eq!(mask.selection, None);
        assert_eq!(mask.image, None);
        assert!(mask.strokes == original);
        let before = session.document.clone();
        let counts = session.history.counts();
        for (index, patch) in [
            json!({}),
            json!({"strokes":[]}),
            json!({"inverted":null}),
            json!({"selection":0}),
            json!({"selection":999}),
            json!({"image":"BAD"}),
        ]
        .into_iter()
        .enumerate()
        {
            let mut request = json!({"session_id":session.session_id,"request_id":format!("mask-invalid-{index}"),"expected_revision":4,"texture_set_id":1,"layer_id":3});
            request
                .as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            assert!(
                session
                    .command("asset.layer.mask.update", request, &root)
                    .is_err()
            );
            assert_eq!(session.document, before);
            assert_eq!(session.revision, 4);
            assert_eq!(session.history.counts(), counts);
        }
        assert!(session.command("asset.layer.mask.update",json!({"session_id":session.session_id,"request_id":"mask-stale","expected_revision":3,
            "texture_set_id":1,"layer_id":3,"inverted":false}),&root).unwrap_err().contains("conflict"));
        let commands = json!([
            {"method":"asset.layer.mask.update","params":{"texture_set_id":1,"layer_id":3,"inverted":false}},
            {"method":"asset.layer.update","params":{"texture_set_id":1,"layer_id":3,"name":"transaction mask"}}
        ]);
        let mut transaction = json!({"session_id":session.session_id,"request_id":"mask-validate","expected_revision":4,"commands":commands});
        assert_eq!(
            session
                .command("transaction.validate", transaction.clone(), &root)
                .unwrap()["valid"],
            true
        );
        assert_eq!(session.document, before);
        assert_eq!(session.history.counts(), counts);
        transaction["request_id"] = json!("mask-apply");
        assert_eq!(
            session
                .command("transaction.apply", transaction, &root)
                .unwrap()["revision"],
            5
        );
        let layer = session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 3)
            .unwrap();
        assert!(!layer.mask.inverted);
        assert_eq!(layer.name, "transaction mask");
        assert!(layer.mask.strokes == original);
        assert_eq!(session.history.counts(), (counts.0 + 1, 0));
        session.undo(5).unwrap();
        assert_eq!(session.document, before);
        let schema = super::super::super::schema::definitions()
            .iter()
            .find(|schema| schema.method == "asset.layer.mask.update")
            .unwrap()
            .describe();
        assert_eq!(schema["availability"]["transaction_member"], true);
        assert_eq!(schema["input_schema"]["additionalProperties"], false);
        assert_eq!(schema["input_schema"]["anyOf"].as_array().unwrap().len(), 3);
        assert!(schema["output_schema"]["properties"]["selected_layer"].is_object());
        let (mut legacy, _) = fixture();
        assert!(
            !legacy.requires_stabilized_preparation(
                "asset.layer.mask.update",
                &json!({"inverted":true})
            )
        );
        assert_eq!(
            legacy
                .command(
                    "asset.layer.mask.update",
                    json!({"expected_revision":0,"texture_set_id":1,"layer_id":3,"inverted":true}),
                    &root
                )
                .unwrap()["revision"],
            1
        );
    }

    #[test]
    fn transaction_capacity_pressure_after_first_validation_rejects_whole_candidate() {
        let (mut session, params) = fixture();
        let root = std::env::current_dir().unwrap();
        session
            .command("paint.stabilized_stroke", params, &root)
            .unwrap();
        let before = session.document.clone();
        let history_counts = session.history.counts();
        let (_, history) = session.history.preparation_snapshot().unwrap();
        let guard = NativePreparationGuard {
            quick_mask: Default::default(),
            binding: BrushToolBinding {
                document_epoch: session.brush_document_epoch(),
                texture_set_id: 1,
                layer_id: 3,
            },
            tool_generation: 0,
            selection_epoch: 0,
            gesture_id: 0,
            canvas_epoch: 0,
        };
        let params = json!({"session_id":session.session_id,"request_id":"aggregate-capacity","expected_revision":1,
        "commands":[
            {"method":"asset.layer.add","params":{"texture_set_id":1,"name":"First","operation":{"type":"fill"}}},
            {"method":"asset.layer.add","params":{"texture_set_id":1,"name":"Second","operation":{"type":"fill"}}}
        ]});
        let budget = ScratchBudget::default();
        let counters = Arc::new(Counters::default());
        let mut control = WorkControl::new(budget.clone(), counters.clone());
        let competing = std::cell::RefCell::new(None);
        let cancel = || {
            if counters.validated_dabs.load(Ordering::Relaxed) > 0 && competing.borrow().is_none() {
                let remaining = asset::stabilization::PREPARATION_BYTES - budget.retained_bytes();
                *competing.borrow_mut() =
                    Some(budget.reserve(remaining.saturating_sub(128)).unwrap());
            }
            false
        };
        let error = run_api(
            before.clone(),
            history,
            1,
            "transaction.apply",
            params,
            &root,
            &guard,
            None,
            None,
            &cancel,
            &mut control,
            None,
            None,
            Default::default(),
            false,
            None,
        )
        .err()
        .expect("Second mutation must reject live capacity pressure");
        assert!(error.contains("scratch budget"), "{error}");
        assert!(counters.validated_dabs.load(Ordering::Relaxed) > 0);
        assert_eq!(session.document, before);
        assert_eq!(session.revision, 1);
        assert_eq!(session.history.counts(), history_counts);
        drop(competing);
        drop(control);
        assert_eq!(budget.retained_bytes(), 0);
    }

    #[test]
    fn native_mask_metadata_merges_other_changes_and_rejects_invalid_candidate_atomically() {
        let (mut session, mut params) = fixture();
        let root = std::env::current_dir().unwrap();
        params["mask"] = json!(true);
        session
            .command("paint.stabilized_stroke", params, &root)
            .unwrap();
        let original = session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 3)
            .unwrap()
            .mask
            .strokes
            .clone();
        let (reply, receiver) = mpsc::channel();
        session.defer_native_mask_settings(Request {prepared_identity:None,method:"asset.layer.update".into(),
            params:json!({"session_id":session.session_id,"request_id":"native-mask-metadata","expected_revision":1,
                "texture_set_id":1,"layer_id":3,"name":"Changed mask","opacity":0.5}),reply:reply.into(),
            expires_at:Instant::now()+Duration::from_secs(9)},
            NativeMaskSettings {selection:None,image:None,inverted:true},root.clone());
        assert_eq!(finish(&mut session, &receiver).unwrap()["revision"], 2);
        let layer = session
            .document
            .asset
            .as_ref()
            .unwrap()
            .layer(1, 3)
            .unwrap();
        assert_eq!(layer.name, "Changed mask");
        assert_eq!(layer.opacity, 0.5);
        assert!(layer.mask.inverted);
        assert_eq!(layer.mask.strokes, original);
        assert_eq!(session.history.counts(), (2, 0));
        let before = session.document.clone();
        let (reply, receiver) = mpsc::channel();
        session.defer_native_mask_settings(Request {prepared_identity:None,method:"asset.layer.update".into(),
            params:json!({"session_id":session.session_id,"request_id":"native-mask-invalid","expected_revision":2,
                "texture_set_id":1,"layer_id":3,"opacity":2.0}),reply:reply.into(),
            expires_at:Instant::now()+Duration::from_secs(9)},
            NativeMaskSettings {selection:None,image:None,inverted:false},root);
        assert!(finish(&mut session, &receiver).is_err());
        assert_eq!(session.document, before);
        assert_eq!(session.revision, 2);
        assert_eq!(session.history.counts(), (2, 0));
    }

    #[test]
    fn transport_identity_reuses_off_owner_digest_and_rejects_changed_retry() {
        let (mut session, params) = fixture();
        let method = "paint.stabilized_stroke";
        let expected = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&(method, &params)).unwrap())
        );
        let identity = EditorSession::prepared_request_identity(method, &params).unwrap();
        assert_eq!(identity.signature, expected);
        let alias = json!({"expected_revision":0,"path":"same.twproj"});
        assert_eq!(
            EditorSession::prepared_request_identity("project.load", &alias)
                .unwrap()
                .signature,
            EditorSession::prepared_request_identity("project.open", &alias)
                .unwrap()
                .signature
        );
        assert!(
            EditorSession::prepared_request_identity(method, &json!({"x":"x".repeat(4_000_001)}))
                .is_err()
        );
        let hold = session.acceptance_stabilized_gate.arm();
        let (reply, receiver) = crate::bridge::reply_channel();
        let request = Request {
            prepared_identity: Some(identity),
            method: method.into(),
            params: params.clone(),
            reply,
            expires_at: Instant::now() + Duration::from_secs(9),
        };
        super::super::super::commands::DIGEST_BYTES.with(|count| count.set(0));
        assert!(session.requires_stabilized_request(&request));
        session.defer_stabilized_paint(request, std::env::current_dir().unwrap());
        assert_eq!(
            super::super::super::commands::DIGEST_BYTES.with(|count| count.get()),
            0
        );
        hold.wait_entered(Duration::from_secs(3)).unwrap();
        let mut changed = params.clone();
        changed["request"]["brush"]["radius"] = json!(17.0);
        let identity = EditorSession::prepared_request_identity(method, &changed).unwrap();
        let (reply, rejected) = crate::bridge::reply_channel();
        super::super::super::commands::DIGEST_BYTES.with(|count| count.set(0));
        session.defer_stabilized_paint(
            Request {
                prepared_identity: Some(identity),
                method: method.into(),
                params: changed,
                reply,
                expires_at: Instant::now() + Duration::from_secs(9),
            },
            std::env::current_dir().unwrap(),
        );
        assert!(
            rejected
                .recv()
                .unwrap()
                .error()
                .unwrap()
                .contains("different command")
        );
        assert_eq!(
            super::super::super::commands::DIGEST_BYTES.with(|count| count.get()),
            0
        );
        drop(hold);
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            session.poll_stabilized_paint();
            if let Ok(reply) = receiver.try_recv() {
                assert!(reply.error().is_none());
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(session.revision, 1);
        assert_eq!(session.history.counts(), (1, 0));
    }

    fn await_retained_bytes(budget: &ScratchBudget, expected: usize) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while budget.retained_bytes() != expected {
            assert!(
                Instant::now() < deadline,
                "Disposal retained {} bytes; expected {expected}",
                budget.retained_bytes()
            );
            thread::yield_now();
        }
    }

    #[test]
    fn shared_prepared_page_has_one_allocation_for_thirty_two_waiters_and_status() {
        let (mut session, mut raw) = fixture();
        let root = std::env::current_dir().unwrap();
        raw["request"]["reference_resolution"] = json!([1, 1]);
        raw["request"]["settings"]["distance"] = json!(0.25);
        raw["request"]["brush"]["radius"] = json!(0.01);
        raw["request"]["brush"]["spacing"] = json!(0.01);
        raw["request"]["input"]["points"] =
            json!([{"position":[0,0],"pressure":1},{"position":[0.5,0],"pressure":1}]);
        session
            .command("paint.stabilized_stroke", raw, &root)
            .unwrap();
        session.receipts.clear();
        let budget = session.stabilization_scratch_budget();
        await_retained_bytes(&budget, 0);
        assert_eq!(budget.retained_bytes(), 0);
        let params = json!({"session_id":session.session_id,"request_id":"shared-page","texture_set_id":1,"layer_id":3});
        let mut gate = session.acceptance_stabilized_gate.arm();
        let mut receivers = Vec::new();
        for _ in 0..32 {
            let (reply, receiver) = crate::bridge::reply_channel();
            session.defer_stabilized_paint(
                Request {
                    prepared_identity: None,
                    method: "paint.strokes".into(),
                    params: params.clone(),
                    reply,
                    expires_at: Instant::now() + Duration::from_secs(5),
                },
                root.clone(),
            );
            receivers.push(receiver);
        }
        gate.wait_entered(Duration::from_secs(3)).unwrap();
        gate.release();
        let deadline = Instant::now() + Duration::from_secs(5);
        while session.stabilized_paint.pending.is_some() {
            session.poll_stabilized_paint();
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
        let cached = session.receipts["shared-page"].1.clone();
        assert!(cached.retained_bytes() > 100_000);
        await_retained_bytes(&budget, cached.retained_bytes());
        assert_eq!(budget.retained_bytes(), cached.retained_bytes());
        let status = session.command_shared(
            "paint.preparation.status",
            json!({"session_id":session.session_id,"target_request_id":"shared-page"}),
            &root,
        );
        assert!(status.error().is_none(), "{:?}", status.error());
        let wire = serde_json::to_vec(&status).unwrap();
        let decoded: Value = serde_json::from_slice(&wire).unwrap();
        assert_eq!(decoded["result"]["result"]["total"], 1);
        assert_eq!(
            decoded["result"]["result"]["strokes"][0]["path"]["dabs"]
                .as_array()
                .unwrap()
                .len(),
            2501
        );
        drop(decoded);
        drop(wire);
        drop(status);
        await_retained_bytes(&budget, cached.retained_bytes());
        let replies = receivers
            .into_iter()
            .map(|receiver| receiver.recv().unwrap())
            .collect::<Vec<_>>();
        assert!(replies.iter().all(|reply| reply.ptr_eq(&cached)));
        session.receipts.clear();
        assert_eq!(budget.retained_bytes(), cached.retained_bytes());
        drop(replies);
        assert_eq!(budget.retained_bytes(), cached.retained_bytes());
        drop(cached);
        await_retained_bytes(&budget, 0);
        assert_eq!(budget.retained_bytes(), 0);
    }

    #[test]
    fn shared_receipt_byte_eviction_is_truthful_and_retains_external_owners() {
        let (mut session, _) = fixture();
        let budget = session.stabilization_scratch_budget();
        let mut held = None;
        for index in 0..10 {
            let id = format!("byte-{index:02}");
            let result = shared_result(
                Ok(json!({"data":"x".repeat(2*1024*1024)})),
                &budget,
                &|| false,
            )
            .unwrap();
            if index == 0 {
                held = Some(result.clone());
            }
            let api = ApiPending {
                request_id: id,
                signature: format!("sig-{index}"),
                method: "paint.strokes".into(),
                recoverable: true,
                waiters: vec![],
                result: Some(result),
            };
            let status = PreparationStatus {
                state: PreparationState::Complete,
                cancel_requested: false,
                committed_revision: None,
                progress: Default::default(),
                error: None,
            };
            session.finish_preparation_receipt(
                api,
                0,
                status,
                Ok(NativePreparationOutcome {
                    revision: 0,
                    selected_layer: 3,
                    stroke_count: 0,
                    no_hit: false,
                }),
            );
        }
        let cached_bytes = session
            .receipts
            .values()
            .map(|(_, reply, _)| reply.retained_bytes())
            .sum::<usize>();
        assert!(cached_bytes <= 16 * 1024 * 1024);
        assert!(session.receipts.len() < 10);
        let held = held.unwrap();
        await_retained_bytes(&budget, cached_bytes + held.retained_bytes());
        assert_eq!(
            budget.retained_bytes(),
            cached_bytes + held.retained_bytes()
        );
        let status = session
            .preparation_command(
                "paint.preparation.status",
                &json!({"target_request_id":"byte-00"}),
            )
            .unwrap();
        assert_eq!(status["state"], "complete");
        assert_eq!(status["receipt_available"], false);
        assert_eq!(status["receipt_evicted"], true);
        assert!(status.get("result").is_none());
        session.receipts.clear();
        await_retained_bytes(&budget, held.retained_bytes());
        assert_eq!(budget.retained_bytes(), held.retained_bytes());
        drop(held);
        await_retained_bytes(&budget, 0);
        assert_eq!(budget.retained_bytes(), 0);
    }
    #[test]
    fn aggregate_work_rejection_preserves_document_history_and_reports_actual_work() {
        let (mut session, mut params) = fixture();
        let before = session.document.clone();
        params["request"]["reference_resolution"] = json!([8192, 1]);
        params["request"]["settings"]["distance"] = json!(0.25);
        params["request"]["brush"]["radius"] = json!(4.);
        params["request"]["brush"]["spacing"] = json!(1.);
        params["request"]["input"]["points"] = json!(
            (0..=30)
                .map(|i| json!({"position":[i%2,0],"pressure":1}))
                .collect::<Vec<_>>()
        );
        let receiver = submit(
            &mut session,
            "paint.stabilized_stroke",
            params,
            Duration::from_secs(5),
        );
        assert!(
            finish(&mut session, &receiver)
                .unwrap_err()
                .contains("traversal")
        );
        assert_eq!(session.document, before);
        assert_eq!(session.revision, 0);
        assert_eq!(session.history.counts(), (0, 0));
        let progress = status(&mut session, "raw-1")["progress"].clone();
        assert_eq!(progress["canonical_operations"], 1_000_000);
        assert_eq!(progress["input_records"], 31);
        assert_eq!(progress["validated_dabs"], 0);
    }
    #[test]
    fn prepared_api_receipt_retry_keeps_one_history_entry_and_survives_rpc_expiry() {
        let (mut session, params) = fixture();
        let mut gate = session.acceptance_stabilized_gate.arm();
        let original = submit(
            &mut session,
            "paint.stabilized_stroke",
            params.clone(),
            Duration::from_millis(1),
        );
        gate.wait_entered(Duration::from_secs(2)).unwrap();
        thread::sleep(Duration::from_millis(2));
        session.poll_stabilized_paint();
        assert!(
            original
                .recv()
                .unwrap()
                .unwrap_err()
                .contains("RPC deadline")
        );
        assert_eq!(status(&mut session, "raw-1")["state"], "preparing");
        let retry = submit(
            &mut session,
            "paint.stabilized_stroke",
            params.clone(),
            Duration::from_secs(5),
        );
        let mut wrong = params.clone();
        wrong["request"]["settings"]["distance"] = json!(3);
        let rejected = submit(
            &mut session,
            "paint.stabilized_stroke",
            wrong,
            Duration::from_secs(5),
        );
        assert!(
            rejected
                .recv()
                .unwrap()
                .unwrap_err()
                .contains("different command")
        );
        gate.release();
        let result = finish(&mut session, &retry).unwrap();
        assert_eq!(result["revision"], 1);
        assert_eq!(result["stroke_count"], 1);
        let recovered = submit(
            &mut session,
            "paint.stabilized_stroke",
            params,
            Duration::from_secs(5),
        );
        assert_eq!(recovered.recv().unwrap().unwrap(), result);
        assert_eq!(session.history.counts(), (1, 0));
        assert_eq!(status(&mut session, "raw-1")["result"], result);
    }
    #[test]
    fn prepared_screen_selection_cancellation_retires_without_ids_history_or_mask_edits() {
        let (mut session, _) = fixture();
        let before = session.document.clone();
        let project = session.document.asset.as_ref().unwrap();
        let params = json!({"expected_revision":session.revision,"session_id":session.session_id,"request_id":"screen-cancel",
            "name":"Cancelled area","mesh_hash":project.mesh.sha256,"screen":{
                "camera":crate::asset::geometry::Camera::framed(&project.mesh),"viewport":[64,64],
                "region":{"shape":"rectangle","bounds":[0,0,64,64]},"respect_opacity":false}});
        let mut gate = session.acceptance_stabilized_gate.arm();
        let receiver = submit(
            &mut session,
            "selection.create",
            params,
            Duration::from_secs(5),
        );
        gate.wait_entered(Duration::from_secs(2)).unwrap();
        let cancelled=session.command("paint.preparation.cancel",json!({"expected_revision":0,"session_id":session.session_id,"target_request_id":"screen-cancel"}),std::path::Path::new(".")).unwrap();
        assert_eq!(cancelled["cancel_requested"], true);
        assert_eq!(session.document, before);
        gate.release();
        assert!(finish(&mut session, &receiver).is_err());
        assert_eq!(status(&mut session, "screen-cancel")["state"], "cancelled");
        assert_eq!(session.document, before);
        assert_eq!(session.revision, 0);
        assert_eq!(session.history.counts(), (0, 0));
    }

    #[test]
    fn prepared_api_cancel_before_delivery_retires_and_ready_publication_commits_once() {
        let (mut session, params) = fixture();
        let before = session.document.clone();
        let mut gate = session.acceptance_stabilized_gate.arm();
        let receiver = submit(
            &mut session,
            "paint.stabilized_stroke",
            params,
            Duration::from_secs(5),
        );
        gate.wait_entered(Duration::from_secs(2)).unwrap();
        let value = session
            .preparation_command(
                "paint.preparation.cancel",
                &json!({"target_request_id":"raw-1","expected_revision":0}),
            )
            .unwrap();
        assert_eq!(value["state"], "retiring");
        assert_eq!(value["cancel_requested"], true);
        assert!(session.stabilized_paint.pending.is_some());
        assert_eq!(session.document, before);
        gate.release();
        assert!(finish(&mut session, &receiver).is_err());
        assert_eq!(status(&mut session, "raw-1")["state"], "cancelled");
        assert_eq!(session.document, before);
        assert_eq!(session.history.counts(), (0, 0));
    }
    #[test]
    fn screen_selection_cancel_retires_candidate_without_history_or_face_ids() {
        let (mut session, _) = fixture();
        let before = session.document.clone();
        let project = session.document.asset.as_ref().unwrap();
        let camera = crate::asset::geometry::Camera::framed(&project.mesh);
        let params = json!({"expected_revision":0,"session_id":session.session_id,"request_id":"screen-cancel",
            "mesh_hash":project.mesh.sha256,"name":"Cancelled region","screen":{"camera":camera,"viewport":[64,64],
            "region":{"shape":"rectangle","bounds":[0,0,64,64]},"respect_opacity":false}});
        let mut gate = session.acceptance_stabilized_gate.arm();
        let receiver = submit(
            &mut session,
            "selection.create",
            params,
            Duration::from_secs(5),
        );
        gate.wait_entered(Duration::from_secs(2)).unwrap();
        let root = std::env::current_dir().unwrap();
        let result=session.command("paint.preparation.cancel",json!({"expected_revision":0,"session_id":session.session_id,"target_request_id":"screen-cancel"}),&root).unwrap();
        assert!(result["cancel_requested"].as_bool().unwrap());
        assert_eq!(session.document, before);
        gate.release();
        assert!(finish(&mut session, &receiver).is_err());
        assert_eq!(status(&mut session, "screen-cancel")["state"], "cancelled");
        assert_eq!(session.document, before);
        assert_eq!(session.history.counts(), (0, 0));
    }
    #[test]
    fn resource_replacement_cancel_discards_prepared_bindings_and_history() {
        let (mut session, _) = fixture();
        let project = Arc::make_mut(session.document.asset.as_mut().unwrap());
        let mut keys = Vec::new();
        for value in [0.2, 0.8] {
            let bytes = crate::pixels::Pixels::new(8, 8, 4, [value, value, value, 1.].repeat(64))
                .unwrap()
                .png()
                .unwrap();
            let key = format!("{:x}", Sha256::digest(&bytes));
            project.resources.insert(
                key.clone(),
                Arc::new(asset::Resource {
                    name: "cancel image".into(),
                    sha256: key.clone(),
                    provenance: None,
                    bytes: Arc::new(bytes),
                }),
            );
            keys.push(key);
        }
        project.texture_sets[0].layers[0].mask.image = Some(keys[0].clone());
        let before = session.document.clone();
        let params = json!({"expected_revision":0,"session_id":session.session_id,
            "request_id":"resource-cancel","resource":keys[0],"replacement":keys[1]});
        let mut gate = session.acceptance_stabilized_gate.arm();
        let receiver = submit(
            &mut session,
            "asset.resource.replace",
            params,
            Duration::from_secs(5),
        );
        gate.wait_entered(Duration::from_secs(2)).unwrap();
        let root = std::env::current_dir().unwrap();
        let result = session
            .command(
                "paint.preparation.cancel",
                json!({"expected_revision":0,
            "session_id":session.session_id,"target_request_id":"resource-cancel"}),
                &root,
            )
            .unwrap();
        assert_eq!(result["cancel_requested"], true);
        assert_eq!(session.document, before);
        gate.release();
        assert!(finish(&mut session, &receiver).is_err());
        assert_eq!(
            status(&mut session, "resource-cancel")["state"],
            "cancelled"
        );
        assert_eq!(session.document, before);
        assert_eq!(session.history.counts(), (0, 0));
    }

    #[test]
    fn prepared_api_generated_replacement_survives_undo_and_checks_current_digest() {
        let (mut session, params) = fixture();
        let root = std::env::current_dir().unwrap();
        session
            .command("paint.stabilized_stroke", params.clone(), &root)
            .unwrap();
        let page = session
            .command(
                "paint.strokes",
                json!({"texture_set_id":1,"layer_id":3}),
                &root,
            )
            .unwrap();
        let digest = page["stroke_sha256"][0].clone();
        session
            .edit(1, |document| {
                document.name = "changed".into();
                Ok(())
            })
            .unwrap();
        session.undo(2).unwrap();
        let mut replacement = params;
        replacement["request_id"] = json!("replace-1");
        replacement["expected_revision"] = json!(3);
        replacement["replace_index"] = json!(0);
        replacement["replace_stroke_sha256"] = digest.clone();
        replacement["request"]["settings"]["distance"] = json!(4);
        let result = session
            .command("paint.stabilized_stroke", replacement.clone(), &root)
            .unwrap();
        assert_eq!(result["revision"], 4);
        assert_eq!(result["stroke_count"], 1);
        assert_eq!(result["replaced_index"], 0);
        replacement["request_id"] = json!("stale-replace");
        replacement["expected_revision"] = json!(4);
        assert!(
            session
                .command("paint.stabilized_stroke", replacement.clone(), &root)
                .unwrap_err()
                .contains("digest changed")
        );
        session.stabilized_paint.clear_provenance();
        replacement["request_id"] = json!("cleared-replace");
        assert!(
            session
                .command("paint.stabilized_stroke", replacement, &root)
                .unwrap_err()
                .contains("provenance")
        );
        assert_eq!(session.revision, 4);
    }
    #[test]
    fn prepared_import_transactions_validate_aliases_and_rollback_late_failure() {
        let (mut session, params) = fixture();
        let root = std::env::current_dir().unwrap();
        session
            .command("paint.stabilized_stroke", params, &root)
            .unwrap();
        let stroke = target_strokes(&session.document, &json!({"texture_set_id":1,"layer_id":3}))
            .unwrap()[0]
            .clone();
        let before = session.document.clone();
        let commands = json!([
            {"method":"asset.layer.add","as":"paint","params":{"texture_set_id":1,"name":"Imported","operation":{"type":"paint","strokes":[]}}},
            {"method":"paint.stroke","params":{"texture_set_id":1,"layer_id":{"$ref":"paint.selected_layer"},"stroke":stroke}}
        ]);
        let validation = json!({"session_id":session.session_id,"request_id":"validate-1","expected_revision":1,"commands":commands});
        let result = session
            .command("transaction.validate", validation.clone(), &root)
            .unwrap();
        assert_eq!(result["provisional"], true);
        assert_eq!(result["results"][1]["provisional"], true);
        assert_eq!(session.document, before);
        assert_eq!(session.history.counts(), (1, 0));
        let mut failed = validation.clone();
        failed["request_id"] = json!("apply-fail");
        failed["commands"].as_array_mut().unwrap().push(
            json!({"method":"asset.layer.remove","params":{"texture_set_id":1,"layer_id":9999}}),
        );
        assert!(session.command("transaction.apply", failed, &root).is_err());
        assert_eq!(session.document, before);
        assert_eq!(session.history.counts(), (1, 0));
        let mut applied = validation;
        applied["request_id"] = json!("apply-1");
        let result = session
            .command("transaction.apply", applied, &root)
            .unwrap();
        assert_eq!(result["revision"], 2);
        assert_eq!(session.history.counts(), (2, 0));
        assert_eq!(
            session.document.asset.as_ref().unwrap().texture_sets[0]
                .layers
                .len(),
            2
        );
    }
    #[test]
    fn resolved_document_routes_preset_apply_to_candidate_worker() {
        let (mut session, params) = fixture();
        let root = std::env::current_dir().unwrap();
        assert!(!session.requires_stabilized_preparation("paint.preset.apply", &json!({})));
        session
            .command("paint.stabilized_stroke", params, &root)
            .unwrap();
        assert!(
            session.requires_stabilized_preparation("paint.preset.apply", &json!({})),
            "Missing-alpha preset imports must validate resolved candidates off owner"
        );
    }

    #[test]
    fn resolved_preset_import_prepares_resource_history_and_draft_atomically() {
        use asset::brush_presets::{self, BrushToolSettings};
        let (mut session, params) = fixture();
        let root = std::env::current_dir()
            .unwrap()
            .join("outputs/artist-agent-stabilization-20261116-01/preset-runtime")
            .join(&session.session_id);
        std::fs::create_dir_all(&root).unwrap();
        session
            .command("paint.stabilized_stroke", params, &root)
            .unwrap();
        let snapshot = session.brush_tool_snapshot(1, 3).unwrap();
        let mut live = snapshot.settings;
        live.stabilization.uv_distance = 29.;
        live.stabilization.screen_distance = 41.;
        live.stabilization.finish = asset::stabilization::FinishPolicy::Cursor;
        session
            .update_brush_tool(snapshot.binding, snapshot.tool_generation, live)
            .unwrap();
        let bytes = crate::pixels::Pixels::new(16, 16, 1, vec![0.75; 256])
            .unwrap()
            .png()
            .unwrap();
        let resource = asset::Resource {
            name: "prepared alpha".into(),
            sha256: format!("{:x}", Sha256::digest(&bytes)),
            provenance: None,
            bytes: Arc::new(bytes),
        };
        for enabled in [false, true] {
            let mut settings = BrushToolSettings::default();
            settings.brush.alpha = Some(resource.sha256.clone());
            settings.brush.radius = 37.;
            settings.stabilization.enabled = enabled;
            settings.stabilization.uv_distance = 7.;
            settings.stabilization.screen_distance = 11.;
            let saved = brush_presets::save(
                &root,
                if enabled { "Enabled" } else { "Off" },
                &[],
                &settings,
                Some(&resource),
                &|| false,
            )
            .unwrap();
            let before = session.document.clone();
            let snapshot = session.brush_tool_snapshot(1, 3).unwrap();
            let history = session.history.counts();
            let mut gate = session.acceptance_stabilized_gate.arm();
            let (sender, receiver) = mpsc::channel();
            session.defer_preset(Request { prepared_identity:None,method:"paint.preset.apply".into(),params:json!({"session_id":session.session_id,
                "request_id":format!("preset-{enabled}"),"expected_revision":session.revision,"texture_set_id":1,"layer_id":3,
                "expected_tool_generation":snapshot.tool_generation,"id":saved["id"],"preset_sha256":saved["preset_sha256"]}),
                reply:sender.into(),expires_at:Instant::now()+Duration::from_secs(5)},root.clone(),true);
            gate.wait_entered(Duration::from_secs(2)).unwrap();
            assert_eq!(session.document, before);
            assert_eq!(
                session.brush_tool_snapshot(1, 3).unwrap().settings,
                snapshot.settings
            );
            assert_eq!(session.history.counts(), history);
            gate.release();
            let response = finish(&mut session, &receiver).unwrap();
            assert_eq!(response["resource_imported"], !enabled);
            assert_eq!(
                session.history.counts().0,
                history.0 + usize::from(!enabled)
            );
            let actual = session.brush_tool_snapshot(1, 3).unwrap();
            assert_eq!(actual.settings.brush.radius, 37.);
            assert_eq!(actual.settings.brush.alpha, Some(resource.sha256.clone()));
            assert_eq!(actual.settings.stabilization.enabled, enabled);
            assert_eq!(
                actual.settings.stabilization.uv_distance,
                if enabled { 7. } else { 29. }
            );
            assert_eq!(
                actual.settings.stabilization.screen_distance,
                if enabled { 11. } else { 41. }
            );
            assert!(actual.ready);
        }
    }

    #[test]
    fn summary_stroke_page_exposes_typed_digest_counts_and_current_reprepare_authority() {
        let (mut session, params) = fixture();
        let root = std::env::current_dir().unwrap();
        session
            .command("paint.stabilized_stroke", params, &root)
            .unwrap();
        let result = session
            .command(
                "paint.strokes",
                json!({"texture_set_id":1,"layer_id":3,"summary_only":true}),
                &root,
            )
            .unwrap();
        assert_eq!(result["result_format"], "summary");
        assert_eq!(result["strokes"][0]["space"], "uv_stabilized");
        assert_eq!(result["strokes"][0]["source_reprepare_available"], true);
        let strokes =
            target_strokes(&session.document, &json!({"texture_set_id":1,"layer_id":3})).unwrap();
        assert_eq!(
            result["stroke_sha256"][0],
            stroke_digest(&strokes[0]).unwrap()
        );
        let StrokePath::UvStabilized(path) = &strokes[0].path else {
            panic!()
        };
        assert_eq!(result["strokes"][0]["input_records"], path.input.len());
        assert_eq!(result["strokes"][0]["dab_records"], path.dabs.len());
        assert!(result["strokes"][0].get("path").is_none());
    }

    #[test]
    fn summary_page_keeps_cap_level_dabs_accessible_for_guarded_replacement_and_masks() {
        let (mut session, mut params) = fixture();
        let root = std::env::current_dir().unwrap();
        params["request"]["reference_resolution"] = json!([1000, 1000]);
        params["request"]["brush"]["radius"] = json!(0.01);
        params["request"]["brush"]["spacing"] = json!(1.);
        params["request"]["settings"]["distance"] = json!(16.);
        params["request"]["settings"]["finish"] = json!("cursor");
        params["request"]["input"]["points"] = json!([
            {"position":[0.,0.5],"pressure":1.},{"position":[0.99999,0.5],"pressure":1.}]);
        session
            .command("paint.stabilized_stroke", params.clone(), &root)
            .unwrap();
        let page_params = json!({"texture_set_id":1,"layer_id":3,"summary_only":true,"limit":1});
        let full = session
            .command(
                "paint.strokes",
                json!({"texture_set_id":1,"layer_id":3,"limit":1}),
                &root,
            )
            .unwrap_err();
        assert!(full.contains("summary_only"), "{full}");
        let summary = session
            .command("paint.strokes", page_params.clone(), &root)
            .unwrap();
        assert_eq!(summary["strokes"][0]["dab_records"], 100000);
        assert_eq!(summary["strokes"][0]["input_records"], 2);
        assert_eq!(summary["strokes"][0]["source_reprepare_available"], true);
        assert!(serde_json::to_vec(&summary).unwrap().len() < 2048);
        let mut replacement = params;
        replacement["request_id"] = json!("large-replace");
        replacement["expected_revision"] = json!(session.revision);
        replacement["replace_index"] = json!(0);
        replacement["replace_stroke_sha256"] = summary["stroke_sha256"][0].clone();
        replacement["request"]["brush"]["opacity"] = json!(0.5);
        session
            .command("paint.stabilized_stroke", replacement, &root)
            .unwrap();
        let stroke = target_strokes(&session.document, &page_params).unwrap()[0].clone();
        let digest = stroke_digest(&stroke).unwrap();
        let mut mask_document = session.document.clone();
        Arc::make_mut(mask_document.asset.as_mut().unwrap())
            .layer_mut(1, 3)
            .unwrap()
            .mask
            .strokes
            .push(stroke);
        // A separately loaded baked document has no generated-source authority.
        let mut loaded = EditorSession::new(mask_document);
        let mask = loaded
            .command(
                "paint.strokes",
                json!({"texture_set_id":1,"layer_id":3,"mask":true,"summary_only":true}),
                &root,
            )
            .unwrap();
        assert_eq!(mask["stroke_sha256"], json!([digest]));
        assert_eq!(mask["strokes"][0]["source_reprepare_available"], false);
        let empty = loaded.command("paint.strokes",json!({"texture_set_id":1,"layer_id":3,"mask":true,"summary_only":true,"offset":1,"limit":1}),&root).unwrap();
        assert_eq!(empty["offset"], 1);
        assert_eq!(empty["total"], 1);
        assert_eq!(empty["strokes"], json!([]));
        assert_eq!(empty["stroke_sha256"], json!([]));
        // Seed the finite provenance boundary, then publish through the real path.
        while session.stabilized_paint.generated.len() < 4096 {
            let index = session.stabilized_paint.generated.len();
            session.stabilized_paint.generated.push_back(Generated {
                set: 99,
                layer: 99,
                mask: false,
                digest: format!("{index:064x}"),
            });
        }
        let (_, mut fresh) = fixture();
        fresh["session_id"] = json!(session.session_id);
        fresh["request_id"] = json!("evict-old-large");
        fresh["expected_revision"] = json!(session.revision);
        session
            .command("paint.stabilized_stroke", fresh, &root)
            .unwrap();
        // The replaced large digest may be second in the ledger, evict it too.
        let (_, mut fresh) = fixture();
        fresh["session_id"] = json!(session.session_id);
        fresh["request_id"] = json!("evict-replacement-large");
        fresh["expected_revision"] = json!(session.revision);
        session
            .command("paint.stabilized_stroke", fresh, &root)
            .unwrap();
        let evicted = session
            .command("paint.strokes", page_params, &root)
            .unwrap();
        assert_eq!(evicted["strokes"][0]["source_reprepare_available"], false);
    }

    #[test]
    fn prepared_file_snapshot_checksum_retry_budget_and_mask_routes_are_atomic() {
        let (mut session, params) = fixture();
        let root = std::env::current_dir().unwrap();
        session
            .command("paint.stabilized_stroke", params, &root)
            .unwrap();
        let stroke = target_strokes(&session.document, &json!({"texture_set_id":1,"layer_id":3}))
            .unwrap()[0]
            .clone();
        let bytes = serde_json::to_vec(&stroke).unwrap();
        let directory = root
            .join("outputs/artist-agent-stabilization-20261116-01/file-runtime")
            .join(&session.session_id);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("stroke.json");
        std::fs::write(&path, &bytes).unwrap();
        let request = json!({"session_id":session.session_id,"request_id":"file-original","expected_revision":session.revision,
            "texture_set_id":1,"layer_id":3,"path":path,"prepare":true,"stroke_sha256":format!("{:x}",Sha256::digest(&bytes))});
        let before = session.document.clone();
        let mut gate = session.acceptance_stabilized_gate.arm();
        let receiver = submit(
            &mut session,
            "paint.stroke_file",
            request.clone(),
            Duration::from_secs(5),
        );
        gate.wait_entered(Duration::from_secs(2)).unwrap();
        assert_eq!(session.document, before);
        assert!(session.stabilization_scratch_budget().retained_bytes() >= bytes.len());
        std::fs::write(&path, b"{}").unwrap();
        let retry = submit(
            &mut session,
            "paint.stroke_file",
            request.clone(),
            Duration::from_secs(5),
        );
        gate.release();
        let result = finish(&mut session, &receiver).unwrap();
        assert_eq!(finish(&mut session, &retry).unwrap(), result);
        assert_eq!(result["stroke_count"], 2);
        await_retained_bytes(
            &session.stabilization_scratch_budget(),
            session
                .receipts
                .values()
                .map(|(_, reply, _)| reply.retained_bytes())
                .sum(),
        );
        assert_eq!(
            session.stabilization_scratch_budget().retained_bytes(),
            session
                .receipts
                .values()
                .map(|(_, reply, _)| reply.retained_bytes())
                .sum::<usize>()
        );
        let before = session.document.clone();
        let history = session.history.counts();
        let mut changed = request.clone();
        changed["stroke_sha256"] = json!(format!("{:x}", Sha256::digest(b"{}")));
        assert!(
            session
                .command("paint.stroke_file", changed, &root)
                .unwrap_err()
                .contains("different command")
        );
        let mut mismatch = request.clone();
        mismatch["request_id"] = json!("file-mismatch");
        mismatch["expected_revision"] = json!(session.revision);
        assert!(
            session
                .command("paint.stroke_file", mismatch, &root)
                .unwrap_err()
                .contains("checksum")
        );
        assert_eq!(session.document, before);
        assert_eq!(session.history.counts(), history);
        let mut omitted = request.clone();
        omitted["request_id"] = json!("file-no-prepare");
        omitted["expected_revision"] = json!(session.revision);
        omitted.as_object_mut().unwrap().remove("prepare");
        assert!(
            session
                .command("paint.stroke_file", omitted, &root)
                .unwrap_err()
                .contains("prepare:true")
        );
        std::fs::write(&path, &bytes).unwrap();
        let retained = session.stabilization_scratch_budget().retained_bytes();
        let held = session
            .stabilization_scratch_budget()
            .reserve(asset::stabilization::PREPARATION_BYTES - retained - 4096)
            .unwrap();
        let mut over = request.clone();
        over["request_id"] = json!("file-budget");
        over["expected_revision"] = json!(session.revision);
        assert!(
            session
                .command("paint.stroke_file", over, &root)
                .unwrap_err()
                .contains("scratch budget")
        );
        assert_eq!(session.document, before);
        assert_eq!(session.history.counts(), history);
        drop(held);
        // The failed request can reply before its worker drops the last
        // temporary lease. Check the same bounded retirement invariant used
        // for successful prepared requests above.
        await_retained_bytes(
            &session.stabilization_scratch_budget(),
            session
                .receipts
                .values()
                .map(|(_, reply, _)| reply.retained_bytes())
                .sum(),
        );
        assert_eq!(
            session.stabilization_scratch_budget().retained_bytes(),
            session
                .receipts
                .values()
                .map(|(_, reply, _)| reply.retained_bytes())
                .sum::<usize>()
        );
        let fill=session.command("asset.layer.add",json!({"session_id":session.session_id,"request_id":"file-mask-target",
            "expected_revision":session.revision,"texture_set_id":1,"name":"Mask target","operation":{"type":"fill"}}),&root).unwrap()["selected_layer"].as_u64().unwrap();
        let mut mask = request;
        mask["request_id"] = json!("file-mask");
        mask["expected_revision"] = json!(session.revision);
        mask["layer_id"] = json!(fill);
        mask["mask"] = json!(true);
        assert_eq!(
            session.command("paint.stroke_file", mask, &root).unwrap()["stroke_count"],
            1
        );
        let inspected = session
            .command(
                "paint.strokes",
                json!({"texture_set_id":1,"layer_id":fill,"mask":true,"summary_only":true}),
                &root,
            )
            .unwrap();
        assert_eq!(
            inspected["stroke_sha256"][0],
            stroke_digest(&stroke).unwrap()
        );
        assert_eq!(inspected["strokes"][0]["source_reprepare_available"], false);
        let (mut old, _) = fixture();
        let original = old.document.clone();
        assert!(
            old.command(
                "paint.stroke_file",
                json!({"expected_revision":0,"texture_set_id":1,"layer_id":3,"path":path}),
                &root
            )
            .unwrap_err()
            .contains("prepare:true")
        );
        assert_eq!(old.document, original);
        let mut legacy = stroke;
        legacy.evaluator_version = 1;
        legacy.path = StrokePath::Uv {
            points: vec![[0.5, 0.5, 1.]],
        };
        std::fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        assert_eq!(
            old.command(
                "paint.stroke_file",
                json!({"expected_revision":0,"texture_set_id":1,"layer_id":3,"path":path}),
                &root
            )
            .unwrap()["stroke_count"],
            1
        );
        assert_eq!(old.command("paint.stroke_file",json!({"expected_revision":1,"texture_set_id":1,"layer_id":3,"path":path,"prepare":false}),&root).unwrap()["stroke_count"],2);
        let before = session.document.clone();
        let revision = session.revision;
        let counts = session.history.counts();
        for flag in [None, Some(false)] {
            let mut legacy_request = json!({"session_id":session.session_id,"request_id":format!("resolved-legacy-{flag:?}"),
                "expected_revision":revision,"texture_set_id":1,"layer_id":3,"path":path});
            if let Some(flag) = flag {
                legacy_request["prepare"] = json!(flag);
            }
            assert!(session.requires_stabilized_preparation("paint.stroke_file", &legacy_request));
            assert!(
                session
                    .command("paint.stroke_file", legacy_request, &root)
                    .unwrap_err()
                    .contains("prepare:true")
            );
            assert_eq!(session.document, before);
            assert_eq!(session.revision, revision);
            assert_eq!(session.history.counts(), counts);
        }
    }
    #[test]
    fn prepared_summary_inspection_reuses_captured_document_metadata() {
        let (mut session, _) = fixture();
        let mut base = session.document.clone();
        base.name = "n".repeat(1024 * 1024);
        let original_name = base.name.as_ptr();
        let budget = asset::stabilization::control::ScratchBudget::default();
        let held = budget
            .reserve(asset::stabilization::PREPARATION_BYTES - 32768)
            .unwrap();
        let mut control = WorkControl::new(budget.clone(), Arc::new(Default::default()));
        let (_, history) = session.history.preparation_snapshot().unwrap();
        let guard = NativePreparationGuard {
            quick_mask: Default::default(),
            binding: session.brush_tool_snapshot(1, 3).unwrap().binding,
            tool_generation: 0,
            selection_epoch: 0,
            gesture_id: 1,
            canvas_epoch: 1,
        };
        let prepared = run_api(
            base,
            history,
            0,
            "paint.strokes",
            json!({"texture_set_id":1,"layer_id":3,"summary_only":true}),
            Path::new("."),
            &guard,
            None,
            None,
            &|| false,
            &mut control,
            None,
            None,
            Default::default(),
            false,
            None,
        )
        .unwrap();
        assert_eq!(
            prepared.document.name.as_ptr(),
            original_name,
            "Read-only inspection cloned the captured document metadata"
        );
        assert!(!prepared.changed);
        drop(prepared);
        drop(control);
        drop(held);
        assert_eq!(budget.retained_bytes(), 0);
    }

    #[test]
    fn charged_reply_cache_eviction_destroys_trees_off_owner() {
        for byte_pressure in [false, true] {
            let (mut session, _) = fixture();
            let mut page = json!({"strokes":(0..5000).map(|index|json!({"point":[index,0,1],"direction":[1,0]})).collect::<Vec<_>>(),"marker":"cache-disposal-marker"});
            let marker = page["marker"].as_str().unwrap().as_ptr();
            let watched = crate::allocation_probe::watch_deallocation(marker);
            let budget = session.stabilization_scratch_budget();
            let reply = shared_result(Ok(page.take()), &budget, &|| false).unwrap();
            session.remember_shared_command(
                Some("000-page".into()),
                "page-signature".into(),
                reply,
            );
            assert!(budget.retained_bytes() > 0);
            if byte_pressure {
                let pressure = shared_result(
                    Ok(Value::String("x".repeat(16 * 1024 * 1024))),
                    &budget,
                    &|| false,
                )
                .unwrap();
                session.remember_shared_command(
                    Some("pressure".into()),
                    "pressure-signature".into(),
                    pressure,
                );
            } else {
                for index in 0..512 {
                    session.remember_command(
                        Some(format!("z-{index:04}")),
                        "small".into(),
                        Ok(json!({"revision":0})),
                    );
                }
            }
            assert!(!session.receipts.contains_key("000-page"));
            assert_ne!(
                watched.destroyed_on(),
                std::thread::current().id(),
                "Cache eviction freed a structured reply on its owner"
            );
        }
    }

    #[test]
    fn authenticated_join_rejection_cache_and_expiry_dispose_params_off_owner() {
        for route in ["join", "conflict", "busy", "cached", "expired"] {
            let (mut session, mut params) = fixture();
            params["request"]["input"]["points"] = json!(
                (0..5000)
                    .map(|_| json!({"position":[0.5,0.5],"pressure":1}))
                    .collect::<Vec<_>>()
            );
            assert!(serde_json::to_vec(&params).unwrap().len() > 100000);
            let mut gate = session.acceptance_stabilized_gate.arm();
            let first = submit(
                &mut session,
                "paint.stabilized_stroke",
                params.clone(),
                Duration::from_secs(9),
            );
            gate.wait_entered(Duration::from_secs(3)).unwrap();
            if route == "cached" {
                gate.release();
                finish(&mut session, &first).unwrap();
            }
            if route == "conflict" {
                params["request"]["brush"]["radius"] = json!(17.0);
            }
            if route == "busy" {
                params["request_id"] = json!("another-identity");
            }
            let watched = crate::allocation_probe::watch_deallocation(
                params["request_id"].as_str().unwrap().as_ptr(),
            );
            let identity =
                EditorSession::prepared_request_identity("paint.stabilized_stroke", &params)
                    .unwrap();
            let (reply, receiver) = crate::bridge::reply_channel();
            let mut request = Request {
                prepared_identity: Some(identity),
                method: "paint.stabilized_stroke".into(),
                params,
                reply,
                expires_at: Instant::now() + Duration::from_secs(9),
            };
            if route == "expired" {
                request.expires_at = Instant::now() - Duration::from_millis(1);
            }
            let completion = request.prepare_disposal().unwrap();
            session.defer_stabilized_paint(request, std::env::current_dir().unwrap());
            assert_ne!(
                watched.destroyed_on(),
                std::thread::current().id(),
                "{route} recursively freed incoming params on owner"
            );
            completion.wait();
            if route == "join" {
                assert!(receiver.try_recv().is_err());
            } else if route != "expired" {
                assert!(receiver.recv_timeout(Duration::from_secs(1)).is_ok());
            }
            gate.release();
            if route != "cached" {
                finish(&mut session, &first).unwrap();
            }
        }
    }

    #[test]
    fn prepaid_reply_retirement_saturates_budget_without_blocking_owner_or_releasing_early() {
        let budget = ScratchBudget::default();
        let gate = crate::acceptance::DeliveryGate::default();
        let mut held = gate.arm();
        let ticket = crate::bridge::disposal::Ticket::held(gate).unwrap();
        let first_value = json!({"block":"retirement"});
        let bytes = SharedReply::allocation_bytes(
            super::super::budget::json_heap(&first_value, &|| false).unwrap(),
        );
        let first = SharedReply::charged(
            Ok(first_value),
            budget.reserve(bytes).unwrap(),
            bytes,
            ticket,
        );
        drop(first);
        held.wait_entered(Duration::from_secs(3)).unwrap();
        let mut replies = Vec::new();
        loop {
            let value = Value::String("x".repeat(256 * 1024));
            match shared_result(Ok(value), &budget, &|| false) {
                Ok(reply) => replies.push(reply),
                Err(error) => {
                    assert!(error.contains("scratch budget"));
                    break;
                }
            }
            assert!(replies.len() < 300);
        }
        assert!(replies.len() > 200);
        let retained = budget.retained_bytes();
        assert!(retained <= asset::stabilization::PREPARATION_BYTES);
        let (sent, returned) = mpsc::channel();
        let owner = thread::spawn(move || {
            let (_, allocations) = crate::allocation_probe::allocated(|| drop(replies));
            sent.send(allocations).unwrap();
        });
        let returned = returned.recv_timeout(Duration::from_secs(3));
        assert_eq!(
            budget.retained_bytes(),
            retained,
            "Queued nodes released permits while their payloads were still held"
        );
        held.release();
        owner.join().unwrap();
        assert_eq!(
            returned.unwrap(),
            0,
            "Retirement handoff allocated an overflow queue on owner"
        );
        crate::bridge::disposal::drain();
        assert_eq!(budget.retained_bytes(), 0);
    }
}
