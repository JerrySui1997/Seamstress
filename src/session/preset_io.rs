//! Bounded worker preparation with owner-thread guarded finalization.
use super::{EditorSession, brush_tools::BrushToolSnapshot};
use crate::{
    asset::{
        Resource,
        brush_presets::{self, BrushToolSettings, PreparedPreset},
    },
    bridge::Request,
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Instant,
};
type Response = Result<Value, String>;

#[derive(Default)]
pub(super) struct PresetQueue {
    pending: Option<Pending>,
}
impl Drop for PresetQueue {
    fn drop(&mut self) {
        if let Some(pending) = &self.pending {
            pending.cancel.store(true, Ordering::Relaxed);
        }
    }
}
struct Pending {
    request_id: Option<String>,
    signature: String,
    waiters: Vec<Request>,
    receiver: mpsc::Receiver<Result<Prepared, String>>,
    cancel: Arc<AtomicBool>,
    guard: Option<ApplyGuard>,
    deadline: Instant,
}
impl PresetQueue {
    pub(super) fn pending_signature(&self, id: &str) -> Option<&str> {
        self.pending
            .as_ref()
            .filter(|p| p.request_id.as_deref() == Some(id))
            .map(|p| p.signature.as_str())
    }
}
struct ApplyGuard {
    revision: u64,
    snapshot: BrushToolSnapshot,
    selection: Option<u64>,
}
enum Work {
    StackQuery(String, Value),
    StackSave(u64, Box<crate::document::Document>, Value),
    Query(String, Value),
    Save {
        source_revision: u64,
        name: String,
        tags: Vec<String>,
        settings: Box<BrushToolSettings>,
        resource: Option<Arc<Resource>>,
    },
    Apply(Value),
}
enum Prepared {
    Value(Value),
    Save(Value, u64),
    Apply(Box<PreparedPreset>),
}
impl Work {
    fn run(self, root: &Path, cancel: &dyn Fn() -> bool) -> Result<Prepared, String> {
        match self {
            Self::StackQuery(mode, params) => {
                crate::asset::stack_presets::query(root, &mode, &params, cancel)
                    .map(Prepared::Value)
            }
            Self::StackSave(revision, document, params) => {
                crate::asset::stack_presets::save(root, &document, &params, cancel)
                    .map(|v| Prepared::Save(v, revision))
            }
            Self::Query(mode, params) => {
                brush_presets::query(root, &mode, &params, cancel).map(Prepared::Value)
            }
            Self::Save {
                source_revision,
                name,
                tags,
                settings,
                resource,
            } => brush_presets::save(root, &name, &tags, &settings, resource.as_deref(), cancel)
                .map(|v| Prepared::Save(v, source_revision)),
            Self::Apply(params) => brush_presets::prepare_apply(root, &params, cancel)
                .map(|prepared| Prepared::Apply(Box::new(prepared))),
        }
    }
}
impl EditorSession {
    pub fn is_preset_io(method: &str) -> bool {
        method.starts_with("paint.preset.")
            || matches!(
                method,
                "asset.preset.list" | "asset.preset.get" | "asset.preset.save"
            )
    }
    pub fn cancel_preset_io(&mut self) {
        self.cancel_prepared_preset();
        if let Some(pending) = &self.preset_io.pending {
            pending.cancel.store(true, Ordering::Relaxed);
        }
    }
    fn capture_preset(
        &mut self,
        method: &str,
        params: &Value,
        selection: Option<u64>,
    ) -> Result<(Work, Option<ApplyGuard>), String> {
        if method.starts_with("asset.preset.") {
            if matches!(method, "asset.preset.list" | "asset.preset.get") {
                return Ok((
                    Work::StackQuery(
                        method.trim_start_matches("asset.preset.").into(),
                        params.clone(),
                    ),
                    None,
                ));
            }
            let revision = params["expected_revision"]
                .as_u64()
                .ok_or("Missing expected_revision")?;
            self.check_revision(revision)?;
            if self.read_only {
                return Err("Project is open read-only".into());
            }
            let set = params["texture_set_id"]
                .as_u64()
                .ok_or("Missing texture_set_id")?;
            self.document
                .asset
                .as_ref()
                .ok_or("Import a mesh first")?
                .texture_set(set)?;
            return match method {
                "asset.preset.save" => Ok((
                    Work::StackSave(revision, Box::new(self.document.clone()), params.clone()),
                    None,
                )),
                _ => Err("Unknown stack preset command".into()),
            };
        }
        if matches!(method, "paint.preset.list" | "paint.preset.get") {
            return Ok((
                Work::Query(
                    method.trim_start_matches("paint.preset.").into(),
                    params.clone(),
                ),
                None,
            ));
        }
        let expected = params["expected_revision"]
            .as_u64()
            .ok_or("Missing expected_revision")?;
        self.check_revision(expected)?;
        if self.read_only {
            return Err("Project is open read-only".into());
        }
        if method == "paint.preset.apply" {
            let target = (
                params["texture_set_id"]
                    .as_u64()
                    .ok_or("Missing texture_set_id")?,
                params["layer_id"].as_u64().ok_or("Missing layer_id")?,
            );
            if self
                .brush_tools
                .entries
                .get(&target)
                .map(|(generation, _, _)| *generation)
                != params["expected_tool_generation"].as_u64()
            {
                return Err("Brush tool changed; inspect and reconcile".into());
            }
        }
        let snapshot = self.brush_tool_snapshot(
            params["texture_set_id"]
                .as_u64()
                .ok_or("Missing texture_set_id")?,
            params["layer_id"].as_u64().ok_or("Missing layer_id")?,
        )?;
        if method == "paint.preset.save" {
            let settings: BrushToolSettings =
                serde_json::from_value(params["settings"].clone()).map_err(|e| e.to_string())?;
            settings.validate()?;
            let resource = settings
                .brush
                .alpha
                .as_ref()
                .map(|key| {
                    self.document
                        .asset
                        .as_ref()
                        .unwrap()
                        .resources
                        .get(key)
                        .cloned()
                        .ok_or("Alpha unavailable: reapply the preset or clear alpha")
                })
                .transpose()?;
            return Ok((
                Work::Save {
                    source_revision: expected,
                    name: params["name"].as_str().ok_or("Missing name")?.into(),
                    tags: serde_json::from_value(params.get("tags").cloned().unwrap_or(json!([])))
                        .map_err(|e| e.to_string())?,
                    settings: Box::new(settings),
                    resource,
                },
                None,
            ));
        }
        if method != "paint.preset.apply" {
            return Err("Unknown preset command".into());
        }
        if params["expected_tool_generation"].as_u64() != Some(snapshot.tool_generation) {
            return Err("Brush tool changed; inspect and reconcile".into());
        }
        self.check_brush_input(snapshot.binding.texture_set_id, snapshot.binding.layer_id)?;
        Ok((
            Work::Apply(params.clone()),
            Some(ApplyGuard {
                revision: expected,
                snapshot,
                selection,
            }),
        ))
    }
    fn finish_preset(&mut self, prepared: Prepared, guard: Option<ApplyGuard>) -> Response {
        match prepared {
            Prepared::Value(v) => Ok(v),
            Prepared::Save(mut v, source) => {
                v["source_revision"] = json!(source);
                v["revision"] = json!(self.revision);
                Ok(v)
            }
            Prepared::Apply(prepared) => {
                let mut prepared = *prepared;
                let guard = guard.ok_or("Missing preset binding")?;
                self.check_revision(guard.revision)?;
                if self.read_only {
                    return Err("Project is open read-only".into());
                }
                let current = self.brush_tool_snapshot(
                    guard.snapshot.binding.texture_set_id,
                    guard.snapshot.binding.layer_id,
                )?;
                if current.binding != guard.snapshot.binding
                    || current.tool_generation != guard.snapshot.tool_generation
                    || guard
                        .selection
                        .is_some_and(|s| s != self.brush_selection_epoch)
                {
                    return Err("Preset target or draft changed; inspect and reconcile".into());
                }
                self.check_brush_input(current.binding.texture_set_id, current.binding.layer_id)?;
                if !prepared.settings.stabilization.enabled {
                    prepared.settings.stabilization = current.settings.stabilization;
                    prepared.settings.stabilization.enabled = false;
                }
                prepared.settings.validate()?;
                // Reserve generation before the only possible authored edit.
                let generation = if prepared.settings != current.settings {
                    self.brush_tools
                        .generation
                        .checked_add(1)
                        .ok_or("Brush generation limit reached")?
                } else {
                    current.tool_generation
                };
                let resource_key = prepared.resource.as_ref().map(|r| r.sha256.clone());
                let imported = resource_key.as_ref().is_some_and(|key| {
                    !self
                        .document
                        .asset
                        .as_ref()
                        .unwrap()
                        .resources
                        .contains_key(key)
                });
                if let Some(resource) = &prepared.resource
                    && let Some(existing) = self
                        .document
                        .asset
                        .as_ref()
                        .unwrap()
                        .resources
                        .get(&resource.sha256)
                    && (existing.sha256 != resource.sha256 || existing.bytes != resource.bytes)
                {
                    return Err(
                        "Existing alpha resource identity differs from verified preset bytes"
                            .into(),
                    );
                }
                if imported {
                    let resource = prepared.resource.unwrap();
                    self.edit(guard.revision, |doc| {
                        Arc::make_mut(doc.asset.as_mut().ok_or("Import a mesh first")?)
                            .resources
                            .insert(resource.sha256.clone(), Arc::new(resource));
                        Ok(())
                    })?;
                }
                self.brush_tools.generation = self.brush_tools.generation.max(generation);
                let key = (current.binding.texture_set_id, current.binding.layer_id);
                let mut radii = self.brush_tools.entries[&key].2.clone();
                radii.record(&prepared.settings);
                self.brush_tools
                    .entries
                    .insert(key, (generation, prepared.settings.clone(), radii));
                Ok(
                    json!({"revision":self.revision,"texture_set_id":current.binding.texture_set_id,"layer_id":current.binding.layer_id,"tool_generation":generation,"settings":prepared.settings,"preset_sha256":prepared.preset_sha256,"resource":resource_key,"resource_imported":imported,"ready":true}),
                )
            }
        }
    }
    pub(super) fn preset_command(&mut self, method: &str, params: &Value, root: &Path) -> Response {
        let (work, guard) = self.capture_preset(method, params, None)?;
        let prepared = work.run(root, &|| false)?;
        self.finish_preset(prepared, guard)
    }
    pub fn defer_preset(&mut self, mut request: Request, root: PathBuf, native: bool) {
        if self.requires_stabilized_preparation(&request.method, &request.params) {
            self.defer_prepared_request(request, root, native, false);
            return;
        }
        if !request.is_current() {
            return;
        }
        let (id, signature, receipt) = match self.prepare_command(&request.method, &request.params)
        {
            Ok(v) => v,
            Err(e) => {
                let _ = request.reply.send(Err(e));
                return;
            }
        };
        if let Some(result) = receipt {
            let _ = request.reply.send_shared(result);
            return;
        }
        if let Some(pending) = &mut self.preset_io.pending {
            if id.is_some() && id == pending.request_id && pending.waiters.len() < 32 {
                request.discard_params();
                pending.waiters.push(request);
            } else {
                let _ = request.reply.send(Err(
                    "Brush preset preparation queue is full; wait for the current operation".into(),
                ));
            }
            return;
        }
        let captured = self.capture_preset(
            &request.method,
            &request.params,
            native.then_some(self.brush_selection_epoch),
        );
        let (work, guard) = match captured {
            Ok(v) => v,
            Err(e) => {
                self.remember_command(id, signature, Err(e.clone()));
                let _ = request.reply.send(Err(e));
                return;
            }
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let deadline = request.expires_at;
        let (sender, receiver) = mpsc::sync_channel(1);
        #[cfg(test)]
        let delivery_gate =
            matches!(&work, Work::Apply(_)).then(|| self.acceptance_preset_gate.clone());
        match std::thread::Builder::new()
            .name("brush-preset-io".into())
            .spawn(move || {
                let result = work.run(&root, &|| {
                    worker_cancel.load(Ordering::Relaxed) || Instant::now() >= deadline
                });
                #[cfg(test)]
                if let Some(gate) = delivery_gate {
                    gate.pause();
                }
                let _ = sender.send(result);
            }) {
            Ok(_) => {
                self.preset_io.pending = Some(Pending {
                    request_id: id,
                    signature,
                    waiters: {
                        request.discard_params();
                        vec![request]
                    },
                    receiver,
                    cancel,
                    guard,
                    deadline,
                })
            }
            Err(e) => {
                let _ = request.reply.send(Err(e.to_string()));
            }
        }
    }
    pub fn poll_presets(&mut self) {
        let Some(pending) = &self.preset_io.pending else {
            return;
        };
        let result = match pending.receiver.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("Brush preset worker disconnected".into()),
        };
        let pending = self.preset_io.pending.take().unwrap();
        let result = match result {
            Ok(value @ Prepared::Save(..)) => self.finish_preset(value, pending.guard),
            _ if pending.cancel.load(Ordering::Relaxed) || Instant::now() >= pending.deadline => {
                Err("Brush preset operation cancelled or deadline exceeded".into())
            }
            result => result.and_then(|v| self.finish_preset(v, pending.guard)),
        };
        #[cfg(test)]
        {
            self.acceptance_preset_result = Some(result.as_ref().map(|_| ()).map_err(Clone::clone));
        }
        self.remember_command(pending.request_id, pending.signature, result.clone());
        for waiter in pending.waiters {
            if waiter.is_current() {
                let _ = waiter.reply.send(result.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    fn queued(
        session: &mut EditorSession,
    ) -> (
        mpsc::SyncSender<Result<Prepared, String>>,
        mpsc::Receiver<Response>,
    ) {
        let (sender, receiver) = mpsc::sync_channel(1);
        let (reply, response) = mpsc::channel();
        let deadline = Instant::now() + Duration::from_secs(30);
        session.preset_io.pending = Some(Pending {
            request_id: Some("queued".into()),
            signature: "signature".into(),
            waiters: vec![Request {
                prepared_identity: None,
                method: "paint.preset.list".into(),
                params: json!({}),
                reply: reply.into(),
                expires_at: deadline,
            }],
            receiver,
            cancel: Arc::new(AtomicBool::new(false)),
            guard: None,
            deadline,
        });
        (sender, response)
    }
    #[test]
    fn disconnected_preset_worker_releases_queue_and_records_recoverable_failure() {
        let mut session = EditorSession::new(Default::default());
        let (sender, receiver) = queued(&mut session);
        drop(sender);
        session.poll_presets();
        assert!(session.preset_io.pending.is_none());
        assert!(
            receiver
                .recv()
                .unwrap()
                .unwrap_err()
                .contains("disconnected")
        );
        assert!(session.receipts["queued"].1.error().is_some());
        assert_eq!(session.revision, 0);
    }
    #[test]
    fn expired_request_does_not_start_worker_or_record_receipt() {
        let mut session = EditorSession::new(Default::default());
        let (reply, receiver) = mpsc::channel();
        session.defer_preset(
            Request {
                prepared_identity: None,
                method: "paint.preset.list".into(),
                params: json!({}),
                reply: reply.into(),
                expires_at: Instant::now(),
            },
            std::env::temp_dir(),
            false,
        );
        assert!(session.preset_io.pending.is_none());
        assert!(session.receipts.is_empty());
        assert!(receiver.try_recv().is_err());
    }
    #[test]
    fn dropping_session_cancels_accepted_preset_preparation() {
        let mut session = EditorSession::new(Default::default());
        let (_sender, _receiver) = queued(&mut session);
        let cancel = session.preset_io.pending.as_ref().unwrap().cancel.clone();
        drop(session);
        assert!(cancel.load(Ordering::Relaxed));
    }
    #[test]
    fn deadline_is_rechecked_after_worker_delivery_before_owner_finalization() {
        let mut session = EditorSession::new(Default::default());
        let (sender, receiver) = queued(&mut session);
        sender
            .send(Ok(Prepared::Value(json!({"unexpected":"late"}))))
            .unwrap();
        session.preset_io.pending.as_mut().unwrap().deadline = Instant::now();
        session.poll_presets();
        assert!(receiver.recv().unwrap().unwrap_err().contains("deadline"));
        assert!(session.preset_io.pending.is_none());
        assert_eq!(session.history.counts(), (0, 0));
    }
}
