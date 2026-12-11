//! Deterministic surface-bound particle flow; saved dabs replay without simulation.
use super::{AssetProject, PaintMode, Stroke, StrokePath, SurfaceSample};
use serde::{Deserialize, Serialize};
mod simulation;
mod topology;
pub(crate) use simulation::prepare;
pub use simulation::simulate;
pub const MAX_DABS: usize = 32_896;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Boundary {
    #[default]
    Stop,
    Bounce,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ParticleSettings {
    pub count: u32,
    pub steps: u32,
    pub duration: f32,
    pub acceleration: [f32; 3],
    pub wind: [f32; 3],
    pub drag: f32,
    pub initial_speed: f32,
    pub spread_world: f32,
    pub radius_world: f32,
    pub fade: f32,
    pub boundary: Boundary,
    pub restitution: f32,
    pub seed: u64,
}
impl Default for ParticleSettings {
    fn default() -> Self {
        Self {
            count: 32,
            steps: 60,
            duration: 1.,
            acceleration: [0., -0.4, 0.],
            wind: [0.; 3],
            drag: 0.7,
            initial_speed: 0.02,
            spread_world: 0.035,
            radius_world: 0.01,
            fade: 0.6,
            boundary: Boundary::Stop,
            restitution: 0.5,
            seed: 0,
        }
    }
}
impl ParticleSettings {
    pub fn validate(&self) -> Result<(), String> {
        let in_range = |v: f32, low: f32, high: f32| v.is_finite() && (low..=high).contains(&v);
        if !(1..=128).contains(&self.count)
            || !(1..=256).contains(&self.steps)
            || !in_range(self.duration, 0.01, 10.)
            || !in_range(self.drag, 0., 100.)
            || !in_range(self.initial_speed, 0., 100.)
            || !in_range(self.spread_world, 0., 100.)
            || !in_range(self.radius_world, 0.000001, 100.)
            || !in_range(self.fade, 0., 1.)
            || !finite_force(&self.acceleration)
            || !finite_force(&self.wind)
            || !in_range(self.restitution, 0., 1.)
        {
            return Err("Particles need 1–128 particles, 1–256 steps, finite forces/size and 0–1 fade/restitution".into());
        }
        Ok(())
    }
}
fn finite_force(v: &[f32; 3]) -> bool {
    v.iter().all(|v| v.is_finite() && v.abs() <= 100.)
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParticleDab {
    pub point: SurfaceSample,
    pub direction: [f32; 3],
    pub particle: u32,
    pub age: f32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParticleCapture {
    pub mesh_hash: String,
    pub texture_set_id: u64,
    pub dabs: Vec<ParticleDab>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParticleStroke {
    pub settings: ParticleSettings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture: Option<ParticleCapture>,
}
impl ParticleStroke {
    pub fn intent(settings: ParticleSettings) -> Self {
        Self {
            settings,
            capture: None,
        }
    }
    pub fn validate(
        &self,
        project: &AssetProject,
        stroke: &Stroke,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        self.settings.validate()?;
        if stroke.evaluator_version != 2
            || !matches!(stroke.mode, PaintMode::Paint | PaintMode::Erase)
            || stroke.path.surface_points().is_none()
                && !matches!(stroke.path, StrokePath::SurfaceStabilized(_))
        {
            return Err(
                "Particles require evaluator 2, a 3D brush path and Paint or Erase mode".into(),
            );
        }
        let capture = self
            .capture
            .as_ref()
            .ok_or("Prepare particle trajectories before committing")?;
        if capture.mesh_hash != project.mesh.sha256
            || capture.dabs.is_empty()
            || capture.dabs.len() > MAX_DABS
        {
            return Err("Particle capture is missing, stale or exceeds its dab limit".into());
        }
        let material = project.texture_set(capture.texture_set_id)?.material;
        if capture.dabs.is_empty()
            || capture.dabs.len()
                > self.settings.count as usize * (self.settings.steps as usize + 1)
        {
            return Err("Particle capture exceeds its configured count/steps".into());
        }
        let mut previous: Option<(u32, f32)> = None;
        for dab in &capture.dabs {
            if cancel() {
                return Err("Particle validation cancelled".into());
            }
            let hit = project.mesh.surface_point(
                &capture.mesh_hash,
                dab.point.triangle,
                dab.point.barycentric,
            )?;
            if hit.material != material
                || !dab.point.pressure.is_finite()
                || !(0. ..=1.).contains(&dab.point.pressure)
                || dab
                    .direction
                    .iter()
                    .any(|v| !v.is_finite() || v.abs() > 10000.)
                || !dab.age.is_finite()
                || !(0. ..=self.settings.duration).contains(&dab.age)
                || dab.particle >= self.settings.count
            {
                return Err("Invalid resolved particle dab or texture-set binding".into());
            }
            let (particle, age) = previous.unwrap_or((u32::MAX, 0.));
            if particle != dab.particle {
                if dab.particle != particle.wrapping_add(1) || dab.age != 0. {
                    return Err(
                        "Particle trails must start at age zero in consecutive particle order"
                            .into(),
                    );
                }
            } else if dab.age <= age {
                return Err("Particle dab ages must increase strictly".into());
            }
            let step = dab.age / self.settings.duration * self.settings.steps as f32;
            if (step - step.round()).abs() > 0.0001 {
                return Err("Particle ages must use the configured fixed time step".into());
            }
            previous = Some((dab.particle, dab.age));
        }
        if previous.is_none_or(|(particle, _)| particle + 1 != self.settings.count) {
            return Err("Particle capture must contain every configured trail".into());
        }
        Ok(())
    }
    pub fn heap_bytes(&self) -> usize {
        self.capture.as_ref().map_or(0, |c| {
            c.mesh_hash.capacity() + c.dabs.capacity() * std::mem::size_of::<ParticleDab>()
        })
    }
}
