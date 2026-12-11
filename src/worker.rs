use crate::{
    document::{Document, Extensions},
    engine::{CachePolicy, Evaluation},
};
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Receiver},
};
pub struct PreviewResult {
    pub generation: u64,
    pub result: Result<Evaluation, String>,
}
#[derive(Default)]
struct Pending {
    request: Option<PreviewRequest>,
    last_document: Option<Document>,
    last_runtime_extensions: Option<Extensions>,
    clear: Option<CachePolicy>,
    shutdown: bool,
}
struct PreviewRequest {
    generation: u64,
    revision: u64,
    document: Document,
    policy: Option<CachePolicy>,
    scratch_root: Option<std::path::PathBuf>,
    runtime_extensions: Option<Extensions>,
}
pub struct PreviewWorker {
    pending: Arc<(Mutex<Pending>, Condvar)>,
    generation: Arc<AtomicU64>,
    revision: Arc<AtomicU64>,
    rx: Receiver<PreviewResult>,
    handle: Option<std::thread::JoinHandle<()>>,
}
impl PreviewWorker {
    pub fn new() -> Self {
        let pending = Arc::new((Mutex::new(Pending::default()), Condvar::new()));
        let generation = Arc::new(AtomicU64::new(0));
        let revision = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::channel();
        let p = pending.clone();
        let g = generation.clone();
        let r = revision.clone();
        let handle = std::thread::spawn(move || {
            let mut engine = crate::engine::Evaluator::default();
            loop {
                let request = {
                    let (lock, wake) = &*p;
                    let mut state = lock.lock().unwrap();
                    while state.request.is_none() && state.clear.is_none() && !state.shutdown {
                        state = wake.wait(state).unwrap();
                    }
                    if state.shutdown {
                        return;
                    }
                    if let Some(policy) = state.clear.take() {
                        engine.clear_releasable(policy);
                    }
                    state.request.take()
                };
                let Some(PreviewRequest {
                    generation: id,
                    revision,
                    document: doc,
                    policy,
                    scratch_root,
                    runtime_extensions,
                }) = request
                else {
                    continue;
                };
                let result = crate::extensions::with_scratch_root(scratch_root.as_deref(), || {
                    let cancelled = || r.load(Ordering::Relaxed) != revision;
                    if let Some(policy) = policy {
                        engine.evaluate_interactive_with_options(
                            &doc,
                            crate::pixels::MapKind::Colour,
                            &cancelled,
                            policy,
                            runtime_extensions.as_ref(),
                        )
                    } else {
                        engine.evaluate(&doc, crate::pixels::MapKind::Colour, &cancelled)
                    }
                });
                if g.load(Ordering::Relaxed) == id
                    && tx
                        .send(PreviewResult {
                            generation: id,
                            result,
                        })
                        .is_err()
                {
                    return;
                }
            }
        });
        Self {
            pending,
            generation,
            revision,
            rx,
            handle: Some(handle),
        }
    }
    pub fn submit(&self, document: Document) -> u64 {
        self.enqueue(document, None, None, None)
    }
    pub fn submit_with_policy(&self, document: Document, policy: CachePolicy) -> u64 {
        self.submit_with_runtime(document, policy, None)
    }
    pub fn submit_with_runtime(
        &self,
        document: Document,
        policy: CachePolicy,
        scratch_root: Option<std::path::PathBuf>,
    ) -> u64 {
        self.submit_with_options(document, policy, scratch_root, None)
    }
    pub fn submit_with_options(
        &self,
        document: Document,
        policy: CachePolicy,
        scratch_root: Option<std::path::PathBuf>,
        runtime_extensions: Option<Extensions>,
    ) -> u64 {
        self.enqueue(document, Some(policy), scratch_root, runtime_extensions)
    }
    fn enqueue(
        &self,
        document: Document,
        policy: Option<CachePolicy>,
        scratch_root: Option<std::path::PathBuf>,
        runtime_extensions: Option<Extensions>,
    ) -> u64 {
        let (lock, wake) = &*self.pending;
        let mut state = lock.lock().unwrap();
        let id = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        // Selection and cache settings do not invalidate in-flight image work.
        // Let it commit Python boundaries before applying the coalesced policy.
        // Comparing immutable snapshots shares Arc-backed source and graph data
        // rather than serializing accepted maps or reconstruction planes.
        if policy.is_none()
            || state.last_document.as_ref() != Some(&document)
            || state.last_runtime_extensions != runtime_extensions
        {
            self.revision.fetch_add(1, Ordering::SeqCst);
        }
        let revision = self.revision.load(Ordering::SeqCst);
        state.last_document = Some(document.clone());
        state.last_runtime_extensions = runtime_extensions.clone();
        state.request = Some(PreviewRequest {
            generation: id,
            revision,
            document,
            policy,
            scratch_root,
            runtime_extensions,
        });
        drop(state);
        wake.notify_one();
        id
    }
    pub fn clear_cache(&self, policy: CachePolicy) {
        let (lock, wake) = &*self.pending;
        lock.lock().unwrap().clear = Some(policy);
        wake.notify_one();
    }
    pub fn latest(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }
    pub fn poll(&self) -> Option<PreviewResult> {
        let mut latest = None;
        while let Ok(result) = self.rx.try_recv() {
            if result.generation == self.latest() {
                latest = Some(result);
            }
        }
        latest
    }
}
impl Default for PreviewWorker {
    fn default() -> Self {
        Self::new()
    }
}
impl Drop for PreviewWorker {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.revision.fetch_add(1, Ordering::SeqCst);
        let (lock, wake) = &*self.pending;
        lock.lock().unwrap().shutdown = true;
        wake.notify_one();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
