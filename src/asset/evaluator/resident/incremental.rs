//! One complete authored source and its immutable resident preview baseline.
use super::*;

#[derive(Default)]
pub(crate) struct ResidentPreviewCache {
    baseline: Option<(Arc<AssetProject>, Arc<ResidentMaterial>)>,
}
impl ResidentPreviewCache {
    pub(crate) fn clear(&mut self) {
        self.baseline = None;
    }

    pub(crate) fn evaluate(
        &mut self,
        evaluator: &mut GpuEvaluator,
        project: Arc<AssetProject>,
        generation: u64,
        revision: u64,
        limit: u32,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Arc<ResidentMaterial>, String> {
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        let mut stages = crate::asset::runtime::PerformanceStages::new(Some(revision));
        project.validate(u64::MAX)?;
        stages.finish("preview_validation");
        let prior = self.baseline.as_ref().filter(|(_, snapshot)| {
            snapshot.gpu.device == evaluator.gpu.device
                && Arc::ptr_eq(&snapshot.budget, &evaluator.resident_budget)
        });
        let limit = limit.clamp(1, 2048);
        let mut plans = Vec::with_capacity(project.texture_sets.len());
        for set in &project.texture_sets {
            if cancel() {
                return Err("Asset evaluation cancelled".into());
            }
            let ratio =
                (f64::from(limit) / f64::from(set.resolution[0].max(set.resolution[1]))).min(1.);
            let resolution = set
                .resolution
                .map(|v| (f64::from(v) * ratio).round().max(1.) as u32);
            let previous = prior
                .and_then(|(_, snapshot)| snapshot.sets.get(&set.id))
                .filter(|set| set.resolution == resolution);
            let dirty = match (prior, previous) {
                (Some((old, _)), Some(_)) => {
                    Dirty::between(old, &project, set, resolution, cancel)?
                }
                _ => Dirty::full(resolution),
            };
            plans.push(ResidentSetPlan {
                texture_set_id: set.id,
                resolution,
                dirty,
                previous,
            });
        }
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        stages.finish("preview_planning");
        let snapshot = Arc::new(
            evaluator.evaluate_resident_planned(&project, generation, revision, &plans, cancel)?,
        );
        if cancel() {
            return Err("Asset evaluation cancelled".into());
        }
        self.baseline = Some((project, snapshot.clone()));
        Ok(snapshot)
    }
}
