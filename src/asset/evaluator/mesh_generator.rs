//! Typed mask compilation; target-set semantic roles remain project-owned.
use super::*;
use crate::asset::{
    mesh_generators::{Generator, PositionMode},
    mesh_maps,
};

impl Program<'_> {
    pub(super) fn compile_mesh_generator(
        &mut self,
        set: u64,
        generator: &Generator,
        cancel: &dyn Fn() -> bool,
    ) -> Result<u32, String> {
        generator.validate()?;
        let mut images = [NONE; 4];
        let mut role_bits = 0u32;
        let mut position_scale = [1.; 3];
        for kind in generator.required_inputs().kinds() {
            let (key, min, max) = {
                let resolved = mesh_maps::resolve_cancellable(self.project, set, kind, cancel)?;
                (
                    resolved.binding.resource.clone(),
                    resolved.binding.bounds_min,
                    resolved.binding.bounds_max,
                )
            };
            images[kind as usize] = self.image_controlled(Some(&key), cancel)?;
            role_bits |= 1 << kind as u32;
            if kind == mesh_maps::MeshMapKind::Position {
                let extent: [f64; 3] =
                    std::array::from_fn(|axis| f64::from(max[axis]) - f64::from(min[axis]));
                let longest = extent.into_iter().fold(0., f64::max);
                if longest <= 0. {
                    return Err("Object-space masks require nonzero mesh bounds".into());
                }
                position_scale = extent.map(|v| (v / longest) as f32);
            }
        }
        let mut parameters = [[0.; 4]; 8];
        parameters[0][1] = role_bits as f32;
        parameters[1] = [
            (images[0] & 0xffff) as f32,
            (images[0] >> 16) as f32,
            (images[1] & 0xffff) as f32,
            (images[1] >> 16) as f32,
        ];
        parameters[2] = [
            (images[2] & 0xffff) as f32,
            (images[2] >> 16) as f32,
            (images[3] & 0xffff) as f32,
            (images[3] >> 16) as f32,
        ];
        match generator {
            Generator::CavityDirt {
                ao_weight,
                curvature_weight,
                curvature_sensitivity,
                threshold,
                softness,
                ..
            } => {
                parameters[0][0] = 0.;
                parameters[0][2] = *threshold;
                parameters[0][3] = *softness;
                parameters[3] = [*ao_weight, *curvature_weight, *curvature_sensitivity, 0.];
            }
            Generator::ConvexEdges {
                sensitivity,
                threshold,
                softness,
                ..
            } => {
                parameters[0][0] = 1.;
                parameters[0][2] = *threshold;
                parameters[0][3] = *softness;
                parameters[3][2] = *sensitivity;
            }
            Generator::Direction {
                direction,
                threshold,
                softness,
                ..
            } => {
                parameters[0][0] = 2.;
                parameters[0][2] = *threshold;
                parameters[0][3] = *softness;
                let length = direction
                    .iter()
                    .map(|v| f64::from(*v).powi(2))
                    .sum::<f64>()
                    .sqrt();
                parameters[4][..3]
                    .copy_from_slice(&direction.map(|v| (f64::from(v) / length) as f32));
            }
            Generator::Position {
                axis,
                mode,
                range,
                softness,
                ..
            } => {
                parameters[0][0] = 3.;
                parameters[0][3] = *softness;
                parameters[3][3] = match mode {
                    PositionMode::Above => 0.,
                    PositionMode::Below => 1.,
                    PositionMode::Band => 2.,
                };
                parameters[4][3] = axis.index() as f32;
                parameters[5][..2].copy_from_slice(range);
            }
        }
        let breakup = generator.breakup();
        parameters[5][2] = breakup.amount;
        parameters[5][3] = breakup.frequency;
        parameters[6] = [
            (breakup.seed & 0xffff) as f32,
            (breakup.seed >> 16) as f32,
            0.,
            0.,
        ];
        parameters[7][..3].copy_from_slice(&position_scale);
        if self.packed_data_len().saturating_add(parameters.len()) > self.resource_limit / 16 {
            return Err("Mesh-aware masks exceed GPU material capacity".into());
        }
        let start = self.data.len() as u32;
        self.data.extend_from_slice(&parameters);
        self.mesh_generators = true;
        Ok(start)
    }
}
