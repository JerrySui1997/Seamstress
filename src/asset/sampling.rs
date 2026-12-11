//! Immutable material sampling for clone-below, blur and smudge strokes.
use super::{AssetProject, Channel, MaterialOperation, TextureSet};
use crate::pixels::Pixels;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
mod capture;
mod geometry;
#[cfg(test)]
mod tests;
pub(crate) use capture::prepare;
pub(crate) fn heap_bytes(stroke: &super::Stroke) -> usize {
    stroke.sampling.as_ref().map_or(0, |s| {
        s.knots.capacity() * 16 + s.capture.as_ref().map_or(0, SourceCapture::heap_bytes)
    })
}

/// UV arc length makes pull independent of input packet density. Restart at UV
/// islands so a seam jump is not interpreted as a drag across the whole atlas.
pub(crate) fn smudge_knots(
    project: &AssetProject,
    stroke: &super::Stroke,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<[f32; 4]>, String> {
    use super::StrokePath;
    let mut points = Vec::<([f32; 2], u32)>::new();
    match &stroke.path {
        StrokePath::Uv { points: input } => points.extend(input.iter().map(|p| ([p[0], p[1]], 0))),
        StrokePath::UvStabilized(path) => {
            points.extend(path.dabs.iter().map(|d| ([d.point[0], d.point[1]], 0)))
        }
        StrokePath::UvPolygon { .. } => return Err("Smudge requires a brush path".into()),
        path => {
            let membership = project.mesh.uv_islands_cancellable(cancel)?;
            let mut samples = Vec::new();
            if let StrokePath::SurfaceStabilized(path) = path {
                samples.extend(path.dabs.iter().map(|d| &d.point));
            } else {
                samples.extend(path.surface_points().ok_or("Unsupported smudge path")?);
            }
            for (index, p) in samples.iter().enumerate() {
                if index % 1024 == 0 && cancel() {
                    return Err("Smudge preparation cancelled".into());
                }
                let hit =
                    project
                        .mesh
                        .surface_point(&project.mesh.sha256, p.triangle, p.barycentric)?;
                points.push((hit.uv, membership[p.triangle as usize]));
            }
        }
    }
    if points.len() > 100_000 {
        return Err("Smudge path exceeds 100000 knots".into());
    }
    let mut output: Vec<[f32; 4]> = Vec::with_capacity(points.len().min(4097));
    let mut run = 0u32;
    let mut distance = 0f64;
    for (index, &(uv, island)) in points.iter().enumerate() {
        if index % 1024 == 0 && cancel() {
            return Err("Smudge preparation cancelled".into());
        }
        if index > 0 {
            let (previous, old_island) = points[index - 1];
            if island != old_island {
                run += 1;
                distance = 0.;
            } else {
                distance += glam::DVec2::new(
                    f64::from(uv[0] - previous[0]) * f64::from(stroke.reference_resolution[0]),
                    f64::from(uv[1] - previous[1]) * f64::from(stroke.reference_resolution[1]),
                )
                .length();
            }
        }
        if !distance.is_finite() || distance > f32::MAX as f64 {
            return Err("Smudge path length is not representable".into());
        }
        output.push([uv[0], uv[1], distance as f32, run as f32]);
        if output.len() >= 3 {
            let n = output.len();
            let (a, b, c) = (output[n - 3], output[n - 2], output[n - 1]);
            let ab = glam::DVec2::new(f64::from(b[0] - a[0]), f64::from(b[1] - a[1]));
            let bc = glam::DVec2::new(f64::from(c[0] - b[0]), f64::from(c[1] - b[1]));
            if a[3] == c[3]
                && ab.dot(bc) >= 0.
                && ab.perp_dot(bc).abs() <= 1e-9 * (ab.length() * bc.length()).max(1e-16)
            {
                output.remove(n - 2);
            }
        }
        if output.len() > 4096 {
            return Err("Smudge path exceeds 4096 bends; shorten the gesture".into());
        }
    }
    Ok(output)
}

pub const MAGIC: &[u8; 8] = b"TWSAMP01";
const HEADER: usize = 24;
pub const MAX_SOURCE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SamplingSettings {
    pub blur_radius_texels: f32,
    pub smudge_pull: f32,
}
impl Default for SamplingSettings {
    fn default() -> Self {
        Self {
            blur_radius_texels: 4.,
            smudge_pull: 0.5,
        }
    }
}
impl SamplingSettings {
    pub fn validate(&self) -> Result<(), String> {
        if !self.blur_radius_texels.is_finite()
            || !(0.25..=64.).contains(&self.blur_radius_texels)
            || !self.smudge_pull.is_finite()
            || !(0. ..=1.).contains(&self.smudge_pull)
        {
            return Err(
                "Sampling needs a blur radius of 0.25–64 reference texels and smudge pull of 0–1"
                    .into(),
            );
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StrokeSampling {
    pub settings: SamplingSettings,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub knots: Vec<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture: Option<SourceCapture>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceCapture {
    pub mesh_hash: String,
    pub texture_set_id: u64,
    pub layer_id: u64,
    pub source_revision: u64,
    pub resolution: [u32; 2],
    /// Top-left texel rectangle, right/bottom exclusive, in the original source.
    pub rect: [u32; 4],
    pub images: BTreeMap<Channel, String>,
}
impl SourceCapture {
    pub fn image_uv(&self, uv: [f32; 2]) -> Result<[f32; 2], String> {
        let [left, top, right, bottom] = self.rect;
        super::validate_resolution(self.resolution)?;
        if left >= right
            || top >= bottom
            || right > self.resolution[0]
            || bottom > self.resolution[1]
            || uv.iter().any(|v| !v.is_finite())
        {
            return Err("Invalid sampled source rectangle or UV".into());
        }
        Ok([
            (uv[0] * self.resolution[0] as f32 - left as f32) / (right - left) as f32,
            (uv[1] * self.resolution[1] as f32 - (self.resolution[1] - bottom) as f32)
                / (bottom - top) as f32,
        ])
    }
    pub fn validate(&self, project: &AssetProject) -> Result<(), String> {
        self.image_uv([0., 0.])?;
        if self.mesh_hash != project.mesh.sha256
            || self.texture_set_id == 0
            || self.layer_id == 0
            || self.images.is_empty()
        {
            return Err(
                "Sampled stroke needs its captured mesh, source target and channel images".into(),
            );
        }
        let mut bytes = 0usize;
        for (&channel, key) in &self.images {
            let resource = project
                .resources
                .get(key)
                .ok_or("Sampled source unavailable; restore its resource")?;
            let (size, semantic) = map_header(&resource.bytes)?;
            if semantic != channel
                || size != [self.rect[2] - self.rect[0], self.rect[3] - self.rect[1]]
            {
                return Err("Sampled image channel or rectangle does not match its capture".into());
            }
            bytes = bytes
                .checked_add(resource.bytes.len())
                .ok_or("Sampled source size overflow")?;
        }
        if bytes > MAX_SOURCE_BYTES {
            return Err(
                "Captured source exceeds 32 MiB; shorten the gesture or select fewer channels"
                    .into(),
            );
        }
        Ok(())
    }
    pub fn heap_bytes(&self) -> usize {
        self.mesh_hash.capacity()
            + self.images.len()
                * (std::mem::size_of::<(Channel, String)>() + 4 * std::mem::size_of::<usize>())
            + self.images.values().map(String::capacity).sum::<usize>()
    }
}

/// Retain the visible prefix, including earlier marks on the selected Paint layer.
/// Close its containing groups normally, preserving group masks/opacity/blending.
pub fn prefix_project(
    project: &AssetProject,
    set_id: u64,
    layer_id: u64,
    include_target: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<AssetProject, String> {
    let set = project.texture_set(set_id)?;
    if !matches!(
        project.layer(set_id, layer_id)?.operation,
        MaterialOperation::Paint { .. }
    ) {
        return Err("Select a Paint layer for material sampling".into());
    }
    fn collect(
        set: &TextureSet,
        parent: Option<u64>,
        target: u64,
        include_target: bool,
        keep: &mut BTreeSet<u64>,
        cancel: &dyn Fn() -> bool,
    ) -> Result<bool, String> {
        for layer in set.layers.iter().filter(|l| l.parent == parent) {
            if cancel() {
                return Err("Material source capture cancelled".into());
            }
            if layer.id == target {
                if include_target {
                    keep.insert(layer.id);
                }
                return Ok(true);
            }
            keep.insert(layer.id);
            if matches!(layer.operation, MaterialOperation::Group)
                && collect(set, Some(layer.id), target, include_target, keep, cancel)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
    let mut keep = BTreeSet::new();
    if !collect(set, None, layer_id, include_target, &mut keep, cancel)? {
        return Err("Paint target is not in the material tree".into());
    }
    let mut candidate = project.clone();
    candidate
        .texture_sets
        .iter_mut()
        .find(|s| s.id == set_id)
        .ok_or("Unknown texture set")?
        .layers
        .retain(|l| keep.contains(&l.id));
    Ok(candidate)
}

pub(crate) fn map_header(bytes: &[u8]) -> Result<([u32; 2], Channel), String> {
    if bytes.len() < HEADER || &bytes[..8] != MAGIC {
        return Err("Invalid captured material image header".into());
    }
    let word = |start| u32::from_le_bytes(bytes[start..start + 4].try_into().unwrap());
    let size = [word(8), word(12)];
    super::validate_resolution(size)?;
    let channel = *Channel::ALL
        .get(word(16) as usize)
        .ok_or("Unknown captured image channel")?;
    if word(20) != 0 {
        return Err("Unsupported captured image flags".into());
    }
    let expected = (size[0] as usize)
        .checked_mul(size[1] as usize)
        .and_then(|n| n.checked_mul(16))
        .and_then(|n| n.checked_add(HEADER))
        .ok_or("Captured image size overflow")?;
    if bytes.len() != expected {
        return Err("Captured image length does not match its dimensions".into());
    }
    Ok((size, channel))
}
pub fn encode_map(
    pixels: &Pixels,
    channel: Channel,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<u8>, String> {
    let width = u32::try_from(pixels.width).map_err(|_| "Captured image width overflow")?;
    let height = u32::try_from(pixels.height).map_err(|_| "Captured image height overflow")?;
    super::validate_resolution([width, height])?;
    let samples = pixels
        .width
        .checked_mul(pixels.height)
        .and_then(|n| n.checked_mul(4))
        .ok_or("Captured image size overflow")?;
    let size = samples
        .checked_mul(4)
        .and_then(|n| n.checked_add(HEADER))
        .ok_or("Captured image size overflow")?;
    if pixels.channels != 4 || pixels.data.len() != samples || size > MAX_SOURCE_BYTES {
        return Err("Captured image exceeds storage bounds".into());
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size)
        .map_err(|_| "Captured image allocation failed")?;
    bytes.extend_from_slice(MAGIC);
    for word in [width, height, channel as u32, 0] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    for (index, value) in pixels.data.iter().enumerate() {
        if index % 4096 == 0 && cancel() {
            return Err("Material source capture cancelled".into());
        }
        if !value.is_finite() {
            return Err("Captured material contains non-finite values".into());
        }
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    Ok(bytes)
}
pub type DecodedMap = ([u32; 2], Channel, Vec<[f32; 4]>);

pub fn decode_map(
    bytes: &[u8],
    limit: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<DecodedMap, String> {
    if bytes.len() > limit || bytes.len() > MAX_SOURCE_BYTES {
        return Err("Captured image exceeds material capacity".into());
    }
    let (size, channel) = map_header(bytes)?;
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(size[0] as usize * size[1] as usize)
        .map_err(|_| "Captured image allocation failed")?;
    for (index, pixel) in bytes[HEADER..].as_chunks::<16>().0.iter().enumerate() {
        if index % 1024 == 0 && cancel() {
            return Err("Material source capture cancelled".into());
        }
        let value = std::array::from_fn(|i| {
            f32::from_le_bytes(pixel[i * 4..i * 4 + 4].try_into().unwrap())
        });
        if value.iter().any(|v| !v.is_finite()) {
            return Err("Captured material contains non-finite values".into());
        }
        pixels.push(value);
    }
    Ok((size, channel, pixels))
}
