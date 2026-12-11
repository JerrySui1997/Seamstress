//! Presentation is independent of full-resolution evaluation. Never prepare CPU mips on the UI thread.
use crate::pixels::{MapKind, Pixels};
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Receiver},
};

pub struct DisplayImage {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}
pub fn prepare(
    source: &Pixels,
    mip: usize,
    gray: bool,
    max_side: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<Arc<DisplayImage>, String> {
    if max_side == 0 {
        return Err("Invalid display bound".into());
    }
    let mut level = mip;
    while (source.width.max(source.height) >> level) > max_side {
        level += 1;
    }
    let mipped = if level > 0 {
        Some(source.mip_cancellable(level, MapKind::Colour, cancelled)?)
    } else {
        None
    };
    let image = mipped.as_ref().unwrap_or(source);
    let mut rgba = Vec::with_capacity(image.width * image.height * 4);
    for row in image.data.chunks_exact(image.width * image.channels) {
        if cancelled() {
            return Err("Presentation superseded".into());
        }
        for p in row.chunks_exact(image.channels) {
            let mut rgb = if image.channels <= 2 {
                [p[0]; 3]
            } else {
                [p[0], p[1], p[2]]
            };
            if gray {
                let value = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
                rgb.fill(value);
            }
            rgba.extend(rgb.map(|v| (v.clamp(0., 1.) * 255.).round() as u8));
            rgba.push(if matches!(image.channels, 2 | 4) {
                (p[image.channels - 1].clamp(0., 1.) * 255.).round() as u8
            } else {
                255
            });
        }
    }
    Ok(Arc::new(DisplayImage {
        size: [image.width, image.height],
        rgba,
    }))
}
type Request = (u64, Arc<Pixels>, Arc<Pixels>, usize, bool, usize);
#[derive(Default)]
struct Pending {
    request: Option<Request>,
    shutdown: bool,
}
pub struct PresentationResult {
    pub generation: u64,
    pub result: Result<(Arc<DisplayImage>, Arc<DisplayImage>), String>,
}
pub struct PresentationWorker {
    pending: Arc<(Mutex<Pending>, Condvar)>,
    generation: Arc<AtomicU64>,
    rx: Receiver<PresentationResult>,
    handle: Option<std::thread::JoinHandle<()>>,
}
impl Default for PresentationWorker {
    fn default() -> Self {
        Self::new()
    }
}
impl PresentationWorker {
    pub fn new() -> Self {
        let pending = Arc::new((Mutex::new(Pending::default()), Condvar::new()));
        let generation = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::channel();
        let (p, g) = (pending.clone(), generation.clone());
        let handle = std::thread::spawn(move || {
            loop {
                let (id, source, result, mip, gray, limit) = {
                    let (lock, wake) = &*p;
                    let mut state = lock.lock().unwrap();
                    while state.request.is_none() && !state.shutdown {
                        state = wake.wait(state).unwrap();
                    }
                    if state.shutdown {
                        return;
                    }
                    state.request.take().unwrap()
                };
                let cancelled = || g.load(Ordering::Relaxed) != id;
                let result = (|| {
                    let a = prepare(&source, mip, false, limit, &cancelled)?;
                    let b = if Arc::ptr_eq(&source, &result) && !gray {
                        a.clone()
                    } else {
                        prepare(&result, mip, gray, limit, &cancelled)?
                    };
                    Ok((a, b))
                })();
                if !cancelled()
                    && tx
                        .send(PresentationResult {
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
            rx,
            handle: Some(handle),
        }
    }
    pub fn submit(&self, source: Arc<Pixels>, result: Arc<Pixels>, mip: usize, gray: bool) -> u64 {
        self.submit_with_limit(source, result, mip, gray, 2048)
    }
    pub fn submit_with_limit(
        &self,
        source: Arc<Pixels>,
        result: Arc<Pixels>,
        mip: usize,
        gray: bool,
        limit: usize,
    ) -> u64 {
        let id = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let (lock, wake) = &*self.pending;
        lock.lock().unwrap().request = Some((id, source, result, mip, gray, limit.clamp(1, 8192)));
        wake.notify_one();
        id
    }
    pub fn latest(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }
    pub fn poll(&self) -> Option<PresentationResult> {
        let mut latest = None;
        while let Ok(result) = self.rx.try_recv() {
            if result.generation == self.latest() {
                latest = Some(result);
            }
        }
        latest
    }
}
impl Drop for PresentationWorker {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        let (lock, wake) = &*self.pending;
        lock.lock().unwrap().shutdown = true;
        wake.notify_one();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}
