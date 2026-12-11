# Shared GPU scope ownership — focused review package

Captured from current source on 2026-11-14. There is no Git metadata or pre-scope source snapshot for this task, so this is **not a unified diff**. The excerpts below contain full modified functions/types with their current source line numbers. Unchanged functions and shaders are omitted; source line numbers may move after later work. No implementation changes were made while preparing this package.

The result report and exact commands are in [the scope report](2026-11-14-agent-texturing-gpu-scopes-report.md). Fresh command logs are in `outputs/gpu-scopes-20261114-01/`.

## Review index and every modified scope site

| File / region | Scope ownership and exit | Change to inspect |
| --- | --- | --- |
| `gpu.rs`: `GpuContext`, constructors | Shared private Arc/Mutex survives clones | Native initialization creates one context and clones it into renderer/session. Headless initialization creates a new owner for its new device. |
| `gpu.rs`: `error_scope`, `error_scope_cancellable`, `enter_scope` | Acquire owner before pushing OOM then validation | Cancellable acquisition checks every 2 ms; no reentrant/nested scopes. |
| `gpu.rs`: `GpuErrorScope::finish`, `drain`, Drop | Pop validation and OOM before owner releases | Explicit finish returns labelled GPU errors; Drop guarantees drainage on early Result returns. |
| Evaluator `new` | `Material shader` through pipeline creation | Adds OOM coverage and shared ownership to former validation-only scope. |
| Evaluator `evaluate_set` resources | `Material resources` through buffers/bind group | Guard drops on storage preflight `?`; explicit finish before output CPU buffers and channel/tile loops. |
| Evaluator tile submission | `Material tile submission` through write, dispatch, copy, submit | Finish before mapping, polling, row copies and next cancellation check; no whole-export guard. |
| Mesh renderer `new` | `Mesh pipeline` through pipelines/uniform/sampler/mip creation | Replaces independent push/pop pair. |
| Mesh `replace_scene` each map | `Mesh material map upload` after CPU float/half conversion, through upload/mip submission/view | Releases before next channel's CPU conversion. |
| Mesh `replace_scene` each batch | `Mesh batch upload` through material bind and vertex buffer | Finishes before opacity classification and center calculations; publishes whole scene only after all staged batches succeed. |
| Mesh `prepare` | `Mesh viewport preparation` around uniform write/target creation | Finishes before CPU transparency sorting. Failure drops target/order caches for recovery. |
| Mesh `sort_transparency` | `Mesh transparent index allocation` around buffer creation | Returns Result; sorting and run construction happen before acquisition. |
| Mesh `prepare_native` | `Mesh native encoding` around private scene pass encoding | Result updates visible last_error; native_ready becomes true only after successful finish. |
| Mesh `capture_with_allocator` | `Mesh capture allocation/encoding/submission` | Finish before mapping/polling/CPU channel conversion. Existing safe validation-injection regression retained. |
| Material `new` | `Material GPU resources` around all resource construction | Former validation-only scope now includes OOM and extends through neutral uploads/mip resources. |
| Material `prepare` | `Material preview upload` after settings/data preflight | Stages views/bind group, finishes scopes, then commits and clears pending images. Failure keeps valid resources and pending maps for retry. |
| Material `capture` | `Material capture submission` around target/readback allocation, encoding and submission | Finish before mapping/polling/CPU row copies. |

The old standalone `finish_gpu_scopes(device, context)` in render.rs was removed. It popped two scopes but did not own the shared device scope stack; all its callers now finish a guard that owns that stack.

## Guarded early-return semantics and limitations

- Acquisition failure occurs before pushing scopes. Cancellation while waiting returns a contextual Result without owning or changing the stack.
- After acquisition, any `?` or explicit early Result return drops the guard and drains both scopes before unlocking. That preserves the operation's original CPU validation/cancellation error; GPU errors encountered during implicit Drop are drained rather than replacing that already-selected error.
- Normal paths call `finish()`, which drains both scopes even if the first pop contains an error, combines available GPU error messages, and unlocks only after drainage. No guard survives map polling, CPU pixel processing, or a complete multi-tile evaluation/export.
- Nested acquisition on one context would deadlock and is explicitly unsupported. Context clones share ownership; independently wrapping the same Device in separate contexts does not. Current app initialization uses clones.
- Eframe/egui and external users of the public device/queue do not participate. In particular, externally owned pass completion/submission and draw callbacks into an externally owned pass remain outside this protocol. The guard does not isolate arbitrary uncooperative external GPU calls.
- Tests induce safe validation failures, not physical VRAM exhaustion. This package makes no panic-recovery, artist-quality or hardware-vendor portability claim.

## Budget change

The old `n * 8 * 2` estimate charged two 1024 sets as 256 MiB per scene, then rejected a replacement against 320 MiB. `map_resident_bytes` now sums exact RGBA16F mip dimensions. Two 1024 sets/eight channels use approximately 170.67 MiB per scene, 341.33 MiB during replacement. Current plus candidate are explicitly limited to **448 MiB**, with the existing **192 MiB** viewport/readback reserve, a **640 MiB accounting policy**. Geometry is included; this is not a measured driver VRAM guarantee. Invalid scene replacement retains the accepted scene. Three constant-chunk iterator warnings were also fixed with `as_chunks`/`as_chunks_mut` in the modified renderer functions.

## Full modified production functions and types

### `src/gpu.rs:6–11` — `pub struct GpuContext {`

```text
   6 | pub struct GpuContext {
   7 |     pub device: wgpu::Device,
   8 |     pub queue: wgpu::Queue,
   9 |     pub adapter_info: wgpu::AdapterInfo,
  10 |     scope_owner: Arc<Mutex<()>>,
  11 | }
```

### `src/gpu.rs:13–20` — `pub fn from_render_state(`

```text
  13 |     pub fn from_render_state(state: &eframe::egui_wgpu::RenderState) -> Self {
  14 |         Self {
  15 |             device: state.device.clone(),
  16 |             queue: state.queue.clone(),
  17 |             adapter_info: state.adapter.get_info(),
  18 |             scope_owner: Arc::new(Mutex::new(())),
  19 |         }
  20 |     }
```

### `src/gpu.rs:24–30` — `pub fn error_scope(`

```text
  24 |     pub fn error_scope(&self, label: &str) -> Result<GpuErrorScope<'_>, String> {
  25 |         let owner = self
  26 |             .scope_owner
  27 |             .lock()
  28 |             .map_err(|_| "GPU scope owner poisoned")?;
  29 |         Ok(self.enter_scope(label, owner))
  30 |     }
```

### `src/gpu.rs:32–49` — `pub fn error_scope_cancellable(`

```text
  32 |     pub fn error_scope_cancellable(
  33 |         &self,
  34 |         label: &str,
  35 |         cancel: &dyn Fn() -> bool,
  36 |     ) -> Result<GpuErrorScope<'_>, String> {
  37 |         loop {
  38 |             if cancel() {
  39 |                 return Err(format!("{label}: cancelled"));
  40 |             }
  41 |             match self.scope_owner.try_lock() {
  42 |                 Ok(owner) => return Ok(self.enter_scope(label, owner)),
  43 |                 Err(TryLockError::Poisoned(_)) => return Err("GPU scope owner poisoned".into()),
  44 |                 Err(TryLockError::WouldBlock) => {
  45 |                     std::thread::sleep(std::time::Duration::from_millis(2))
  46 |                 }
  47 |             }
  48 |         }
  49 |     }
```

### `src/gpu.rs:50–59` — `fn enter_scope`

```text
  50 |     fn enter_scope<'a>(&'a self, label: &str, owner: MutexGuard<'a, ()>) -> GpuErrorScope<'a> {
  51 |         self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
  52 |         self.device.push_error_scope(wgpu::ErrorFilter::Validation);
  53 |         GpuErrorScope {
  54 |             device: &self.device,
  55 |             _owner: owner,
  56 |             label: label.into(),
  57 |             active: true,
  58 |         }
  59 |     }
```

### `src/gpu.rs:61–121` — `pub fn headless()`

```text
  61 |     pub fn headless() -> Result<Self, String> {
  62 |         if wgpu::Instance::enabled_backend_features().is_empty() {
  63 |             return Err("No native wgpu backend was compiled; enable DX12 or Vulkan".into());
  64 |         }
  65 |         pollster::block_on(async {
  66 |             let mut errors = Vec::new();
  67 |             let backends = if cfg!(target_os = "windows") {
  68 |                 vec![wgpu::Backends::DX12, wgpu::Backends::VULKAN]
  69 |             } else {
  70 |                 vec![wgpu::Backends::PRIMARY]
  71 |             };
  72 |             for backend in backends {
  73 |                 let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
  74 |                     backends: backend,
  75 |                     ..Default::default()
  76 |                 });
  77 |                 let adapter = match instance
  78 |                     .request_adapter(&wgpu::RequestAdapterOptions {
  79 |                         power_preference: wgpu::PowerPreference::HighPerformance,
  80 |                         compatible_surface: None,
  81 |                         force_fallback_adapter: false,
  82 |                     })
  83 |                     .await
  84 |                 {
  85 |                     Ok(adapter) => adapter,
  86 |                     Err(error) => {
  87 |                         errors.push(format!("{backend:?}: {error}"));
  88 |                         continue;
  89 |                     }
  90 |                 };
  91 |                 let adapter_info = adapter.get_info();
  92 |                 if matches!(adapter_info.device_type, wgpu::DeviceType::Cpu) {
  93 |                     errors.push(format!(
  94 |                         "{backend:?}: rejected CPU adapter {}",
  95 |                         adapter_info.name
  96 |                     ));
  97 |                     continue;
  98 |                 }
  99 |                 match adapter
 100 |                     .request_device(&wgpu::DeviceDescriptor {
 101 |                         label: Some("Texture Workshop shared GPU"),
 102 |                         ..Default::default()
 103 |                     })
 104 |                     .await
 105 |                 {
 106 |                     Ok((device, queue)) => {
 107 |                         return Ok(Self {
 108 |                             device,
 109 |                             queue,
 110 |                             adapter_info,
 111 |                             scope_owner: Arc::new(Mutex::new(())),
 112 |                         });
 113 |                     }
 114 |                     Err(error) => {
 115 |                         errors.push(format!("{backend:?}: could not create device: {error}"))
 116 |                     }
 117 |                 }
 118 |             }
 119 |             Err(format!("No hardware GPU available: {}", errors.join("; ")))
 120 |         })
 121 |     }
```

### `src/gpu.rs:126–131` — `pub struct GpuErrorScope`

```text
 126 | pub struct GpuErrorScope<'a> {
 127 |     device: &'a wgpu::Device,
 128 |     _owner: MutexGuard<'a, ()>,
 129 |     label: String,
 130 |     active: bool,
 131 | }
```

### `src/gpu.rs:132–150` — `impl GpuErrorScope`

```text
 132 | impl GpuErrorScope<'_> {
 133 |     fn drain(&mut self) -> Option<String> {
 134 |         self.active = false;
 135 |         let validation = pollster::block_on(self.device.pop_error_scope());
 136 |         let memory = pollster::block_on(self.device.pop_error_scope());
 137 |         let errors = [validation, memory]
 138 |             .into_iter()
 139 |             .flatten()
 140 |             .map(|e| e.to_string())
 141 |             .collect::<Vec<_>>();
 142 |         (!errors.is_empty()).then(|| format!("{}: {}", self.label, errors.join("; ")))
 143 |     }
 144 |     pub fn finish(mut self) -> Result<(), String> {
 145 |         match self.drain() {
 146 |             Some(error) => Err(error),
 147 |             None => Ok(()),
 148 |         }
 149 |     }
 150 | }
```

### `src/gpu.rs:151–157` — `impl Drop for GpuErrorScope`

```text
 151 | impl Drop for GpuErrorScope<'_> {
 152 |     fn drop(&mut self) {
 153 |         if self.active {
 154 |             let _ = self.drain();
 155 |         }
 156 |     }
 157 | }
```

### `src/asset/evaluator.rs:79–99` — `pub fn new(`

```text
  79 |     pub fn new(gpu: GpuContext) -> Result<Self, String> {
  80 |         let scope = gpu.error_scope("Material shader")?;
  81 |         let module = gpu
  82 |             .device
  83 |             .create_shader_module(wgpu::ShaderModuleDescriptor {
  84 |                 label: Some("Asset material evaluation"),
  85 |                 source: wgpu::ShaderSource::Wgsl(include_str!("evaluate.wgsl").into()),
  86 |             });
  87 |         let pipeline = gpu
  88 |             .device
  89 |             .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
  90 |                 label: Some("Asset tiles"),
  91 |                 layout: None,
  92 |                 module: &module,
  93 |                 entry_point: Some("main"),
  94 |                 compilation_options: Default::default(),
  95 |                 cache: None,
  96 |             });
  97 |         scope.finish()?;
  98 |         Ok(Self { gpu, pipeline })
  99 |     }
```

### `src/asset/evaluator.rs:100–296` — `pub fn evaluate_set(`

```text
 100 |     pub fn evaluate_set(
 101 |         &mut self,
 102 |         project: &AssetProject,
 103 |         texture_set_id: u64,
 104 |         resolution: [u32; 2],
 105 |         cancel: &dyn Fn() -> bool,
 106 |     ) -> Result<EvaluatedSet, String> {
 107 |         if cancel() {
 108 |             return Err("Asset evaluation cancelled".into());
 109 |         }
 110 |         // Validate even for direct engine clients, without relying on the session adapter.
 111 |         project.validate(u64::MAX)?;
 112 |         validate_resolution(resolution)?;
 113 |         if project
 114 |             .mesh
 115 |             .triangles
 116 |             .len()
 117 |             .saturating_mul(std::mem::size_of::<TriangleGpu>())
 118 |             > self.gpu.device.limits().max_storage_buffer_binding_size as usize
 119 |         {
 120 |             return Err("Mesh exceeds GPU geometry buffer capacity".into());
 121 |         }
 122 |         let set = project.texture_set(texture_set_id)?;
 123 |         let mut program = Program::new(project, cancel)?;
 124 |         program.children(set, None, cancel)?;
 125 |         let surface_required = program.nodes.iter().any(|n| n.mask[2] != 0)
 126 |             || program.stamps.iter().any(|s| s.uv[3] > 0.5);
 127 |         let height_required = program.nodes.iter().any(|n| {
 128 |             (n.kind[2] & (1 << 4)) != 0
 129 |                 && ((n.kind[0] == 0 && n.values[4][0] != 0.)
 130 |                     || (n.kind[0] == 2 && n.images[1][0] != NONE))
 131 |         }) || program
 132 |             .strokes
 133 |             .iter()
 134 |             .any(|s| s.channels[0] & (1 << 4) != 0 && s.values[4][0] != 0.);
 135 |         let flags = u32::from(surface_required) | (u32::from(height_required) << 1);
 136 |         // Prefix clones multiply actual stamp visits, not just stroke count.
 137 |         // Reject excessive per-pixel work before any GPU resources/submission.
 138 |         let tile_extent = program.tile_extent(height_required)?;
 139 |         let limits = self.gpu.device.limits();
 140 |         let storage = |bytes: &[u8], label| -> Result<wgpu::Buffer, String> {
 141 |             if bytes.len() > limits.max_storage_buffer_binding_size as usize
 142 |                 || bytes.len() as u64 > limits.max_buffer_size
 143 |             {
 144 |                 return Err(format!("{label} exceeds GPU buffer limit"));
 145 |             }
 146 |             Ok(self
 147 |                 .gpu
 148 |                 .device
 149 |                 .create_buffer_init(&wgpu::util::BufferInitDescriptor {
 150 |                     label: Some(label),
 151 |                     contents: if bytes.is_empty() { &[0; 256] } else { bytes },
 152 |                     usage: wgpu::BufferUsages::STORAGE,
 153 |                 }))
 154 |         };
 155 |         let allocation_scope = self
 156 |             .gpu
 157 |             .error_scope_cancellable("Material resources", cancel)?;
 158 |         let nodes = storage(bytemuck::cast_slice(&program.nodes), "Material program")?;
 159 |         let strokes = storage(bytemuck::cast_slice(&program.strokes), "Recorded strokes")?;
 160 |         let stamps = storage(bytemuck::cast_slice(&program.stamps), "Brush stamps")?;
 161 |         let data = storage(
 162 |             bytemuck::cast_slice(&program.data),
 163 |             "Immutable image resources",
 164 |         )?;
 165 |         let triangles = storage(bytemuck::cast_slice(&program.triangles), "UV geometry")?;
 166 |         let output = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
 167 |             label: Some("Material tile"),
 168 |             size: u64::from(TILE * TILE) * 16,
 169 |             usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
 170 |             mapped_at_creation: false,
 171 |         });
 172 |         let readback = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
 173 |             label: Some("Material tile readback"),
 174 |             size: u64::from(TILE * TILE) * 16,
 175 |             usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
 176 |             mapped_at_creation: false,
 177 |         });
 178 |         let uniform = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
 179 |             label: Some("Material tile parameters"),
 180 |             size: 48,
 181 |             usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
 182 |             mapped_at_creation: false,
 183 |         });
 184 |         let buffers = [
 185 |             &uniform, &nodes, &strokes, &stamps, &data, &triangles, &output,
 186 |         ];
 187 |         let entries = buffers
 188 |             .iter()
 189 |             .enumerate()
 190 |             .map(|(i, b)| wgpu::BindGroupEntry {
 191 |                 binding: i as u32,
 192 |                 resource: b.as_entire_binding(),
 193 |             })
 194 |             .collect::<Vec<_>>();
 195 |         let bind = self
 196 |             .gpu
 197 |             .device
 198 |             .create_bind_group(&wgpu::BindGroupDescriptor {
 199 |                 label: Some("Material tile resources"),
 200 |                 layout: &self.pipeline.get_bind_group_layout(0),
 201 |                 entries: &entries,
 202 |             });
 203 |         allocation_scope.finish()?;
 204 |         let mut maps = BTreeMap::new();
 205 |         for (channel_index, channel) in Channel::ALL.into_iter().enumerate() {
 206 |             let mut pixels = vec![0.; resolution[0] as usize * resolution[1] as usize * 4];
 207 |             for y in (0..resolution[1]).step_by(tile_extent as usize) {
 208 |                 for x in (0..resolution[0]).step_by(tile_extent as usize) {
 209 |                     if cancel() {
 210 |                         return Err("Asset evaluation cancelled".into());
 211 |                     }
 212 |                     let w = tile_extent.min(resolution[0] - x);
 213 |                     let h = tile_extent.min(resolution[1] - y);
 214 |                     let params = Params {
 215 |                         size: [
 216 |                             resolution[0],
 217 |                             resolution[1],
 218 |                             channel_index as u32,
 219 |                             program.nodes.len() as u32,
 220 |                         ],
 221 |                         tile: [x, y, w, h],
 222 |                         info: [flags, set.material, 0, 32],
 223 |                     };
 224 |                     let scope = self
 225 |                         .gpu
 226 |                         .error_scope_cancellable("Material tile submission", cancel)?;
 227 |                     self.gpu
 228 |                         .queue
 229 |                         .write_buffer(&uniform, 0, bytemuck::bytes_of(&params));
 230 |                     let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
 231 |                     {
 232 |                         let mut pass = encoder.begin_compute_pass(&Default::default());
 233 |                         pass.set_pipeline(&self.pipeline);
 234 |                         pass.set_bind_group(0, &bind, &[]);
 235 |                         pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
 236 |                     }
 237 |                     let bytes = u64::from(w * h) * 16;
 238 |                     encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, bytes);
 239 |                     let submission = self.gpu.queue.submit([encoder.finish()]);
 240 |                     scope.finish()?;
 241 |                     let (send, recv) = std::sync::mpsc::sync_channel(1);
 242 |                     readback
 243 |                         .slice(..bytes)
 244 |                         .map_async(wgpu::MapMode::Read, move |r| {
 245 |                             let _ = send.send(r);
 246 |                         });
 247 |                     self.gpu
 248 |                         .device
 249 |                         .poll(wgpu::PollType::Wait {
 250 |                             submission_index: Some(submission),
 251 |                             timeout: Some(std::time::Duration::from_secs(30)),
 252 |                         })
 253 |                         .map_err(|e| format!("Material GPU wait: {e}"))?;
 254 |                     recv.recv_timeout(std::time::Duration::from_secs(1))
 255 |                         .map_err(|e| e.to_string())?
 256 |                         .map_err(|e| e.to_string())?;
 257 |                     {
 258 |                         let mapped = readback.slice(..bytes).get_mapped_range();
 259 |                         let floats: &[f32] = bytemuck::cast_slice(&mapped);
 260 |                         // Row copies only: all pixel arithmetic and encodings run in the shader.
 261 |                         for row in 0..h as usize {
 262 |                             let target =
 263 |                                 ((y as usize + row) * resolution[0] as usize + x as usize) * 4;
 264 |                             pixels[target..target + w as usize * 4].copy_from_slice(
 265 |                                 &floats[row * w as usize * 4..(row + 1) * w as usize * 4],
 266 |                             );
 267 |                         }
 268 |                     }
 269 |                     readback.unmap();
 270 |                 }
 271 |             }
 272 |             if pixels.iter().any(|v| !v.is_finite()) {
 273 |                 return Err(format!("GPU produced non-finite {} samples", channel.key()));
 274 |             }
 275 |             // Asset maps permit 1px axes (unlike legacy source-image authoring).
 276 |             // Storage size was checked above; this loop is validation, not processing.
 277 |             maps.insert(
 278 |                 channel,
 279 |                 Arc::new(Pixels {
 280 |                     width: resolution[0] as usize,
 281 |                     height: resolution[1] as usize,
 282 |                     channels: 4,
 283 |                     bits: 8,
 284 |                     data: pixels,
 285 |                 }),
 286 |             );
 287 |         }
 288 |         if cancel() {
 289 |             return Err("Asset evaluation cancelled".into());
 290 |         }
 291 |         Ok(EvaluatedSet {
 292 |             texture_set_id,
 293 |             resolution,
 294 |             maps,
 295 |         })
 296 |     }
```

### `src/asset/render.rs:12–14` — replacement budget policy constant

```text
  12 | // Current + staged scene coexist for atomic replacement. Together with the
  13 | // 192 MiB viewport/readback reserve, presentation remains bounded to 640 MiB.
  14 | const SCENE_REPLACEMENT_BYTES: u64 = 448 * 1024 * 1024;
```

### `src/asset/render.rs:15–24` — `fn map_resident_bytes(`

```text
  15 | fn map_resident_bytes(mut size: [u32; 2]) -> u64 {
  16 |     let mut bytes = 0;
  17 |     loop {
  18 |         bytes += u64::from(size[0]) * u64::from(size[1]) * 8;
  19 |         if size == [1, 1] {
  20 |             return bytes;
  21 |         }
  22 |         size = [(size[0] / 2).max(1), (size[1] / 2).max(1)];
  23 |     }
  24 | }
```

### `src/asset/render.rs:235–411` — `pub fn new(`

```text
 235 |     pub fn new(gpu: GpuContext, format: wgpu::TextureFormat) -> Result<Self, String> {
 236 |         if !matches!(
 237 |             format,
 238 |             wgpu::TextureFormat::Rgba8Unorm
 239 |                 | wgpu::TextureFormat::Rgba8UnormSrgb
 240 |                 | wgpu::TextureFormat::Bgra8Unorm
 241 |                 | wgpu::TextureFormat::Bgra8UnormSrgb
 242 |         ) {
 243 |             return Err("Mesh rendering requires RGBA8/BGRA8 output".into());
 244 |         }
 245 |         let d = &gpu.device;
 246 |         let scope = gpu.error_scope("Mesh pipeline")?;
 247 |         let mut entries = vec![wgpu::BindGroupLayoutEntry {
 248 |             binding: 0,
 249 |             visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
 250 |             ty: wgpu::BindingType::Buffer {
 251 |                 ty: wgpu::BufferBindingType::Uniform,
 252 |                 has_dynamic_offset: false,
 253 |                 min_binding_size: None,
 254 |             },
 255 |             count: None,
 256 |         }];
 257 |         for binding in 1..=8 {
 258 |             entries.push(wgpu::BindGroupLayoutEntry {
 259 |                 binding,
 260 |                 visibility: wgpu::ShaderStages::FRAGMENT,
 261 |                 ty: wgpu::BindingType::Texture {
 262 |                     sample_type: wgpu::TextureSampleType::Float { filterable: true },
 263 |                     view_dimension: wgpu::TextureViewDimension::D2,
 264 |                     multisampled: false,
 265 |                 },
 266 |                 count: None,
 267 |             })
 268 |         }
 269 |         entries.push(wgpu::BindGroupLayoutEntry {
 270 |             binding: 9,
 271 |             visibility: wgpu::ShaderStages::FRAGMENT,
 272 |             ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
 273 |             count: None,
 274 |         });
 275 |         let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
 276 |             label: Some("mesh maps"),
 277 |             entries: &entries,
 278 |         });
 279 |         let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
 280 |             label: None,
 281 |             bind_group_layouts: &[&layout],
 282 |             push_constant_ranges: &[],
 283 |         });
 284 |         let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
 285 |             label: Some("mesh PBR"),
 286 |             source: wgpu::ShaderSource::Wgsl(include_str!("render.wgsl").into()),
 287 |         });
 288 |         let attrs =
 289 |             wgpu::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x4,3=>Float32x2,4=>Uint32];
 290 |         let descriptor = wgpu::RenderPipelineDescriptor {
 291 |             label: Some("mesh native/capture"),
 292 |             layout: Some(&pl),
 293 |             vertex: wgpu::VertexState {
 294 |                 module: &shader,
 295 |                 entry_point: Some("vs_main"),
 296 |                 compilation_options: Default::default(),
 297 |                 buffers: &[wgpu::VertexBufferLayout {
 298 |                     array_stride: std::mem::size_of::<Vertex>() as u64,
 299 |                     step_mode: wgpu::VertexStepMode::Vertex,
 300 |                     attributes: &attrs,
 301 |                 }],
 302 |             },
 303 |             fragment: Some(wgpu::FragmentState {
 304 |                 module: &shader,
 305 |                 entry_point: Some("fs_main"),
 306 |                 compilation_options: Default::default(),
 307 |                 targets: &[Some(wgpu::ColorTargetState {
 308 |                     format: wgpu::TextureFormat::Rgba8UnormSrgb,
 309 |                     blend: None,
 310 |                     write_mask: wgpu::ColorWrites::ALL,
 311 |                 })],
 312 |             }),
 313 |             primitive: wgpu::PrimitiveState {
 314 |                 cull_mode: None,
 315 |                 ..Default::default()
 316 |             },
 317 |             depth_stencil: Some(wgpu::DepthStencilState {
 318 |                 format: wgpu::TextureFormat::Depth32Float,
 319 |                 depth_write_enabled: true,
 320 |                 depth_compare: wgpu::CompareFunction::Less,
 321 |                 stencil: Default::default(),
 322 |                 bias: Default::default(),
 323 |             }),
 324 |             multisample: Default::default(),
 325 |             multiview: None,
 326 |             cache: None,
 327 |         };
 328 |         let pipeline = d.create_render_pipeline(&descriptor);
 329 |         let mut transparent_descriptor = descriptor.clone();
 330 |         transparent_descriptor.label = Some("mesh sorted transparency");
 331 |         let mut fragment = transparent_descriptor
 332 |             .fragment
 333 |             .clone()
 334 |             .ok_or("Missing mesh shader")?;
 335 |         let targets = [Some(wgpu::ColorTargetState {
 336 |             format: wgpu::TextureFormat::Rgba8UnormSrgb,
 337 |             blend: Some(wgpu::BlendState::ALPHA_BLENDING),
 338 |             write_mask: wgpu::ColorWrites::ALL,
 339 |         })];
 340 |         fragment.targets = &targets;
 341 |         transparent_descriptor.fragment = Some(fragment);
 342 |         if let Some(depth) = &mut transparent_descriptor.depth_stencil {
 343 |             depth.depth_write_enabled = false;
 344 |         }
 345 |         let transparent_pipeline = d.create_render_pipeline(&transparent_descriptor);
 346 |         let blit_shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
 347 |             label: Some("mesh composite"),
 348 |             source: wgpu::ShaderSource::Wgsl(include_str!("composite.wgsl").into()),
 349 |         });
 350 |         let blit_pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
 351 |             label: Some("mesh composite"),
 352 |             layout: None,
 353 |             vertex: wgpu::VertexState {
 354 |                 module: &blit_shader,
 355 |                 entry_point: Some("vs_main"),
 356 |                 compilation_options: Default::default(),
 357 |                 buffers: &[],
 358 |             },
 359 |             fragment: Some(wgpu::FragmentState {
 360 |                 module: &blit_shader,
 361 |                 entry_point: Some("fs_main"),
 362 |                 compilation_options: Default::default(),
 363 |                 targets: &[Some(wgpu::ColorTargetState {
 364 |                     format,
 365 |                     blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
 366 |                     write_mask: wgpu::ColorWrites::ALL,
 367 |                 })],
 368 |             }),
 369 |             primitive: Default::default(),
 370 |             depth_stencil: None,
 371 |             multisample: Default::default(),
 372 |             multiview: None,
 373 |             cache: None,
 374 |         });
 375 |         let uniform = d.create_buffer(&wgpu::BufferDescriptor {
 376 |             label: Some("mesh camera"),
 377 |             size: std::mem::size_of::<Uniform>() as u64,
 378 |             usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
 379 |             mapped_at_creation: false,
 380 |         });
 381 |         let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
 382 |             label: Some("mesh maps"),
 383 |             mag_filter: wgpu::FilterMode::Linear,
 384 |             min_filter: wgpu::FilterMode::Linear,
 385 |             mipmap_filter: wgpu::FilterMode::Linear,
 386 |             ..Default::default()
 387 |         });
 388 |         let mips = MipGenerator::new(d);
 389 |         scope.finish()?;
 390 |         Ok(Self {
 391 |             gpu,
 392 |             format,
 393 |             pipeline,
 394 |             transparent_pipeline,
 395 |             transparent_order: None,
 396 |             sort_camera: None,
 397 |             mode_lit: true,
 398 |             layout,
 399 |             uniform,
 400 |             sampler,
 401 |             mips,
 402 |             batches: vec![],
 403 |             scene: None,
 404 |             target: None,
 405 |             blit_pipeline,
 406 |             last_error: None,
 407 |             native_ready: false,
 408 |             scene_error: None,
 409 |             resident_bytes: 0,
 410 |         })
 411 |     }
```

### `src/asset/render.rs:423–624` — `fn replace_scene(`

```text
 423 |     fn replace_scene(
 424 |         &mut self,
 425 |         project: Arc<AssetProject>,
 426 |         maps: Arc<MaterialMaps>,
 427 |     ) -> Result<(), String> {
 428 |         if self
 429 |             .scene
 430 |             .as_ref()
 431 |             .is_some_and(|(p, m)| Arc::ptr_eq(p, &project) && Arc::ptr_eq(m, &maps))
 432 |         {
 433 |             return Ok(());
 434 |         }
 435 |         project.validate(u64::MAX)?;
 436 |         if project.mesh.parts.len() > 0x00ff_ffff {
 437 |             return Err("Mesh part count exceeds the 24-bit inspection identity range".into());
 438 |         }
 439 |         for vertex in &project.mesh.vertices {
 440 |             let n = Vec3::from(vertex.normal);
 441 |             let t = Vec3::new(vertex.tangent[0], vertex.tangent[1], vertex.tangent[2]);
 442 |             if vertex.position.iter().any(|v| v.abs() > 1e10)
 443 |                 || n.length_squared() < 1e-12
 444 |                 || t.length_squared() < 1e-12
 445 |                 || n.normalize().cross(t.normalize()).length_squared() < 1e-8
 446 |                 || vertex.tangent[3].abs() < 0.5
 447 |             {
 448 |                 return Err("Mesh has an invalid normal/tangent basis or exceeds presentation coordinate bounds".into());
 449 |             }
 450 |         }
 451 |         let bytes = project
 452 |             .mesh
 453 |             .triangles
 454 |             .len()
 455 |             .checked_mul(3 * std::mem::size_of::<Vertex>() + 24)
 456 |             .ok_or("Mesh allocation overflow")?;
 457 |         let mut total = bytes as u64;
 458 |         if total > 256 * 1024 * 1024 {
 459 |             return Err("Expanded mesh exceeds 256 MiB GPU geometry limit".into());
 460 |         }
 461 |         for set in &project.texture_sets {
 462 |             let evaluated = maps.get(&set.id).ok_or("Missing evaluated texture set")?;
 463 |             if evaluated.texture_set_id != set.id
 464 |                 || evaluated.resolution.contains(&0)
 465 |                 || evaluated.resolution.iter().any(|x| *x > 8192)
 466 |             {
 467 |                 return Err("Invalid evaluated texture set binding or dimensions".into());
 468 |             }
 469 |             for channel in Channel::ALL {
 470 |                 let pixels = evaluated
 471 |                     .maps
 472 |                     .get(&channel)
 473 |                     .ok_or("Missing evaluated material channel")?;
 474 |                 let n = u64::from(evaluated.resolution[0]) * u64::from(evaluated.resolution[1]);
 475 |                 if pixels.width != evaluated.resolution[0] as usize
 476 |                     || pixels.height != evaluated.resolution[1] as usize
 477 |                     || pixels.channels != 4
 478 |                     || pixels.data.len() as u64 != n * 4
 479 |                     || pixels.data.iter().any(|v| !v.is_finite())
 480 |                 {
 481 |                     return Err("Invalid evaluated RGBA map".into());
 482 |                 }
 483 |                 total = total.saturating_add(map_resident_bytes(evaluated.resolution));
 484 |             }
 485 |         }
 486 |         if total.saturating_add(self.resident_bytes) > SCENE_REPLACEMENT_BYTES {
 487 |             return Err("Scene replacement exceeds GPU storage budget: 448 MiB including current scene; 192 MiB reserved for bounded viewport/readback".into());
 488 |         }
 489 |         let mut geometry: BTreeMap<u32, Vec<Vertex>> = BTreeMap::new();
 490 |         for t in &project.mesh.triangles {
 491 |             let vertices = geometry.entry(t.material).or_default();
 492 |             for &index in &t.vertices {
 493 |                 let v = &project.mesh.vertices[index as usize];
 494 |                 vertices.push(Vertex {
 495 |                     position: v.position,
 496 |                     normal: v.normal,
 497 |                     tangent: v.tangent,
 498 |                     uv: v.uv,
 499 |                     part: t.part,
 500 |                 });
 501 |             }
 502 |         }
 503 | 
 504 |         let mut batches = vec![];
 505 |         for set in &project.texture_sets {
 506 |             let Some(vertices) = geometry.get(&set.material) else {
 507 |                 continue;
 508 |             };
 509 |             let evaluated = &maps[&set.id];
 510 |             let mut views = vec![];
 511 |             for c in Channel::ALL {
 512 |                 let p = &evaluated.maps[&c];
 513 |                 let mut data = Vec::with_capacity(p.data.len() * 2);
 514 |                 for (i, &v) in p.data.iter().enumerate() {
 515 |                     let linear = if c.is_color() && i % 4 != 3 {
 516 |                         if v <= 0.04045 {
 517 |                             v / 12.92
 518 |                         } else {
 519 |                             ((v + 0.055) / 1.055).powf(2.4)
 520 |                         }
 521 |                     } else {
 522 |                         v
 523 |                     };
 524 |                     data.extend_from_slice(&to_half(linear).to_le_bytes())
 525 |                 }
 526 |                 let scope = self.gpu.error_scope("Mesh material map upload")?;
 527 |                 let texture = self.gpu.device.create_texture(&wgpu::TextureDescriptor {
 528 |                     label: Some("linear asset map"),
 529 |                     size: wgpu::Extent3d {
 530 |                         width: p.width as u32,
 531 |                         height: p.height as u32,
 532 |                         depth_or_array_layers: 1,
 533 |                     },
 534 |                     mip_level_count: p.width.max(p.height).ilog2() + 1,
 535 |                     sample_count: 1,
 536 |                     dimension: wgpu::TextureDimension::D2,
 537 |                     format: wgpu::TextureFormat::Rgba16Float,
 538 |                     usage: wgpu::TextureUsages::TEXTURE_BINDING
 539 |                         | wgpu::TextureUsages::COPY_DST
 540 |                         | wgpu::TextureUsages::RENDER_ATTACHMENT,
 541 |                     view_formats: &[],
 542 |                 });
 543 |                 self.gpu.queue.write_texture(
 544 |                     texture.as_image_copy(),
 545 |                     &data,
 546 |                     wgpu::TexelCopyBufferLayout {
 547 |                         offset: 0,
 548 |                         bytes_per_row: Some(p.width as u32 * 8),
 549 |                         rows_per_image: Some(p.height as u32),
 550 |                     },
 551 |                     texture.size(),
 552 |                 );
 553 |                 self.mips.generate(&self.gpu, &texture, false);
 554 |                 views.push(texture.create_view(&Default::default()));
 555 |                 scope.finish()?;
 556 |             }
 557 |             let scope = self.gpu.error_scope("Mesh batch upload")?;
 558 |             let mut entries = vec![wgpu::BindGroupEntry {
 559 |                 binding: 0,
 560 |                 resource: self.uniform.as_entire_binding(),
 561 |             }];
 562 |             for (i, v) in views.iter().enumerate() {
 563 |                 entries.push(wgpu::BindGroupEntry {
 564 |                     binding: i as u32 + 1,
 565 |                     resource: wgpu::BindingResource::TextureView(v),
 566 |                 })
 567 |             }
 568 |             entries.push(wgpu::BindGroupEntry {
 569 |                 binding: 9,
 570 |                 resource: wgpu::BindingResource::Sampler(&self.sampler),
 571 |             });
 572 |             let bind = self
 573 |                 .gpu
 574 |                 .device
 575 |                 .create_bind_group(&wgpu::BindGroupDescriptor {
 576 |                     label: Some("mesh material"),
 577 |                     layout: &self.layout,
 578 |                     entries: &entries,
 579 |                 });
 580 |             let buffer = self
 581 |                 .gpu
 582 |                 .device
 583 |                 .create_buffer_init(&wgpu::util::BufferInitDescriptor {
 584 |                     label: Some("mesh geometry"),
 585 |                     contents: bytemuck::cast_slice(vertices),
 586 |                     usage: wgpu::BufferUsages::VERTEX,
 587 |                 });
 588 |             scope.finish()?;
 589 |             let transparent = evaluated.maps[&Channel::Opacity]
 590 |                 .data
 591 |                 .as_chunks::<4>()
 592 |                 .0
 593 |                 .iter()
 594 |                 .any(|v| v[0] < 1.);
 595 |             let centers = if transparent {
 596 |                 vertices
 597 |                     .as_chunks::<3>()
 598 |                     .0
 599 |                     .iter()
 600 |                     .map(|v| {
 601 |                         (Vec3::from(v[0].position)
 602 |                             + Vec3::from(v[1].position)
 603 |                             + Vec3::from(v[2].position))
 604 |                             / 3.
 605 |                     })
 606 |                     .collect()
 607 |             } else {
 608 |                 vec![]
 609 |             };
 610 |             batches.push(Batch {
 611 |                 vertices: buffer,
 612 |                 count: vertices.len() as u32,
 613 |                 bind,
 614 |                 transparent,
 615 |                 centers,
 616 |             });
 617 |         }
 618 |         self.batches = batches;
 619 |         self.sort_camera = None;
 620 |         self.transparent_order = None;
 621 |         self.resident_bytes = total;
 622 |         self.scene = Some((project, maps));
 623 |         Ok(())
 624 |     }
```

### `src/asset/render.rs:639–698` — `fn prepare(`

```text
 639 |     fn prepare(&mut self, size: [u32; 2], s: &ViewSettings) -> Result<(), String> {
 640 |         validate_size(size)?;
 641 |         s.validate()?;
 642 |         if let Some(error) = &self.scene_error {
 643 |             return Err(error.clone());
 644 |         }
 645 |         if self.scene.is_none() {
 646 |             return Err("No evaluated mesh scene".into());
 647 |         }
 648 |         let mode = match s.mode {
 649 |             ViewMode::Lit => 0,
 650 |             ViewMode::Unlit => 1,
 651 |             ViewMode::PartId => 2,
 652 |             ViewMode::Normal => 3,
 653 |             ViewMode::Depth => 4,
 654 |             ViewMode::Uv => 5,
 655 |             ViewMode::Channel(c) => 10 + Channel::ALL.iter().position(|x| *x == c).unwrap_or(0),
 656 |         };
 657 |         let u = Uniform {
 658 |             matrix: s.camera.matrix(size).to_cols_array_2d(),
 659 |             view: Mat4::look_at_rh(
 660 |                 s.camera.eye.into(),
 661 |                 s.camera.target.into(),
 662 |                 s.camera.up.into(),
 663 |             )
 664 |             .to_cols_array_2d(),
 665 |             eye: [s.camera.eye[0], s.camera.eye[1], s.camera.eye[2], 1.],
 666 |             light: [
 667 |                 s.light_direction[0],
 668 |                 s.light_direction[1],
 669 |                 s.light_direction[2],
 670 |                 s.light_intensity,
 671 |             ],
 672 |             color: [
 673 |                 s.light_color[0],
 674 |                 s.light_color[1],
 675 |                 s.light_color[2],
 676 |                 s.ambient,
 677 |             ],
 678 |             config: [s.exposure, mode as f32, s.camera.near, s.camera.far],
 679 |             output: [1., 0., 0., 0.],
 680 |         };
 681 |         let scope_gpu = self.gpu.clone();
 682 |         let scope = scope_gpu.error_scope("Mesh viewport preparation")?;
 683 |         self.gpu
 684 |             .queue
 685 |             .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
 686 |         self.ensure_target(size);
 687 |         self.mode_lit = matches!(s.mode, ViewMode::Lit | ViewMode::Unlit);
 688 |         let result = scope
 689 |             .finish()
 690 |             .and_then(|_| self.sort_transparency(&s.camera));
 691 |         if let Err(error) = result {
 692 |             self.target = None;
 693 |             self.sort_camera = None;
 694 |             self.transparent_order = None;
 695 |             return Err(error);
 696 |         }
 697 |         Ok(())
 698 |     }
```

### `src/asset/render.rs:770–809` — `fn sort_transparency(`

```text
 770 |     fn sort_transparency(&mut self, camera: &Camera) -> Result<(), String> {
 771 |         if self.mode_lit && self.sort_camera.as_ref() != Some(camera) {
 772 |             let view = Mat4::look_at_rh(camera.eye.into(), camera.target.into(), camera.up.into());
 773 |             let mut triangles = vec![];
 774 |             for (batch, b) in self.batches.iter().enumerate() {
 775 |                 for (index, center) in b.centers.iter().enumerate() {
 776 |                     triangles.push((batch, index as u32 * 3, view.transform_point3(*center).z));
 777 |                 }
 778 |             }
 779 |             triangles.sort_by(|a, b| a.2.total_cmp(&b.2).then(a.0.cmp(&b.0)).then(a.1.cmp(&b.1)));
 780 |             if !triangles.is_empty() {
 781 |                 let mut indices = Vec::with_capacity(triangles.len() * 3);
 782 |                 let mut runs: Vec<(usize, std::ops::Range<u32>)> = vec![];
 783 |                 for (batch, start, _) in triangles {
 784 |                     let offset = indices.len() as u32;
 785 |                     indices.extend([start, start + 1, start + 2]);
 786 |                     if let Some((previous, range)) = runs.last_mut()
 787 |                         && *previous == batch
 788 |                     {
 789 |                         range.end += 3;
 790 |                     } else {
 791 |                         runs.push((batch, offset..offset + 3));
 792 |                     }
 793 |                 }
 794 |                 let scope = self.gpu.error_scope("Mesh transparent index allocation")?;
 795 |                 let indices =
 796 |                     self.gpu
 797 |                         .device
 798 |                         .create_buffer_init(&wgpu::util::BufferInitDescriptor {
 799 |                             label: Some("camera sorted transparent triangles"),
 800 |                             contents: bytemuck::cast_slice(&indices),
 801 |                             usage: wgpu::BufferUsages::INDEX,
 802 |                         });
 803 |                 scope.finish()?;
 804 |                 self.transparent_order = Some(TransparentOrder { indices, runs });
 805 |             }
 806 |             self.sort_camera = Some(camera.clone());
 807 |         }
 808 |         Ok(())
 809 |     }
```

### `src/asset/render.rs:858–878` — `pub fn prepare_native(`

```text
 858 |     pub fn prepare_native(
 859 |         &mut self,
 860 |         size: [u32; 2],
 861 |         s: &ViewSettings,
 862 |         encoder: &mut wgpu::CommandEncoder,
 863 |     ) -> Result<(), String> {
 864 |         self.native_ready = false;
 865 |         let result = self.prepare(size, s);
 866 |         if let Err(e) = &result {
 867 |             self.last_error = Some(e.clone());
 868 |             return result;
 869 |         }
 870 |         let gpu = self.gpu.clone();
 871 |         let scope = gpu.error_scope("Mesh native encoding")?;
 872 |         self.encode(encoder);
 873 |         let result = scope.finish();
 874 |         self.last_error = result.as_ref().err().cloned();
 875 |         result?;
 876 |         self.native_ready = true;
 877 |         Ok(())
 878 |     }
```

### `src/asset/render.rs:904–980` — `fn capture_with_allocator(`

```text
 904 |     fn capture_with_allocator(
 905 |         &mut self,
 906 |         size: [u32; 2],
 907 |         settings: &ViewSettings,
 908 |         allocate: impl FnOnce(&wgpu::Device, u64) -> wgpu::Buffer,
 909 |     ) -> Result<DisplayImage, String> {
 910 |         self.prepare(size, settings)?;
 911 |         let t = self.target.as_ref().ok_or("Missing render target")?;
 912 |         let stride = (size[0] * 4).div_ceil(256) * 256;
 913 |         // prepare() drains its scopes before readback allocation. Scope this entire
 914 |         // GPU submission separately, with no early returns until both scopes drain.
 915 |         let scope = self
 916 |             .gpu
 917 |             .error_scope("Mesh capture allocation/encoding/submission")?;
 918 |         let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
 919 |         self.encode(&mut encoder);
 920 |         let buffer = allocate(&self.gpu.device, u64::from(stride) * u64::from(size[1]));
 921 |         encoder.copy_texture_to_buffer(
 922 |             t.color.as_image_copy(),
 923 |             wgpu::TexelCopyBufferInfo {
 924 |                 buffer: &buffer,
 925 |                 layout: wgpu::TexelCopyBufferLayout {
 926 |                     offset: 0,
 927 |                     bytes_per_row: Some(stride),
 928 |                     rows_per_image: Some(size[1]),
 929 |                 },
 930 |             },
 931 |             t.color.size(),
 932 |         );
 933 |         let submission = self.gpu.queue.submit([encoder.finish()]);
 934 |         scope.finish()?;
 935 |         let (tx, rx) = std::sync::mpsc::sync_channel(1);
 936 |         buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
 937 |             let _ = tx.send(r);
 938 |         });
 939 |         self.gpu
 940 |             .device
 941 |             .poll(wgpu::PollType::Wait {
 942 |                 submission_index: Some(submission),
 943 |                 timeout: Some(std::time::Duration::from_secs(30)),
 944 |             })
 945 |             .map_err(|e| format!("Mesh capture wait: {e}"))?;
 946 |         rx.recv_timeout(std::time::Duration::from_secs(1))
 947 |             .map_err(|e| e.to_string())?
 948 |             .map_err(|e| format!("Mesh readback: {e}"))?;
 949 |         let mapped = buffer.slice(..).get_mapped_range();
 950 |         let mut rgba = Vec::with_capacity(size[0] as usize * size[1] as usize * 4);
 951 |         for row in mapped.chunks_exact(stride as usize) {
 952 |             rgba.extend_from_slice(&row[..size[0] as usize * 4]);
 953 |         }
 954 |         drop(mapped);
 955 |         buffer.unmap(); // Convert linear-premultiplied GPU output to straight-alpha display bytes.
 956 |         for pixel in rgba.as_chunks_mut::<4>().0 {
 957 |             if pixel[3] > 0 && pixel[3] < 255 {
 958 |                 let alpha = pixel[3] as f32 / 255.;
 959 |                 for c in &mut pixel[..3] {
 960 |                     let v = *c as f32 / 255.;
 961 |                     let l = if v <= 0.04045 {
 962 |                         v / 12.92
 963 |                     } else {
 964 |                         ((v + 0.055) / 1.055).powf(2.4)
 965 |                     };
 966 |                     let l = (l / alpha).clamp(0., 1.);
 967 |                     let v = if l <= 0.0031308 {
 968 |                         l * 12.92
 969 |                     } else {
 970 |                         1.055 * l.powf(1. / 2.4) - 0.055
 971 |                     };
 972 |                     *c = (v * 255.).round() as u8;
 973 |                 }
 974 |             }
 975 |         }
 976 |         Ok(DisplayImage {
 977 |             size: [size[0] as usize, size[1] as usize],
 978 |             rgba,
 979 |         })
 980 |     }
```

### `src/app/material_view.rs:31–147` — `pub fn new(`

```text
  31 |     pub fn new(gpu: GpuContext, format: wgpu::TextureFormat) -> Result<Self, String> {
  32 |         let device = &gpu.device;
  33 |         let scope = gpu.error_scope("Material GPU resources")?;
  34 |         let mut entries = vec![wgpu::BindGroupLayoutEntry {
  35 |             binding: 0,
  36 |             visibility: wgpu::ShaderStages::FRAGMENT,
  37 |             ty: wgpu::BindingType::Buffer {
  38 |                 ty: wgpu::BufferBindingType::Uniform,
  39 |                 has_dynamic_offset: false,
  40 |                 min_binding_size: None,
  41 |             },
  42 |             count: None,
  43 |         }];
  44 |         for binding in 1..=6 {
  45 |             entries.push(wgpu::BindGroupLayoutEntry {
  46 |                 binding,
  47 |                 visibility: wgpu::ShaderStages::FRAGMENT,
  48 |                 ty: wgpu::BindingType::Texture {
  49 |                     sample_type: wgpu::TextureSampleType::Float { filterable: true },
  50 |                     view_dimension: wgpu::TextureViewDimension::D2,
  51 |                     multisampled: false,
  52 |                 },
  53 |                 count: None,
  54 |             });
  55 |         }
  56 |         entries.push(wgpu::BindGroupLayoutEntry {
  57 |             binding: 7,
  58 |             visibility: wgpu::ShaderStages::FRAGMENT,
  59 |             ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
  60 |             count: None,
  61 |         });
  62 |         let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
  63 |             label: Some("material maps"),
  64 |             entries: &entries,
  65 |         });
  66 |         let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
  67 |             label: Some("material"),
  68 |             bind_group_layouts: &[&layout],
  69 |             push_constant_ranges: &[],
  70 |         });
  71 |         let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
  72 |             label: Some("material WGSL"),
  73 |             source: wgpu::ShaderSource::Wgsl(include_str!("material.wgsl").into()),
  74 |         });
  75 |         let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
  76 |             label: Some("material shared capture/native"),
  77 |             layout: Some(&pipeline_layout),
  78 |             vertex: wgpu::VertexState {
  79 |                 module: &shader,
  80 |                 entry_point: Some("vs_main"),
  81 |                 compilation_options: Default::default(),
  82 |                 buffers: &[],
  83 |             },
  84 |             fragment: Some(wgpu::FragmentState {
  85 |                 module: &shader,
  86 |                 entry_point: Some("fs_main"),
  87 |                 compilation_options: Default::default(),
  88 |                 targets: &[Some(wgpu::ColorTargetState {
  89 |                     format,
  90 |                     blend: None,
  91 |                     write_mask: wgpu::ColorWrites::ALL,
  92 |                 })],
  93 |             }),
  94 |             primitive: Default::default(),
  95 |             depth_stencil: None,
  96 |             multisample: Default::default(),
  97 |             multiview: None,
  98 |             cache: None,
  99 |         });
 100 |         let uniform = device.create_buffer(&wgpu::BufferDescriptor {
 101 |             label: Some("material view parameters"),
 102 |             size: 96,
 103 |             usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
 104 |             mapped_at_creation: false,
 105 |         });
 106 |         let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
 107 |             label: Some("material repeat"),
 108 |             address_mode_u: wgpu::AddressMode::Repeat,
 109 |             address_mode_v: wgpu::AddressMode::Repeat,
 110 |             mag_filter: wgpu::FilterMode::Linear,
 111 |             min_filter: wgpu::FilterMode::Linear,
 112 |             mipmap_filter: wgpu::FilterMode::Linear,
 113 |             ..Default::default()
 114 |         });
 115 |         let mips = MipGenerator::new(device);
 116 |         let views = std::array::from_fn(|i| {
 117 |             Self::upload(
 118 |                 &gpu,
 119 |                 &mips,
 120 |                 i,
 121 |                 &DisplayImage {
 122 |                     size: [1, 1],
 123 |                     rgba: Self::neutral(i).to_vec(),
 124 |                 },
 125 |             )
 126 |         });
 127 |         scope.finish()?;
 128 |         Ok(Self {
 129 |             gpu,
 130 |             format,
 131 |             pipeline,
 132 |             layout,
 133 |             uniform,
 134 |             sampler,
 135 |             views,
 136 |             mips,
 137 |             bind_group: None,
 138 |             base: None,
 139 |             pending: std::array::from_fn(|_| None),
 140 |             identities: Default::default(),
 141 |             present: [false; 5],
 142 |             generated_geometry: false,
 143 |             relief_scale: 0.02,
 144 |             clay: false,
 145 |             last_error: None,
 146 |         })
 147 |     }
```

### `src/app/material_view.rs:210–304` — `fn prepare(&mut self,`

```text
 210 |     fn prepare(&mut self, aspect: f32, s: &PreviewSettings) -> Result<(), String> {
 211 |         s.validate()?;
 212 |         // Validate every upload before consuming any pending slot.
 213 |         for image in self.pending.iter().flatten() {
 214 |             if image.size.contains(&0)
 215 |                 || image.size.iter().any(|n| *n > 2048)
 216 |                 || image.rgba.len() != image.size[0] * image.size[1] * 4
 217 |             {
 218 |                 return Err(
 219 |                     "Material display maps require valid RGBA data bounded to 2048 pixels".into(),
 220 |                 );
 221 |             }
 222 |         }
 223 |         let scope = self.gpu.error_scope("Material preview upload")?;
 224 |         let mut views = self.views.clone();
 225 |         let mut bind_group = self.bind_group.clone();
 226 |         let mut changed = bind_group.is_none();
 227 |         for (i, image) in self.pending.iter().enumerate() {
 228 |             if let Some(image) = image {
 229 |                 views[i] = Self::upload(&self.gpu, &self.mips, i, image);
 230 |                 changed = true;
 231 |             }
 232 |         }
 233 |         if changed {
 234 |             let mut entries = vec![wgpu::BindGroupEntry {
 235 |                 binding: 0,
 236 |                 resource: self.uniform.as_entire_binding(),
 237 |             }];
 238 |             for (i, view) in views.iter().enumerate() {
 239 |                 entries.push(wgpu::BindGroupEntry {
 240 |                     binding: i as u32 + 1,
 241 |                     resource: wgpu::BindingResource::TextureView(view),
 242 |                 });
 243 |             }
 244 |             entries.push(wgpu::BindGroupEntry {
 245 |                 binding: 7,
 246 |                 resource: wgpu::BindingResource::Sampler(&self.sampler),
 247 |             });
 248 |             bind_group = Some(
 249 |                 self.gpu
 250 |                     .device
 251 |                     .create_bind_group(&wgpu::BindGroupDescriptor {
 252 |                         label: Some("material instance maps"),
 253 |                         layout: &self.layout,
 254 |                         entries: &entries,
 255 |                     }),
 256 |             );
 257 |         }
 258 |         let flag = |b: bool| if b { 1. } else { 0. };
 259 |         let values: [[f32; 4]; 6] = [
 260 |             [aspect, s.yaw, s.pitch, s.distance],
 261 |             [s.tiling, s.light_angle, s.exposure, s.roughness],
 262 |             [
 263 |                 s.metallic,
 264 |                 s.normal_strength,
 265 |                 crate::preview::effective_height_strength(s, self.generated_geometry),
 266 |                 if self.generated_geometry {
 267 |                     self.relief_scale * 2.3 / s.tiling
 268 |                 } else {
 269 |                     s.height_strength
 270 |                 },
 271 |             ],
 272 |             [
 273 |                 match s.shape {
 274 |                     Shape::Sphere => 0.,
 275 |                     Shape::Plane => 1.,
 276 |                     Shape::Cube => 2.,
 277 |                     Shape::Relief => 3.,
 278 |                 },
 279 |                 flag(s.unlit),
 280 |                 flag(self.clay),
 281 |                 s.light as f32,
 282 |             ],
 283 |             [
 284 |                 s.pan[0],
 285 |                 s.pan[1],
 286 |                 flag(self.present[0]),
 287 |                 flag(self.present[1]),
 288 |             ],
 289 |             [
 290 |                 flag(self.present[2]),
 291 |                 flag(self.present[3]),
 292 |                 flag(self.present[4]),
 293 |                 flag(self.format.is_srgb()),
 294 |             ],
 295 |         ];
 296 |         self.gpu
 297 |             .queue
 298 |             .write_buffer(&self.uniform, 0, bytemuck::cast_slice(&values));
 299 |         scope.finish()?;
 300 |         self.views = views;
 301 |         self.bind_group = bind_group;
 302 |         self.pending.fill(None);
 303 |         Ok(())
 304 |     }
```

### `src/app/material_view.rs:314–421` — `pub fn capture(`

```text
 314 |     pub fn capture(
 315 |         &mut self,
 316 |         size: [u32; 2],
 317 |         settings: &PreviewSettings,
 318 |     ) -> Result<DisplayImage, String> {
 319 |         if size.contains(&0) || size.iter().any(|n| *n > 4096) {
 320 |             return Err("Capture dimensions must be 1..4096".into());
 321 |         }
 322 |         if !matches!(
 323 |             self.format,
 324 |             wgpu::TextureFormat::Rgba8Unorm
 325 |                 | wgpu::TextureFormat::Rgba8UnormSrgb
 326 |                 | wgpu::TextureFormat::Bgra8Unorm
 327 |                 | wgpu::TextureFormat::Bgra8UnormSrgb
 328 |         ) {
 329 |             return Err("Capture requires an RGBA8 or BGRA8 target".into());
 330 |         }
 331 |         self.prepare(size[0] as f32 / size[1] as f32, settings)?;
 332 |         let scope = self.gpu.error_scope("Material capture submission")?;
 333 |         let texture = self.gpu.device.create_texture(&wgpu::TextureDescriptor {
 334 |             label: Some("material capture"),
 335 |             size: wgpu::Extent3d {
 336 |                 width: size[0],
 337 |                 height: size[1],
 338 |                 depth_or_array_layers: 1,
 339 |             },
 340 |             mip_level_count: 1,
 341 |             sample_count: 1,
 342 |             dimension: wgpu::TextureDimension::D2,
 343 |             format: self.format,
 344 |             usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
 345 |             view_formats: &[],
 346 |         });
 347 |         let view = texture.create_view(&Default::default());
 348 |         let stride = (size[0] * 4).div_ceil(256) * 256;
 349 |         let buffer = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
 350 |             label: Some("bounded capture readback"),
 351 |             size: stride as u64 * size[1] as u64,
 352 |             usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
 353 |             mapped_at_creation: false,
 354 |         });
 355 |         let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
 356 |         {
 357 |             let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
 358 |                 label: Some("material capture"),
 359 |                 color_attachments: &[Some(wgpu::RenderPassColorAttachment {
 360 |                     view: &view,
 361 |                     resolve_target: None,
 362 |                     depth_slice: None,
 363 |                     ops: wgpu::Operations {
 364 |                         load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
 365 |                         store: wgpu::StoreOp::Store,
 366 |                     },
 367 |                 })],
 368 |                 ..Default::default()
 369 |             });
 370 |             self.draw(&mut pass);
 371 |         }
 372 |         encoder.copy_texture_to_buffer(
 373 |             texture.as_image_copy(),
 374 |             wgpu::TexelCopyBufferInfo {
 375 |                 buffer: &buffer,
 376 |                 layout: wgpu::TexelCopyBufferLayout {
 377 |                     offset: 0,
 378 |                     bytes_per_row: Some(stride),
 379 |                     rows_per_image: Some(size[1]),
 380 |                 },
 381 |             },
 382 |             texture.size(),
 383 |         );
 384 |         let submission = self.gpu.queue.submit([encoder.finish()]);
 385 |         scope.finish()?;
 386 |         let (send, recv) = std::sync::mpsc::sync_channel(1);
 387 |         buffer
 388 |             .slice(..)
 389 |             .map_async(wgpu::MapMode::Read, move |result| {
 390 |                 let _ = send.send(result);
 391 |             });
 392 |         self.gpu
 393 |             .device
 394 |             .poll(wgpu::PollType::Wait {
 395 |                 submission_index: Some(submission),
 396 |                 timeout: Some(std::time::Duration::from_secs(30)),
 397 |             })
 398 |             .map_err(|e| format!("GPU capture wait: {e}"))?;
 399 |         recv.recv_timeout(std::time::Duration::from_secs(1))
 400 |             .map_err(|e| format!("GPU capture callback: {e}"))?
 401 |             .map_err(|e| format!("GPU capture mapping: {e}"))?;
 402 |         let mapped = buffer.slice(..).get_mapped_range();
 403 |         let mut rgba = Vec::with_capacity(size[0] as usize * size[1] as usize * 4);
 404 |         for row in mapped.chunks_exact(stride as usize) {
 405 |             rgba.extend_from_slice(&row[..size[0] as usize * 4]);
 406 |         }
 407 |         drop(mapped);
 408 |         buffer.unmap();
 409 |         if matches!(
 410 |             self.format,
 411 |             wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
 412 |         ) {
 413 |             for px in rgba.as_chunks_mut::<4>().0 {
 414 |                 px.swap(0, 2);
 415 |             }
 416 |         }
 417 |         Ok(DisplayImage {
 418 |             size: [size[0] as usize, size[1] as usize],
 419 |             rgba,
 420 |         })
 421 |     }
```

## Full new and modified regression tests

Recorded results: scope tests 2/2, allocation/budget tests 2/2, compositor 12/12, renderer 8/8, inspection 1/1, material GPU 4/4. Two-set replacement had a RED run rejecting its second upload under the old 320 MiB calculation, followed by GREEN after correction. Safe GPU-upload rejection retains pending images, then retries successfully after restoring a valid buffer. Existing capture-allocation failure test was not modified and remains in covering results; it checks validation-scope drainage with an uncaptured probe. Formatting passes; Clippy has 45 unrelated findings and none in the four touched GPU files.

The concurrency test controls entry/release of the failing operation and asserts a successful operation cannot complete while ownership is held. It then verifies each caller's Result, subsequent work, early-return drainage and an uncaptured validation probe. The second test cancels a blocked waiter and runs the real tiled evaluator with an assertion that every CPU/cancellation checkpoint observes an unlocked scope owner.

### `src/gpu.rs:167–174` — `fn invalid(`

```text
 167 |     fn invalid(device: &wgpu::Device) {
 168 |         let _ = device.create_buffer(&wgpu::BufferDescriptor {
 169 |             label: Some("safe validation probe"),
 170 |             size: 4,
 171 |             usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::VERTEX,
 172 |             mapped_at_creation: false,
 173 |         });
 174 |     }
```

### `src/gpu.rs:176–241` — `fn concurrent_scopes_attribute_errors_and_drain_early_results(`

```text
 176 |     fn concurrent_scopes_attribute_errors_and_drain_early_results() {
 177 |         let gpu = GpuContext::headless().unwrap();
 178 |         let (entered_tx, entered_rx) = mpsc::channel();
 179 |         let (release_tx, release_rx) = mpsc::channel();
 180 |         let fail_gpu = gpu.clone();
 181 |         let failure = std::thread::spawn(move || {
 182 |             let scope = fail_gpu.error_scope("originating failure").unwrap();
 183 |             entered_tx.send(()).unwrap();
 184 |             release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
 185 |             invalid(&fail_gpu.device);
 186 |             scope.finish()
 187 |         });
 188 |         entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
 189 |         let (attempt_tx, attempt_rx) = mpsc::channel();
 190 |         let (done_tx, done_rx) = mpsc::channel();
 191 |         let success_gpu = gpu.clone();
 192 |         let success = std::thread::spawn(move || {
 193 |             attempt_tx.send(()).unwrap();
 194 |             let scope = success_gpu.error_scope("successful operation").unwrap();
 195 |             let _ = success_gpu.device.create_buffer(&wgpu::BufferDescriptor {
 196 |                 label: None,
 197 |                 size: 4,
 198 |                 usage: wgpu::BufferUsages::COPY_DST,
 199 |                 mapped_at_creation: false,
 200 |             });
 201 |             let result = scope.finish();
 202 |             done_tx.send(()).unwrap();
 203 |             result
 204 |         });
 205 |         attempt_rx.recv_timeout(Duration::from_secs(5)).unwrap();
 206 |         assert!(
 207 |             matches!(
 208 |                 done_rx.recv_timeout(Duration::from_millis(50)),
 209 |                 Err(mpsc::RecvTimeoutError::Timeout)
 210 |             ),
 211 |             "overlapping region must wait"
 212 |         );
 213 |         release_tx.send(()).unwrap();
 214 |         let error = failure.join().unwrap().unwrap_err();
 215 |         assert!(error.contains("originating failure"));
 216 |         success.join().unwrap().unwrap();
 217 |         let early_result = || -> Result<(), String> {
 218 |             let _scope = gpu.error_scope("early return")?;
 219 |             invalid(&gpu.device);
 220 |             Err("CPU validation cancelled operation".into())
 221 |         };
 222 |         assert!(early_result().is_err());
 223 |         gpu.error_scope("subsequent work")
 224 |             .unwrap()
 225 |             .finish()
 226 |             .unwrap();
 227 |         // No validation or OOM scope may remain underneath new operation scopes.
 228 |         let uncaptured = Arc::new(AtomicUsize::new(0));
 229 |         let sink = uncaptured.clone();
 230 |         gpu.device.on_uncaptured_error(Arc::new(move |_| {
 231 |             sink.fetch_add(1, Ordering::SeqCst);
 232 |         }));
 233 |         invalid(&gpu.device);
 234 |         assert_eq!(
 235 |             uncaptured.load(Ordering::SeqCst),
 236 |             1,
 237 |             "validation scope leaked"
 238 |         );
 239 |         // Harmless map allocation under an invalid usage rule also must not leak;
 240 |         // no real OOM is induced in tests.
 241 |     }
```

### `src/gpu.rs:243–276` — `fn scope_wait_cancels_and_evaluation_releases_between_tiles(`

```text
 243 |     fn scope_wait_cancels_and_evaluation_releases_between_tiles() {
 244 |         let gpu = GpuContext::headless().unwrap();
 245 |         let scope = gpu.error_scope("other operation").unwrap();
 246 |         let clone = gpu.clone();
 247 |         let cancel = Arc::new(AtomicBool::new(false));
 248 |         let signal = cancel.clone();
 249 |         let (attempt_tx, attempt_rx) = mpsc::channel();
 250 |         let waiter = std::thread::spawn(move || {
 251 |             attempt_tx.send(()).unwrap();
 252 |             clone
 253 |                 .error_scope_cancellable("cancelled waiter", &|| signal.load(Ordering::SeqCst))
 254 |                 .map(|scope| scope.finish())
 255 |         });
 256 |         attempt_rx.recv_timeout(Duration::from_secs(5)).unwrap();
 257 |         cancel.store(true, Ordering::SeqCst);
 258 |         assert!(waiter.join().unwrap().unwrap_err().contains("cancelled"));
 259 |         scope.finish().unwrap();
 260 |         let mut evaluator = crate::asset::evaluator::GpuEvaluator::new(gpu.clone()).unwrap();
 261 |         let mesh = crate::asset::mesh::from_obj(
 262 |             b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
 263 |             "scope fixture",
 264 |         )
 265 |         .unwrap();
 266 |         let project = crate::asset::AssetProject::new(mesh, [259, 17]).unwrap();
 267 |         let checkpoints = AtomicUsize::new(0);
 268 |         evaluator.evaluate_set(&project,1,[259,17],&||{
 269 |             assert!(gpu.scope_owner.try_lock().is_ok(),"whole evaluation/export held scope ownership through CPU/cancellation checkpoint");
 270 |             checkpoints.fetch_add(1,Ordering::SeqCst);false
 271 |         }).unwrap();
 272 |         assert!(
 273 |             checkpoints.load(Ordering::SeqCst) >= 16,
 274 |             "multiple channel/tile checkpoints required"
 275 |         );
 276 |     }
```

### `src/asset/render.rs:1107–1163` — `fn two_1024_texture_sets_replace_without_losing_valid_scene(`

```text
1107 |     fn two_1024_texture_sets_replace_without_losing_valid_scene() {
1108 |         let gpu = GpuContext::headless().unwrap();
1109 |         let mesh=super::super::mesh::from_obj(b"v -1 -1 0\nv 1 -1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0.5 1\nusemtl A\nf 1/1 2/2 3/3\nusemtl B\nf 1/1 2/2 3/3\n","two material replacement").unwrap();
1110 |         let project = Arc::new(AssetProject::new(mesh, [1024, 1024]).unwrap());
1111 |         assert_eq!(project.texture_sets.len(), 2);
1112 |         let make_maps = |value: f32| {
1113 |             let shared = Arc::new(Pixels {
1114 |                 width: 1024,
1115 |                 height: 1024,
1116 |                 channels: 4,
1117 |                 bits: 8,
1118 |                 data: vec![value; 1024 * 1024 * 4],
1119 |             });
1120 |             Arc::new(
1121 |                 project
1122 |                     .texture_sets
1123 |                     .iter()
1124 |                     .map(|s| {
1125 |                         (
1126 |                             s.id,
1127 |                             Arc::new(EvaluatedSet {
1128 |                                 texture_set_id: s.id,
1129 |                                 resolution: [1024, 1024],
1130 |                                 maps: Channel::ALL
1131 |                                     .into_iter()
1132 |                                     .map(|c| (c, shared.clone()))
1133 |                                     .collect(),
1134 |                             }),
1135 |                         )
1136 |                     })
1137 |                     .collect::<MaterialMaps>(),
1138 |             )
1139 |         };
1140 |         let mut renderer = MeshRenderer::new(gpu, wgpu::TextureFormat::Rgba8Unorm).unwrap();
1141 |         renderer
1142 |             .set_scene(project.clone(), make_maps(0.25))
1143 |             .unwrap();
1144 |         renderer
1145 |             .set_scene(project.clone(), make_maps(0.75))
1146 |             .expect("normal two-set preview edit must replace the current scene");
1147 |         let accepted = renderer.scene.as_ref().unwrap().1.clone();
1148 |         assert!(
1149 |             renderer
1150 |                 .set_scene(project.clone(), Arc::new(BTreeMap::new()))
1151 |                 .is_err()
1152 |         );
1153 |         assert!(
1154 |             Arc::ptr_eq(&renderer.scene.as_ref().unwrap().1, &accepted),
1155 |             "invalid replacement preserves existing GPU scene"
1156 |         );
1157 |         renderer.set_scene(project.clone(), accepted).unwrap();
1158 |         assert!(
1159 |             renderer
1160 |                 .capture([32, 32], &ViewSettings::framed(&project.mesh))
1161 |                 .is_ok()
1162 |         );
1163 |     }
```

### `src/app/material_view.rs:813–843` — `fn rejected_gpu_upload_retains_pending_maps_for_recovery(`

```text
 813 |     fn rejected_gpu_upload_retains_pending_maps_for_recovery() {
 814 |         let gpu = crate::gpu::GpuContext::headless().unwrap();
 815 |         let mut renderer =
 816 |             MaterialRenderer::new(gpu.clone(), wgpu::TextureFormat::Rgba8Unorm).unwrap();
 817 |         let settings = PreviewSettings::default();
 818 |         let before = renderer.capture([32, 32], &settings).unwrap();
 819 |         renderer.colour(Arc::new(DisplayImage {
 820 |             size: [1, 1],
 821 |             rgba: vec![220, 30, 15, 255],
 822 |         }));
 823 |         let bad_uniform = gpu.device.create_buffer(&wgpu::BufferDescriptor {
 824 |             label: Some("safe rejected upload fixture"),
 825 |             size: 96,
 826 |             usage: wgpu::BufferUsages::COPY_SRC,
 827 |             mapped_at_creation: false,
 828 |         });
 829 |         let valid_uniform = std::mem::replace(&mut renderer.uniform, bad_uniform);
 830 |         assert!(
 831 |             renderer
 832 |                 .prepare(1., &settings)
 833 |                 .unwrap_err()
 834 |                 .contains("Material preview upload")
 835 |         );
 836 |         assert!(
 837 |             renderer.pending[0].is_some(),
 838 |             "rejected resource transaction must remain retryable"
 839 |         );
 840 |         renderer.uniform = valid_uniform;
 841 |         let after = renderer.capture([32, 32], &settings).unwrap();
 842 |         assert!(before.rgba != after.rgba);
 843 |     }
```
