//! Typed, destination-bound mask generators. No authored colour is synthesized.
use serde::{Deserialize, Serialize};

mod bindings;
pub(crate) use bindings::{InputContext, validate_source_inputs};

pub fn uses_project(project: &super::AssetProject) -> bool {
    project
        .texture_sets
        .iter()
        .flat_map(|set| &set.layers)
        .flat_map(|layer| layer.effects.iter().chain(&layer.mask.effects))
        .any(|effect| {
            matches!(
                &effect.operation,
                super::effects::EffectOperation::Combine {
                    source: super::effects::MaskSource::MeshGenerator { .. },
                    ..
                }
            )
        })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RequiredInputs {
    pub ao: bool,
    pub curvature: bool,
    pub object_normal: bool,
    pub position: bool,
}
impl RequiredInputs {
    pub fn is_empty(self) -> bool {
        !self.ao && !self.curvature && !self.object_normal && !self.position
    }
}

fn one() -> f32 {
    1.
}
fn threshold() -> f32 {
    0.05
}
fn softness() -> f32 {
    0.25
}
fn up() -> [f32; 3] {
    [0., 1., 0.]
}
fn position_range() -> [f32; 2] {
    [0.15, 0.45]
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Breakup {
    pub amount: f32,
    pub frequency: f32,
    pub seed: u32,
}
impl Default for Breakup {
    fn default() -> Self {
        Self {
            amount: 0.,
            frequency: 8.,
            seed: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    #[default]
    Y,
    Z,
}
impl Axis {
    pub fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionMode {
    Above,
    #[default]
    Below,
    Band,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Generator {
    CavityDirt {
        #[serde(default = "one")]
        ao_weight: f32,
        #[serde(default)]
        curvature_weight: f32,
        #[serde(default = "one")]
        curvature_sensitivity: f32,
        #[serde(default = "threshold")]
        threshold: f32,
        #[serde(default = "softness")]
        softness: f32,
        #[serde(default)]
        breakup: Breakup,
    },
    ConvexEdges {
        #[serde(default = "one")]
        sensitivity: f32,
        #[serde(default = "threshold")]
        threshold: f32,
        #[serde(default = "softness")]
        softness: f32,
        #[serde(default)]
        breakup: Breakup,
    },
    Direction {
        #[serde(default = "up")]
        direction: [f32; 3],
        #[serde(default)]
        threshold: f32,
        #[serde(default = "softness")]
        softness: f32,
        #[serde(default)]
        breakup: Breakup,
    },
    Position {
        #[serde(default)]
        axis: Axis,
        #[serde(default)]
        mode: PositionMode,
        #[serde(default = "position_range")]
        range: [f32; 2],
        #[serde(default = "softness")]
        softness: f32,
        #[serde(default)]
        breakup: Breakup,
    },
}
impl Default for Generator {
    fn default() -> Self {
        Self::CavityDirt {
            ao_weight: 1.,
            curvature_weight: 0.,
            curvature_sensitivity: 1.,
            threshold: threshold(),
            softness: softness(),
            breakup: Breakup::default(),
        }
    }
}
impl Generator {
    pub fn defaults() -> [Self; 4] {
        [
            Self::default(),
            Self::ConvexEdges {
                sensitivity: 1.,
                threshold: threshold(),
                softness: softness(),
                breakup: Breakup::default(),
            },
            Self::Direction {
                direction: up(),
                threshold: 0.,
                softness: softness(),
                breakup: Breakup::default(),
            },
            Self::Position {
                axis: Axis::Y,
                mode: PositionMode::Below,
                range: position_range(),
                softness: softness(),
                breakup: Breakup::default(),
            },
        ]
    }
    pub fn key(&self) -> &'static str {
        match self {
            Self::CavityDirt { .. } => "cavity_dirt",
            Self::ConvexEdges { .. } => "convex_edges",
            Self::Direction { .. } => "direction",
            Self::Position { .. } => "position",
        }
    }
    pub fn breakup(&self) -> &Breakup {
        match self {
            Self::CavityDirt { breakup, .. }
            | Self::ConvexEdges { breakup, .. }
            | Self::Direction { breakup, .. }
            | Self::Position { breakup, .. } => breakup,
        }
    }
    pub fn breakup_mut(&mut self) -> &mut Breakup {
        match self {
            Self::CavityDirt { breakup, .. }
            | Self::ConvexEdges { breakup, .. }
            | Self::Direction { breakup, .. }
            | Self::Position { breakup, .. } => breakup,
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            Self::CavityDirt { .. } => "Cavity dirt",
            Self::ConvexEdges { .. } => "Convex edges",
            Self::Direction { .. } => "Facing direction",
            Self::Position { .. } => "Position",
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        let bounded =
            |value: f32, low: f32, high: f32| value.is_finite() && (low..=high).contains(&value);
        let valid_softness = |value: f32| value.is_finite() && value > 0. && value <= 2.;
        let valid = match self {
            Self::CavityDirt {
                ao_weight,
                curvature_weight,
                curvature_sensitivity,
                threshold,
                softness,
                ..
            } => {
                bounded(*ao_weight, 0., 1.)
                    && bounded(*curvature_weight, 0., 1.)
                    && bounded(*curvature_sensitivity, 0., 1000.)
                    && bounded(*threshold, 0., 1.)
                    && valid_softness(*softness)
            }
            Self::ConvexEdges {
                sensitivity,
                threshold,
                softness,
                ..
            } => {
                bounded(*sensitivity, 0., 1000.)
                    && bounded(*threshold, 0., 1.)
                    && valid_softness(*softness)
            }
            Self::Direction {
                direction,
                threshold,
                softness,
                ..
            } => {
                direction.iter().all(|v| bounded(*v, -1e6, 1e6))
                    && direction.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() > 1e-20
                    && bounded(*threshold, -1., 1.)
                    && valid_softness(*softness)
            }
            Self::Position {
                range, softness, ..
            } => {
                range.iter().all(|v| bounded(*v, 0., 1.))
                    && range[1] - range[0] >= 1e-6
                    && valid_softness(*softness)
            }
        };
        let breakup = self.breakup();
        if !valid || !bounded(breakup.amount, 0., 1.) || !bounded(breakup.frequency, 0.25, 256.) {
            return Err("Mesh-aware mask needs finite weights/ranges, a nonzero direction, positive softness and valid breakup controls".into());
        }
        Ok(())
    }
    pub fn required_inputs(&self) -> RequiredInputs {
        let mut inputs = RequiredInputs::default();
        match self {
            Self::CavityDirt {
                ao_weight,
                curvature_weight,
                curvature_sensitivity,
                ..
            } => {
                if *ao_weight > 0. {
                    inputs.ao = true;
                }
                if *curvature_weight > 0. && *curvature_sensitivity > 0. {
                    inputs.curvature = true;
                }
            }
            Self::ConvexEdges { sensitivity, .. } => {
                if *sensitivity > 0. {
                    inputs.curvature = true;
                }
            }
            Self::Direction { .. } => {
                inputs.object_normal = true;
            }
            Self::Position { .. } => {
                inputs.position = true;
            }
        }
        if !inputs.is_empty() && self.breakup().amount > 0. {
            inputs.position = true;
        }
        inputs
    }
}

/// Per-texel canonical Data values for the scalar CPU reference and previews.
#[derive(Clone)]
pub(crate) struct Samples {
    pub ao: Option<[f32; 4]>,
    pub curvature: Option<[f32; 4]>,
    pub object_normal: Option<[f32; 4]>,
    pub position: Option<[f32; 4]>,
    pub position_scale: [f32; 3],
}
impl Default for Samples {
    fn default() -> Self {
        Self {
            ao: None,
            curvature: None,
            object_normal: None,
            position: None,
            position_scale: [1.; 3],
        }
    }
}

fn smooth(low: f32, high: f32, value: f32) -> f32 {
    let t = ((value - low) / (high - low)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn data_sample(value: Option<[f32; 4]>, role: &str) -> Result<[f32; 4], String> {
    let value = value.ok_or_else(|| format!("Mesh-aware mask requires a current {role} map"))?;
    if value.iter().any(|v| !v.is_finite()) || !(0. ..=1.).contains(&value[3]) {
        return Err(format!("Invalid canonical {role} map sample"));
    }
    Ok(value)
}

fn noise_hash(point: [i32; 3], seed: u32) -> f32 {
    let mut value = seed
        ^ (point[0] as u32).wrapping_mul(0x9e37_79b9)
        ^ (point[1] as u32).wrapping_mul(0x85eb_ca6b)
        ^ (point[2] as u32).wrapping_mul(0xc2b2_ae35);
    value ^= value >> 16;
    value = value.wrapping_mul(0x7feb_352d);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846c_a68b);
    value ^= value >> 16;
    (value & 0x00ff_ffff) as f32 / 16_777_215.
}
fn noise(point: [f32; 3], seed: u32) -> f32 {
    let cell = point.map(|v| v.floor() as i32);
    let t = point.map(|v| {
        let f = v - v.floor();
        f * f * (3. - 2. * f)
    });
    let mut value = 0.;
    for z in 0..2 {
        for y in 0..2 {
            for x in 0..2 {
                let weight = if x == 0 { 1. - t[0] } else { t[0] }
                    * if y == 0 { 1. - t[1] } else { t[1] }
                    * if z == 0 { 1. - t[2] } else { t[2] };
                value += weight * noise_hash([cell[0] + x, cell[1] + y, cell[2] + z], seed);
            }
        }
    }
    value
}

pub(crate) fn sample(generator: &Generator, samples: &Samples) -> Result<f32, String> {
    generator.validate()?;
    let needs = generator.required_inputs();
    if needs.is_empty() {
        return Ok(0.);
    }
    let ao = needs
        .ao
        .then(|| data_sample(samples.ao, "ambient occlusion"))
        .transpose()?;
    let curvature = needs
        .curvature
        .then(|| data_sample(samples.curvature, "curvature"))
        .transpose()?;
    let normal = needs
        .object_normal
        .then(|| data_sample(samples.object_normal, "object normal"))
        .transpose()?;
    let position = needs
        .position
        .then(|| data_sample(samples.position, "position"))
        .transpose()?;
    let coverage = [ao, curvature, normal, position]
        .iter()
        .flatten()
        .map(|v| v[3])
        .fold(1., f32::min);
    if coverage == 0. {
        return Ok(0.);
    }
    if ao.is_some_and(|v| !(0. ..=1.).contains(&v[0]))
        || position.is_some_and(|v| v[..3].iter().any(|c| !(0. ..=1.).contains(c)))
    {
        return Err("Canonical AO/position samples must be in 0–1".into());
    }
    let value = match generator {
        Generator::CavityDirt {
            ao_weight,
            curvature_weight,
            curvature_sensitivity,
            threshold,
            softness,
            ..
        } => {
            let mut signal = 0.;
            let mut weight = 0.;
            if let Some(ao) = ao {
                signal += ao_weight * (1. - ao[0]);
                weight += ao_weight;
            }
            if let Some(curvature) = curvature {
                signal += curvature_weight * (-curvature[0] * curvature_sensitivity).clamp(0., 1.);
                weight += curvature_weight;
            }
            smooth(*threshold, threshold + softness, signal / weight)
        }
        Generator::ConvexEdges {
            sensitivity,
            threshold,
            softness,
            ..
        } => smooth(
            *threshold,
            threshold + softness,
            (curvature.unwrap()[0] * sensitivity).clamp(0., 1.),
        ),
        Generator::Direction {
            direction,
            threshold,
            softness,
            ..
        } => {
            let normal = normal.unwrap();
            let length = normal[..3]
                .iter()
                .map(|v| f64::from(*v).powi(2))
                .sum::<f64>()
                .sqrt();
            if length <= 1e-10 {
                return Err("Covered object normals must be nonzero".into());
            }
            let direction_length = direction
                .iter()
                .map(|v| f64::from(*v).powi(2))
                .sum::<f64>()
                .sqrt();
            let dot = direction
                .iter()
                .zip(normal)
                .map(|(&a, b)| f64::from(a) * f64::from(b))
                .sum::<f64>()
                / (length * direction_length);
            smooth(*threshold, threshold + softness, dot.clamp(-1., 1.) as f32)
        }
        Generator::Position {
            axis,
            mode,
            range,
            softness,
            ..
        } => {
            let point = position.unwrap()[axis.index()];
            match mode {
                PositionMode::Above => smooth(range[0], range[1], point),
                PositionMode::Below => 1. - smooth(range[0], range[1], point),
                PositionMode::Band => {
                    smooth(range[0] - softness, range[0], point)
                        * (1. - smooth(range[1], range[1] + softness, point))
                }
            }
        }
    };
    let breakup = generator.breakup();
    let modulation = if breakup.amount > 0. {
        if samples
            .position_scale
            .iter()
            .any(|v| !v.is_finite() || !(0. ..=1.).contains(v))
            || samples.position_scale.iter().all(|v| *v == 0.)
        {
            return Err("Object-space breakup needs a finite normalized object extent".into());
        }
        let position = position.unwrap();
        let point = std::array::from_fn(|axis| {
            position[axis] * samples.position_scale[axis] * breakup.frequency
        });
        1. - breakup.amount + breakup.amount * noise(point, breakup.seed)
    } else {
        1.
    };
    Ok((value * coverage * modulation).clamp(0., 1.))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scalar(value: f32) -> [f32; 4] {
        [value, value, value, 1.]
    }
    fn cavity(ao_weight: f32, curvature_weight: f32) -> Generator {
        Generator::CavityDirt {
            ao_weight,
            curvature_weight,
            curvature_sensitivity: 1.,
            threshold: 0.,
            softness: 1.,
            breakup: Breakup::default(),
        }
    }
    #[test]
    fn active_terms_need_only_the_inputs_they_use() {
        assert_eq!(
            cavity(1., 0.).required_inputs(),
            RequiredInputs {
                ao: true,
                ..Default::default()
            }
        );
        assert_eq!(
            cavity(0., 1.).required_inputs(),
            RequiredInputs {
                curvature: true,
                ..Default::default()
            }
        );
        assert!(cavity(0., 0.).required_inputs().is_empty());
        let mut generator = cavity(1., 0.);
        generator.breakup_mut().amount = 0.1;
        assert_eq!(
            generator.required_inputs(),
            RequiredInputs {
                ao: true,
                position: true,
                ..Default::default()
            }
        );
        let mut neutral = cavity(0., 0.);
        neutral.breakup_mut().amount = 1.;
        assert!(neutral.required_inputs().is_empty());
    }
    #[test]
    fn scalar_signs_and_neutral_values_are_independent_oracles() {
        assert_eq!(
            sample(
                &cavity(1., 0.),
                &Samples {
                    ao: Some(scalar(1.)),
                    ..Default::default()
                }
            )
            .unwrap(),
            0.
        );
        assert_eq!(
            sample(
                &cavity(1., 0.),
                &Samples {
                    ao: Some(scalar(0.)),
                    ..Default::default()
                }
            )
            .unwrap(),
            1.
        );
        assert_eq!(
            sample(
                &cavity(0., 1.),
                &Samples {
                    curvature: Some(scalar(-0.5)),
                    ..Default::default()
                }
            )
            .unwrap(),
            0.5
        );
        assert_eq!(
            sample(
                &cavity(0., 1.),
                &Samples {
                    curvature: Some(scalar(0.5)),
                    ..Default::default()
                }
            )
            .unwrap(),
            0.
        );
        let edge = Generator::ConvexEdges {
            sensitivity: 1.,
            threshold: 0.,
            softness: 1.,
            breakup: Breakup::default(),
        };
        assert_eq!(
            sample(
                &edge,
                &Samples {
                    curvature: Some(scalar(0.5)),
                    ..Default::default()
                }
            )
            .unwrap(),
            0.5
        );
        assert_eq!(
            sample(
                &edge,
                &Samples {
                    curvature: Some(scalar(-1.)),
                    ..Default::default()
                }
            )
            .unwrap(),
            0.
        );
    }
    #[test]
    fn direction_position_and_breakup_preserve_continuous_structure() {
        let direction = Generator::Direction {
            direction: [0., 10., 0.],
            threshold: 0.,
            softness: 1.,
            breakup: Breakup::default(),
        };
        assert_eq!(
            sample(
                &direction,
                &Samples {
                    object_normal: Some([0., 1., 0., 1.]),
                    ..Default::default()
                }
            )
            .unwrap(),
            1.
        );
        assert_eq!(
            sample(
                &direction,
                &Samples {
                    object_normal: Some([1., 0., 0., 1.]),
                    ..Default::default()
                }
            )
            .unwrap(),
            0.
        );
        let position = Generator::Position {
            axis: Axis::Y,
            mode: PositionMode::Below,
            range: [0., 1.],
            softness: 0.1,
            breakup: Breakup::default(),
        };
        assert_eq!(
            sample(
                &position,
                &Samples {
                    position: Some([0., 0.5, 0., 1.]),
                    ..Default::default()
                }
            )
            .unwrap(),
            0.5
        );
        let mut generator = cavity(1., 0.);
        let inputs = Samples {
            ao: Some(scalar(0.25)),
            position: Some([0.17, 0.29, 0.43, 1.]),
            position_scale: [1., 0.7, 0.3],
            ..Default::default()
        };
        let base = sample(&generator, &inputs).unwrap();
        generator.breakup_mut().amount = 0.1;
        let first = sample(&generator, &inputs).unwrap();
        assert_eq!(first, sample(&generator, &inputs).unwrap());
        assert!((base * 0.9..=base).contains(&first));
        let empty = Samples {
            ao: Some(scalar(1.)),
            ..inputs
        };
        assert_eq!(sample(&generator, &empty).unwrap(), 0.);
    }
    #[test]
    fn missing_inputs_and_invalid_settings_do_not_silently_fallback() {
        assert!(sample(&cavity(1., 0.), &Samples::default()).is_err());
        let mut invalid = cavity(1., 0.);
        invalid.breakup_mut().frequency = f32::NAN;
        assert!(invalid.validate().is_err());
        assert!(
            serde_json::from_value::<Generator>(
                serde_json::json!({"kind":"cavity_dirt","unknown":1})
            )
            .is_err()
        );
    }

    #[test]
    fn coverage_and_active_roles_do_not_introduce_foreign_data() {
        let unused = Samples {
            ao: Some(scalar(0.5)),
            curvature: Some([f32::NAN; 4]),
            ..Default::default()
        };
        assert_eq!(sample(&cavity(1., 0.), &unused).unwrap(), 0.5);
        assert_eq!(sample(&cavity(0., 0.), &Samples::default()).unwrap(), 0.);
        assert_eq!(
            sample(
                &cavity(1., 0.),
                &Samples {
                    ao: Some([0., 0., 0., 0.]),
                    ..Default::default()
                }
            )
            .unwrap(),
            0.
        );
        let direction = Generator::Direction {
            direction: [0., 1., 0.],
            threshold: 0.,
            softness: 1.,
            breakup: Breakup::default(),
        };
        assert!(
            sample(
                &direction,
                &Samples {
                    object_normal: Some([0., 0., 0., 1.]),
                    ..Default::default()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn seeded_breakup_is_continuous_and_only_reduces_structural_coverage() {
        let mut generator = cavity(1., 0.);
        *generator.breakup_mut() = Breakup {
            amount: 0.1,
            frequency: 8.,
            seed: 7,
        };
        let inputs = Samples {
            ao: Some(scalar(0.25)),
            position: Some([0.17, 0.29, 0.43, 1.]),
            ..Default::default()
        };
        let first = sample(&generator, &inputs).unwrap();
        generator.breakup_mut().seed = 8;
        assert_ne!(
            first,
            sample(&generator, &inputs).unwrap(),
            "Seed must affect breakup"
        );
        generator.breakup_mut().seed = 7;
        let mut moved = inputs.clone();
        moved.position.as_mut().unwrap()[0] += 1e-5;
        assert!((first - sample(&generator, &moved).unwrap()).abs() < 0.001);
    }
}
