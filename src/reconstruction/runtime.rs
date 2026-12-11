//! One coalescing native worker; no subprocesses, network, or model runtime.
use super::*;
use serde::Serialize;
use std::sync::{
    Condvar, Mutex,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Receiver},
};

#[derive(Clone, Debug, Serialize)]
pub struct ReconstructionStatus {
    pub id: u64,
    pub state: String,
    pub stage: String,
    pub operation: String,
    pub source_revision: u64,
    pub error: Option<String>,
    pub elapsed_ms: u64,
}
impl Default for ReconstructionStatus {
    fn default() -> Self {
        Self {
            id: 0,
            state: "idle".into(),
            stage: String::new(),
            operation: "idle".into(),
            source_revision: 0,
            error: None,
            elapsed_ms: 0,
        }
    }
}
enum Work {
    Analyze(
        ReconstructionSettings,
        String,
        Option<Arc<SourceAsset>>,
        Option<Arc<SourceAsset>>,
    ),
    Generate(
        ReconstructionBranch,
        Option<Arc<SourceAsset>>,
        Option<Arc<SourceAsset>>,
    ),
    Edit(
        ReconstructionBranch,
        serde_json::Value,
        Option<Arc<SourceAsset>>,
        Option<Arc<SourceAsset>>,
    ),
    Restore(ReconstructionBranch),
}
struct Request {
    id: u64,
    revision: u64,
    source: Arc<Pixels>,
    work: Work,
}
#[derive(Default)]
struct Pending {
    request: Option<Request>,
    shutdown: bool,
}
pub struct ReconstructionResult {
    pub id: u64,
    pub source_revision: u64,
    pub preview: bool,
    pub result: Result<(ReconstructionBranch, Arc<MaterialBundle>), String>,
}
pub struct ReconstructionWorker {
    pending: Arc<(Mutex<Pending>, Condvar)>,
    generation: Arc<AtomicU64>,
    status: Arc<Mutex<ReconstructionStatus>>,
    rx: Receiver<ReconstructionResult>,
    handle: Option<std::thread::JoinHandle<()>>,
}
impl Default for ReconstructionWorker {
    fn default() -> Self {
        Self::new()
    }
}
impl ReconstructionWorker {
    pub fn new() -> Self {
        let pending: Arc<(Mutex<Pending>, Condvar)> =
            Arc::new((Mutex::new(Pending::default()), Condvar::new()));
        let generation = Arc::new(AtomicU64::new(0));
        let status = Arc::new(Mutex::new(ReconstructionStatus::default()));
        let (tx, rx) = mpsc::channel();
        let p = pending.clone();
        let g = generation.clone();
        let s = status.clone();
        let handle = std::thread::spawn(move || {
            loop {
                let request = {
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
                let id = request.id;
                let revision = request.revision;
                let start = std::time::Instant::now();
                let cancel = || g.load(Ordering::Acquire) != id;
                let stage = |name: &str| {
                    let mut status = s.lock().unwrap();
                    if status.id == id {
                        status.stage = name.into();
                        status.elapsed_ms = start.elapsed().as_millis() as u64;
                    }
                };
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                    || -> Result<_, String> {
                        cancelled(&cancel)?;
                        if let Work::Restore(branch) = &request.work {
                            stage("Restoring accepted material maps");
                            let bundle = stack::load(&request.source, branch, &cancel)?;
                            return Ok((branch.clone(), Arc::new(bundle)));
                        }
                        let draft = matches!(&request.work, Work::Generate(..) | Work::Edit(..));
                        let (mut branch, h_asset, n_asset) = match request.work {
                            Work::Analyze(mut settings, stack_hash, h, n) => {
                                stage("Finding edges and pattern regions");
                                let graph = analysis::analyze(
                                    &request.source,
                                    &settings.analysis,
                                    &cancel,
                                )?;
                                if settings.modifier == RegionModifier::default() {
                                    match graph.family {
                                        MaterialFamily::Roof => {
                                            settings.modifier.profile = ShapeProfile::Roof
                                        }
                                        MaterialFamily::Weave => {
                                            settings.modifier.profile = ShapeProfile::Weave
                                        }
                                        MaterialFamily::Wood => {
                                            settings.modifier.profile = ShapeProfile::Cylindrical
                                        }
                                        MaterialFamily::Continuous => {
                                            settings.modifier.profile = ShapeProfile::Flat;
                                            settings.modifier.amplitude = 0.;
                                        }
                                        _ => {}
                                    }
                                }
                                cancelled(&cancel)?;
                                let input = crate::engine::import_source(
                                    "Reconstruction input",
                                    None,
                                    &request.source.png()?,
                                )?;
                                (
                                    ReconstructionBranch {
                                        enabled: true,
                                        input_hash: input_hash(&request.source),
                                        stack_hash,
                                        input,
                                        graph: Arc::new(graph),
                                        settings,
                                        repairs: vec![],
                                        bundle: None,
                                    },
                                    h,
                                    n,
                                )
                            }
                            Work::Generate(branch, h, n) => (branch, h, n),
                            Work::Edit(mut branch, action, h, n) => {
                                stage("Applying region edit");
                                branch.graph = Arc::new(graph::edit_repaired(
                                    &branch.graph,
                                    &branch.repairs,
                                    &action,
                                    &cancel,
                                )?);
                                branch.bundle = None;
                                (branch, h, n)
                            }
                            Work::Restore(_) => unreachable!(),
                        };
                        if branch.input_hash != input_hash(&request.source) {
                            return Err(
                                "The reconstruction input changed; analyze a new candidate".into(),
                            );
                        }
                        stage("Constructing height, normals and geometry lines");
                        // Imported maps are carried separately in the request and decoded on this worker.
                        let h = h_asset
                            .as_ref()
                            .map(|a| crate::engine::decode_asset(a))
                            .transpose()?;
                        let n = n_asset
                            .as_ref()
                            .map(|a| crate::engine::decode_asset(a))
                            .transpose()?;
                        if draft && request.source.width.max(request.source.height) > 1024 {
                            stage("Building a 1024-pixel draft preview");
                            if let Some(preview) = draft_bundle(
                                &request.source,
                                &branch,
                                h.as_ref(),
                                n.as_ref(),
                                &cancel,
                            )? {
                                cancelled(&cancel)?;
                                let _ = tx.send(ReconstructionResult {
                                    id,
                                    source_revision: revision,
                                    preview: true,
                                    result: Ok((branch.clone(), Arc::new(preview))),
                                });
                                stage("Full-resolution refinement; draft is not exportable");
                            }
                        }
                        let bundle = relief::generate(
                            &request.source,
                            &branch.graph,
                            &branch.settings,
                            &branch.repairs,
                            h.as_ref(),
                            n.as_ref(),
                            &cancel,
                        )?;
                        cancelled(&cancel)?;
                        stage("Encoding portable material maps");
                        branch.bundle = Some(Arc::new(export::store_cancellable(
                            &bundle,
                            &settings_hash(&branch),
                            &cancel,
                        )?));
                        cancelled(&cancel)?;
                        Ok((branch, Arc::new(bundle)))
                    },
                ))
                .unwrap_or_else(|_| {
                    Err(
                        "Native reconstruction worker failed; the previous material is preserved"
                            .into(),
                    )
                });
                if !cancel() {
                    let mut state = s.lock().unwrap();
                    if state.id == id {
                        state.state = if result.is_ok() { "complete" } else { "error" }.into();
                        state.error = result.as_ref().err().cloned();
                        state.elapsed_ms = start.elapsed().as_millis() as u64;
                    }
                    drop(state);
                    if tx
                        .send(ReconstructionResult {
                            id,
                            source_revision: revision,
                            preview: false,
                            result,
                        })
                        .is_err()
                    {
                        return;
                    }
                }
            }
        });
        Self {
            pending,
            generation,
            status,
            rx,
            handle: Some(handle),
        }
    }
    fn submit(&self, source: Arc<Pixels>, work: Work, revision: u64) -> Result<u64, String> {
        let id = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let operation = match &work {
            Work::Analyze(..) => "analyze",
            Work::Generate(..) => "generate",
            Work::Edit(..) => "edit",
            Work::Restore(..) => "restore",
        }
        .to_string();
        *self.status.lock().map_err(|e| e.to_string())? = ReconstructionStatus {
            id,
            state: "running".into(),
            stage: "Queued".into(),
            operation,
            source_revision: revision,
            error: None,
            elapsed_ms: 0,
        };
        let (lock, wake) = &*self.pending;
        lock.lock().map_err(|e| e.to_string())?.request = Some(Request {
            id,
            revision,
            source,
            work,
        });
        wake.notify_one();
        Ok(id)
    }
    pub fn analyze(
        &self,
        source: Arc<Pixels>,
        settings: ReconstructionSettings,
        revision: u64,
        stack_hash: String,
    ) -> Result<u64, String> {
        self.analyze_with_maps(source, settings, revision, stack_hash, None, None)
    }
    pub fn analyze_with_maps(
        &self,
        source: Arc<Pixels>,
        settings: ReconstructionSettings,
        revision: u64,
        stack_hash: String,
        height: Option<Arc<SourceAsset>>,
        normal: Option<Arc<SourceAsset>>,
    ) -> Result<u64, String> {
        validate_settings(&settings)?;
        self.submit(
            source,
            Work::Analyze(settings, stack_hash, height, normal),
            revision,
        )
    }
    pub fn generate(
        &self,
        source: Arc<Pixels>,
        branch: ReconstructionBranch,
        revision: u64,
        height: Option<Arc<SourceAsset>>,
        normal: Option<Arc<SourceAsset>>,
    ) -> Result<u64, String> {
        validate_settings(&branch.settings)?;
        self.submit(source, Work::Generate(branch, height, normal), revision)
    }
    pub fn edit(
        &self,
        source: Arc<Pixels>,
        branch: ReconstructionBranch,
        action: serde_json::Value,
        revision: u64,
        height: Option<Arc<SourceAsset>>,
        normal: Option<Arc<SourceAsset>>,
    ) -> Result<u64, String> {
        validate_settings(&branch.settings)?;
        self.submit(source, Work::Edit(branch, action, height, normal), revision)
    }
    pub fn restore(
        &self,
        source: Arc<Pixels>,
        branch: ReconstructionBranch,
        revision: u64,
    ) -> Result<u64, String> {
        validate_settings(&branch.settings)?;
        if branch.bundle.is_none() {
            return Err("No accepted material to restore".into());
        }
        self.submit(source, Work::Restore(branch), revision)
    }
    pub fn status(&self) -> ReconstructionStatus {
        self.status.lock().unwrap().clone()
    }
    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        let (lock, _) = &*self.pending;
        lock.lock().unwrap().request = None;
        let mut s = self.status.lock().unwrap();
        s.state = "cancelled".into();
        s.stage = "Cancelled; previous material preserved".into();
    }
    pub fn poll(&self) -> Option<ReconstructionResult> {
        let mut out = None;
        while let Ok(r) = self.rx.try_recv() {
            if r.id == self.generation.load(Ordering::Acquire) {
                out = Some(r);
            }
        }
        out
    }
}
impl Drop for ReconstructionWorker {
    fn drop(&mut self) {
        self.cancel();
        let (lock, wake) = &*self.pending;
        lock.lock().unwrap().shutdown = true;
        wake.notify_one();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

struct PreviewRequest {
    id: u64,
    source: Arc<Pixels>,
    branch: Arc<ReconstructionBranch>,
    settings: ReconstructionSettings,
    height: Option<Arc<SourceAsset>>,
    normal: Option<Arc<SourceAsset>>,
}
#[derive(Default)]
struct PreviewPending {
    request: Option<PreviewRequest>,
    shutdown: bool,
}
pub struct SurfacePreviewResult {
    pub id: u64,
    pub result: Result<(Arc<ReconstructionBranch>, Arc<MaterialBundle>), String>,
}

/// Independent, coalescing CPU worker. It cannot cancel accepted material jobs,
/// does not encode PNGs, and only returns a bounded, non-exportable draft.
pub struct SurfacePreviewWorker {
    pending: Arc<(Mutex<PreviewPending>, Condvar)>,
    generation: Arc<AtomicU64>,
    rx: Receiver<SurfacePreviewResult>,
    handle: Option<std::thread::JoinHandle<()>>,
}
impl Default for SurfacePreviewWorker {
    fn default() -> Self {
        let pending = Arc::new((Mutex::new(PreviewPending::default()), Condvar::new()));
        let generation = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::channel();
        let p = pending.clone();
        let g = generation.clone();
        let handle = std::thread::spawn(move || {
            loop {
                let request = {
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
                let cancel = || g.load(Ordering::Acquire) != request.id;
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    cancelled(&cancel)?;
                    let mut branch = (*request.branch).clone();
                    if branch.input_hash != input_hash(&request.source) {
                        return Err("The reconstruction input changed; find pieces again".into());
                    }
                    branch.settings = request.settings;
                    branch.bundle = None;
                    let h = request
                        .height
                        .as_ref()
                        .map(|a| crate::engine::decode_asset(a))
                        .transpose()?;
                    let n = request
                        .normal
                        .as_ref()
                        .map(|a| crate::engine::decode_asset(a))
                        .transpose()?;
                    let (branch, bundle) = bounded_surface_preview(
                        &request.source,
                        &branch,
                        h.as_ref(),
                        n.as_ref(),
                        &cancel,
                    )?;
                    cancelled(&cancel)?;
                    Ok((Arc::new(branch), Arc::new(bundle)))
                }))
                .unwrap_or_else(|_| Err("Native surface preview worker failed".into()));
                if !cancel()
                    && tx
                        .send(SurfacePreviewResult {
                            id: request.id,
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
}
impl SurfacePreviewWorker {
    pub fn submit(
        &self,
        source: Arc<Pixels>,
        branch: Arc<ReconstructionBranch>,
        settings: ReconstructionSettings,
        height: Option<Arc<SourceAsset>>,
        normal: Option<Arc<SourceAsset>>,
    ) -> Result<u64, String> {
        validate_settings(&settings)?;
        let id = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let (lock, wake) = &*self.pending;
        lock.lock().map_err(|e| e.to_string())?.request = Some(PreviewRequest {
            id,
            source,
            branch,
            settings,
            height,
            normal,
        });
        wake.notify_one();
        Ok(id)
    }
    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.pending.0.lock().unwrap().request = None;
    }
    pub fn poll(&self) -> Option<SurfacePreviewResult> {
        let mut latest = None;
        while let Ok(result) = self.rx.try_recv() {
            if result.id == self.generation.load(Ordering::Acquire) {
                latest = Some(result);
            }
        }
        latest
    }
}
impl Drop for SurfacePreviewWorker {
    fn drop(&mut self) {
        self.cancel();
        self.pending.0.lock().unwrap().shutdown = true;
        self.pending.1.notify_one();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn draft_bundle(
    source: &Pixels,
    branch: &ReconstructionBranch,
    height: Option<&Pixels>,
    normal: Option<&Pixels>,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<MaterialBundle>, String> {
    match bounded_surface_preview(source, branch, height, normal, cancel) {
        Ok((_, bundle)) => Ok(Some(bundle)),
        Err(_) => {
            cancelled(cancel)?;
            Ok(None)
        }
    }
}

/// Native draft pipeline. Called only by workers; never persists generated maps.
fn bounded_surface_preview(
    source: &Pixels,
    branch: &ReconstructionBranch,
    height: Option<&Pixels>,
    normal: Option<&Pixels>,
    cancel: &dyn Fn() -> bool,
) -> Result<(ReconstructionBranch, MaterialBundle), String> {
    let scale = (1024. / source.width.max(source.height) as f32).min(1.);
    let w = (source.width as f32 * scale).round() as usize;
    let h = (source.height as f32 * scale).round() as usize;
    if w < 8 || h < 8 {
        return Err("Preview requires an input of at least 8 pixels on each side".into());
    }
    let resize = |p: &Pixels| -> Result<Pixels, String> {
        let mut out = Vec::with_capacity(w * h * p.channels);
        for y in 0..h {
            cancelled(cancel)?;
            for x in 0..w {
                out.extend_from_slice(p.pixel(x * p.width / w, y * p.height / h));
            }
        }
        Pixels::new(w, h, p.channels, out)
    };
    let image = resize(source)?;
    let mut g = (*branch.graph).clone();
    let mut labels = Vec::with_capacity(w * h);
    let mut confidence = Vec::with_capacity(w * h);
    for y in 0..h {
        cancelled(cancel)?;
        for x in 0..w {
            let i = (y * g.height / h) * g.width + x * g.width / w;
            labels.push(g.labels[i]);
            confidence.push(g.confidence[i]);
        }
    }
    let ids: std::collections::BTreeSet<u32> = labels.iter().copied().collect();
    g.width = w;
    g.height = h;
    g.labels = Arc::new(labels);
    g.confidence = Arc::new(confidence);
    g.regions.retain(|r| ids.contains(&r.id));
    g.overlaps
        .retain(|o| ids.contains(&o.upper) && ids.contains(&o.lower));
    let rect = |r: [u32; 4]| -> Option<[u32; 4]> {
        let a = [
            (r[0] as f32 * scale).floor() as u32,
            (r[1] as f32 * scale).floor() as u32,
            ((r[2] as f32 * scale).ceil() as u32).min(w as u32),
            ((r[3] as f32 * scale).ceil() as u32).min(h as u32),
        ];
        if a[0] < a[2] && a[1] < a[3] {
            Some(a)
        } else {
            None
        }
    };
    g.overlaps.retain_mut(|o| {
        if let Some(r) = rect(o.rect) {
            o.rect = r;
            true
        } else {
            false
        }
    });
    let modifier = |m: &mut RegionModifier| {
        m.bevel *= scale;
        m.groove_width *= scale;
    };
    for r in &mut g.regions {
        if let Some(m) = &mut r.modifier {
            modifier(m);
        }
    }
    for r in &mut g.groups {
        if let Some(m) = &mut r.modifier {
            modifier(m);
        }
    }
    graph::rebuild(&mut g)?;
    let mut settings = branch.settings.clone();
    if let Some(surface) = &mut settings.surface {
        // Categorical nearest sampling can remove a tiny representative. A
        // draft chooses another visible piece; accepted settings stay intact.
        surface.representative_id = surface.representative_id.filter(|id| ids.contains(id));
    }
    modifier(&mut settings.modifier);
    settings.lines.width *= scale;
    let repairs: Vec<Repair> = branch
        .repairs
        .iter()
        .filter_map(|r| {
            Some(Repair {
                rect: rect(r.rect)?,
                offset: [
                    (r.offset[0] as f32 * scale).round() as i32,
                    (r.offset[1] as f32 * scale).round() as i32,
                ],
                region: r.region.filter(|id| ids.contains(id)),
            })
        })
        .collect();
    let height = height.map(resize).transpose()?;
    let normal = normal.map(resize).transpose()?;
    let bundle = relief::generate(
        &image,
        &g,
        &settings,
        &repairs,
        height.as_ref(),
        normal.as_ref(),
        cancel,
    )?;
    let mut preview = branch.clone();
    preview.graph = Arc::new(g);
    preview.settings = settings;
    preview.repairs = repairs;
    preview.bundle = None;
    Ok((preview, bundle))
}

#[cfg(test)]
mod surface_tests {
    use super::*;

    #[test]
    fn surface_draft_refits_when_categorical_sampling_removes_representative() {
        let (w, h) = (2048, 64);
        let source = Pixels::new(w, h, 3, vec![0.5; w * h * 3]).unwrap();
        let mut labels = vec![2; w * h];
        for y in 10..50 {
            labels[y * w + 1] = 1;
        }
        let mut graph = PatternGraph {
            width: w,
            height: h,
            family: MaterialFamily::Roof,
            periodic: false,
            labels: Arc::new(labels),
            confidence: Arc::new(vec![1.; w * h]),
            regions: vec![],
            groups: vec![],
            adjacency: vec![],
            overlaps: vec![],
            next_id: 3,
            evidence: AnalysisEvidence {
                orientation: std::f32::consts::FRAC_PI_2,
                confidence: 1.,
                ..Default::default()
            },
        };
        graph::rebuild(&mut graph).unwrap();
        let settings = ReconstructionSettings {
            surface: Some(surface::SurfaceSettings {
                representative_id: Some(1),
                prototype: Some(surface::SurfacePrototype {
                    edge_width: 0.,
                    ..Default::default()
                }),
            }),
            ..Default::default()
        };
        let branch = ReconstructionBranch {
            enabled: true,
            input_hash: input_hash(&source),
            stack_hash: "draft".into(),
            input: crate::engine::import_source("draft", None, &source.png().unwrap()).unwrap(),
            graph: Arc::new(graph),
            settings,
            repairs: vec![],
            bundle: None,
        };
        let draft = draft_bundle(&source, &branch, None, None, &|| false)
            .unwrap()
            .expect("a vanished representative must not suppress the bounded surface draft");
        assert_eq!((draft.height.width, draft.height.height), (1024, 32));
        assert_eq!(draft.metrics.surface.as_ref().unwrap().representative_id, 2);
        assert_eq!(branch.settings.surface.unwrap().representative_id, Some(1));
        // The constant thickness is proportional to piece width. Its physical
        // height stays invariant when the chart is regenerated at half size.
        let (offset, range) = super::super::export::height_encoding(&draft);
        assert!(
            ((draft.height.data[16 * 1024 + 512] * range + offset) * branch.settings.relief_scale
                - 0.02)
                .abs()
                < 0.0001
        );
    }
}
