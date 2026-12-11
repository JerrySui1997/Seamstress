//! Explicit import normalization and bounded diagnostic previews, off the owner.
use super::*;
use crate::asset::{AssetProject, Resource, stabilization::control::ScratchBudget};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportSpec {
    pub mesh_hash: String,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub encoding: ImportEncoding,
    pub curvature_scale: f32,
}
pub struct ImportedMap {
    pub resource: Resource,
    pub binding: MeshMapBinding,
    pub peak_bytes: usize,
}

#[derive(Debug, Serialize)]
pub struct MapPreview {
    pub resolution: [u32; 2],
    pub rgba_base64: String,
}
#[derive(Debug, Serialize)]
pub struct MapInspection {
    pub owner_layer_id: u64,
    pub resource: String,
    pub kind: MeshMapKind,
    pub resolution: [u32; 2],
    pub covered_texels: usize,
    pub minimum: [f32; 3],
    pub maximum: [f32; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<MapPreview>,
}

pub fn import_map(
    project: &AssetProject,
    set: u64,
    kind: MeshMapKind,
    bytes: Vec<u8>,
    spec: &ImportSpec,
    cancel: &dyn Fn() -> bool,
    budget: &ScratchBudget,
) -> Result<ImportedMap, String> {
    use sha2::{Digest, Sha256};
    cancelled(cancel)?;
    let set = project.texture_set(set)?;
    let (min, max) = project.mesh.bounds();
    if spec.mesh_hash != project.mesh.sha256 || spec.bounds_min != min || spec.bounds_max != max {
        return Err("Imported mesh-map mesh/object-bounds context is stale or mismatched".into());
    }
    if bytes.len() > MAX_OUTPUT_BYTES
        || !spec.curvature_scale.is_finite()
        || spec.curvature_scale <= 0.
    {
        return Err("Mesh-map input budget or import scale is invalid".into());
    }
    let digest = |bytes: &[u8]| -> Result<String, String> {
        let mut hash = Sha256::new();
        for chunk in bytes.chunks(64 * 1024) {
            cancelled(cancel)?;
            hash.update(chunk);
        }
        Ok(format!("{:x}", hash.finalize()))
    };
    let source_sha256 = digest(&bytes)?;
    let input_bytes = bytes.len();
    let mut scratch_bytes = 0;
    let (encoded, resolution) = if spec.encoding == ImportEncoding::Canonical {
        let (role, resolution) = blob_info(&bytes)?;
        if role != kind || spec.curvature_scale != 1. {
            return Err(
                "Canonical mesh-map role must match; its values already have scale1".into(),
            );
        }
        for (i, raw) in bytes[HEADER_BYTES..].chunks_exact(16).enumerate() {
            if i % 1024 == 0 {
                cancelled(cancel)?;
            }
            let pixel = std::array::from_fn(|c| {
                f32::from_le_bytes(raw[c * 4..c * 4 + 4].try_into().unwrap())
            });
            validate_pixel(kind, &pixel)?;
        }
        (bytes, resolution)
    } else {
        if is_blob(&bytes) {
            return Err("Choose canonical encoding for a typed mesh-map blob".into());
        }
        let (w, h) = image::ImageReader::new(std::io::Cursor::new(&bytes))
            .with_guessed_format()
            .map_err(|e| e.to_string())?
            .into_dimensions()
            .map_err(|e| e.to_string())?;
        let resolution = [w, h];
        let decoded = decoded_bytes(resolution)?;
        scratch_bytes = decoded
            .checked_mul(2)
            .and_then(|v| v.checked_add(1024 * 1024))
            .ok_or("Mesh-map import scratch overflow")?;
        let _capacity = budget.reserve(scratch_bytes)?;
        if input_bytes
            .checked_add(HEADER_BYTES + decoded)
            .is_none_or(|v| v > MAX_OUTPUT_BYTES)
        {
            return Err("Mesh-map import input/output budget exceeded".into());
        }
        let image = crate::pixels::Pixels::decode(&bytes)?;
        if matches!(kind, MeshMapKind::ObjectNormal | MeshMapKind::Position) && image.channels < 3 {
            return Err("Object normal and position maps need RGB data".into());
        }
        let min = glam::Vec3::from(min);
        let extent = glam::Vec3::from(max) - min;
        let encoded = encode_with(kind, resolution, cancel, |i| {
            let pixel = &image.data[i * image.channels..(i + 1) * image.channels];
            let alpha = if image.channels == 2 || image.channels == 4 {
                pixel[image.channels - 1]
            } else {
                1.
            };
            if alpha == 0. {
                return Ok([0.; 4]);
            }
            let scalar = pixel[0];
            let rgb = match kind {
                MeshMapKind::Ao => [scalar; 3],
                MeshMapKind::Curvature => {
                    [if spec.encoding == ImportEncoding::Unorm {
                        (2. * scalar - 1.) * spec.curvature_scale
                    } else {
                        scalar * spec.curvature_scale
                    }; 3]
                }
                MeshMapKind::ObjectNormal => {
                    let normal = glam::Vec3::from_array(std::array::from_fn(|c| {
                        if spec.encoding == ImportEncoding::Unorm {
                            2. * pixel[c] - 1.
                        } else {
                            pixel[c]
                        }
                    }));
                    if normal.length_squared() < 1e-12 {
                        return Err("Imported covered object normal has zero direction".into());
                    }
                    normal.normalize().to_array()
                }
                MeshMapKind::Position => std::array::from_fn(|c| {
                    if spec.encoding == ImportEncoding::Signed {
                        if extent[c] > 0. {
                            (pixel[c] - min[c]) / extent[c]
                        } else {
                            0.5
                        }
                    } else {
                        pixel[c]
                    }
                }),
            };
            Ok([rgb[0], rgb[1], rgb[2], alpha])
        })?;
        (encoded, resolution)
    };
    let sha256 = digest(&encoded)?;
    let retained = project
        .resources
        .values()
        .map(|r| r.bytes.len())
        .sum::<usize>();
    let peak_bytes = retained
        .saturating_add(encoded.len())
        .saturating_add(scratch_bytes)
        .saturating_add(if spec.encoding == ImportEncoding::Canonical {
            0
        } else {
            input_bytes
        });
    let binding = MeshMapBinding {
        resource: sha256.clone(),
        mesh_hash: project.mesh.sha256.clone(),
        texture_set_id: set.id,
        material: set.material,
        uv_set: 0,
        resolution,
        bounds_min: spec.bounds_min,
        bounds_max: spec.bounds_max,
        selection_sha256: None,
        provenance: MeshMapProvenance::Imported {
            source_sha256,
            encoding: spec.encoding,
            curvature_scale: spec.curvature_scale,
        },
    };
    Ok(ImportedMap {
        resource: Resource {
            name: format!("Imported {}", kind.label()),
            sha256,
            provenance: Some("Explicit imported geometry data".into()),
            bytes: std::sync::Arc::new(encoded),
        },
        binding,
        peak_bytes,
    })
}
pub fn inspect_map(
    project: &AssetProject,
    set: u64,
    layer: u64,
    kind: MeshMapKind,
    preview: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<MapInspection, String> {
    use base64::Engine as _;
    let target = project.layer(set, layer)?;
    let crate::asset::MaterialOperation::MeshMaps(source) = &target.operation else {
        return Err("Select a Mesh maps layer to inspect its data".into());
    };
    let binding = source
        .bindings
        .get(&kind)
        .ok_or("This Mesh maps layer has no binding for the selected role")?;
    let resource = super::bindings::validate_binding(
        project,
        project.texture_set(set)?,
        kind,
        binding,
        cancel,
    )?;
    let pixel = |i: usize| -> [f32; 4] {
        let raw = &resource.bytes[HEADER_BYTES + i * 16..HEADER_BYTES + (i + 1) * 16];
        std::array::from_fn(|c| f32::from_le_bytes(raw[c * 4..c * 4 + 4].try_into().unwrap()))
    };
    let count = decoded_bytes(binding.resolution)? / 16;
    let mut covered_texels = 0;
    let mut minimum = [f32::INFINITY; 3];
    let mut maximum = [f32::NEG_INFINITY; 3];
    for i in 0..count {
        if i % 1024 == 0 {
            cancelled(cancel)?;
        }
        let p = pixel(i);
        if p[3] > 0. {
            covered_texels += 1;
            for c in 0..3 {
                minimum[c] = minimum[c].min(p[c]);
                maximum[c] = maximum[c].max(p[c]);
            }
        }
    }
    if covered_texels == 0 {
        minimum = [0.; 3];
        maximum = [0.; 3];
    }
    let preview = if preview {
        let [width, height] = binding.resolution;
        let scale = (128. / width.max(height) as f32).min(1.);
        let resolution = [width, height].map(|n| (n as f32 * scale).round().max(1.) as u32);
        let mut rgba = Vec::with_capacity(resolution[0] as usize * resolution[1] as usize * 4);
        for y in 0..resolution[1] {
            cancelled(cancel)?;
            for x in 0..resolution[0] {
                let sx = (((x as f64 + 0.5) * width as f64 / resolution[0] as f64).floor() as u32)
                    .min(width - 1);
                let sy = (((y as f64 + 0.5) * height as f64 / resolution[1] as f64).floor() as u32)
                    .min(height - 1);
                let p = pixel(sy as usize * width as usize + sx as usize);
                let rgb = match kind {
                    MeshMapKind::ObjectNormal => {
                        [p[0] * 0.5 + 0.5, p[1] * 0.5 + 0.5, p[2] * 0.5 + 0.5]
                    }
                    MeshMapKind::Curvature => {
                        let t = p[0].tanh();
                        [0.5 + 0.5 * t, 0.5 - 0.2 * t.abs(), 0.5 - 0.5 * t]
                    }
                    _ => [p[0], p[1], p[2]],
                };
                rgba.extend(rgb.map(|v| (v.clamp(0., 1.) * 255.).round() as u8));
                rgba.push((p[3] * 255.).round() as u8);
            }
        }
        Some(MapPreview {
            resolution,
            rgba_base64: base64::engine::general_purpose::STANDARD.encode(rgba),
        })
    } else {
        None
    };
    Ok(MapInspection {
        owner_layer_id: layer,
        resource: binding.resource.clone(),
        kind,
        resolution: binding.resolution,
        covered_texels,
        minimum,
        maximum,
        preview,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeMap, io::Cursor, sync::Arc};
    fn fixture() -> AssetProject {
        AssetProject::new(
            crate::asset::mesh::from_obj(
                b"v 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nf 1/1 2/2 3/3\n",
                "import",
            )
            .unwrap(),
            [8, 8],
        )
        .unwrap()
    }
    fn spec(project: &AssetProject, encoding: ImportEncoding) -> ImportSpec {
        let (bounds_min, bounds_max) = project.mesh.bounds();
        ImportSpec {
            mesh_hash: project.mesh.sha256.clone(),
            bounds_min,
            bounds_max,
            encoding,
            curvature_scale: if encoding == ImportEncoding::Canonical {
                1.
            } else {
                4.
            },
        }
    }
    fn png(pixel: [u8; 4]) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(8, 8, image::Rgba(pixel)))
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }
    #[test]
    fn imported_unorm_normal_and_signed_curvature_share_canonical_roles() {
        let project = fixture();
        let normal = import_map(
            &project,
            1,
            MeshMapKind::ObjectNormal,
            png([128, 128, 255, 255]),
            &spec(&project, ImportEncoding::Unorm),
            &|| false,
            &Default::default(),
        )
        .unwrap();
        let data = decode_blob(&normal.resource.bytes, &|| false).unwrap();
        assert!(
            data.pixels
                .iter()
                .all(|p| p[2] > 0.999 && p[0].abs() < 0.004)
        );
        let curvature = import_map(
            &project,
            1,
            MeshMapKind::Curvature,
            png([0, 0, 0, 255]),
            &spec(&project, ImportEncoding::Unorm),
            &|| false,
            &Default::default(),
        )
        .unwrap();
        assert!(
            decode_blob(&curvature.resource.bytes, &|| false)
                .unwrap()
                .pixels
                .iter()
                .all(|p| p[0] == -4.)
        );
        assert_eq!(curvature.binding.resolution, [8, 8]);
    }
    #[test]
    fn canonical_import_checks_context_and_inspection_is_targeted_and_bounded() {
        let mut project = fixture();
        let bytes = encode_blob(
            MeshMapKind::Curvature,
            [2, 1],
            &[[-10., -10., -10., 1.], [20., 20., 20., 0.]],
            &|| false,
        )
        .unwrap();
        let imported = import_map(
            &project,
            1,
            MeshMapKind::Curvature,
            bytes.clone(),
            &spec(&project, ImportEncoding::Canonical),
            &|| false,
            &Default::default(),
        )
        .unwrap();
        assert!(
            import_map(
                &project,
                1,
                MeshMapKind::Ao,
                bytes.clone(),
                &spec(&project, ImportEncoding::Canonical),
                &|| false,
                &Default::default()
            )
            .is_err()
        );
        let mut stale = spec(&project, ImportEncoding::Canonical);
        stale.mesh_hash = "wrong mesh".into();
        assert!(
            import_map(
                &project,
                1,
                MeshMapKind::Curvature,
                bytes,
                &stale,
                &|| false,
                &Default::default()
            )
            .is_err()
        );
        project.resources.insert(
            imported.resource.sha256.clone(),
            Arc::new(imported.resource),
        );
        let mut layer = crate::asset::MaterialLayer::new(
            2,
            "Maps",
            crate::asset::MaterialOperation::MeshMaps(MeshMapSource {
                settings: Default::default(),
                bindings: BTreeMap::from([(MeshMapKind::Curvature, imported.binding)]),
            }),
        );
        layer.enabled = false;
        project.texture_sets[0].layers.push(layer);
        let inspection =
            inspect_map(&project, 1, 2, MeshMapKind::Curvature, true, &|| false).unwrap();
        assert_eq!(inspection.owner_layer_id, 2);
        assert_eq!(inspection.covered_texels, 1);
        assert_eq!(inspection.minimum, [-10.; 3]);
        assert_eq!(inspection.maximum, [-10.; 3]);
        assert!(
            inspection
                .preview
                .unwrap()
                .resolution
                .into_iter()
                .all(|s| s <= 128)
        );
    }
}
