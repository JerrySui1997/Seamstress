use serde::Serialize;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Default)]
pub struct JobControl {
    cancelled: Arc<AtomicBool>,
}
impl JobControl {
    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
    pub fn check(&self) -> Result<(), String> {
        if self.cancelled() {
            Err("Job cancelled".into())
        } else {
            Ok(())
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct Status {
    pub id: u64,
    pub state: String,
    pub source_revision: u64,
    pub path: String,
    pub error: Option<String>,
}
#[derive(Default)]
pub struct Jobs {
    next: u64,
    handle: Option<std::thread::JoinHandle<()>>,
    states: std::sync::Arc<std::sync::Mutex<std::collections::BTreeMap<u64, Status>>>,
    active: Option<(u64, JobControl)>,
}
impl Jobs {
    pub fn submit(
        &mut self,
        revision: u64,
        path: String,
        work: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) -> Result<u64, String> {
        self.submit_controlled(revision, path, move |_| work())
    }

    pub fn submit_controlled(
        &mut self,
        revision: u64,
        path: String,
        work: impl FnOnce(JobControl) -> Result<(), String> + Send + 'static,
    ) -> Result<u64, String> {
        let states = self.states.lock().map_err(|e| e.to_string())?;
        if states.values().any(|s| s.state == "running") {
            return Err(
                "An export is already running. Inspect its job status before starting another."
                    .into(),
            );
        }
        drop(states);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        self.next = self.next.checked_add(1).ok_or("Job ID limit reached")?;
        let id = self.next;
        let mut states = self.states.lock().map_err(|e| e.to_string())?;
        states.insert(
            id,
            Status {
                id,
                state: "running".into(),
                source_revision: revision,
                path,
                error: None,
            },
        );
        while states.len() > 64 {
            states.pop_first();
        }
        drop(states);
        let states = self.states.clone();
        let control = JobControl::default();
        self.active = Some((id, control.clone()));
        self.handle = Some(std::thread::spawn(move || {
            let result =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(control.clone())))
                    .unwrap_or_else(|_| Err("Background export panicked".into()));
            if let Some(status) = states
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_mut(&id)
            {
                status.state = if result.is_ok() {
                    "complete"
                } else if control.cancelled() {
                    "cancelled"
                } else {
                    "error"
                }
                .into();
                status.error = result.err();
            }
        }));
        Ok(id)
    }

    pub fn cancel(&mut self, id: u64) -> Result<(), String> {
        let status = self.status(id)?;
        if status.state != "running" {
            return Err("Job has already finished".into());
        }
        let (_, control) = self
            .active
            .as_ref()
            .filter(|(active, _)| *active == id)
            .ok_or("Unknown active job")?;
        control.cancel();
        Ok(())
    }
    pub fn status(&self, id: u64) -> Result<Status, String> {
        self.states
            .lock()
            .map_err(|e| e.to_string())?
            .get(&id)
            .cloned()
            .ok_or_else(|| "Unknown export job".into())
    }
}

impl Drop for Jobs {
    fn drop(&mut self) {
        // A normal app close must finish its accepted output rather than terminate mid-write.
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
