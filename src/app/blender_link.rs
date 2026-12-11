//! Authenticated, local Blender preview. A poll renews a short lease; normal
//! editor sessions do not allocate a second evaluator or transfer material maps.
mod mapping;
use super::{
    Workbench,
    live_frames::{LiveEvaluator, LiveSource},
};
use crate::storage::Scratch;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Edit {
    revision: u64,
    gesture: u64,
    sample: u64,
    control_drag: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Request {
    edit: Edit,
    preview: bool,
}

impl Request {
    // A slow preview may finish behind the pen, but it must belong to the
    // currently active gesture. Completing or cancelling it invalidates it.
    fn current(self, edit: Edit) -> bool {
        if self.preview
            && self.edit.control_drag.is_some()
            && self.edit.control_drag == edit.control_drag
            && self.edit.gesture == 0
            && edit.gesture == 0
        {
            return self.edit.revision <= edit.revision;
        }
        self.edit.revision == edit.revision
            && self.edit.gesture == edit.gesture
            && self.edit.control_drag == edit.control_drag
            && (self.preview || self.edit.sample == edit.sample)
    }
}

struct Work {
    source: LiveSource,
    request: Request,
    cancelled: Arc<AtomicBool>,
}

struct Worker {
    submit: mpsc::SyncSender<Work>,
    results: mpsc::Receiver<Result<mapping::Frame, String>>,
    pending: Option<(Request, Arc<AtomicBool>)>,
}

impl Worker {
    fn new(repaint: Option<eframe::egui::Context>) -> Result<Self, String> {
        let (submit, jobs) = mpsc::sync_channel::<Work>(1);
        let (reply, results) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("Blender material preview".into())
            .spawn(move || {
                let mut renderer = LiveEvaluator::default();
                while let Ok(work) = jobs.recv() {
                    let cancelled = || work.cancelled.load(Ordering::Acquire);
                    let result = work
                        .source
                        .render(&mut renderer, &cancelled)
                        .and_then(|maps| {
                            if cancelled() {
                                return Err("Preview superseded".into());
                            }
                            mapping::publish(
                                maps,
                                work.request.edit.revision,
                                work.request.preview,
                                work.request.edit.gesture != 0,
                            )
                        });
                    if reply.send(result).is_err() {
                        break;
                    }
                    if let Some(ctx) = &repaint {
                        ctx.request_repaint();
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            submit,
            results,
            pending: None,
        })
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some((_, cancel)) = &self.pending {
            cancel.store(true, Ordering::Release);
        }
    }
}

enum Geometry {
    Writing {
        receive: mpsc::Receiver<Result<Scratch, String>>,
        control: crate::jobs::JobControl,
    },
    Ready(Scratch),
}
impl Drop for Geometry {
    fn drop(&mut self) {
        if let Self::Writing { control, .. } = self {
            control.cancel();
        }
    }
}

#[derive(Default)]
pub(super) struct BlenderLink {
    epoch: u64,
    active_document: Option<String>,
    last_poll: Option<Instant>,
    change: Option<(Edit, Instant)>,
    last_image_submit: Option<Instant>,
    worker: Option<Worker>,
    geometry: Option<(String, Geometry)>,
    frame: Option<(Request, mapping::Frame)>,
    failure: Option<(Request, String)>,
    sequence: u64,
    repaint: Option<eframe::egui::Context>,
    polls: Vec<(Instant, crate::bridge::Request)>,
    drag_serial: u64,
    control_drag: Option<(eframe::egui::Id, u64)>,
}

impl BlenderLink {
    pub(super) fn document_opened(&mut self) {
        self.epoch += 1;
        self.stop();
        self.geometry = None;
    }
    fn stop(&mut self) {
        self.worker = None;
        self.frame = None;
        self.change = None;
        self.failure = None;
        self.active_document = None;
        self.control_drag = None;
        self.last_poll = None;
    }
}

impl Workbench {
    /// Only revisions authored by the widget while its pointer is captured
    /// belong to this stream. A bridge edit or history change breaks the chain.
    pub(super) fn observe_blender_control_drag(
        &mut self,
        ctx: &eframe::egui::Context,
        before: u64,
    ) {
        let revision = self.revision;
        let link = &mut self.blender_link;
        let dragged = if link.last_poll.is_some() {
            ctx.dragged_id()
        } else {
            None
        };
        let Some(widget) = dragged else {
            link.control_drag = None;
            return;
        };
        if link
            .control_drag
            .is_some_and(|(id, rev)| id != widget || rev != before)
        {
            link.control_drag = None;
        }
        if revision != before {
            if link.control_drag.is_none() {
                link.drag_serial += 1;
            }
            link.control_drag = Some((widget, revision));
        }
    }
    pub(super) fn live_control_drag_id(&self) -> Option<u64> {
        self.blender_link
            .control_drag
            .filter(|(_, revision)| *revision == self.revision)
            .map(|_| self.blender_link.drag_serial)
    }
    fn link_document(&self) -> String {
        let source = self
            .document
            .source
            .as_ref()
            .map_or("", |s| s.sha256.as_str());
        format!(
            "{}/{}/{}/{}",
            self.session_id,
            self.blender_link.epoch,
            self.brush_document_epoch(),
            source
        )
    }
    fn link_edit(&self) -> Edit {
        Edit {
            revision: self.revision,
            gesture: self.live_gesture_id(),
            sample: self.live_gesture_key(),
            control_drag: self.live_control_drag_id(),
        }
    }

    pub(super) fn handle_blender_poll(&mut self, request: crate::bridge::Request, root: &Path) {
        let result = self.blender_link_command("live_link.poll", &request.params, root);
        let wait = request.params["wait_ms"].as_u64().unwrap_or(0);
        if wait > 0
            && self.blender_link.polls.len() < 8
            && result
                .as_ref()
                .is_ok_and(|r| r["frame"].is_null() && r["error"].is_null())
        {
            self.blender_link
                .polls
                .push((Instant::now() + Duration::from_millis(wait), request));
        } else {
            let _ = request.reply.send(result);
        }
    }

    pub(super) fn present_blender_link(&mut self, ctx: &eframe::egui::Context) {
        if self.blender_link.repaint.is_none() {
            self.blender_link.repaint = Some(ctx.clone());
        }
        if self.blender_link.last_poll.is_none() && self.blender_link.polls.is_empty() {
            return;
        }
        self.tick_blender_link();
        let document = self.link_document();
        let edit = self.link_edit();
        let mut index = 0;
        while index < self.blender_link.polls.len() {
            let (deadline, request) = &self.blender_link.polls[index];
            let result = if request.params["document"].as_str() != Some(document.as_str()) {
                Err("The linked document changed. Choose the Blender target again.".into())
            } else {
                let after = request.params["after"].as_u64().unwrap_or(0);
                let receipt = self.live_frame_receipt(&document, edit, after);
                if receipt["frame"].is_null()
                    && receipt["error"].is_null()
                    && Instant::now() < *deadline
                {
                    index += 1;
                    continue;
                }
                Ok(receipt)
            };
            let (_, request) = self.blender_link.polls.swap_remove(index);
            let _ = request.reply.send(result);
        }
    }

    fn tick_blender_link(&mut self) {
        let Some(last_poll) = self.blender_link.last_poll else {
            return;
        };
        if last_poll.elapsed() > Duration::from_secs(10)
            || self.blender_link.active_document.as_deref() != Some(&self.link_document())
        {
            self.blender_link.stop();
            return;
        }
        let edit = self.link_edit();
        let link = &mut self.blender_link;
        if link.change.is_none_or(|(previous, _)| previous != edit) {
            link.change = Some((edit, Instant::now()));
        }
        let settle = if edit.gesture == 0 { 300 } else { 850 };
        let preview = link.change.unwrap().1.elapsed() < Duration::from_millis(settle);
        let mut request = Request { edit, preview };
        if let Some(worker) = &mut link.worker
            && let Some((pending, cancel)) = &worker.pending
        {
            if !pending.current(edit) {
                cancel.store(true, Ordering::Release);
            }
            match worker.results.try_recv() {
                Ok(result) => {
                    if !cancel.load(Ordering::Acquire) && pending.current(edit) {
                        match result {
                            Ok(frame) => {
                                link.frame = Some((*pending, frame));
                                link.sequence += 1;
                                link.failure = None;
                            }
                            Err(error) => link.failure = Some((*pending, error)),
                        }
                    }
                    worker.pending = None;
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    link.failure = Some((request, "Material preview worker stopped".into()));
                    link.worker = None;
                    return;
                }
            }
        }
        if link.frame.as_ref().is_some_and(|(r, _)| *r == request)
            || link.failure.as_ref().is_some_and(|(r, _)| *r == request)
        {
            return;
        }
        if self.dirty_at.is_some()
            && self.session.document.asset.is_none()
            && self
                .blender_link
                .last_image_submit
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(80))
            && !self.live_drag_evaluation_pending()
        {
            self.blender_link.last_image_submit = Some(Instant::now());
            self.submit_runtime();
        }
        let source = match self.capture_live_source(preview) {
            Ok(source) => source,
            Err(error) if preview && error == "Image evaluation pending" => {
                let Some((revision, source)) = edit
                    .control_drag
                    .and_then(|drag| self.accepted_live_drag_image(drag))
                else {
                    return;
                };
                request.edit.revision = revision;
                if self
                    .blender_link
                    .frame
                    .as_ref()
                    .is_some_and(|(current, _)| {
                        current.current(edit) && current.edit.revision >= revision
                    })
                {
                    return;
                }
                source
            }
            Err(error) => {
                if error != "Image evaluation pending" {
                    self.blender_link.failure = Some((request, error));
                }
                return;
            }
        };
        let link = &mut self.blender_link;
        if link.worker.is_none() {
            match Worker::new(link.repaint.clone()) {
                Ok(worker) => link.worker = Some(worker),
                Err(error) => {
                    link.failure = Some((request, error));
                    return;
                }
            }
        }
        let worker = link.worker.as_mut().unwrap();
        let cancelled = Arc::new(AtomicBool::new(false));
        if worker
            .submit
            .try_send(Work {
                source,
                request,
                cancelled: cancelled.clone(),
            })
            .is_ok()
        {
            worker.pending = Some((request, cancelled));
        } else {
            link.failure = Some((request, "Could not schedule the material preview".into()));
        }
    }

    pub(super) fn blender_link_command(
        &mut self,
        method: &str,
        params: &Value,
        root: &Path,
    ) -> Result<Value, String> {
        if !cfg!(windows) {
            return Err("Blender Live Link requires Windows".into());
        }
        let document = self.link_document();
        if method == "live_link.describe" {
            let asset = self.document.asset.as_ref();
            let sets: Vec<_> = asset
                .into_iter()
                .flat_map(|p| {
                    p.texture_sets.iter().map(|s|
                json!({"id":s.id,"name":s.name,"material":p.mesh.materials.get(s.material as usize),
                    "mesh_material":format!("material_{}",s.material),"resolution":s.resolution}))
                })
                .collect();
            return Ok(
                json!({"document":document,"revision":self.revision,"name":self.document.name,
                "kind":if asset.is_some() {"asset"} else {"image"}, "sets":sets,
                "source_hash":self.document.source.as_ref().map(|s| &s.sha256),
                "mesh_hash":asset.map(|p| &p.mesh.sha256)}),
            );
        }
        if params["document"].as_str() != Some(&document) {
            return Err("The linked document changed. Choose the Blender target again.".into());
        }
        if method == "live_link.mesh" {
            self.session.check_revision(
                params["expected_revision"]
                    .as_u64()
                    .ok_or("Missing expected_revision")?,
            )?;
            return self.live_mesh(document, root);
        }
        if method != "live_link.poll" {
            return Err("Unknown Blender link command".into());
        }
        let after = params["after"]
            .as_u64()
            .ok_or("Missing live frame sequence")?;
        if params
            .get("wait_ms")
            .is_some_and(|v| v.as_u64().is_none_or(|n| n > 500))
        {
            return Err("wait_ms must be an integer from 0 to 500".into());
        }
        if self.blender_link.active_document.as_ref() != Some(&document) {
            self.blender_link.stop();
            self.blender_link.active_document = Some(document.clone());
        }
        self.blender_link.last_poll = Some(Instant::now());
        self.tick_blender_link();
        Ok(self.live_frame_receipt(&document, self.link_edit(), after))
    }

    fn live_frame_receipt(&self, document: &str, edit: Edit, after: u64) -> Value {
        let link = &self.blender_link;
        let frame = link
            .frame
            .as_ref()
            .filter(|(req, _)| req.current(edit) && link.sequence > after)
            .map(|(_, frame)| &frame.metadata);
        let error = link
            .failure
            .as_ref()
            .filter(|(req, _)| req.current(edit))
            .map(|(_, e)| e);
        json!({"document":document,"sequence":link.sequence,"frame":frame,"error":error})
    }

    fn live_mesh(&mut self, document: String, root: &Path) -> Result<Value, String> {
        if self
            .blender_link
            .geometry
            .as_ref()
            .is_none_or(|(key, _)| key != &document)
        {
            let project = self
                .document
                .asset
                .clone()
                .ok_or("Open a mesh project first")?;
            let root = root.to_owned();
            let (send, receive) = mpsc::sync_channel(1);
            let control = crate::jobs::JobControl::default();
            let writer = control.clone();
            std::thread::Builder::new()
                .name("Blender mesh transfer".into())
                .spawn(move || {
                    let result = Scratch::new(&root).and_then(|scratch| {
                        crate::asset::export::write_live_mesh(&project, scratch.path(), &writer)?;
                        Ok(scratch)
                    });
                    let _ = send.send(result);
                })
                .map_err(|e| e.to_string())?;
            self.blender_link.geometry = Some((document, Geometry::Writing { receive, control }));
        }
        let (_, geometry) = self.blender_link.geometry.as_mut().unwrap();
        if let Geometry::Writing { receive, .. } = geometry {
            match receive.try_recv() {
                Ok(Ok(scratch)) => *geometry = Geometry::Ready(scratch),
                Err(mpsc::TryRecvError::Empty) => return Ok(json!({"pending":true})),
                Ok(Err(error)) => {
                    self.blender_link.geometry = None;
                    return Err(error);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.blender_link.geometry = None;
                    return Err("Mesh transfer worker stopped".into());
                }
            }
        }
        let Geometry::Ready(scratch) = geometry else {
            unreachable!()
        };
        Ok(json!({"pending":false,"path":scratch.path().join("asset.obj")}))
    }

    pub(super) fn blender_link_button(&mut self, ui: &mut eframe::egui::Ui) {
        if !cfg!(windows) {
            return;
        }
        let button = ui.button("Link to Blender");
        self.workspace
            .regions
            .insert("blender-live-link".into(), button.rect);
        if button.clicked() {
            match self.invite_blender() {
                Ok(()) => {
                    self.workspace.notice =
                        "In Blender, open the Seamstress panel and choose the link target.".into()
                }
                Err(error) => self.workspace.notice = error,
            }
        }
    }

    fn invite_blender(&self) -> Result<(), String> {
        let session = self
            .bridge
            .as_ref()
            .ok_or("Start the editor with its local session enabled")?;
        let folder = std::env::var_os("SEAMSTRESS_BLENDER_INVITATION_DIR")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("LOCALAPPDATA")
                    .map(|d| PathBuf::from(d).join("Seamstress/live-link"))
            })
            .ok_or("Local app data is unavailable")?;
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let path = std::path::absolute(&session.session_file).map_err(|e| e.to_string())?;
        let invitation = json!({"session_file":path,"document":self.link_document()});
        let mut random = [0; 8];
        getrandom::fill(&mut random).map_err(|e| e.to_string())?;
        let temporary = folder.join(format!("invite-{:016x}.tmp", u64::from_le_bytes(random)));
        Self::write_new(&temporary, invitation.to_string().as_bytes())?;
        let result = std::fs::rename(&temporary, folder.join("invitation.json"));
        if result.is_err() {
            let _ = std::fs::remove_file(temporary);
        }
        result.map_err(|e| e.to_string())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::Workbench;
    use serde_json::json;

    #[test]
    fn preview_from_a_completed_control_drag_cannot_arrive_after_release() {
        let dragging = super::Edit {
            revision: 7,
            gesture: 0,
            sample: 0,
            control_drag: Some(12),
        };
        let preview = super::Request {
            edit: dragging,
            preview: true,
        };
        assert!(preview.current(super::Edit {
            revision: 8,
            ..dragging
        }));
        assert!(!preview.current(super::Edit {
            control_drag: None,
            ..dragging
        }));
    }

    #[test]
    fn link_identifies_document_and_rejects_a_stale_poll() {
        let mut editor = Workbench::demo().unwrap();
        let root = std::env::temp_dir();
        let state = editor
            .handle_agent("live_link.describe", json!({}), &root)
            .unwrap();
        assert_eq!(state["kind"], "image");
        assert!(state["document"].as_str().is_some_and(|id| !id.is_empty()));
        let err = editor
            .handle_agent("live_link.poll", json!({"document":"old","after":0}), &root)
            .unwrap_err();
        assert!(err.contains("document"), "{err}");
    }

    #[test]
    fn waiting_reader_is_released_when_the_editor_replaces_its_document() {
        use crate::bridge::{Request, reply_channel};
        use std::time::{Duration, Instant};
        let mut app = Workbench::demo().unwrap();
        let doc = app.link_document();
        let (reply, reader) = reply_channel();
        app.handle_blender_poll(
            Request {
                method: "live_link.poll".into(),
                params: json!({"document":doc,"after":0,"wait_ms":500}),
                reply,
                prepared_identity: None,
                expires_at: Instant::now() + Duration::from_secs(1),
            },
            &std::env::temp_dir(),
        );
        assert!(reader.try_recv().is_err());
        app.blender_link.document_opened();
        app.present_blender_link(&eframe::egui::Context::default());
        let result = reader.recv_timeout(Duration::from_millis(50)).unwrap();
        assert!(
            result
                .error()
                .is_some_and(|error| error.contains("document changed"))
        );
    }
}
