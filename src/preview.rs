//! Material inspection state. Preview controls never change authored colour pixels.
use crate::document::SourceAsset;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapSlot {
    Normal,
    Roughness,
    Metallic,
    Height,
    Occlusion,
}
impl MapSlot {
    pub const ALL: [Self; 5] = [
        Self::Normal,
        Self::Roughness,
        Self::Metallic,
        Self::Height,
        Self::Occlusion,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal (+Y)",
            Self::Roughness => "Roughness",
            Self::Metallic => "Metallic",
            Self::Height => "Height (bump only)",
            Self::Occlusion => "Occlusion",
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Material {
    pub maps: BTreeMap<MapSlot, Arc<SourceAsset>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Sphere,
    Plane,
    Cube,
    Relief,
}

/// Static renderer texture allocation bound including mips; not measured driver VRAM.
pub const MAX_PREVIEW_TEXTURE_BYTES: usize = 6 * 2048 * 2048 * 4 * 4 / 3;

pub fn effective_height_strength(settings: &PreviewSettings, generated: bool) -> f32 {
    if generated || settings.shape == Shape::Relief {
        0.
    } else {
        settings.height_strength
    }
}

/// Preserve aspect ratio and keep every reconstruction display channel bounded.
pub fn bounded_dimensions(width: usize, height: usize) -> [usize; 2] {
    bounded_dimensions_with_limit(width, height, 2048)
}
pub fn bounded_dimensions_with_limit(width: usize, height: usize, max_side: usize) -> [usize; 2] {
    let scale = (max_side.clamp(1, 2048) as f64 / width.max(height).max(1) as f64).min(1.);
    [
        (width as f64 * scale).round().max(1.) as usize,
        (height as f64 * scale).round().max(1.) as usize,
    ]
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PreviewSettings {
    pub shape: Shape,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub pan: [f32; 2],
    pub tiling: f32,
    pub light_angle: f32,
    pub exposure: f32,
    pub roughness: f32,
    pub metallic: f32,
    pub normal_strength: f32,
    pub height_strength: f32,
    pub unlit: bool,
    pub light: u32,
}
impl Default for PreviewSettings {
    fn default() -> Self {
        Self {
            shape: Shape::Sphere,
            yaw: 0.4,
            pitch: 0.22,
            distance: 3.5,
            pan: [0.; 2],
            tiling: 2.,
            light_angle: -0.65,
            exposure: 0.,
            roughness: 0.65,
            metallic: 0.,
            normal_strength: 1.,
            height_strength: 0.,
            unlit: false,
            light: 0,
        }
    }
}
impl PreviewSettings {
    pub fn reset_camera(&mut self) {
        self.yaw = 0.4;
        self.pitch = 0.22;
        self.distance = 3.5;
        self.pan = [0.; 2];
    }
    pub fn validate(&self) -> Result<(), String> {
        for (v, lo, hi) in [
            (self.yaw, -100., 100.),
            (self.pitch, -1.45, 1.45),
            (self.distance, 1.6, 8.),
            (self.tiling, 0.25, 12.),
            (self.light_angle, -100., 100.),
            (self.exposure, -3., 3.),
            (self.roughness, 0.04, 1.),
            (self.metallic, 0., 1.),
            (self.normal_strength, 0., 3.),
            (self.height_strength, 0., 0.15),
            (self.pan[0], -10., 10.),
            (self.pan[1], -10., 10.),
        ] {
            if !v.is_finite() || v < lo || v > hi {
                return Err("Preview parameter is outside its supported range".into());
            }
        }
        if self.light > 2 {
            return Err("Unknown lighting preset".into());
        }
        Ok(())
    }
}
