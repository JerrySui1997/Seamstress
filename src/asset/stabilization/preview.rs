//! One bounded worker for ephemeral tether updates; publication is a scalar copy.
use super::control::{ScratchBudget, ScratchPermit};
use super::{
    FilterPoint, InputPoint, LazyMouseSettings, LazyMouseState, MAX_INPUTS, PREPARATION_BYTES,
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

pub struct PreviewUpdate {
    pub gesture_id: u64,
    pub result: Result<Option<FilterPoint>, String>,
    pub finished: bool,
}
struct Gesture {
    cancel: Arc<AtomicBool>,
    accepted_inputs: usize,
    _state_permit: ScratchPermit,
}
#[derive(Default)]
struct Admission {
    gestures: BTreeMap<u64, Gesture>,
    last_id: u64,
    queued_points: usize,
    queued_bytes: usize,
}
enum Command {
    Begin(u64, LazyMouseSettings, [f64; 2], Arc<AtomicBool>),
    Push(u64, Vec<InputPoint>, ScratchPermit),
    End(u64),
}
pub struct PreviewWorker {
    budget: ScratchBudget,
    sender: Option<mpsc::SyncSender<Command>>,
    admission: Arc<Mutex<Admission>>,
    latest: Arc<Mutex<Option<PreviewUpdate>>>,
    join: Option<thread::JoinHandle<()>>,
}
impl Default for PreviewWorker {
    fn default() -> Self {
        Self::new()
    }
}
impl PreviewWorker {
    pub fn new() -> Self {
        Self::with_budget(ScratchBudget::default())
    }
    pub fn with_budget(budget: ScratchBudget) -> Self {
        let (sender, receiver) = mpsc::sync_channel(32);
        let admission = Arc::new(Mutex::new(Admission::default()));
        let latest = Arc::new(Mutex::new(None));
        let worker_admission = admission.clone();
        let worker_latest = latest.clone();
        let join = thread::spawn(move || {
            let mut states: BTreeMap<u64, (LazyMouseState, Arc<AtomicBool>)> = BTreeMap::new();
            while let Ok(command) = receiver.recv() {
                let (id, result, finished) = match command {
                    Command::Begin(id, settings, scale, cancel) => {
                        let result = LazyMouseState::new_scaled(settings, scale).map(|state| {
                            states.insert(id, (state, cancel));
                            None
                        });
                        (id, result, false)
                    }
                    Command::Push(id, points, permit) => {
                        let result = match states.get_mut(&id) {
                            Some((state, cancel)) => {
                                let mut result = Ok(());
                                for &point in &points {
                                    if let Err(error) = state.push(
                                        point,
                                        &|| cancel.load(Ordering::Acquire),
                                        &mut |_| Ok(()),
                                    ) {
                                        result = Err(error);
                                        break;
                                    }
                                }
                                result.map(|_| state.preview())
                            }
                            None => Err("Preview gesture is unavailable".into()),
                        };
                        let count = points.len();
                        let bytes = points.capacity() * std::mem::size_of::<InputPoint>();
                        drop(points);
                        drop(permit);
                        if let Ok(mut guard) = worker_admission.lock() {
                            guard.queued_points -= count;
                            guard.queued_bytes -= bytes;
                        }
                        (id, result, false)
                    }
                    Command::End(id) => {
                        let result = match states.get_mut(&id) {
                            Some((state, cancel)) => state
                                .end(&|| cancel.load(Ordering::Acquire), &mut |_| Ok(()))
                                .map(|_| state.preview()),
                            None => Err("Preview gesture is unavailable".into()),
                        };
                        (id, result, true)
                    }
                };
                let cancelled: Vec<_> = states
                    .iter()
                    .filter(|(_, (_, cancel))| cancel.load(Ordering::Acquire))
                    .map(|(id, _)| *id)
                    .collect();
                for cancelled_id in cancelled {
                    states.remove(&cancelled_id);
                    if let Ok(mut guard) = worker_admission.lock() {
                        guard.gestures.remove(&cancelled_id);
                    }
                }
                let finished = finished || result.is_err();
                if finished {
                    states.remove(&id);
                    if let Ok(mut guard) = worker_admission.lock() {
                        guard.gestures.remove(&id);
                    }
                }
                if let Ok(mut guard) = worker_latest.lock() {
                    *guard = Some(PreviewUpdate {
                        gesture_id: id,
                        result,
                        finished,
                    });
                }
            }
        });
        Self {
            budget,
            sender: Some(sender),
            admission,
            latest,
            join: Some(join),
        }
    }
    pub fn begin(
        &self,
        gesture_id: u64,
        settings: LazyMouseSettings,
        metric_scale: [f64; 2],
    ) -> Result<(), String> {
        LazyMouseState::new_scaled(settings, metric_scale)?;
        let mut guard = self
            .admission
            .lock()
            .map_err(|_| "Preview admission unavailable")?;
        if gesture_id <= guard.last_id || guard.gestures.len() >= 64 {
            return Err("Preview gesture identity is busy".into());
        }
        let permit = self
            .budget
            .reserve(std::mem::size_of::<LazyMouseState>() + std::mem::size_of::<Gesture>())?;
        let cancel = Arc::new(AtomicBool::new(false));
        self.sender
            .as_ref()
            .ok_or("Preview worker closed")?
            .try_send(Command::Begin(
                gesture_id,
                settings,
                metric_scale,
                cancel.clone(),
            ))
            .map_err(|_| "Preview worker is busy; retry or cancel the gesture")?;
        guard.last_id = gesture_id;
        guard.gestures.insert(
            gesture_id,
            Gesture {
                cancel,
                accepted_inputs: 0,
                _state_permit: permit,
            },
        );
        Ok(())
    }
    pub fn push(&self, gesture_id: u64, points: Vec<InputPoint>) -> Result<(), String> {
        let count = points.len();
        let bytes = points
            .capacity()
            .checked_mul(std::mem::size_of::<InputPoint>())
            .ok_or("Preview allocation size overflow")?;
        let mut guard = self
            .admission
            .lock()
            .map_err(|_| "Preview admission unavailable")?;
        let gesture = guard
            .gestures
            .get(&gesture_id)
            .ok_or("Unknown preview gesture")?;
        if gesture.cancel.load(Ordering::Acquire) {
            return Err("Preview gesture was cancelled".into());
        }
        let total = gesture
            .accepted_inputs
            .checked_add(count)
            .filter(|n| *n <= MAX_INPUTS)
            .ok_or("Preview raw input limit reached")?;
        let queued_points = guard
            .queued_points
            .checked_add(count)
            .filter(|n| *n <= MAX_INPUTS)
            .ok_or("Preview queued input limit reached")?;
        let queued_bytes = guard
            .queued_bytes
            .checked_add(bytes)
            .filter(|n| *n <= PREPARATION_BYTES)
            .ok_or("Preview scratch budget reached")?;
        self.sender
            .as_ref()
            .ok_or("Preview worker closed")?
            .try_send(Command::Push(
                gesture_id,
                points,
                self.budget.reserve(bytes)?,
            ))
            .map_err(|_| "Preview worker is busy; retry or cancel the gesture")?;
        guard.queued_points = queued_points;
        guard.queued_bytes = queued_bytes;
        if let Some(gesture) = guard.gestures.get_mut(&gesture_id) {
            gesture.accepted_inputs = total;
        }
        Ok(())
    }
    pub fn end(&self, gesture_id: u64) -> Result<(), String> {
        self.sender
            .as_ref()
            .ok_or("Preview worker closed")?
            .try_send(Command::End(gesture_id))
            .map_err(|_| "Preview worker is busy; retry End or cancel the gesture".into())
    }
    pub fn cancel(&self, gesture_id: u64) {
        if let Ok(guard) = self.admission.lock()
            && let Some(gesture) = guard.gestures.get(&gesture_id)
        {
            gesture.cancel.store(true, Ordering::Release);
        }
        // Retirement occurs on the worker, after any already queued batches.
        let _ = self.end(gesture_id);
    }
    pub fn poll(&self) -> Option<PreviewUpdate> {
        self.latest.lock().ok()?.take()
    }
}
impl Drop for PreviewWorker {
    fn drop(&mut self) {
        if let Ok(guard) = self.admission.lock() {
            for gesture in guard.gestures.values() {
                gesture.cancel.store(true, Ordering::Release);
            }
        }
        self.sender.take();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}
