use crate::{
    diagnostics::Report,
    document::{Document, Operation, SourceAsset},
    pixels::{MapKind, Pixels},
    reconstruction::{self as r, MaterialBundle, ReconstructionBranch, ReconstructionSettings},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::sync::Arc;

/// Soft budget for evictable images. Source, final, selected input/output and
/// Python boundaries are pinned independently of this budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CachePolicy {
    pub budget_bytes: usize,
    pub selected: Option<u64>,
}
impl Default for CachePolicy {
    fn default() -> Self {
        Self {
            budget_bytes: 1024 * 1024 * 1024,
            selected: None,
        }
    }
}

#[derive(Debug)]
pub struct Evaluation {
    pub source: Arc<Pixels>,
    pub stages: Vec<(u64, Arc<Pixels>)>,
    /// Dimensions for every layer, including stages evicted from `stages`.
    pub stage_metadata: Vec<(u64, [usize; 2])>,
    pub output: Arc<Pixels>,
    pub diagnostics: Vec<(u64, Report)>,
    pub material: Option<Arc<MaterialBundle>>,
    pub material_layer: Option<u64>,
    pub material_settings: Option<ReconstructionSettings>,
    pub reconstruction_issues: Vec<(u64, String)>,
}
impl Evaluation {
    pub fn stage(&self, id: u64) -> Option<Arc<Pixels>> {
        self.stages
            .iter()
            .find(|(stage, _)| *stage == id)
            .map(|(_, pixels)| pixels.clone())
    }
    pub fn retained_bytes(&self) -> usize {
        let mut images = vec![&self.source, &self.output];
        images.extend(self.stages.iter().map(|(_, pixels)| pixels));
        if let Some(bundle) = &self.material {
            images.extend(bundle_images(bundle));
        }
        unique_image_bytes(images)
    }
}

fn bundle_images(bundle: &MaterialBundle) -> Vec<&Arc<Pixels>> {
    let mut images = vec![
        &bundle.colour,
        &bundle.height,
        &bundle.normal,
        &bundle.lines,
        &bundle.ink,
        &bundle.repair_mask,
        &bundle.confidence,
    ];
    images.extend(bundle.feature_masks.values());
    images
}
fn unique_image_bytes<'a>(images: impl IntoIterator<Item = &'a Arc<Pixels>>) -> usize {
    let mut seen = std::collections::HashSet::new();
    images
        .into_iter()
        .filter(|p| seen.insert(Arc::as_ptr(p) as usize))
        .fold(0usize, |bytes, p| {
            bytes.saturating_add(p.data.capacity().saturating_mul(std::mem::size_of::<f32>()))
        })
}

#[derive(Default)]
pub struct Evaluator {
    asset: Option<Arc<SourceAsset>>,
    source: Option<Arc<Pixels>>,
    kind: Option<MapKind>,
    keys: Vec<String>,
    outputs: Vec<Option<Arc<Pixels>>>,
    stage_ids: Vec<u64>,
    python: Vec<bool>,
    document_key: Option<String>,
    reports: Vec<Option<Report>>,
    cuts: Vec<Vec<crate::cuts::CutStep>>,
    material_cache: Option<(Arc<ReconstructionBranch>, Arc<MaterialBundle>)>,
}
impl Evaluator {
    pub fn evaluate(
        &mut self,
        document: &Document,
        kind: MapKind,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Evaluation, String> {
        self.evaluate_impl(document, kind, cancel, None, None)
    }
    pub fn evaluate_interactive(
        &mut self,
        document: &Document,
        kind: MapKind,
        cancel: &dyn Fn() -> bool,
        policy: CachePolicy,
    ) -> Result<Evaluation, String> {
        self.evaluate_interactive_with_options(document, kind, cancel, policy, None)
    }
    /// Apply per-open-document execution options without changing authored
    /// Reconstruction bindings or portable project contents.
    pub fn evaluate_interactive_with_options(
        &mut self,
        document: &Document,
        kind: MapKind,
        cancel: &dyn Fn() -> bool,
        policy: CachePolicy,
        runtime_extensions: Option<&crate::document::Extensions>,
    ) -> Result<Evaluation, String> {
        let result = self.evaluate_impl(document, kind, cancel, Some(policy), runtime_extensions);
        // A transformed final material owns the maps it needs. Keeping the
        // untransformed decode here would retain evicted full-size stages behind
        // an otherwise sparse image cache (and outside its accounting).
        self.material_cache = None;
        result
    }
    pub fn clear_releasable(&mut self, policy: CachePolicy) {
        retain_outputs(
            &mut self.outputs,
            &self.stage_ids,
            &self.python,
            self.source.as_ref(),
            CachePolicy {
                budget_bytes: 0,
                ..policy
            },
        );
        self.material_cache = None;
    }
    fn evaluate_impl(
        &mut self,
        document: &Document,
        kind: MapKind,
        cancel: &dyn Fn() -> bool,
        policy: Option<CachePolicy>,
        runtime_extensions: Option<&crate::document::Extensions>,
    ) -> Result<Evaluation, String> {
        let extensions = runtime_extensions.unwrap_or(&document.extensions);
        let asset = document
            .source
            .as_ref()
            .ok_or("Import a source image to begin")?;
        if self.asset.as_ref() != Some(asset) || self.kind != Some(kind) {
            let bytes = STANDARD
                .decode(&asset.encoded_base64)
                .map_err(|e| e.to_string())?;
            if format!("{:x}", Sha256::digest(&bytes)) != asset.sha256 {
                return Err("Embedded source checksum does not match the project".into());
            }
            self.source = Some(Arc::new(Pixels::decode(&bytes)?));
            self.asset = Some(asset.clone());
            self.kind = Some(kind);
            self.keys.clear();
            self.outputs.clear();
            self.reports.clear();
            self.cuts.clear();
            self.material_cache = None;
            self.document_key = None;
        }
        let layer_keys = document
            .layers
            .iter()
            .map(|layer| layer_cache_key(layer, extensions))
            .collect::<Result<Vec<_>, _>>()?;
        // Cache identities avoid serializing the large accepted reconstruction maps.
        let document_key = serde_json::to_string(&(
            document.version,
            &document.name,
            document.next_id,
            document
                .material
                .maps
                .iter()
                .map(|(slot, asset)| (slot, &asset.sha256))
                .collect::<Vec<_>>(),
            &layer_keys,
        ))
        .map_err(|e| e.to_string())?;
        let unchanged = policy.is_some() && self.document_key.as_ref() == Some(&document_key);
        let source = self.source.as_ref().unwrap().clone();
        if let Some(policy) = policy {
            retain_outputs(
                &mut self.outputs,
                &self.stage_ids,
                &self.python,
                Some(&source),
                policy,
            );
        }
        let stage_ids: Vec<_> = document.layers.iter().map(|layer| layer.id).collect();
        let python: Vec<_> = document
            .layers
            .iter()
            .map(|layer| matches!(layer.operation, Operation::PythonEffect { .. }))
            .collect();
        let mut out = source.clone();
        let mut outputs = vec![];
        let mut stage_metadata = vec![];
        let mut diagnostics = vec![];
        let mut keys = vec![];
        let mut reports = vec![];
        let mut cache_valid = true;
        let mut material: Option<MaterialBundle> = None;
        let mut material_layer = None;
        let mut material_settings = None;
        let mut reconstruction_issues = vec![];
        let mut cuts = vec![];
        for (index, layer) in document.layers.iter().enumerate() {
            if cancel() {
                return Err("Superseded by a newer edit".into());
            }
            let key = layer_keys[index].clone();
            cache_valid = cache_valid
                && self.keys.get(index) == Some(&key)
                && (unchanged || !matches!(layer.operation, Operation::PythonEffect { .. }));
            let mut report = None;
            let mut cut_steps = vec![];
            if layer.enabled
                && let Operation::Reconstruction {
                    settings, state, ..
                } = &layer.operation
            {
                if kind != MapKind::Colour {
                    return Err("Reconstruction requires a colour stack; export its evaluated material for companion maps".into());
                }
                let restored = (|| -> Result<MaterialBundle, String> {
                    let branch = state
                        .as_ref()
                        .ok_or("Reconstruction is pending analysis and accepted material")?;
                    if &branch.settings != settings {
                        return Err(
                            "Reconstruction settings changed; regenerate its accepted material"
                                .into(),
                        );
                    }
                    if r::input_hash(&out) != branch.input_hash
                        || reconstruction_binding(document, layer.id, settings)?
                            != branch.stack_hash
                    {
                        return Err("Reconstruction input is stale; authored IDs are preserved until explicitly reanalyzed".into());
                    }
                    if let Some((cached_state, cached)) = &self.material_cache
                        && Arc::ptr_eq(branch, cached_state)
                    {
                        return Ok((**cached).clone());
                    }
                    let restored = Arc::new(r::stack::load(&out, branch, cancel)?);
                    self.material_cache = Some((branch.clone(), restored.clone()));
                    Ok((*restored).clone())
                })();
                match restored {
                    Ok(bundle) => {
                        out = bundle.colour.clone();
                        material = Some(bundle);
                        material_layer = Some(layer.id);
                        material_settings = Some(settings.clone());
                    }
                    Err(error) => {
                        r::cancelled(cancel)?;
                        reconstruction_issues.push((layer.id, error));
                        material = None;
                        material_layer = None;
                        material_settings = None;
                    }
                }
            } else if (cache_valid
                || unchanged && matches!(layer.operation, Operation::PythonEffect { .. }))
                && let Some(Some(cached)) = self.outputs.get(index)
            {
                out = cached.clone();
                report = self.reports[index].clone();
                cut_steps = self.cuts.get(index).cloned().unwrap_or_default();
            } else if layer.enabled {
                let result: Result<Arc<Pixels>, String> = (|| {
                    Ok(match &layer.operation {
                        Operation::Diagnose { expected_columns } => {
                            report = Some(crate::diagnostics::analyze(&out, *expected_columns)?);
                            out.clone()
                        }
                        Operation::Crop { rect } => Arc::new(out.crop(*rect)?),
                        Operation::Perspective { corners } => {
                            Arc::new(crate::alignment::perspective(&out, *corners, kind)?)
                        }
                        Operation::Grid { points } => {
                            Arc::new(crate::alignment::grid(&out, points, kind)?)
                        }
                        Operation::Cuts {
                            overlap,
                            axes,
                            emphasis,
                            feather,
                            mask,
                        } => {
                            if kind != MapKind::Colour {
                                return Err("Create a colour recipe and replay its resolved cuts onto companion maps".into());
                            }
                            let mask =
                                mask.as_ref().map(|asset| decode_asset(asset)).transpose()?;
                            let (pixels, steps) = crate::cuts::apply_protected(
                                &out,
                                *overlap,
                                *axes,
                                *emphasis,
                                *feather,
                                mask.as_ref(),
                            )?;
                            cut_steps = steps;
                            Arc::new(pixels)
                        }
                        Operation::PeriodicSmooth => {
                            if kind != MapKind::Colour {
                                return Err("Periodic colour correction cannot run on packed data or tangent normals".into());
                            }
                            Arc::new(crate::smooth::periodic(&out)?)
                        }
                        Operation::Stochastic {
                            seed,
                            scale,
                            sharpness,
                            restore_luminance,
                        } => Arc::new(crate::stochastic::synthesize(
                            &out,
                            *seed,
                            *scale,
                            *sharpness,
                            *restore_luminance,
                            kind,
                        )?),
                        Operation::PythonEffect {
                            plugin_id,
                            parameters,
                        } => {
                            if kind != MapKind::Colour {
                                return Err("Python effects must declare companion-map semantics before processing data or normal maps".into());
                            }
                            if !extensions.enabled.contains(plugin_id) {
                                return Err(format!(
                                    "Python extension '{plugin_id}' is not enabled. Enable trusted code explicitly in Extensions."
                                ));
                            }
                            let python = extensions
                                .python_executable
                                .as_ref()
                                .ok_or("Configure a Python executable in Extensions")?;
                            let root = extensions
                                .search_path
                                .as_ref()
                                .ok_or("Choose an extension directory")?;
                            let canonical =
                                std::fs::canonicalize(root).map_err(|e| e.to_string())?;
                            if extensions.trusted_root.as_deref()
                                != Some(canonical.to_string_lossy().as_ref())
                            {
                                return Err("Extension directory changed. Rescan and explicitly enable trusted code again.".into());
                            }
                            let plugins = crate::extensions::discover(std::path::Path::new(root))?;
                            let plugin = plugins
                                .iter()
                                .find(|p| &p.manifest.id == plugin_id)
                                .ok_or("Configured Python extension was not found")?;
                            Arc::new(crate::extensions::run(
                                std::path::Path::new(python),
                                plugin,
                                parameters,
                                &out,
                                std::time::Duration::from_secs(15),
                            )?)
                        }
                        Operation::Reconstruction { .. } => unreachable!(),
                    })
                })();
                out = result.map_err(|error| format!("{}: {error}", layer.name))?;
            }
            if layer.enabled
                && !matches!(layer.operation, Operation::Reconstruction { .. })
                && let Some(bundle) = &mut material
            {
                r::stack::transform(bundle, &layer.operation, out.clone(), &cut_steps, cancel)
                    .map_err(|error| format!("{}: {error}", layer.name))?;
            }
            if let Some(report) = &report {
                diagnostics.push((layer.id, report.clone()));
            }
            keys.push(key);
            reports.push(report);
            outputs.push(Some(out.clone()));
            stage_metadata.push((layer.id, [out.width, out.height]));
            if let Some(policy) = policy {
                retain_outputs(&mut outputs, &stage_ids, &python, Some(&source), policy);
            }
            cuts.push(cut_steps);
        }
        self.keys = keys;
        self.stage_ids = stage_ids;
        self.python = python;
        self.outputs = outputs.clone();
        self.document_key = Some(document_key);
        self.reports = reports;
        self.cuts = cuts;
        if !reconstruction_issues.is_empty() {
            material = None;
            material_layer = None;
            material_settings = None;
        }
        if let (Some(bundle), Some(settings)) = (&mut material, &material_settings) {
            r::stack::finish(bundle, settings, out.clone(), cancel)?;
        }
        Ok(Evaluation {
            source,
            stages: document
                .layers
                .iter()
                .zip(outputs)
                .filter_map(|(layer, output)| output.map(|output| (layer.id, output)))
                .collect(),
            stage_metadata,
            output: out,
            diagnostics,
            material: material.map(Arc::new),
            material_layer,
            material_settings,
            reconstruction_issues,
        })
    }
}

fn retain_outputs(
    outputs: &mut [Option<Arc<Pixels>>],
    ids: &[u64],
    python: &[bool],
    source: Option<&Arc<Pixels>>,
    policy: CachePolicy,
) {
    let selected = policy
        .selected
        .and_then(|id| ids.iter().position(|candidate| *candidate == id));
    let working_len = outputs.len();
    let pinned = |index: usize| {
        index + 1 == ids.len()
            // During evaluation this is the rolling input for the next layer.
            // It is already needed by `out` and must not consume cache budget.
            || index + 1 == working_len
            || python.get(index) == Some(&true)
            || selected == Some(index)
            || selected.is_some_and(|selected| selected > 0 && index + 1 == selected)
    };
    let mut seen = std::collections::HashSet::new();
    if let Some(source) = source {
        seen.insert(Arc::as_ptr(source) as usize);
    }
    for (index, image) in outputs.iter().enumerate() {
        if pinned(index)
            && let Some(image) = image
        {
            seen.insert(Arc::as_ptr(image) as usize);
        }
    }
    let mut remaining = policy.budget_bytes;
    // Prefer stages closest to the final image when the budget cannot retain all.
    for (index, image) in outputs.iter_mut().enumerate().rev() {
        if pinned(index) {
            continue;
        }
        if let Some(pixels) = image {
            let pointer = Arc::as_ptr(pixels) as usize;
            if seen.contains(&pointer) {
                continue;
            }
            let bytes = pixels
                .data
                .capacity()
                .saturating_mul(std::mem::size_of::<f32>());
            if bytes <= remaining {
                remaining -= bytes;
                seen.insert(pointer);
            } else {
                *image = None;
            }
        }
    }
}
pub fn evaluate(
    document: &Document,
    kind: MapKind,
    cancel: &dyn Fn() -> bool,
) -> Result<Evaluation, String> {
    Evaluator::default().evaluate(document, kind, cancel)
}

// Never serialize the portable state here: one layer may embed many full-size
// PNG maps. Immutable Arc identity invalidates the colour cache on state edits.
fn layer_cache_key(
    layer: &crate::document::Layer,
    extensions: &crate::document::Extensions,
) -> Result<String, String> {
    if let Operation::Reconstruction {
        settings,
        state,
        sources,
    } = &layer.operation
    {
        let sources: Vec<_> = sources
            .maps
            .iter()
            .map(|(slot, a)| (slot, &a.sha256))
            .collect();
        serde_json::to_string(&(
            layer.id,
            layer.enabled,
            settings,
            state.as_ref().map(|s| Arc::as_ptr(s) as usize),
            sources,
            extensions,
        ))
        .map_err(|e| e.to_string())
    } else {
        serde_json::to_string(&(layer, extensions)).map_err(|e| e.to_string())
    }
}

/// Fingerprint exactly the inputs of this Reconstruction node. Layers above it
/// and its own accepted maps are excluded, so accepting a result cannot self-cycle.
pub fn reconstruction_binding(
    document: &Document,
    layer_id: u64,
    settings: &ReconstructionSettings,
) -> Result<String, String> {
    let index = document
        .layers
        .iter()
        .position(|l| l.id == layer_id)
        .ok_or("Reconstruction layer was not found")?;
    let Operation::Reconstruction { sources, .. } = &document.layers[index].operation else {
        return Err("Requested layer is not Reconstruction".into());
    };
    let mut hash = Sha256::new();
    if let Some(source) = &document.source {
        hash.update(source.sha256.as_bytes());
    }
    for layer in &document.layers[..index] {
        hash.update(layer.id.to_le_bytes());
        hash.update([layer.enabled as u8]);
        match &layer.operation {
            Operation::Reconstruction { state, .. } => {
                let accepted = state
                    .as_ref()
                    .and_then(|s| s.bundle.as_ref())
                    .and_then(|b| b.maps.get("colour"))
                    .map(|a| &a.sha256);
                hash.update(
                    serde_json::to_vec(&(
                        "reconstruction",
                        state.as_ref().map(|b| &b.input_hash),
                        state.as_ref().map(|b| &b.repairs),
                        accepted,
                    ))
                    .map_err(|e| e.to_string())?,
                );
            }
            operation => {
                let mut operation = operation.clone();
                if let Operation::Cuts { mask, .. } = &mut operation {
                    if let Some(asset) = mask {
                        hash.update(asset.sha256.as_bytes());
                    }
                    *mask = None;
                }
                hash.update(serde_json::to_vec(&operation).map_err(|e| e.to_string())?);
            }
        }
    }
    hash.update(serde_json::to_vec(&document.extensions).map_err(|e| e.to_string())?);
    if settings.imported_geometry {
        for slot in [
            crate::preview::MapSlot::Height,
            crate::preview::MapSlot::Normal,
        ] {
            if let Some(asset) = sources.maps.get(&slot) {
                hash.update(asset.sha256.as_bytes());
            }
        }
    }
    Ok(format!("{:x}", hash.finalize()))
}
pub fn import_source(
    name: &str,
    path: Option<String>,
    bytes: &[u8],
) -> Result<Arc<SourceAsset>, String> {
    Pixels::decode(bytes)?;
    Ok(Arc::new(SourceAsset {
        name: name.into(),
        original_path: path,
        encoded_base64: STANDARD.encode(bytes),
        sha256: format!("{:x}", Sha256::digest(bytes)),
    }))
}
pub fn decode_asset(asset: &SourceAsset) -> Result<Pixels, String> {
    let bytes = STANDARD
        .decode(&asset.encoded_base64)
        .map_err(|e| e.to_string())?;
    if format!("{:x}", Sha256::digest(&bytes)) != asset.sha256 {
        return Err("Embedded image checksum mismatch".into());
    }
    Pixels::decode(&bytes)
}
