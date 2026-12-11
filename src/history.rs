use crate::document::Document;
use std::sync::Arc;
#[derive(Clone)]
pub struct History {
    generation: u64,
    undo: Arc<Vec<Arc<Document>>>,
    redo: Arc<Vec<Arc<Document>>>,
    max_steps: usize,
    budget_bytes: usize,
}
impl Default for History {
    fn default() -> Self {
        Self {
            generation: 0,
            undo: Arc::default(),
            redo: Arc::default(),
            max_steps: 100,
            budget_bytes: 256 * 1024 * 1024,
        }
    }
}
impl History {
    pub fn configure(&mut self, max_steps: usize, budget_bytes: usize) {
        if self.max_steps != max_steps || self.budget_bytes != budget_bytes {
            self.advance_generation();
        }
        self.max_steps = max_steps;
        self.budget_bytes = budget_bytes;
        self.enforce();
    }
    fn advance_generation(&mut self) {
        // Saturation permanently prevents prepared publication on this instance.
        self.generation = self.generation.saturating_add(1);
    }
    pub(crate) fn preparation_snapshot(&self) -> Result<(u64, Self), String> {
        if self.generation == u64::MAX {
            return Err("History generation limit reached".into());
        }
        Ok((self.generation, self.clone()))
    }
    pub(crate) fn preparation_matches(&self, expected: u64) -> bool {
        self.generation != u64::MAX && self.generation == expected
    }
    pub(crate) fn replace_prepared(
        &mut self,
        expected: u64,
        prepared: Self,
    ) -> Result<Self, String> {
        if !self.preparation_matches(expected) {
            return Err("History changed during stroke preparation".into());
        }
        Ok(std::mem::replace(self, prepared))
    }
    pub fn retained_bytes(&self) -> usize {
        reconstruction_bytes(
            self.undo.iter().chain(self.redo.iter()).map(Arc::as_ref),
            None,
            &|| false,
        )
        .expect("Existing history indexing exceeds addressable memory")
    }
    pub fn counts(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }
    pub(crate) fn redo_restores_asset(&self) -> bool {
        self.redo
            .last()
            .is_some_and(|document| document.asset.is_some())
    }
    fn enforce(&mut self) {
        while self.undo.len() + self.redo.len() > 1
            && (self.undo.len() + self.redo.len() > self.max_steps
                || self.retained_bytes() > self.budget_bytes)
        {
            // Index zero is farthest from the present in both directions. Keep
            // the nearest undo when only one state can survive the soft budget.
            if self.undo.len() > self.redo.len() {
                Arc::make_mut(&mut self.undo).remove(0);
            } else {
                Arc::make_mut(&mut self.redo).remove(0);
            }
        }
    }
    pub fn record(&mut self, previous: Document) {
        self.advance_generation();
        let previous = authored(previous);
        if self.undo.last().map(Arc::as_ref) != Some(&previous) {
            Arc::make_mut(&mut self.undo).push(Arc::new(previous));
        }
        self.redo = Arc::default();
        self.enforce();
    }
    pub(crate) fn record_prepared(
        &mut self,
        previous: Document,
        cancel: &dyn Fn() -> bool,
        control: &mut crate::asset::stabilization::control::WorkControl,
    ) -> Result<(), String> {
        // Snapshots share both pointer arrays and immutable documents. Admit the
        // pointer-array copy/growth and one new Arc header before mutation.
        // Existing asset payloads stay shared even if Undo runs during a worker.
        let pointer_bytes = self
            .undo
            .len()
            .max(4)
            .saturating_mul(3 * std::mem::size_of::<Arc<Document>>());
        let headers = std::mem::size_of::<Document>()
            + 2 * std::mem::size_of::<Vec<Arc<Document>>>()
            + 6 * std::mem::size_of::<usize>();
        let mut capacity = control
            .scratch
            .reserve(pointer_bytes.saturating_add(headers))?;
        if cancel() {
            return Err("Stroke preparation cancelled".into());
        }
        let previous = authored(previous);
        let same = self
            .undo
            .last()
            .map(|last| last.same_authored_cancellable(&previous, cancel))
            .transpose()?
            .unwrap_or(false);
        self.advance_generation();
        if !same {
            Arc::make_mut(&mut self.undo).push(Arc::new(previous))
        }
        self.redo = Arc::default();
        while self.undo.len() + self.redo.len() > 1
            && (self.undo.len() + self.redo.len() > self.max_steps
                || reconstruction_bytes(
                    self.undo.iter().chain(self.redo.iter()).map(Arc::as_ref),
                    Some(&control.scratch),
                    cancel,
                )? > self.budget_bytes)
        {
            if cancel() {
                return Err("Stroke preparation cancelled".into());
            }
            if self.undo.len() > self.redo.len() {
                Arc::make_mut(&mut self.undo).remove(0);
            } else {
                Arc::make_mut(&mut self.redo).remove(0);
            }
        }
        let retained = std::mem::size_of::<Vec<Arc<Document>>>()
            + 2 * std::mem::size_of::<usize>()
            + if same {
                0
            } else {
                self.undo
                    .capacity()
                    .saturating_mul(std::mem::size_of::<Arc<Document>>())
                    + std::mem::size_of::<Vec<Arc<Document>>>()
                    + std::mem::size_of::<Document>()
                    + 4 * std::mem::size_of::<usize>()
            };
        capacity.resize(retained)?;
        control.retain(capacity);
        Ok(())
    }
    pub fn undo(&mut self, current: &mut Document) -> bool {
        if let Some(previous) = Arc::make_mut(&mut self.undo).pop() {
            self.advance_generation();
            Arc::make_mut(&mut self.redo).push(Arc::new(authored(std::mem::replace(
                current,
                Arc::unwrap_or_clone(previous),
            ))));
            self.enforce();
            true
        } else {
            false
        }
    }
    pub fn redo(&mut self, current: &mut Document) -> bool {
        if let Some(next) = Arc::make_mut(&mut self.redo).pop() {
            self.advance_generation();
            Arc::make_mut(&mut self.undo).push(Arc::new(authored(std::mem::replace(
                current,
                Arc::unwrap_or_clone(next),
            ))));
            self.enforce();
            true
        } else {
            false
        }
    }
}

fn authored(mut document: Document) -> Document {
    // The compatibility mirror must point at the same stripped branch, rather
    // than retain another PNG cache outside the authoritative stack.
    let alias = document
        .layers
        .iter()
        .filter(|layer| {
            matches!(
                layer.operation,
                crate::document::Operation::Reconstruction { .. }
            )
        })
        .map(|layer| layer.id)
        .find(|id| {
            document
                .reconstruction
                .as_ref()
                .zip(document.reconstruction_state(*id))
                .is_some_and(|(a, b)| std::sync::Arc::ptr_eq(a, b))
        });
    for layer in &mut document.layers {
        if let crate::document::Operation::Reconstruction {
            state: Some(branch),
            ..
        } = &mut layer.operation
            && branch.bundle.is_some()
        {
            std::sync::Arc::make_mut(branch).bundle = None;
        }
    }
    if document.layers.iter().any(|layer| {
        matches!(
            layer.operation,
            crate::document::Operation::Reconstruction { .. }
        )
    }) {
        document.sync_reconstruction_alias(alias);
    }
    if let Some(branch) = &mut document.reconstruction
        && branch.bundle.is_some()
    {
        std::sync::Arc::make_mut(branch).bundle = None;
    }
    document
}
fn reconstruction_bytes<'a>(
    documents: impl IntoIterator<Item = &'a Document>,
    budget: Option<&crate::asset::stabilization::control::ScratchBudget>,
    cancel: &dyn Fn() -> bool,
) -> Result<usize, String> {
    let mut seen = crate::asset::stabilization::control::ScratchSet::new(budget)?;
    let mut bytes = 0usize;
    for document in documents {
        if cancel() {
            return Err("History preparation cancelled".into());
        }
        if let Some(asset) = &document.asset {
            if seen.insert(std::sync::Arc::as_ptr(&asset.mesh) as usize)? {
                bytes = bytes.saturating_add(
                    asset.mesh.vertices.len() * std::mem::size_of::<crate::asset::mesh::Vertex>(),
                );
                bytes = bytes.saturating_add(
                    asset.mesh.triangles.len()
                        * std::mem::size_of::<crate::asset::mesh::Triangle>(),
                );
                if let Some(topology) = &asset.mesh.source_topology
                    && seen.insert(std::sync::Arc::as_ptr(topology) as usize)?
                {
                    bytes = bytes.saturating_add(topology.heap_bytes());
                }
            }
            for resource in asset.resources.values() {
                if cancel() {
                    return Err("History preparation cancelled".into());
                }
                if seen.insert(std::sync::Arc::as_ptr(&resource.bytes) as usize)? {
                    bytes = bytes.saturating_add(resource.bytes.len());
                }
            }
            if seen.insert(std::sync::Arc::as_ptr(asset) as usize)? {
                bytes = bytes.saturating_add(std::mem::size_of::<crate::asset::AssetProject>());
                bytes = bytes
                    .saturating_add(crate::asset::resources::source_heap_bytes(asset, cancel)?);
                for set in &asset.texture_sets {
                    bytes = bytes.saturating_add(
                        set.layers.len() * std::mem::size_of::<crate::asset::MaterialLayer>(),
                    );
                    for layer in &set.layers {
                        bytes = bytes.saturating_add(
                            crate::asset::stabilization::control::json::tree_storage::<
                                crate::asset::Channel,
                                crate::asset::ChannelMixing,
                            >(layer.channel_mixing.len()),
                        );
                        for effects in [&layer.effects, &layer.mask.effects] {
                            bytes = bytes.saturating_add(
                                effects.capacity()
                                    * std::mem::size_of::<crate::asset::effects::LayerEffect>(),
                            );
                            for effect in effects {
                                bytes = bytes.saturating_add(effect.heap_bytes());
                            }
                        }
                        bytes = bytes.saturating_add(stroke_bytes(&layer.mask.strokes));
                        if let crate::asset::MaterialOperation::MeshMaps(source) = &layer.operation
                        {
                            bytes = bytes.saturating_add(source.heap_bytes());
                        }
                        if let crate::asset::MaterialOperation::Paint { strokes, base } = &layer.operation
                        {
                            bytes = bytes.saturating_add(stroke_bytes(strokes));
                            if let Some(base) = base {
                                bytes = bytes.saturating_add(base.heap_bytes());
                            }
                        }
                    }
                }
                for selection in &asset.selections {
                    bytes = bytes.saturating_add(selection.triangles.len() * 4);
                }
            }
        }
        let has_nodes = document.layers.iter().any(|layer| {
            matches!(
                layer.operation,
                crate::document::Operation::Reconstruction { .. }
            )
        });
        let branches = document
            .layers
            .iter()
            .filter_map(|layer| match &layer.operation {
                crate::document::Operation::Reconstruction { state, .. } => state.as_ref(),
                _ => None,
            })
            .chain(document.reconstruction.iter().filter(|_| !has_nodes));
        for branch in branches {
            if seen.insert(std::sync::Arc::as_ptr(&branch.graph.labels) as usize)? {
                bytes = bytes.saturating_add(branch.graph.labels.len() * 4);
            }
            if seen.insert(std::sync::Arc::as_ptr(&branch.graph.confidence) as usize)? {
                bytes = bytes.saturating_add(branch.graph.confidence.len() * 4);
            }
            if seen.insert(std::sync::Arc::as_ptr(&branch.input) as usize)? {
                bytes = bytes.saturating_add(branch.input.encoded_base64.len());
            }
        }
    }
    Ok(bytes)
}

pub(crate) fn stroke_bytes(strokes: &[crate::asset::Stroke]) -> usize {
    let mut bytes = std::mem::size_of_val(strokes);
    for stroke in strokes {
        bytes = bytes.saturating_add(
            stroke
                .protection
                .as_ref()
                .map_or(0, crate::asset::protection::StrokeProtection::heap_bytes),
        );
        bytes = bytes.saturating_add(crate::asset::sampling::heap_bytes(stroke));
        bytes = bytes.saturating_add(stroke.brush.procedural_alpha.as_ref().map_or(0, |g| {
            g.nodes.capacity() * std::mem::size_of::<crate::asset::procedural_alpha::AlphaNode>()
        }));
        bytes = bytes.saturating_add(
            stroke
                .particles
                .as_ref()
                .map_or(0, crate::asset::particles::ParticleStroke::heap_bytes),
        );
        if let Some(projector) = &stroke.projector {
            bytes = bytes
                .saturating_add(projector.mesh_hash.capacity())
                .saturating_add(projector.settings.heap_bytes());
        }
        let points = match &stroke.path {
            crate::asset::StrokePath::UvStabilized(path) => {
                path.input.capacity()
                    * std::mem::size_of::<crate::asset::stabilization::InputPoint>()
                    + path.dabs.capacity()
                        * std::mem::size_of::<crate::asset::stabilization::UvDab>()
            }
            crate::asset::StrokePath::SurfaceStabilized(path) => {
                path.input.capacity()
                    * std::mem::size_of::<crate::asset::stabilization::InputPoint>()
                    + path.dabs.capacity()
                        * std::mem::size_of::<crate::asset::stabilization::SurfaceDab>()
                    + path.mesh_hash.capacity()
            }
            crate::asset::StrokePath::UvPolygon { points } => {
                points.capacity() * std::mem::size_of::<[f32; 2]>()
            }
            crate::asset::StrokePath::Uv { points } => {
                points.len() * std::mem::size_of::<[f32; 3]>()
            }
            crate::asset::StrokePath::Surface { points, .. } => {
                points.len() * std::mem::size_of::<crate::asset::SurfaceSample>()
            }
            crate::asset::StrokePath::SurfaceBrush(path) => {
                path.points.len() * std::mem::size_of::<crate::asset::SurfaceSample>()
            }
            crate::asset::StrokePath::SurfaceBrushFrame(path) => {
                path.points.len() * std::mem::size_of::<crate::asset::SurfaceSample>()
            }
        };
        bytes = bytes.saturating_add(points);
    }
    bytes
}

#[cfg(test)]
mod preparation_tests {
    use super::*;
    use crate::asset::stabilization::control::{Counters, ScratchBudget, WorkControl};

    #[test]
    fn prepared_history_shares_entries_and_admits_growth_before_mutation() {
        let mut history = History::default();
        let mesh = crate::asset::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "history",
        )
        .unwrap();
        let project = Arc::new(crate::asset::AssetProject::new(mesh, [16, 16]).unwrap());
        let previous = Document {
            name: "Previous".into(),
            asset: Some(project.clone()),
            ..Document::default()
        };
        history.record(previous.clone());
        let (generation, mut prepared) = history.preparation_snapshot().unwrap();
        assert!(Arc::ptr_eq(&history.undo, &prepared.undo));
        assert!(Arc::ptr_eq(&history.undo[0], &prepared.undo[0]));
        let budget = ScratchBudget::default();
        let occupied = budget
            .reserve(crate::asset::stabilization::PREPARATION_BYTES)
            .unwrap();
        let mut control = WorkControl::new(budget.clone(), Arc::new(Counters::default()));
        let next = Document {
            name: "Next".into(),
            ..Document::default()
        };
        assert!(
            prepared
                .record_prepared(next.clone(), &|| false, &mut control)
                .unwrap_err()
                .contains("scratch budget")
        );
        assert_eq!(prepared.counts(), (1, 0));
        assert!(prepared.preparation_matches(generation));
        assert!(Arc::ptr_eq(&history.undo, &prepared.undo));
        drop(occupied);
        prepared
            .record_prepared(next.clone(), &|| false, &mut control)
            .unwrap();
        assert_eq!(prepared.counts(), (2, 0));
        assert_eq!(history.counts(), (1, 0));
        assert!(budget.retained_bytes() > 0);
        let mut current = Document::default();
        assert!(history.undo(&mut current));
        assert_eq!(current, previous);
        assert!(Arc::ptr_eq(current.asset.as_ref().unwrap(), &project));
        assert!(Arc::ptr_eq(
            prepared.undo[0].asset.as_ref().unwrap(),
            &project
        ));
        assert!(history.redo(&mut current));
        assert_eq!(current, Document::default());
        assert!(!history.preparation_matches(generation));
        drop(prepared);
        drop(control);
        assert_eq!(budget.retained_bytes(), 0);
    }
    #[test]
    fn prepared_history_equal_large_metadata_does_not_allocate_another_copy() {
        let mut history = History::default();
        let previous = Document {
            name: "n".repeat(1024 * 1024),
            ..Default::default()
        };
        history.record(previous.clone());
        let budget = ScratchBudget::default();
        let held = budget
            .reserve(crate::asset::stabilization::PREPARATION_BYTES - 4096)
            .unwrap();
        let mut control = WorkControl::new(budget.clone(), Arc::new(Counters::default()));
        let (result, bytes) = crate::allocation_probe::allocated(|| {
            history.record_prepared(previous, &|| false, &mut control)
        });
        result.unwrap();
        assert!(
            bytes < 4096,
            "History allocated {bytes} with only 4096 bytes available"
        );
        assert_eq!(history.counts(), (1, 0));
        drop(control);
        drop(held);
        assert_eq!(budget.retained_bytes(), 0);
    }

    #[test]
    fn prepared_resource_history_admits_identity_index_before_growth() {
        let mesh = crate::asset::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "history",
        )
        .unwrap();
        let mut project = crate::asset::AssetProject::new(mesh, [16, 16]).unwrap();
        for index in 0..1024 {
            let key = format!("{index:064x}");
            project.resources.insert(
                key.clone(),
                Arc::new(crate::asset::Resource {
                    sha256: key,
                    name: "opaque".into(),
                    provenance: None,
                    bytes: Arc::new(vec![index as u8; 17]),
                }),
            );
        }
        let first = Document {
            name: "first".into(),
            asset: Some(Arc::new(project)),
            ..Default::default()
        };
        let mut second = first.clone();
        second.name = "second".into();
        let mut history = History::default();
        history.record(first);
        let budget = ScratchBudget::default();
        let held = budget
            .reserve(crate::asset::stabilization::PREPARATION_BYTES - 4096)
            .unwrap();
        let mut control = WorkControl::new(budget.clone(), Arc::new(Counters::default()));
        let captured = history.clone();
        let result = history.record_prepared(second.clone(), &|| false, &mut control);
        assert!(
            result.is_err(),
            "Resource identity indexing escaped scratch admission"
        );
        drop(control);
        drop(held);
        assert_eq!(budget.retained_bytes(), 0);
        // Failed worker-local history is discarded. The captured owner history
        // remains unchanged and the same edit succeeds with available capacity.
        assert_eq!(captured.counts(), (1, 0));
        history = captured.clone();
        let mut control = WorkControl::new(budget.clone(), Arc::new(Counters::default()));
        history
            .record_prepared(second.clone(), &|| false, &mut control)
            .unwrap();
        assert_eq!(history.counts(), (2, 0));
        drop(control);
        assert_eq!(budget.retained_bytes(), 0);
        history = captured.clone();
        let mut control = WorkControl::new(budget.clone(), Arc::new(Counters::default()));
        let calls = std::cell::Cell::new(0);
        let cancel = || {
            calls.set(calls.get() + 1);
            calls.get() > 100
        };
        assert!(
            history
                .record_prepared(second, &cancel, &mut control)
                .unwrap_err()
                .contains("cancelled")
        );
        assert!(calls.get() > 100);
        drop(control);
        assert_eq!(budget.retained_bytes(), 0);
        assert_eq!(captured.counts(), (1, 0));
    }
}
