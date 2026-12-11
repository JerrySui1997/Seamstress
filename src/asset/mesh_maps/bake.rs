//! Current-mesh UV rasterization and geometry-derived fields.
use super::*;
use crate::asset::{AssetProject, stabilization::control::ScratchBudget};
use glam::{DVec2, Vec3};
use std::collections::BTreeMap;

pub const MAX_OUTPUT_BYTES: usize = 128 * 1024 * 1024;
const MAX_AO_RAYS: usize = 128 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct BakeEstimate {
    pub output_bytes: usize,
    pub scratch_bytes: usize,
    pub retained_resource_bytes: usize,
    pub peak_bytes: usize,
    pub rays_upper_bound: usize,
}

pub fn estimate(
    project: &AssetProject,
    settings: &MeshMapSettings,
) -> Result<BakeEstimate, String> {
    settings.validate()?;
    let pixels = decoded_bytes(settings.resolution)? / 16;
    let output_bytes = (pixels * 16 + HEADER_BYTES)
        .checked_mul(settings.roles.len())
        .ok_or("Mesh-map output budget overflow")?;
    let rays_upper_bound = if settings.roles.contains(&MeshMapKind::Ao) {
        pixels
            .checked_mul(settings.ao_samples as usize)
            .ok_or("AO ray budget overflow")?
    } else {
        0
    };
    if output_bytes > MAX_OUTPUT_BYTES || rays_upper_bound > MAX_AO_RAYS {
        return Err(
            "Mesh-map output or AO ray budget exceeded; reduce roles, resolution or AO samples"
                .into(),
        );
    }
    let triangles = project.mesh.triangles.len();
    let vertices = project.mesh.vertices.len();
    // Conservative Vec capacity bounds: UV grid entries can geometrically grow
    // up to twice their two-million-entry limit. Curvature drops edges before
    // allocating its normal/Laplacian fields. Outputs are immutable Resources,
    // separately bounded above, not hidden inside the 64MiB transient allowance.
    let raster = 4 * pixels + 8 * triangles;
    let uv = 32 * 1024 * 1024
        + 8 * triangles
        + project
            .selections
            .iter()
            .map(|s| s.triangles.len() * 4)
            .max()
            .unwrap_or(0);
    let curve = if settings.roles.contains(&MeshMapKind::Curvature) {
        (48 * triangles + 12 * vertices).max(36 * vertices) + raster
    } else {
        raster
    };
    let ao = if rays_upper_bound > 0 {
        24 * triangles + 4 * vertices + raster
    } else {
        raster
    };
    let scratch_bytes = uv.max(curve).max(ao).saturating_add(16 * 1024);
    if scratch_bytes > crate::asset::stabilization::PREPARATION_BYTES {
        return Err(
            "Mesh-map scratch budget exceeded; choose a smaller mesh region or resolution".into(),
        );
    }
    let retained_resource_bytes = project.resources.values().try_fold(0usize, |total, r| {
        total
            .checked_add(r.bytes.len())
            .ok_or("Mesh-map retained resource size overflow")
    })?;
    let peak_bytes = retained_resource_bytes
        .checked_add(output_bytes)
        .and_then(|v| v.checked_add(scratch_bytes))
        .ok_or("Mesh-map peak budget overflow")?;
    Ok(BakeEstimate {
        output_bytes,
        scratch_bytes,
        retained_resource_bytes,
        peak_bytes,
        rays_upper_bound,
    })
}

pub struct BakedMaps {
    pub maps: BTreeMap<MeshMapKind, Vec<u8>>,
    pub covered_texels: usize,
    pub peak_bytes: usize,
}

pub fn bake(
    project: &AssetProject,
    set: u64,
    settings: &MeshMapSettings,
    cancel: &dyn Fn() -> bool,
    budget: &ScratchBudget,
) -> Result<BakedMaps, String> {
    cancelled(cancel)?;
    let estimate = estimate(project, settings)?;
    let _capacity = budget.reserve(estimate.scratch_bytes)?;
    project.mesh.validate_cancellable(cancel)?;
    let set = project.texture_set(set)?;
    let mesh = project.mesh.as_ref();
    let targets = super::geometry::target_triangles(project, set.material, settings, cancel)?;
    let [width, height] = settings.resolution;
    let count = width as usize * height as usize;
    let mut raster = Vec::new();
    raster
        .try_reserve_exact(count)
        .map_err(|_| "Mesh-map raster allocation failed")?;
    raster.resize(count, u32::MAX);
    for &id in &targets {
        cancelled(cancel)?;
        let uv = super::geometry::uv(mesh, id);
        let min = uv.into_iter().fold(DVec2::ONE, |a, b| a.min(b));
        let max = uv.into_iter().fold(DVec2::ZERO, |a, b| a.max(b));
        let left = (min.x * width as f64).floor().clamp(0., width as f64) as u32;
        let right = (max.x * width as f64).ceil().clamp(0., width as f64) as u32;
        let top = ((1. - max.y) * height as f64)
            .floor()
            .clamp(0., height as f64) as u32;
        let bottom = ((1. - min.y) * height as f64)
            .ceil()
            .clamp(0., height as f64) as u32;
        for y in top..bottom {
            cancelled(cancel)?;
            for x in left..right {
                let p = DVec2::new(
                    (x as f64 + 0.5) / width as f64,
                    1. - (y as f64 + 0.5) / height as f64,
                );
                if super::geometry::barycentric(uv, p)
                    .is_some_and(|b| b.iter().all(|v| *v >= -1e-6))
                {
                    let index = y as usize * width as usize + x as usize;
                    // Positive-area ambiguity was rejected exactly above. Ties
                    // on shared UV edges use the first triangle deterministically.
                    if raster[index] == u32::MAX {
                        raster[index] = id;
                    }
                }
            }
        }
    }
    let covered_texels = raster.iter().filter(|id| **id != u32::MAX).count();
    if covered_texels == 0 {
        return Err("Mesh-map region covers no texel centers; increase map resolution".into());
    }
    let (low, high) = mesh.bounds();
    let low = Vec3::from(low);
    let extent = Vec3::from(high) - low;
    let diagonal = extent.length();
    if !diagonal.is_finite() || diagonal <= 0. {
        return Err("Mesh maps require finite, nonzero mesh bounds".into());
    }
    let curvature = if settings.roles.contains(&MeshMapKind::Curvature) {
        Some(super::geometry::curvature(mesh, diagonal, cancel)?)
    } else {
        None
    };
    let tree = if settings.roles.contains(&MeshMapKind::Ao) {
        Some(super::geometry::Bvh::new(mesh, cancel)?)
    } else {
        None
    };
    let mut maps = BTreeMap::new();
    for &kind in &settings.roles {
        let bytes = encode_with(kind, settings.resolution, cancel, |i| {
            if i % 64 == 0 {
                cancelled(cancel)?;
            }
            let id = raster[i];
            if id == u32::MAX {
                return Ok([0., 0., 0., 0.]);
            }
            let tri = &mesh.triangles[id as usize];
            let vertices = tri.vertices.map(|v| &mesh.vertices[v as usize]);
            let p = DVec2::new(
                ((i % width as usize) as f64 + 0.5) / width as f64,
                1. - ((i / width as usize) as f64 + 0.5) / height as f64,
            );
            let weights = super::geometry::barycentric(super::geometry::uv(mesh, id), p)
                .ok_or("Degenerate UV triangle in raster")?;
            let position = (0..3)
                .map(|j| Vec3::from(vertices[j].position) * weights[j])
                .sum::<Vec3>();
            let mut normal = (0..3)
                .map(|j| Vec3::from(vertices[j].normal) * weights[j])
                .sum::<Vec3>()
                .normalize_or_zero();
            if normal.length_squared() < 0.5 {
                normal = (Vec3::from(vertices[1].position) - Vec3::from(vertices[0].position))
                    .cross(Vec3::from(vertices[2].position) - Vec3::from(vertices[0].position))
                    .normalize_or_zero();
            }
            let rgb = match kind {
                MeshMapKind::Position => Vec3::from_array(std::array::from_fn(|axis| {
                    if extent[axis] > 0. {
                        ((position[axis] - low[axis]) / extent[axis]).clamp(0., 1.)
                    } else {
                        0.5
                    }
                })),
                MeshMapKind::ObjectNormal => normal,
                MeshMapKind::Curvature => Vec3::splat(
                    (0..3)
                        .map(|j| curvature.as_ref().unwrap()[tri.vertices[j] as usize] * weights[j])
                        .sum::<f32>(),
                ),
                MeshMapKind::Ao => {
                    let tangent = normal.any_orthonormal_vector();
                    let bitangent = normal.cross(tangent);
                    let mut blocked = 0;
                    let rotation = (i as u32).wrapping_mul(0x9e3779b9) as f32
                        * (std::f32::consts::TAU / u32::MAX as f32);
                    for sample in 0..settings.ao_samples {
                        if sample % 8 == 0 {
                            cancelled(cancel)?;
                        }
                        let radius = ((sample as f32 + 0.5) / settings.ao_samples as f32).sqrt();
                        let angle = (sample.reverse_bits() as f32 / u32::MAX as f32)
                            * std::f32::consts::TAU
                            + rotation;
                        let direction = tangent * (radius * angle.cos())
                            + bitangent * (radius * angle.sin())
                            + normal * (1. - radius * radius).sqrt();
                        if tree.as_ref().unwrap().occluded(
                            position + normal * (diagonal * 1e-5),
                            direction,
                            settings.ao_distance * diagonal,
                            cancel,
                        )? {
                            blocked += 1;
                        }
                    }
                    Vec3::splat(1. - blocked as f32 / settings.ao_samples as f32)
                }
            };
            Ok([rgb.x, rgb.y, rgb.z, 1.])
        })?;
        maps.insert(kind, bytes);
    }
    cancelled(cancel)?;
    Ok(BakedMaps {
        maps,
        covered_texels,
        peak_bytes: estimate.peak_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn plane(occluder: bool) -> AssetProject {
        let mut text="v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvn 0 0 1\nf 1/1/1 2/2/1 3/3/1\nf 1/1/1 3/3/1 4/4/1\n".to_owned();
        if occluder {
            text.push_str("v -1 -1 0.1\nv 2 -1 0.1\nv 2 2 0.1\nv -1 2 0.1\nusemtl other\nf 5/1/1 6/2/1 7/3/1\nf 5/1/1 7/3/1 8/4/1\n");
        }
        AssetProject::new(
            crate::asset::mesh::from_obj(text.as_bytes(), "plane").unwrap(),
            [8, 8],
        )
        .unwrap()
    }
    fn settings() -> MeshMapSettings {
        MeshMapSettings {
            resolution: [8, 8],
            ao_distance: 1.,
            ao_samples: 16,
            ..Default::default()
        }
    }
    #[test]
    fn planar_fields_are_continuous_and_ao_is_open_without_occluders() {
        let project = plane(false);
        let maps = bake(&project, 1, &settings(), &|| false, &Default::default()).unwrap();
        assert_eq!(maps.covered_texels, 64);
        for kind in MeshMapKind::ALL {
            let map = decode_blob(&maps.maps[&kind], &|| false).unwrap();
            for (i, pixel) in map.pixels.iter().enumerate() {
                assert_eq!(pixel[3], 1.);
                match kind {
                    MeshMapKind::Ao => assert_eq!(pixel[0], 1.),
                    MeshMapKind::Curvature => assert!(pixel[0].abs() < 1e-5),
                    MeshMapKind::ObjectNormal => assert_eq!(pixel[..3], [0., 0., 1.]),
                    MeshMapKind::Position => {
                        assert!((pixel[0] - ((i % 8) as f32 + 0.5) / 8.).abs() < 1e-6);
                        assert!((pixel[1] - (1. - ((i / 8) as f32 + 0.5) / 8.)).abs() < 1e-6);
                        assert_eq!(pixel[2], 0.5);
                    }
                }
            }
        }
    }
    #[test]
    fn ao_uses_other_parts_while_output_keeps_target_material_scope() {
        let project = plane(true);
        let maps = bake(&project, 1, &settings(), &|| false, &Default::default()).unwrap();
        let ao = decode_blob(&maps.maps[&MeshMapKind::Ao], &|| false).unwrap();
        assert_eq!(maps.covered_texels, 64);
        assert!(ao.pixels.iter().map(|p| p[0]).sum::<f32>() / 64. < 0.15);
        let position = decode_blob(&maps.maps[&MeshMapKind::Position], &|| false).unwrap();
        assert!(position.pixels.iter().all(|p| p[2] == 0.));
    }
    #[test]
    fn ambiguous_uvs_reject_atomically_and_explicit_region_can_recover() {
        let mut project = plane(false);
        let mesh = std::sync::Arc::make_mut(&mut project.mesh);
        let mut duplicate = mesh.triangles[0].clone();
        let start = mesh.vertices.len() as u32;
        for &id in &duplicate.vertices {
            let mut vertex = mesh.vertices[id as usize].clone();
            vertex.position[2] += 1.;
            mesh.vertices.push(vertex);
        }
        duplicate.vertices = [start, start + 1, start + 2];
        mesh.triangles.push(duplicate);
        let before = project.clone();
        assert!(
            bake(&project, 1, &settings(), &|| false, &Default::default())
                .err()
                .unwrap()
                .contains("overlap")
        );
        assert_eq!(project, before);
        project.selections.push(crate::asset::Selection {
            id: 2,
            name: "Original surface".into(),
            mesh_hash: project.mesh.sha256.clone(),
            triangles: vec![0, 1],
        });
        let mut selected = settings();
        selected.selection = Some(2);
        assert_eq!(
            bake(&project, 1, &selected, &|| false, &Default::default())
                .unwrap()
                .covered_texels,
            64
        );
    }
    #[test]
    fn generation_cancels_inside_work_and_rejects_excessive_ray_requests() {
        let project = plane(false);
        let calls = std::cell::Cell::new(0);
        assert!(
            bake(
                &project,
                1,
                &settings(),
                &|| {
                    calls.set(calls.get() + 1);
                    calls.get() > 12
                },
                &Default::default()
            )
            .err()
            .unwrap()
            .contains("cancelled")
        );
        assert!(calls.get() > 12);
        let mut too_large = settings();
        too_large.resolution = [2048, 2048];
        too_large.ao_samples = 128;
        assert!(
            bake(&project, 1, &too_large, &|| false, &Default::default())
                .err()
                .unwrap()
                .contains("budget")
        );
    }

    #[test]
    #[ignore = "Explicit bounded real-mesh timing: TW_MESH_MAP_PROBE_PROJECT and TW_MESH_MAP_PROBE_SET"]
    fn representative_mesh_maps_probe() {
        let path = std::env::var("TW_MESH_MAP_PROBE_PROJECT")
            .expect("Set an existing accepted mesh project path");
        let set = std::env::var("TW_MESH_MAP_PROBE_SET")
            .unwrap_or_else(|_| "1".into())
            .parse::<u64>()
            .unwrap();
        let document = crate::asset::archive::load(std::path::Path::new(&path)).unwrap();
        let project = document.asset.as_ref().unwrap();
        let mut settings = MeshMapSettings {
            resolution: [64, 64],
            ..Default::default()
        };
        let start = std::time::Instant::now();
        let result = bake(project, set, &settings, &|| false, &Default::default()).unwrap();
        eprintln!(
            "mesh_maps_probe {}",
            serde_json::json!({"mesh_hash":project.mesh.sha256,"triangles":project.mesh.triangles.len(),"set":set,"resolution":settings.resolution,"ao_samples":settings.ao_samples,"covered_texels":result.covered_texels,"elapsed_seconds":start.elapsed().as_secs_f64(),"estimated_peak_bytes":result.peak_bytes})
        );
        drop(result);
        settings.resolution = [1024, 1024];
        settings.roles = vec![MeshMapKind::Ao];
        let start = std::time::Instant::now();
        let checks = std::cell::Cell::new(0);
        let result = bake(
            project,
            set,
            &settings,
            &|| {
                checks.set(checks.get() + 1);
                start.elapsed() >= std::time::Duration::from_secs(1)
            },
            &Default::default(),
        );
        let elapsed = start.elapsed();
        assert!(
            result
                .err()
                .expect("1K probe should reach cancellation")
                .contains("cancelled")
        );
        assert!(
            elapsed < std::time::Duration::from_secs(5),
            "cancel traversal took {elapsed:?}"
        );
        eprintln!(
            "mesh_maps_cancel_probe {}",
            serde_json::json!({"mesh_hash":project.mesh.sha256,"set":set,"resolution":settings.resolution,"cancel_after_seconds":1,"elapsed_seconds":elapsed.as_secs_f64(),"polls":checks.get()})
        );
    }
}
