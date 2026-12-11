//! Captured camera projection shared by native authoring and agent strokes.
use super::{AssetProject, CapturedBrushView, Channel};
use glam::{DVec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StencilChannel {
    #[default]
    Luminance,
    Alpha,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StencilSettings {
    pub image: String,
    pub channel: StencilChannel,
    pub inverted: bool,
    pub opacity: f32,
}
impl Default for StencilSettings {
    fn default() -> Self {
        Self {
            image: String::new(),
            channel: StencilChannel::Luminance,
            inverted: false,
            opacity: 1.,
        }
    }
}
impl StencilSettings {
    /// Stencils are linear coverage data, independently of material colour maps.
    pub fn coverage(&self, rgba: [f32; 4]) -> f32 {
        let alpha = rgba[3].clamp(0., 1.);
        let value = match self.channel {
            StencilChannel::Luminance => {
                (rgba[0] * 0.2126 + rgba[1] * 0.7152 + rgba[2] * 0.0722).clamp(0., 1.)
            }
            StencilChannel::Alpha => alpha,
        };
        let value = if self.inverted { 1. - value } else { value };
        value
            * self.opacity
            * if self.channel == StencilChannel::Luminance {
                alpha
            } else {
                1.
            }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectorSettings {
    pub enabled: bool,
    pub stencil: Option<StencilSettings>,
    pub images: BTreeMap<Channel, String>,
    /// Placement in captured viewport fractions, with lower-left origin.
    pub offset: [f32; 2],
    pub scale: [f32; 2],
    pub rotation_degrees: f32,
    pub repeat: bool,
    pub front_faces_only: bool,
    pub height_scale_metres: f32,
    pub height_midpoint: f32,
}
impl Default for ProjectorSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            stencil: None,
            images: BTreeMap::new(),
            offset: [0.; 2],
            scale: [1.; 2],
            rotation_degrees: 0.,
            repeat: false,
            front_faces_only: true,
            height_scale_metres: 0.01,
            height_midpoint: 0.5,
        }
    }
}
fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
impl ProjectorSettings {
    pub fn resource_keys(&self) -> impl Iterator<Item = &str> {
        self.stencil
            .iter()
            .map(|s| s.image.as_str())
            .chain(self.images.values().map(String::as_str))
    }
    pub fn validate(&self) -> Result<(), String> {
        if self
            .offset
            .iter()
            .any(|v| !v.is_finite() || v.abs() > 4096.)
            || self
                .scale
                .iter()
                .any(|v| !v.is_finite() || !(1. / 4096. ..=4096.).contains(&v.abs()))
            || !self.rotation_degrees.is_finite()
            || self.rotation_degrees.abs() > 360.
        {
            return Err("Projector needs finite placement, nonzero scale in ±[1/4096,4096] and rotation in ±360 degrees".into());
        }
        if self.enabled && self.images.is_empty() && self.stencil.is_none() {
            return Err("Choose a stencil or projection image, or turn the projector Off".into());
        }
        if !self.height_scale_metres.is_finite()
            || self.height_scale_metres.abs() > 1.
            || !self.height_midpoint.is_finite()
            || !(0. ..=1.).contains(&self.height_midpoint)
        {
            return Err(
                "Projected height needs a finite scale in ±1 metre and midpoint in 0–1".into(),
            );
        }
        if self.resource_keys().any(|key| !valid_hash(key)) {
            return Err("Projector images require lowercase SHA-256 resource identities".into());
        }
        if self
            .stencil
            .as_ref()
            .is_some_and(|s| !s.opacity.is_finite() || !(0. ..=1.).contains(&s.opacity))
        {
            return Err("Stencil opacity must be in 0–1".into());
        }
        Ok(())
    }
    pub fn heap_bytes(&self) -> usize {
        self.images.len()
            * (std::mem::size_of::<(Channel, String)>() + 4 * std::mem::size_of::<usize>())
            + self.images.values().map(String::capacity).sum::<usize>()
            + self.stencil.as_ref().map_or(0, |s| s.image.capacity())
    }
    /// Inverse placement; outside non-repeating images always has zero coverage.
    pub fn image_uv(&self, view_uv: [f32; 2]) -> Result<Option<[f32; 2]>, String> {
        let mut uv = self.inverse_uv(view_uv)?;
        if self.repeat {
            uv = uv.rem_euclid(DVec2::ONE);
        } else if uv.min_element() < 0. || uv.max_element() > 1. {
            return Ok(None);
        }
        Ok(Some(uv.to_array().map(|v| v as f32)))
    }
    /// Unwrapped coordinates for the view-only repeating overlay.
    pub fn image_uv_unclipped(&self, view_uv: [f32; 2]) -> Result<[f32; 2], String> {
        let mut uv = self.inverse_uv(view_uv)?;
        if self.repeat {
            uv -= self.inverse_uv([0.5, 0.5])?.floor();
        }
        Ok(uv.to_array().map(|v| v as f32))
    }
    fn inverse_uv(&self, view_uv: [f32; 2]) -> Result<DVec2, String> {
        self.validate()?;
        if view_uv.iter().any(|v| !v.is_finite()) {
            return Err("Projector position must be finite".into());
        }
        let delta = DVec2::from(view_uv.map(f64::from))
            - DVec2::splat(0.5)
            - DVec2::from(self.offset.map(f64::from));
        let (sin, cos) = (-f64::from(self.rotation_degrees).to_radians()).sin_cos();
        let uv = DVec2::new(cos * delta.x - sin * delta.y, sin * delta.x + cos * delta.y)
            / DVec2::from(self.scale.map(f64::from))
            + DVec2::splat(0.5);
        if !uv.is_finite() {
            return Err("Projector placement is not representable".into());
        }
        Ok(uv)
    }
    pub fn capture(
        &self,
        mesh_hash: &str,
        view: CapturedBrushView,
    ) -> Result<Option<StrokeProjector>, String> {
        self.validate()?;
        if !self.enabled {
            return Ok(None);
        }
        if !valid_hash(mesh_hash) {
            return Err("Projector needs the current mesh identity".into());
        }
        view.camera.validate()?;
        super::geometry::validate_size(view.viewport)?;
        if !view.camera.matrix(view.viewport).is_finite() {
            return Err("Captured projector matrix is not finite".into());
        }
        Ok(Some(StrokeProjector {
            mesh_hash: mesh_hash.into(),
            view,
            settings: self.clone(),
        }))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StrokeProjector {
    pub mesh_hash: String,
    pub view: CapturedBrushView,
    pub settings: ProjectorSettings,
}
impl StrokeProjector {
    pub fn validate(&self, project: &AssetProject) -> Result<(), String> {
        self.settings
            .capture(&self.mesh_hash, self.view.clone())?
            .ok_or("A captured stroke projector must be enabled")?;
        if self.mesh_hash != project.mesh.sha256 {
            return Err("Projector mesh changed; capture the current camera and mesh again".into());
        }
        if self
            .settings
            .resource_keys()
            .any(|key| !project.resources.contains_key(key))
        {
            return Err(
                "Projector image unavailable; restore its resource or clear the projector".into(),
            );
        }
        Ok(())
    }
    pub fn project_uv(
        &self,
        position: [f32; 3],
        normal: [f32; 3],
    ) -> Result<Option<[f32; 2]>, String> {
        self.view.camera.validate()?;
        super::geometry::validate_size(self.view.viewport)?;
        let point = Vec3::from(position);
        let normal = Vec3::from(normal);
        if !point.is_finite() || !normal.is_finite() {
            return Err("Projector surface must be finite".into());
        }
        if self.settings.front_faces_only
            && normal.dot(Vec3::from(self.view.camera.eye) - point) <= 0.
        {
            return Ok(None);
        }
        let clip =
            self.view.camera.matrix(self.view.viewport) * Vec4::new(point.x, point.y, point.z, 1.);
        if !clip.is_finite() {
            return Err("Projector position is not representable".into());
        }
        if clip.w <= 0.
            || clip.z < 0.
            || clip.z > clip.w
            || clip.x.abs() > clip.w
            || clip.y.abs() > clip.w
        {
            return Ok(None);
        }
        self.settings
            .image_uv([(clip.x / clip.w + 1.) * 0.5, (clip.y / clip.w + 1.) * 0.5])
    }
}

pub(crate) struct PreviewImage {
    pub key: String,
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}
type PreviewReply = (
    String,
    std::sync::mpsc::Receiver<Result<PreviewImage, String>>,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
);
#[derive(Default)]
pub(crate) struct PreviewWorker {
    pending: Option<PreviewReply>,
}
impl PreviewWorker {
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn cancel(&self) {
        if let Some((_, _, cancel)) = &self.pending {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
    pub fn poll(&mut self) -> Option<(String, Result<PreviewImage, String>)> {
        let (key, receiver, _) = self.pending.as_ref()?;
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("Projector preview worker stopped".into())
            }
        };
        let key = key.clone();
        self.pending = None;
        Some((key, result))
    }
    pub fn request(
        &mut self,
        key: String,
        resource: std::sync::Arc<super::Resource>,
        stencil: Option<StencilSettings>,
    ) -> Result<(), String> {
        if self.pending.is_some() {
            return Ok(());
        }
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let output_key = key.clone();
        std::thread::Builder::new()
            .name("projector-preview".into())
            .spawn(move || {
                let result = preview_image(output_key, &resource, stencil.as_ref(), &|| {
                    worker_cancel.load(std::sync::atomic::Ordering::Relaxed)
                });
                let _ = sender.send(result);
            })
            .map_err(|e| e.to_string())?;
        self.pending = Some((key, receiver, cancel));
        Ok(())
    }
}
impl Drop for PreviewWorker {
    fn drop(&mut self) {
        self.cancel();
    }
}
fn preview_image(
    key: String,
    resource: &super::Resource,
    stencil: Option<&StencilSettings>,
    cancel: &dyn Fn() -> bool,
) -> Result<PreviewImage, String> {
    if cancel() {
        return Err("Projector preview cancelled".into());
    }
    if resource.bytes.len() > 128 * 1024 * 1024 {
        return Err("Projector preview source exceeds 128 MiB".into());
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(resource.bytes.as_slice()))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(64 * 1024 * 1024);
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    reader.limits(limits);
    let decoded = reader
        .decode()
        .map_err(|e| format!("Projector preview: {e}"))?;
    if cancel() {
        return Err("Projector preview cancelled".into());
    }
    let thumb = if let Some(stencil) = stencil {
        let mut coverage = decoded.into_rgba8();
        for (index, pixel) in coverage
            .as_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .enumerate()
        {
            if index % 1024 == 0 && cancel() {
                return Err("Projector preview cancelled".into());
            }
            let coverage = stencil.coverage([
                pixel[0] as f32 / 255.,
                pixel[1] as f32 / 255.,
                pixel[2] as f32 / 255.,
                pixel[3] as f32 / 255.,
            ]);
            pixel.copy_from_slice(&[255, 255, 255, (coverage.clamp(0., 1.) * 255.).round() as u8]);
        }
        image::imageops::thumbnail(&coverage, 512, 512)
    } else {
        decoded.thumbnail(512, 512).into_rgba8()
    };
    let size = [thumb.width() as usize, thumb.height() as usize];
    let rgba = thumb.into_raw();
    if cancel() {
        return Err("Projector preview cancelled".into());
    }
    Ok(PreviewImage { key, size, rgba })
}
