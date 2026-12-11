//! CPU-only immutable mesh and opacity picking, shared with authoring workers.
use super::{AssetProject, Channel, mesh::MeshAsset, runtime::MaterialMaps};
use glam::Vec3;
use std::{collections::BTreeMap, sync::Arc};
/// Immutable CPU picking inputs. Keeps geometry and opacity only, never layers/resources.
pub struct PickSnapshot {
    hidden_parts: Vec<u32>,
    hidden_faces: Vec<u32>,
    mesh: Arc<MeshAsset>,
    sets: BTreeMap<u32, u64>,
    opacity: BTreeMap<u64, Arc<crate::pixels::Pixels>>,
    opaque: bool,
    scene_epoch: u64,
}
impl PickSnapshot {
    pub(crate) fn metadata_bytes(&self) -> usize {
        use super::stabilization::control::json::tree_storage;
        std::mem::size_of::<Self>()
            + 2 * std::mem::size_of::<usize>()
            + tree_storage::<u32, u64>(self.sets.len())
            + tree_storage::<u64, Arc<crate::pixels::Pixels>>(self.opacity.len())
            + self.hidden_parts.capacity().saturating_mul(4)
            + self.hidden_faces.capacity().saturating_mul(4)
    }
    pub(crate) fn mesh(&self) -> &Arc<MeshAsset> {
        &self.mesh
    }
    pub fn pick_captured(
        &self,
        pixel: [f32; 2],
        size: [u32; 2],
        camera: &super::geometry::Camera,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Option<super::mesh::SurfacePoint>, String> {
        self.pick_with_hidden_geometry(
            pixel,
            size,
            camera,
            &self.hidden_parts,
            &self.hidden_faces,
            cancel,
        )
    }
    pub(crate) fn pick_with_hidden_geometry(
        &self,
        pixel: [f32; 2],
        size: [u32; 2],
        camera: &super::geometry::Camera,
        hidden_parts: &[u32],
        hidden_faces: &[u32],
        cancel: &dyn Fn() -> bool,
    ) -> Result<Option<super::mesh::SurfacePoint>, String> {
        pick_geometry_with_opacity_cancellable(
            &self.mesh,
            &|material| self.sets.get(&material).copied(),
            pixel,
            size,
            camera,
            hidden_parts,
            hidden_faces,
            &|set, uv| {
                if self.opaque {
                    Ok(1.)
                } else {
                    Ok(sample_opacity(
                        self.opacity
                            .get(&set)
                            .ok_or("Missing picked opacity")?
                            .as_ref(),
                        uv,
                    ))
                }
            },
            cancel,
        )
    }
    pub fn from_scene(
        project: &AssetProject,
        maps: &MaterialMaps,
        opaque: bool,
        scene_epoch: u64,
    ) -> Result<Arc<Self>, String> {
        let mut opacity = BTreeMap::new();
        if !opaque {
            for set in &project.texture_sets {
                let map = maps
                    .get(&set.id)
                    .and_then(|maps| maps.maps.get(&Channel::Opacity))
                    .ok_or("Surface picking is awaiting its opacity observation")?;
                if map.width == 0
                    || map.height == 0
                    || map.channels != 4
                    || map
                        .width
                        .checked_mul(map.height)
                        .and_then(|len| len.checked_mul(4))
                        != Some(map.data.len())
                {
                    return Err("Invalid picked opacity map".into());
                }
                opacity.insert(set.id, map.clone());
            }
        }
        Ok(Arc::new(Self {
            hidden_parts: Vec::new(),
            hidden_faces: Vec::new(),
            mesh: project.mesh.clone(),
            sets: project
                .texture_sets
                .iter()
                .map(|set| (set.material, set.id))
                .collect(),
            opacity,
            opaque,
            scene_epoch,
        }))
    }
    pub(crate) fn with_hidden_geometry(
        self: &Arc<Self>,
        parts: &[u32],
        faces: &[u32],
    ) -> Result<Arc<Self>, String> {
        validate_hidden_geometry(&self.mesh, parts, faces)?;
        if self.hidden_parts == parts && self.hidden_faces == faces {
            return Ok(self.clone());
        }
        Ok(Arc::new(Self {
            mesh: self.mesh.clone(),
            sets: self.sets.clone(),
            opacity: self.opacity.clone(),
            opaque: self.opaque,
            scene_epoch: self.scene_epoch,
            hidden_parts: parts.to_vec(),
            hidden_faces: faces.to_vec(),
        }))
    }
    pub(crate) fn opacity_leases(&self) -> Vec<(usize, u64)> {
        self.opacity
            .values()
            .map(|map| {
                (
                    Arc::as_ptr(map) as usize,
                    (map.data.capacity() as u64).saturating_mul(4),
                )
            })
            .collect()
    }
    pub(crate) fn scene_epoch(&self) -> u64 {
        self.scene_epoch
    }
}

pub(crate) fn validate_hidden_geometry(
    mesh: &MeshAsset,
    parts: &[u32],
    faces: &[u32],
) -> Result<(), String> {
    if parts.len() > 4096
        || parts.windows(2).any(|p| p[0] >= p[1])
        || parts.iter().any(|&p| p as usize >= mesh.parts.len())
        || faces.len() > 4096
        || faces.windows(2).any(|p| p[0] >= p[1])
        || faces.iter().any(|&f| f as usize >= mesh.triangles.len())
    {
        return Err("Hidden parts/faces must be sorted, unique and inside the current mesh (maximum 4096 each)".into());
    }
    Ok(())
}
pub(crate) fn sample_opacity(p: &crate::pixels::Pixels, uv: [f32; 2]) -> f32 {
    let x = uv[0] * p.width as f32 - 0.5;
    let y = (1. - uv[1]) * p.height as f32 - 0.5;
    let left = x.floor();
    let top = y.floor();
    let tx = x - left;
    let ty = y - top;
    let at = |x: f32, y: f32| {
        p.data[(y.clamp(0., (p.height - 1) as f32) as usize * p.width
            + x.clamp(0., (p.width - 1) as f32) as usize)
            * 4]
    };
    let a = at(left, top) * (1. - tx) + at(left + 1., top) * tx;
    let b = at(left, top + 1.) * (1. - tx) + at(left + 1., top + 1.) * tx;
    a * (1. - ty) + b * ty
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn pick_geometry_with_opacity_cancellable(
    mesh: &MeshAsset,
    set_for_material: &dyn Fn(u32) -> Option<u64>,
    pixel: [f32; 2],
    size: [u32; 2],
    camera: &super::geometry::Camera,
    hidden_parts: &[u32],
    hidden_faces: &[u32],
    opacity: &dyn Fn(u64, [f32; 2]) -> Result<f32, String>,
    cancel: &dyn Fn() -> bool,
) -> Result<Option<super::mesh::SurfacePoint>, String> {
    camera.validate()?;
    validate_hidden_geometry(mesh, hidden_parts, hidden_faces)?;
    let (origin, direction) = camera.ray(pixel, size)?;
    let origin = Vec3::from(origin);
    let direction = Vec3::from(direction);
    let forward = (Vec3::from(camera.target) - origin).normalize();
    let mut nearest = f32::INFINITY;
    let mut hit = None;
    for (index, triangle) in mesh.triangles.iter().enumerate() {
        if index % 256 == 0 && cancel() {
            return Err("Surface picking cancelled".into());
        }
        if hidden_parts.binary_search(&triangle.part).is_ok()
            || hidden_faces.binary_search(&(index as u32)).is_ok()
        {
            continue;
        }

        let [a, b, c] = triangle
            .vertices
            .map(|i| Vec3::from(mesh.vertices[i as usize].position));
        let e1 = b - a;
        let e2 = c - a;
        let cross = direction.cross(e2);
        let determinant = e1.dot(cross);
        if determinant.abs() < 1e-8 {
            continue;
        }
        let inverse = determinant.recip();
        let offset = origin - a;
        let u = offset.dot(cross) * inverse;
        let q = offset.cross(e1);
        let v = direction.dot(q) * inverse;
        let w = 1. - (u + v);
        let distance = e2.dot(q) * inverse;
        let depth = distance * direction.dot(forward);
        if u < 0.
            || v < 0.
            || w < 0.
            || distance < 0.
            || distance >= nearest
            || depth < camera.near
            || depth > camera.far
        {
            continue;
        }
        let point = mesh.surface_point(&mesh.sha256, index as u32, [w, u, v])?;
        let set = set_for_material(point.material).ok_or("Missing picked material")?;
        if opacity(set, point.uv)? <= 1. / 255. {
            continue;
        }
        nearest = distance;
        hit = Some(point);
    }
    Ok(hit)
}
