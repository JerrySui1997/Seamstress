//! Shared scalar progress and capacity permits for authoring and its tether.
pub(crate) mod json;
#[cfg(test)]
mod json_tests;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

/// Checked reservation with the caller's original atomic ordering. Recompute
/// against every observed value after contention or a spurious CAS failure.
fn add_bounded(
    counter: &AtomicUsize,
    amount: usize,
    limit: usize,
    success: Ordering,
    failure: Ordering,
) -> bool {
    let mut current = counter.load(failure);
    loop {
        let Some(next) = current.checked_add(amount).filter(|next| *next <= limit) else {
            return false;
        };
        match counter.compare_exchange_weak(current, next, success, failure) {
            Ok(_) => return true,
            Err(observed) => current = observed,
        }
    }
}

#[derive(Default)]
pub(crate) struct Counters {
    pub input_records: AtomicUsize,
    pub canonical_operations: AtomicUsize,
    pub rays: AtomicUsize,
    pub validated_dabs: AtomicUsize,
}
impl Counters {
    /// One admitted unit per source/filter/resampling sample, emitted dab/ray,
    /// resolved record validation and direct replay dab. Charges are monotonic.
    pub(crate) fn work(&self) -> Result<(), String> {
        if add_bounded(
            &self.canonical_operations,
            1,
            super::MAX_OPERATIONS,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(())
        } else {
            Err("Stabilization traversal limit reached; shorten input or increase spacing".into())
        }
    }

    pub(crate) fn snapshot(&self) -> [usize; 4] {
        [
            &self.input_records,
            &self.canonical_operations,
            &self.rays,
            &self.validated_dabs,
        ]
        .map(|counter| counter.load(Ordering::Relaxed))
    }
}

#[derive(Clone, Default)]
pub struct ScratchBudget(Arc<AtomicUsize>);
pub struct ScratchPermit {
    budget: ScratchBudget,
    bytes: usize,
}
impl ScratchBudget {
    pub fn retained_bytes(&self) -> usize {
        self.0.load(Ordering::Acquire)
    }
    pub fn reserve(&self, bytes: usize) -> Result<ScratchPermit, String> {
        if !add_bounded(
            &self.0,
            bytes,
            super::PREPARATION_BYTES,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            return Err(
                "Preparation scratch budget exceeded; shorten input or reduce the batch".into(),
            );
        }
        Ok(ScratchPermit {
            budget: self.clone(),
            bytes,
        })
    }
}
impl ScratchPermit {
    pub fn resize(&mut self, bytes: usize) -> Result<(), String> {
        if bytes > self.bytes {
            let mut extra = self.budget.reserve(bytes - self.bytes)?;
            extra.bytes = 0;
        } else {
            self.budget
                .0
                .fetch_sub(self.bytes - bytes, Ordering::AcqRel);
        }
        self.bytes = bytes;
        Ok(())
    }
    pub(crate) fn reserve_vec<T>(
        &mut self,
        values: &mut Vec<T>,
        limit: usize,
    ) -> Result<(), String> {
        if values.len() < values.capacity() {
            return Ok(());
        }
        let capacity = values
            .capacity()
            .max(16)
            .checked_mul(2)
            .ok_or("Preparation capacity overflow")?
            .min(limit);
        if capacity <= values.len() {
            return Err("Preparation record limit reached".into());
        }
        self.resize(
            capacity
                .checked_mul(std::mem::size_of::<T>())
                .ok_or("Preparation size overflow")?,
        )?;
        values
            .try_reserve_exact(capacity - values.len())
            .map_err(|_| "Preparation allocation failed")?;
        self.resize(
            values
                .capacity()
                .checked_mul(std::mem::size_of::<T>())
                .ok_or("Preparation size overflow")?,
        )
    }
}

/// Hash-table indexing scratch. A growing table temporarily owns old and new
/// storage, so reserve both before rehashing and release the old bound afterward.
pub(crate) struct ScratchSet<T> {
    values: std::collections::HashSet<T>,
    permit: Option<ScratchPermit>,
}
impl<T: Eq + std::hash::Hash> ScratchSet<T> {
    pub(crate) fn new(budget: Option<&ScratchBudget>) -> Result<Self, String> {
        Ok(Self {
            values: Default::default(),
            permit: budget.map(|budget| budget.reserve(0)).transpose()?,
        })
    }
    pub(crate) fn insert(&mut self, value: T) -> Result<bool, String> {
        if self.values.contains(&value) {
            return Ok(false);
        }
        if self.values.len() == self.values.capacity() {
            let previous = table_bytes::<T>(self.values.capacity())?;
            let desired = self
                .values
                .capacity()
                .max(2)
                .checked_mul(2)
                .ok_or("Validation index capacity overflow")?;
            let next = table_bytes::<T>(desired)?;
            if let Some(permit) = &mut self.permit {
                permit.resize(
                    previous
                        .checked_add(next)
                        .ok_or("Validation index capacity overflow")?,
                )?;
            }
            self.values
                .try_reserve(desired - self.values.len())
                .map_err(|_| "Validation index allocation failed")?;
            if let Some(permit) = &mut self.permit {
                permit.resize(table_bytes::<T>(self.values.capacity())?)?;
            }
        }
        Ok(self.values.insert(value))
    }
}
fn table_bytes<T>(capacity: usize) -> Result<usize, String> {
    if capacity == 0 {
        return Ok(0);
    }
    // std's hash table retains at least one empty control slot. Twice the
    // next power-of-two capacity conservatively includes spare buckets, control
    // bytes and alignment, also on the minimum-size table.
    capacity
        .checked_next_power_of_two()
        .and_then(|buckets| buckets.checked_mul(2))
        .and_then(|buckets| buckets.checked_mul(std::mem::size_of::<T>() + 1))
        .and_then(|bytes| bytes.checked_add(32))
        .ok_or_else(|| "Validation index capacity overflow".into())
}

pub(crate) struct WorkControl {
    pub scratch: ScratchBudget,
    pub counters: Arc<Counters>,
    retained: Vec<ScratchPermit>,
    retained_files: Vec<(Vec<u8>, ScratchPermit)>,
    input_capacity: Option<ScratchPermit>,
}
impl WorkControl {
    pub fn new(scratch: ScratchBudget, counters: Arc<Counters>) -> Self {
        Self {
            scratch,
            counters,
            retained: Vec::new(),
            retained_files: Vec::new(),
            input_capacity: None,
        }
    }
    pub fn retain(&mut self, permit: ScratchPermit) {
        self.retained.push(permit);
    }
    pub fn retain_file(&mut self, bytes: Vec<u8>, permit: ScratchPermit) {
        self.retained_files.push((bytes, permit));
    }
    pub fn reserve_input(&mut self, bytes: usize) -> Result<(), String> {
        self.input_capacity = Some(self.scratch.reserve(bytes)?);
        Ok(())
    }
    pub fn charge_input(&mut self, bytes: usize) -> Result<(), String> {
        let mut permit = match self.input_capacity.take() {
            Some(permit) => permit,
            None => self.scratch.reserve(bytes)?,
        };
        permit.resize(bytes)?;
        self.retain(permit);
        Ok(())
    }
    pub fn charge(&mut self, bytes: usize) -> Result<(), String> {
        self.retain(self.scratch.reserve(bytes)?);
        Ok(())
    }
}
impl Drop for ScratchPermit {
    fn drop(&mut self) {
        self.budget.0.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset::{self, stabilization::*};

    #[test]
    fn concurrent_checked_reservations_preserve_exact_limits_and_release() {
        let counter = Arc::new(AtomicUsize::new(0));
        let threads = (0..8)
            .map(|_| {
                let counter = counter.clone();
                std::thread::spawn(move || {
                    (0..1000)
                        .filter(|_| {
                            add_bounded(&counter, 1, 4096, Ordering::Relaxed, Ordering::Relaxed)
                        })
                        .count()
                })
            })
            .collect::<Vec<_>>();
        assert_eq!(
            threads
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .sum::<usize>(),
            4096
        );
        assert_eq!(counter.load(Ordering::Relaxed), 4096);
        let overflow = AtomicUsize::new(usize::MAX);
        assert!(!add_bounded(
            &overflow,
            1,
            usize::MAX,
            Ordering::Relaxed,
            Ordering::Relaxed
        ));
        assert_eq!(overflow.load(Ordering::Relaxed), usize::MAX);
        let budget = ScratchBudget::default();
        let threads = (0..8)
            .map(|_| {
                let budget = budget.clone();
                std::thread::spawn(move || {
                    (0..32)
                        .filter_map(|_| budget.reserve(super::super::PREPARATION_BYTES / 64).ok())
                        .collect::<Vec<_>>()
                })
            })
            .collect::<Vec<_>>();
        let permits = threads
            .into_iter()
            .flat_map(|thread| thread.join().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(permits.len(), 64);
        assert_eq!(budget.retained_bytes(), super::super::PREPARATION_BYTES);
        drop(permits);
        assert_eq!(budget.retained_bytes(), 0);
    }

    #[test]
    fn work_budget_carries_generation_into_validation_at_the_exact_limit() {
        let mesh = asset::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "budget",
        )
        .unwrap();
        let project = asset::AssetProject::new(mesh, [1, 1]).unwrap();
        let counters = Arc::new(Counters::default());
        // 2 source scans +2 pushes +4 lattice samples +End +5 resampler
        // samples +4 emitted dabs =18. Validation adds2 sources +4 dabs.
        counters
            .canonical_operations
            .store(MAX_OPERATIONS - 24, Ordering::Relaxed);
        let mut control = WorkControl::new(ScratchBudget::default(), counters.clone());
        let brush = asset::Brush {
            radius: 1.,
            spacing: 0.25,
            ..Default::default()
        };
        let path = prepare_uv_controlled(
            LazyMouseSettings {
                distance: 0.25,
                ..Default::default()
            },
            vec![
                InputPoint {
                    position: [0., 0.],
                    pressure: 1.,
                },
                InputPoint {
                    position: [1., 0.],
                    pressure: 1.,
                },
            ],
            [1, 1],
            &brush,
            &|| false,
            &mut control,
        )
        .unwrap();
        assert_eq!(path.dabs.len(), 4);
        assert_eq!(
            counters.canonical_operations.load(Ordering::Relaxed),
            MAX_OPERATIONS - 6
        );
        let stroke = asset::Stroke {
            protection: None,
            particles: None,
            sampling: None,
            projector: None,
            evaluator_version: 2,
            reference_resolution: [1, 1],
            mode: asset::PaintMode::Paint,
            brush,
            clone_offset: [0.; 2],
            path: asset::StrokePath::UvStabilized(path),
        };
        validate_resolved_controlled(&project, &stroke, &|| false, &counters).unwrap();
        assert_eq!(
            counters.canonical_operations.load(Ordering::Relaxed),
            MAX_OPERATIONS
        );
        assert_eq!(counters.validated_dabs.load(Ordering::Relaxed), 4);
        assert!(
            validate_resolved_controlled(&project, &stroke, &|| false, &counters)
                .unwrap_err()
                .contains("traversal")
        );
        assert_eq!(
            counters.canonical_operations.load(Ordering::Relaxed),
            MAX_OPERATIONS
        );
    }
    #[test]
    fn resolved_surface_replay_consumes_the_same_validation_budget() {
        let mesh = asset::mesh::from_obj(
            b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
            "budget",
        )
        .unwrap();
        let project = asset::AssetProject::new(mesh, [128, 128]).unwrap();
        let mut stroke = asset::Stroke {
            protection: None,
            particles: None,
            sampling: None,
            projector: None,
            evaluator_version: 2,
            reference_resolution: [128, 128],
            mode: asset::PaintMode::Paint,
            brush: asset::Brush {
                radius: 0.25,
                spacing: 1.,
                ..Default::default()
            },
            clone_offset: [0.; 2],
            path: asset::StrokePath::SurfaceStabilized(SurfaceStabilizedPath {
                settings: Default::default(),
                mesh_hash: project.mesh.sha256.clone(),
                view: asset::CapturedBrushView {
                    camera: asset::geometry::Camera {
                        eye: [0., 0., 2.],
                        target: [0., 0., 0.],
                        up: [0., 1., 0.],
                        vertical_fov_degrees: 90.,
                        near: 0.1,
                        far: 10.,
                    },
                    viewport: [100, 100],
                },
                footprint: StabilizedFootprint::Explicit {
                    alignment: asset::BrushAlignment::CameraPlane,
                    sizing: asset::BrushSizing::Object,
                    reach: Default::default(),
                },
                spacing_pixels: 1.,
                input: vec![InputPoint {
                    position: [50., 50.],
                    pressure: 1.,
                }],
                dabs: vec![SurfaceDab {
                    point: asset::SurfaceSample {
                        triangle: 0,
                        barycentric: [1., 0., 0.],
                        pressure: 1.,
                    },
                    pixel: [50., 50.],
                    direction: [0.; 3],
                    source: SourceLocation::Initial { index: 0 },
                    component_restart: true,
                }],
            }),
        };
        let spacing = asset::brush_geometry::stabilized_spacing_pixels(&project, &stroke).unwrap();
        if let asset::StrokePath::SurfaceStabilized(path) = &mut stroke.path {
            path.spacing_pixels = spacing;
        }
        let counters = Counters::default();
        // Source validation +dab validation consume the last2 slots. The
        // required direct replay is a third unit and must reject atomically.
        counters
            .canonical_operations
            .store(MAX_OPERATIONS - 2, Ordering::Relaxed);
        assert!(
            validate_resolved_controlled(&project, &stroke, &|| false, &counters)
                .unwrap_err()
                .contains("traversal")
        );
        assert_eq!(
            counters.canonical_operations.load(Ordering::Relaxed),
            MAX_OPERATIONS
        );
        assert_eq!(counters.validated_dabs.load(Ordering::Relaxed), 1);
        let counters = Counters::default();
        counters
            .canonical_operations
            .store(MAX_OPERATIONS - 3, Ordering::Relaxed);
        validate_resolved_controlled(&project, &stroke, &|| false, &counters).unwrap();
        assert_eq!(
            counters.canonical_operations.load(Ordering::Relaxed),
            MAX_OPERATIONS
        );
    }
}
