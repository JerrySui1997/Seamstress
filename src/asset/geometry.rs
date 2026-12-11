//! GPU-independent camera geometry.
use super::mesh::MeshAsset;
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub up: [f32; 3],
    pub vertical_fov_degrees: f32,
    pub near: f32,
    pub far: f32,
}
impl Camera {
    /// Project to top-left pixel-edge coordinates and camera-forward depth.
    pub fn project_pixel(
        &self,
        position: [f32; 3],
        viewport: [u32; 2],
    ) -> Result<([f32; 2], f32), String> {
        self.validate()?;
        validate_size(viewport)?;
        let point = Vec3::from(position);
        let depth = (point - Vec3::from(self.eye))
            .dot((Vec3::from(self.target) - Vec3::from(self.eye)).normalize());
        if !point.is_finite() || !depth.is_finite() || depth < self.near || depth > self.far {
            return Err("Brush anchor lies outside captured camera depth".into());
        }
        let projected = self.matrix(viewport).project_point3(point);
        let pixel = [
            (projected.x + 1.) * 0.5 * viewport[0] as f32,
            (1. - projected.y) * 0.5 * viewport[1] as f32,
        ];
        if !projected.is_finite()
            || pixel[0] < 0.
            || pixel[1] < 0.
            || pixel[0] > viewport[0] as f32
            || pixel[1] > viewport[1] as f32
        {
            return Err("Brush anchor lies outside captured viewport".into());
        }
        Ok((pixel, depth))
    }
    pub fn framed(mesh: &MeshAsset) -> Self {
        let (lo, hi) = mesh.bounds();
        let center = (Vec3::from(lo) + Vec3::from(hi)) * 0.5;
        let radius = (Vec3::from(hi) - Vec3::from(lo)).length().max(0.01) * 0.5;
        Self {
            eye: (center + Vec3::new(0.8, 0.5, 1.8).normalize() * radius * 3.).to_array(),
            target: center.to_array(),
            up: [0., 1., 0.],
            vertical_fov_degrees: 45.,
            near: radius * 0.01,
            far: radius * 10.,
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        let eye = Vec3::from(self.eye);
        let delta = Vec3::from(self.target) - eye;
        let up = Vec3::from(self.up);
        if !eye.is_finite()
            || !delta.is_finite()
            || !up.is_finite()
            || delta.length_squared() < 1e-12
            || delta
                .normalize()
                .cross(up.normalize_or_zero())
                .length_squared()
                < 1e-8
            || !self.vertical_fov_degrees.is_finite()
            || !(1.0..=170.).contains(&self.vertical_fov_degrees)
            || !self.near.is_finite()
            || !self.far.is_finite()
            || self.near < 1e-6
            || self.far > 1e12
            || self.far <= self.near
            || self.far / self.near > 1e7
        {
            return Err("Camera needs finite eye/target, independent up, 1–170 degree field of view and positive near < far (ratio <= 1e7)".into());
        }
        Ok(())
    }
    pub(crate) fn matrix(&self, size: [u32; 2]) -> Mat4 {
        Mat4::perspective_rh(
            self.vertical_fov_degrees.to_radians(),
            size[0] as f32 / size[1] as f32,
            self.near,
            self.far,
        ) * Mat4::look_at_rh(self.eye.into(), self.target.into(), self.up.into())
    }
    /// Pixel-edge coordinates: (0,0) is top-left; use x+0.5,y+0.5 for pixel centers.
    pub fn ray(&self, pixel: [f32; 2], size: [u32; 2]) -> Result<([f32; 3], [f32; 3]), String> {
        self.validate()?;
        validate_size(size)?;
        if pixel.iter().any(|v| !v.is_finite())
            || pixel[0] < 0.
            || pixel[1] < 0.
            || pixel[0] > size[0] as f32
            || pixel[1] > size[1] as f32
        {
            return Err("Ray pixel lies outside viewport".into());
        }
        let inv = self.matrix(size).inverse();
        let world = inv.project_point3(Vec3::new(
            2. * pixel[0] / size[0] as f32 - 1.,
            1. - 2. * pixel[1] / size[1] as f32,
            0.,
        ));
        let direction = (world - Vec3::from(self.eye)).normalize();
        if !direction.is_finite() {
            return Err("Camera precision cannot resolve a finite ray; move the camera nearer the mesh scale".into());
        }
        Ok((self.eye, direction.to_array()))
    }
}
pub(crate) fn validate_size(s: [u32; 2]) -> Result<(), String> {
    if s.contains(&0)
        || s.iter().any(|v| *v > 4096)
        || u64::from(s[0]) * u64::from(s[1]) > 16_000_000
    {
        Err("Viewport must be 1–4096 per axis and at most 16 million pixels".into())
    } else {
        Ok(())
    }
}
