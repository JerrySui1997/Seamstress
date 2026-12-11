//! Shared native/headless GPU ownership. Authored pixels never live in this context.
pub use eframe::egui_wgpu::wgpu;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

/// A ceiling, not an allocation or a minimum GPU requirement. Large material
/// images must fit the actual device's binding and buffer limits as well.
pub const MATERIAL_RESOURCE_BYTES: u64 = 1024 * 1024 * 1024;

pub fn material_limits(mut requested: wgpu::Limits, available: &wgpu::Limits) -> wgpu::Limits {
    let bytes = MATERIAL_RESOURCE_BYTES
        .min(u64::from(available.max_storage_buffer_binding_size))
        .min(available.max_buffer_size);
    requested.max_storage_buffer_binding_size = bytes as u32;
    requested.max_buffer_size = requested
        .max_buffer_size
        .max(bytes)
        .min(available.max_buffer_size);
    requested
}

#[cfg(test)]
mod material_capacity_tests {
    use super::*;

    #[test]
    fn requested_capacity_is_bounded_without_requiring_a_larger_gpu() {
        let small = wgpu::Limits::default();
        let selected = material_limits(small.clone(), &small);
        assert_eq!(
            selected.max_storage_buffer_binding_size,
            small.max_storage_buffer_binding_size
        );
        assert_eq!(selected.max_buffer_size, small.max_buffer_size);
        let mut large = small.clone();
        large.max_storage_buffer_binding_size = 2 * 1024 * 1024 * 1024;
        large.max_buffer_size = 2 * 1024 * 1024 * 1024;
        let selected = material_limits(small.clone(), &large);
        assert_eq!(selected.max_storage_buffer_binding_size, 1024 * 1024 * 1024);
        assert_eq!(selected.max_buffer_size, MATERIAL_RESOURCE_BYTES);
        large.max_buffer_size = 256 * 1024 * 1024;
        let selected = material_limits(small, &large);
        assert_eq!(selected.max_storage_buffer_binding_size, 256 * 1024 * 1024);
        assert_eq!(selected.max_buffer_size, 256 * 1024 * 1024);
    }
}

#[derive(Clone)]
pub struct GpuContext {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter_info: wgpu::AdapterInfo,
    scope_owner: Arc<Mutex<()>>,
}
impl GpuContext {
    pub fn from_render_state(state: &eframe::egui_wgpu::RenderState) -> Self {
        Self {
            device: state.device.clone(),
            queue: state.queue.clone(),
            adapter_info: state.adapter.get_info(),
            scope_owner: Arc::new(Mutex::new(())),
        }
    }
    /// Application-owned allocation/encoding regions must use this shared guard.
    /// Clone this context for workers; constructing separate contexts around the
    /// same Device is outside the protocol, as are egui/external device calls.
    pub fn error_scope(&self, label: &str) -> Result<GpuErrorScope<'_>, String> {
        let start = std::time::Instant::now();
        let owner = self
            .scope_owner
            .lock()
            .map_err(|_| "GPU scope owner poisoned")?;
        scope_trace("acquired", label, start.elapsed());
        Ok(self.enter_scope(label, owner))
    }
    /// Native frames defer instead of waiting behind shader/resource work.
    pub fn try_error_scope(&self, label: &str) -> Result<Option<GpuErrorScope<'_>>, String> {
        match self.scope_owner.try_lock() {
            Ok(owner) => Ok(Some(self.enter_scope(label, owner))),
            Err(TryLockError::WouldBlock) => {
                scope_trace("deferred", label, std::time::Duration::ZERO);
                Ok(None)
            }
            Err(TryLockError::Poisoned(_)) => Err("GPU scope owner poisoned".into()),
        }
    }
    /// Acquisition stays cancellable when another bounded GPU region owns scopes.
    pub fn error_scope_cancellable(
        &self,
        label: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<GpuErrorScope<'_>, String> {
        loop {
            if cancel() {
                return Err(format!("{label}: cancelled"));
            }
            match self.scope_owner.try_lock() {
                Ok(owner) => return Ok(self.enter_scope(label, owner)),
                Err(TryLockError::Poisoned(_)) => return Err("GPU scope owner poisoned".into()),
                Err(TryLockError::WouldBlock) => {
                    std::thread::sleep(std::time::Duration::from_millis(2))
                }
            }
        }
    }
    fn enter_scope<'a>(&'a self, label: &str, owner: MutexGuard<'a, ()>) -> GpuErrorScope<'a> {
        self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        GpuErrorScope {
            device: &self.device,
            _owner: owner,
            label: label.into(),
            active: true,
            started: std::time::Instant::now(),
        }
    }
    /// Requires a hardware adapter; never silently substitutes a CPU renderer.
    pub fn headless() -> Result<Self, String> {
        if wgpu::Instance::enabled_backend_features().is_empty() {
            return Err("No native wgpu backend was compiled; enable DX12 or Vulkan".into());
        }
        pollster::block_on(async {
            let mut errors = Vec::new();
            let backends = if cfg!(target_os = "windows") {
                vec![wgpu::Backends::DX12, wgpu::Backends::VULKAN]
            } else {
                vec![wgpu::Backends::PRIMARY]
            };
            for backend in backends {
                let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
                    backends: backend,
                    ..Default::default()
                });
                let adapter = match instance
                    .request_adapter(&wgpu::RequestAdapterOptions {
                        power_preference: wgpu::PowerPreference::HighPerformance,
                        compatible_surface: None,
                        force_fallback_adapter: false,
                    })
                    .await
                {
                    Ok(adapter) => adapter,
                    Err(error) => {
                        errors.push(format!("{backend:?}: {error}"));
                        continue;
                    }
                };
                let adapter_info = adapter.get_info();
                if matches!(adapter_info.device_type, wgpu::DeviceType::Cpu) {
                    errors.push(format!(
                        "{backend:?}: rejected CPU adapter {}",
                        adapter_info.name
                    ));
                    continue;
                }
                match adapter
                    .request_device(&wgpu::DeviceDescriptor {
                        label: Some("Seamstress shared GPU"),
                        required_limits: material_limits(
                            wgpu::Limits::default(),
                            &adapter.limits(),
                        ),
                        ..Default::default()
                    })
                    .await
                {
                    Ok((device, queue)) => {
                        return Ok(Self {
                            device,
                            queue,
                            adapter_info,
                            scope_owner: Arc::new(Mutex::new(())),
                        });
                    }
                    Err(error) => {
                        errors.push(format!("{backend:?}: could not create device: {error}"))
                    }
                }
            }
            Err(format!("No hardware GPU available: {}", errors.join("; ")))
        })
    }
}

fn scope_trace(stage: &str, label: &str, elapsed: std::time::Duration) {
    if std::env::var_os("TEXTURE_WORKSHOP_GPU_SCOPE_TRACE").is_some() {
        eprintln!(
            "GPU scope {stage}: {label} ({:.3} ms)",
            elapsed.as_secs_f64() * 1000.
        );
    }
}

/// RAII drains both scopes on early Result returns. Explicit finish reports GPU
/// errors before releasing ownership. Never nest scopes on the same context.
pub struct GpuErrorScope<'a> {
    device: &'a wgpu::Device,
    _owner: MutexGuard<'a, ()>,
    label: String,
    active: bool,
    started: std::time::Instant,
}
impl GpuErrorScope<'_> {
    fn drain(&mut self) -> Option<String> {
        self.active = false;
        let validation = pollster::block_on(self.device.pop_error_scope());
        let memory = pollster::block_on(self.device.pop_error_scope());
        scope_trace("finished", &self.label, self.started.elapsed());
        let errors = [validation, memory]
            .into_iter()
            .flatten()
            .map(|e| e.to_string())
            .collect::<Vec<_>>();
        (!errors.is_empty()).then(|| format!("{}: {}", self.label, errors.join("; ")))
    }
    pub fn finish(mut self) -> Result<(), String> {
        match self.drain() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}
impl Drop for GpuErrorScope<'_> {
    fn drop(&mut self) {
        if self.active {
            let _ = self.drain();
        }
    }
}

#[cfg(test)]
mod scope_tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    };
    use std::time::Duration;
    fn invalid(device: &wgpu::Device) {
        let _ = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("safe validation probe"),
            size: 4,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::VERTEX,
            mapped_at_creation: false,
        });
    }
    #[test]
    fn concurrent_scopes_attribute_errors_and_drain_early_results() {
        let gpu = GpuContext::headless().unwrap();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let fail_gpu = gpu.clone();
        let failure = std::thread::spawn(move || {
            let scope = fail_gpu.error_scope("originating failure").unwrap();
            entered_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            invalid(&fail_gpu.device);
            scope.finish()
        });
        entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let (attempt_tx, attempt_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let success_gpu = gpu.clone();
        let success = std::thread::spawn(move || {
            attempt_tx.send(()).unwrap();
            let scope = success_gpu.error_scope("successful operation").unwrap();
            let _ = success_gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 4,
                usage: wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let result = scope.finish();
            done_tx.send(()).unwrap();
            result
        });
        attempt_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(
            matches!(
                done_rx.recv_timeout(Duration::from_millis(50)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ),
            "overlapping region must wait"
        );
        release_tx.send(()).unwrap();
        let error = failure.join().unwrap().unwrap_err();
        assert!(error.contains("originating failure"));
        success.join().unwrap().unwrap();
        let early_result = || -> Result<(), String> {
            let _scope = gpu.error_scope("early return")?;
            invalid(&gpu.device);
            Err("CPU validation cancelled operation".into())
        };
        assert!(early_result().is_err());
        gpu.error_scope("subsequent work")
            .unwrap()
            .finish()
            .unwrap();
        // No validation or OOM scope may remain underneath new operation scopes.
        let uncaptured = Arc::new(AtomicUsize::new(0));
        let sink = uncaptured.clone();
        gpu.device.on_uncaptured_error(Arc::new(move |_| {
            sink.fetch_add(1, Ordering::SeqCst);
        }));
        invalid(&gpu.device);
        assert_eq!(
            uncaptured.load(Ordering::SeqCst),
            1,
            "validation scope leaked"
        );
        // Harmless map allocation under an invalid usage rule also must not leak;
        // no real OOM is induced in tests.
    }
    #[test]
    fn scope_wait_cancels_and_evaluation_releases_between_tiles() {
        let gpu = GpuContext::headless().unwrap();
        let scope = gpu.error_scope("other operation").unwrap();
        let clone = gpu.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let signal = cancel.clone();
        let (attempt_tx, attempt_rx) = mpsc::channel();
        let waiter = std::thread::spawn(move || {
            attempt_tx.send(()).unwrap();
            clone
                .error_scope_cancellable("cancelled waiter", &|| signal.load(Ordering::SeqCst))
                .map(|scope| scope.finish())
        });
        attempt_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        cancel.store(true, Ordering::SeqCst);
        assert!(waiter.join().unwrap().unwrap_err().contains("cancelled"));
        scope.finish().unwrap();
        let mut evaluator = crate::asset::evaluator::GpuEvaluator::new(gpu.clone()).unwrap();
        let mesh = crate::asset::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "scope fixture",
        )
        .unwrap();
        let project = crate::asset::AssetProject::new(mesh, [259, 17]).unwrap();
        let checkpoints = AtomicUsize::new(0);
        evaluator.evaluate_set(&project,1,[259,17],&||{
            assert!(gpu.scope_owner.try_lock().is_ok(),"whole evaluation/export held scope ownership through CPU/cancellation checkpoint");
            checkpoints.fetch_add(1,Ordering::SeqCst);false
        }).unwrap();
        assert!(
            checkpoints.load(Ordering::SeqCst) >= 16,
            "multiple channel/tile checkpoints required"
        );
    }
}
