//! Authored object-space projection frames; image evaluation remains on the GPU.
use super::mesh::MeshAsset;
use glam::{DMat3, DVec3};
use serde::{Deserialize, Serialize};

/// New mapping data remains versioned even when its layer is disabled.
pub(crate) fn uses_project(project: &super::AssetProject) -> bool {
    project.texture_sets.iter().flat_map(|set| &set.layers).any(|layer| {
        matches!(&layer.operation, super::MaterialOperation::Projection { mapping, .. } if !mapping.is_uv())
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
    #[default]
    Z,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    pub origin: [f32; 3],
    /// Object rotations in degrees: X first, then Y, then Z.
    pub rotation_degrees: [f32; 3],
    /// Positive tile lengths in object metres, before the layer's UV transform.
    pub tile_size: [f32; 3],
}
impl Transform {
    pub fn for_mesh(mesh: &MeshAsset) -> Self {
        let (low, high) = mesh.bounds();
        let size = low
            .iter()
            .zip(high)
            .map(|(a, b)| b - a)
            .fold(0_f32, f32::max)
            .max(0.000004)
            * 0.25;
        Self {
            origin: std::array::from_fn(|i| low[i] * 0.5 + high[i] * 0.5),
            rotation_degrees: [0.; 3],
            tile_size: [size; 3],
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        if self
            .origin
            .iter()
            .chain(&self.rotation_degrees)
            .any(|v| !v.is_finite())
            || self
                .tile_size
                .iter()
                .any(|v| !v.is_finite() || *v < 0.000001 || !v.recip().is_finite())
        {
            return Err("Object projection needs finite origin/rotation and positive tile sizes of at least 0.000001 metres".into());
        }
        Ok(())
    }
    pub(crate) fn rotation(&self) -> DMat3 {
        let [x, y, z] = self.rotation_degrees.map(|v| f64::from(v).to_radians());
        DMat3::from_rotation_z(z) * DMat3::from_rotation_y(y) * DMat3::from_rotation_x(x)
    }
    pub(crate) fn local(&self, point: [f32; 3]) -> DVec3 {
        self.rotation().transpose()
            * (DVec3::from(point.map(f64::from)) - DVec3::from(self.origin.map(f64::from)))
            / DVec3::from(self.tile_size.map(f64::from))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HeightTransfer {
    pub scale_metres: f32,
    pub midlevel: f32,
}
impl Default for HeightTransfer {
    fn default() -> Self {
        Self {
            scale_metres: 0.01,
            midlevel: 0.5,
        }
    }
}
impl HeightTransfer {
    pub fn validate(self) -> Result<(), String> {
        if !self.scale_metres.is_finite()
            || self.scale_metres.abs() > 10.
            || !self.midlevel.is_finite()
            || !(0.0..=1.0).contains(&self.midlevel)
        {
            return Err(
                "Projected height needs a finite scale within ±10 metres and a 0–1 midlevel".into(),
            );
        }
        Ok(())
    }
}

fn sharpness() -> f32 {
    4.
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Mapping {
    #[default]
    Uv,
    ObjectPlanar {
        axis: Axis,
        transform: Transform,
        #[serde(default)]
        height: HeightTransfer,
    },
    Triplanar {
        transform: Transform,
        #[serde(default = "sharpness")]
        blend_sharpness: f32,
        #[serde(default)]
        height: HeightTransfer,
    },
}
impl<'de> Deserialize<'de> for Mapping {
    fn deserialize<D: serde::Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        // Empty struct form rejects fields that a tagged unit variant ignores.
        #[derive(Deserialize)]
        #[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
        enum Wire {
            Uv {},
            ObjectPlanar {
                axis: Axis,
                transform: Transform,
                #[serde(default)]
                height: HeightTransfer,
            },
            Triplanar {
                transform: Transform,
                #[serde(default = "sharpness")]
                blend_sharpness: f32,
                #[serde(default)]
                height: HeightTransfer,
            },
        }
        Ok(match Wire::deserialize(input)? {
            Wire::Uv {} => Self::Uv,
            Wire::ObjectPlanar {
                axis,
                transform,
                height,
            } => Self::ObjectPlanar {
                axis,
                transform,
                height,
            },
            Wire::Triplanar {
                transform,
                blend_sharpness,
                height,
            } => Self::Triplanar {
                transform,
                blend_sharpness,
                height,
            },
        })
    }
}
impl Mapping {
    pub fn is_uv(&self) -> bool {
        matches!(self, Self::Uv)
    }
    pub fn for_mesh(mesh: &MeshAsset, triplanar: bool) -> Self {
        if triplanar {
            Self::Triplanar {
                transform: Transform::for_mesh(mesh),
                blend_sharpness: sharpness(),
                height: Default::default(),
            }
        } else {
            Self::ObjectPlanar {
                axis: Axis::Z,
                transform: Transform::for_mesh(mesh),
                height: Default::default(),
            }
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Uv => Ok(()),
            Self::ObjectPlanar {
                transform, height, ..
            } => {
                transform.validate()?;
                height.validate()
            }
            Self::Triplanar {
                transform,
                blend_sharpness,
                height,
            } => {
                transform.validate()?;
                height.validate()?;
                if !blend_sharpness.is_finite() || !(1.0..=64.0).contains(blend_sharpness) {
                    return Err("Triplanar blend sharpness must be between 1 and 64".into());
                }
                Ok(())
            }
        }
    }
    /// Seven vec4s; descriptor addresses and tangent-table addresses use exact
    /// integer words/16-bit limbs rather than lossy float-packed bit patterns.
    pub(crate) fn descriptor(&self, tangent_base: Option<u32>) -> Result<[[f32; 4]; 7], String> {
        self.validate()?;
        let (kind, transform, height, sharpness) = match self {
            Self::Uv => return Err("UV mapping uses the existing projection descriptor".into()),
            Self::ObjectPlanar {
                axis,
                transform,
                height,
            } => (
                match axis {
                    Axis::X => 1.,
                    Axis::Y => 2.,
                    Axis::Z => 3.,
                },
                transform,
                *height,
                0.,
            ),
            Self::Triplanar {
                transform,
                blend_sharpness,
                height,
            } => (4., transform, *height, *blend_sharpness),
        };
        let tangent_base = tangent_base.unwrap_or(u32::MAX);
        let rotation = transform.rotation();
        let mut data = [[0.; 4]; 7];
        data[0] = [
            kind,
            sharpness,
            (tangent_base & 0xffff) as f32,
            (tangent_base >> 16) as f32,
        ];
        for axis in 0..3 {
            let direction = rotation.col(axis);
            data[axis + 1] = [
                direction.x as f32,
                direction.y as f32,
                direction.z as f32,
                transform.tile_size[axis].recip(),
            ];
        }
        data[4] = [
            transform.origin[0],
            transform.origin[1],
            transform.origin[2],
            0.,
        ];
        data[5] = [height.scale_metres, height.midlevel, 0., 0.];
        data[6] = [
            transform.tile_size[0],
            transform.tile_size[1],
            transform.tile_size[2],
            0.,
        ];
        Ok(data)
    }
}

#[cfg(test)]
#[path = "object_projection_tests.rs"]
mod tests;
