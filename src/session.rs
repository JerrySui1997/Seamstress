//! UI-independent authored state and revision/history ownership.
use crate::{document::Document, history::History, jobs::Jobs, worker::PreviewWorker};
pub mod brush_tools;
mod commands;
mod exporting;
mod mesh_maps;
mod observations;
mod preset_io;
mod resource_updates;
pub mod schema;
mod screen_selection;

/// Authenticated transport-thread identity. This type is never deserialized
/// from caller JSON; construction performs the complete bounded signature scan.
pub struct PreparedIdentity {
    signature: String,
    resolved: bool,
    pub(crate) disposal: Option<crate::bridge::disposal::Ticket>,
}

pub struct EditorSession {
    stabilized_paint: stabilized_paint::PreparationQueue,
    #[cfg(test)]
    pub(crate) acceptance_stabilized_gate: crate::acceptance::DeliveryGate,
    #[cfg(test)]
    pub(crate) acceptance_stabilized_retirement_gate: crate::acceptance::DeliveryGate,
    #[cfg(test)]
    pub(crate) acceptance_stabilized_panic: bool,
    #[cfg(test)]
    pub(crate) acceptance_stabilized_disconnect: bool,
    #[cfg(test)]
    pub(crate) acceptance_preset_gate: crate::acceptance::DeliveryGate,
    #[cfg(test)]
    pub(crate) acceptance_preset_result: Option<Result<(), String>>,
    pub document: Document,
    pub history: History,
    pub revision: u64,
    pub worker: PreviewWorker,
    pub jobs: Jobs,
    pub session_id: String,
    pub read_only: bool,
    pub gpu: Option<crate::gpu::GpuContext>,
    pub asset_maps: Option<std::sync::Arc<crate::asset::runtime::MaterialMaps>>,
    pub asset_resident: Option<std::sync::Arc<crate::asset::evaluator::resident::ResidentMaterial>>,
    pub asset_readback: Option<crate::asset::evaluator::resident::ResidentReadback>,
    pub asset_rendered_revision: Option<u64>,
    pub asset_evaluation_stats: Option<crate::asset::evaluator::incremental::EvaluationStats>,
    pub asset_error: Option<String>,
    asset_worker: Option<crate::asset::runtime::AssetWorker>,
    pub(crate) lease: Option<crate::asset::archive::ProjectLease>,
    observations: observations::ObservationQueue,
    brush_tools: brush_tools::BrushTools,
    preset_io: preset_io::PresetQueue,
    brush_input: Vec<brush_tools::BrushInputReservation>,
    brush_selection_epoch: u64,
    receipts: std::collections::BTreeMap<
        String,
        (
            String,
            crate::bridge::SharedReply,
            Option<stabilized_paint::api::ReceiptMetadata>,
        ),
    >,
    _reply_disposal: crate::bridge::disposal::Drain,
}

impl EditorSession {
    pub fn new(document: Document) -> Self {
        let mut stabilized_paint = stabilized_paint::PreparationQueue::default();
        stabilized_paint.remember_document(
            &document,
            stabilized_paint::api::resolved_document(&document),
        );
        Self {
            stabilized_paint,
            #[cfg(test)]
            acceptance_stabilized_gate: Default::default(),
            #[cfg(test)]
            acceptance_stabilized_retirement_gate: Default::default(),
            #[cfg(test)]
            acceptance_stabilized_panic: false,
            #[cfg(test)]
            acceptance_stabilized_disconnect: false,
            #[cfg(test)]
            acceptance_preset_gate: Default::default(),
            #[cfg(test)]
            acceptance_preset_result: None,
            document,
            history: History::default(),
            revision: 0,
            worker: PreviewWorker::new(),
            jobs: Jobs::default(),
            session_id: {
                static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
                let sequence = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let time = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos();
                format!("{}-{time:x}-{sequence:x}", std::process::id())
            },
            read_only: false,
            gpu: None,
            asset_maps: None,
            asset_resident: None,
            asset_readback: None,
            asset_rendered_revision: None,
            asset_evaluation_stats: None,
            asset_error: None,
            asset_worker: None,
            lease: None,
            observations: Default::default(),
            brush_tools: Default::default(),
            preset_io: Default::default(),
            brush_input: Vec::new(),
            brush_selection_epoch: 0,
            receipts: Default::default(),
            _reply_disposal: crate::bridge::disposal::Drain,
        }
    }

    pub fn check_revision(&self, expected: u64) -> Result<(), String> {
        if expected != self.revision {
            return Err(format!(
                "Project revision conflict: expected {expected}, current {}. Read project.get and reconcile before editing.",
                self.revision
            ));
        }
        Ok(())
    }

    /// Run edits on an isolated candidate. A rejected edit cannot alter IDs or history.
    pub fn edit<T>(
        &mut self,
        expected: u64,
        edit: impl FnOnce(&mut Document) -> Result<T, String>,
    ) -> Result<T, String> {
        self.check_revision(expected)?;
        self.reconcile_brush_tools()?;
        self.check_brush_epoch_capacity()?;
        if self.read_only {
            return Err("Project is open read-only".into());
        }
        let mut candidate = self.document.clone();
        let result = edit(&mut candidate)?;
        candidate.validate()?;
        self.stabilized_paint.remember_document(
            &candidate,
            stabilized_paint::api::resolved_document(&candidate),
        );
        if candidate != self.document {
            let next = self
                .revision
                .checked_add(1)
                .ok_or("Revision limit reached")?;
            let previous = std::mem::replace(&mut self.document, candidate);
            self.history.record(previous);
            self.revision = next;
            self.reconcile_brush_tools()?;
            self.queue_asset();
        }
        Ok(result)
    }

    pub fn undo(&mut self, expected: u64) -> Result<bool, String> {
        self.check_revision(expected)?;
        self.reconcile_brush_tools()?;
        self.check_brush_epoch_capacity()?;
        if self.read_only {
            return Err("Project is open read-only".into());
        }
        let next = self
            .revision
            .checked_add(1)
            .ok_or("Revision limit reached")?;
        let changed = self.history.undo(&mut self.document);
        if changed {
            self.revision = next;
            self.reconcile_brush_tools()?;
            self.queue_asset();
        }
        Ok(changed)
    }

    pub fn redo(&mut self, expected: u64) -> Result<bool, String> {
        self.check_revision(expected)?;
        self.reconcile_brush_tools()?;
        self.check_brush_epoch_capacity()?;
        if self.read_only {
            return Err("Project is open read-only".into());
        }
        let next = self
            .revision
            .checked_add(1)
            .ok_or("Revision limit reached")?;
        let changed = self.history.redo(&mut self.document);
        if changed {
            self.revision = next;
            self.reconcile_brush_tools()?;
            self.queue_asset();
        }
        Ok(changed)
    }

    pub fn attach_gpu(&mut self, gpu: crate::gpu::GpuContext) {
        self.asset_worker = Some(crate::asset::runtime::AssetWorker::new_resident(
            gpu.clone(),
        ));
        self.asset_readback = Some(crate::asset::evaluator::resident::ResidentReadback::new(
            gpu.clone(),
        ));
        self.gpu = Some(gpu);
        self.queue_asset();
    }

    pub fn open_project(
        &mut self,
        expected: u64,
        path: &std::path::Path,
        read_only: bool,
    ) -> Result<(), String> {
        self.check_revision(expected)?;
        let path = path.canonicalize().map_err(|error| error.to_string())?;
        let root = path.parent().ok_or("Project path needs a directory")?;
        let result = self.wait_prepared_command(
            "project.open",
            serde_json::json!({
                "expected_revision":expected,"path":path,"read_only":read_only
            }),
            root,
            std::time::Duration::from_secs(120),
        )?;
        result.error().map_or(Ok(()), |error| Err(error.to_owned()))
    }

    fn queue_asset(&mut self) {
        self.asset_error = None;
        if let Some(worker) = &self.asset_worker {
            if let Some(project) = &self.document.asset {
                worker.submit(project.clone(), self.revision, 1024);
            } else {
                worker.cancel();
                self.asset_maps = None;
                self.asset_resident = None;
                self.asset_rendered_revision = None;
                self.asset_evaluation_stats = None;
            }
        }
    }

    pub fn poll_assets(&mut self) {
        if let Some(result) = self.asset_worker.as_ref().and_then(|worker| worker.poll()) {
            if result.revision != self.revision {
                return;
            }
            match result.result {
                Ok(maps) => {
                    if let Some(resident) = result.resident {
                        if !resident.matches(result.generation, self.revision) {
                            return;
                        }
                        self.asset_resident = Some(resident);
                        self.asset_maps = None;
                    } else {
                        self.asset_maps = Some(std::sync::Arc::new(maps));
                        self.asset_resident = None;
                    }
                    self.asset_rendered_revision = Some(result.revision);
                    self.asset_evaluation_stats = Some(result.stats);
                    self.asset_error = None;
                }
                Err(error) => self.asset_error = Some(error),
            }
        }
    }
}
pub mod stabilized_paint;
