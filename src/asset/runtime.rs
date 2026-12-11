//! Coalescing asset evaluation outside the editor owner thread.
use super::{
    AssetProject,
    evaluator::{
        EvaluatedSet, GpuEvaluator,
        incremental::{EvaluationStats, PreviewCache},
    },
};
use crate::gpu::GpuContext;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

pub type MaterialMaps = BTreeMap<u64, Arc<EvaluatedSet>>;
/// Opt-in scalar-only performance evidence; never emits project resources/tokens.
pub(crate) fn performance_trace(stage: &str, revision: u64, elapsed: std::time::Duration) {
    if std::env::var_os("TEXTURE_WORKSHOP_PERF_TRACE").is_some() {
        eprintln!(
            "TW_PERF {}",
            serde_json::json!({"stage":stage,"revision":revision,
            "milliseconds":elapsed.as_secs_f64()*1000.})
        );
    }
}

pub(super) struct PerformanceStages(Option<(u64, std::time::Instant)>);

impl PerformanceStages {
    pub(super) fn new(revision: Option<u64>) -> Self {
        Self(
            revision
                .filter(|_| std::env::var_os("TEXTURE_WORKSHOP_PERF_TRACE").is_some())
                .map(|revision| (revision, std::time::Instant::now())),
        )
    }

    pub(super) fn finish(&mut self, stage: &str) {
        if let Some((revision, start)) = &mut self.0 {
            let now = std::time::Instant::now();
            performance_trace(stage, *revision, now.duration_since(*start));
            *start = now;
        }
    }
}

pub struct AssetResult {
    pub generation: u64,
    pub revision: u64,
    pub result: Result<MaterialMaps, String>,
    pub resident: Option<Arc<super::evaluator::resident::ResidentMaterial>>,
    pub stats: EvaluationStats,
}
struct Request {
    project: Arc<AssetProject>,
    revision: u64,
    generation: u64,
    limit: u32,
}
#[derive(Default)]
struct Pending {
    request: Option<Request>,
    reset: bool,
    shutdown: bool,
}

pub struct AssetWorker {
    pending: Arc<(Mutex<Pending>, Condvar)>,
    generation: Arc<AtomicU64>,
    completed: Arc<Mutex<Option<AssetResult>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl AssetWorker {
    pub fn new(gpu: GpuContext) -> Self {
        Self::start(gpu, false)
    }
    pub fn new_resident(gpu: GpuContext) -> Self {
        Self::start(gpu, true)
    }
    fn start(gpu: GpuContext, resident_mode: bool) -> Self {
        let pending = Arc::new((Mutex::new(Pending::default()), Condvar::new()));
        let generation = Arc::new(AtomicU64::new(0));
        let completed = Arc::new(Mutex::new(None));
        let output = completed.clone();
        let shared = pending.clone();
        let current = generation.clone();
        let handle = std::thread::spawn(move || {
            let mut evaluator: Option<Result<GpuEvaluator, String>> = None;
            let mut cache = PreviewCache::default();
            let mut resident_cache =
                super::evaluator::resident::incremental::ResidentPreviewCache::default();
            loop {
                let (request, reset) = {
                    let (lock, wake) = &*shared;
                    let Ok(mut state) = lock.lock() else {
                        return;
                    };
                    while state.request.is_none() && !state.reset && !state.shutdown {
                        state = match wake.wait(state) {
                            Ok(state) => state,
                            Err(_) => return,
                        };
                    }
                    if state.shutdown {
                        return;
                    }
                    (state.request.take(), std::mem::take(&mut state.reset))
                };
                if reset {
                    resident_cache.clear();
                    cache = PreviewCache::default();
                    if let Some(Ok(evaluator)) = evaluator.as_mut() {
                        evaluator.clear_project_caches();
                    }
                }
                let Some(request) = request else {
                    continue;
                };
                let cancelled = || current.load(Ordering::Relaxed) != request.generation;
                let started = std::time::Instant::now();
                let mut resident = None;
                let result = (|| {
                    if cancelled() {
                        return Err("Asset evaluation cancelled".into());
                    }
                    let evaluator = evaluator.get_or_insert_with(|| GpuEvaluator::new(gpu.clone()));
                    performance_trace("evaluator_ready", request.revision, started.elapsed());
                    let evaluator = evaluator.as_mut().map_err(|error| error.clone())?;
                    if resident_mode {
                        resident = Some(resident_cache.evaluate(
                            evaluator,
                            request.project.clone(),
                            request.generation,
                            request.revision,
                            request.limit,
                            &cancelled,
                        )?);
                        performance_trace("evaluation_total", request.revision, started.elapsed());
                        return Ok(MaterialMaps::new());
                    }
                    if cancelled() {
                        return Err("Asset evaluation cancelled".into());
                    }
                    let evaluated = cache.evaluate(
                        evaluator,
                        request.project.clone(),
                        request.limit,
                        &cancelled,
                    );
                    performance_trace("evaluation_total", request.revision, started.elapsed());
                    evaluated
                })();
                if !cancelled() {
                    let Ok(mut completed) = output.lock() else {
                        return;
                    };
                    if cancelled() {
                        continue;
                    }
                    let stats = resident
                        .as_ref()
                        .map_or_else(|| cache.stats().clone(), |value| value.stats.clone());
                    *completed = Some(AssetResult {
                        generation: request.generation,
                        revision: request.revision,
                        result,
                        resident,
                        stats,
                    });
                }
            }
        });
        Self {
            pending,
            generation,
            completed,
            handle: Some(handle),
        }
    }

    pub fn submit(&self, project: Arc<AssetProject>, revision: u64, limit: u32) -> u64 {
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let (lock, wake) = &*self.pending;
        if let Ok(mut pending) = lock.lock() {
            pending.request = Some(Request {
                project,
                revision,
                generation,
                limit: limit.clamp(1, 2048),
            });
            wake.notify_one();
        }
        generation
    }

    pub fn latest(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }
    pub fn poll(&self) -> Option<AssetResult> {
        self.completed
            .lock()
            .ok()?
            .take()
            .filter(|result| result.generation == self.latest())
    }
    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut pending) = self.pending.0.lock() {
            pending.request = None;
            pending.reset = true;
            self.pending.1.notify_one();
        }
        if let Ok(mut completed) = self.completed.lock() {
            *completed = None;
        }
    }
}
impl Drop for AssetWorker {
    fn drop(&mut self) {
        self.cancel();
        let (lock, wake) = &*self.pending;
        if let Ok(mut pending) = lock.lock() {
            pending.shutdown = true;
            wake.notify_one();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
