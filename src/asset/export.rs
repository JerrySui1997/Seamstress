//! Engine delivery from an immutable project revision.
pub mod codecs;
pub mod delivery;
pub mod padding;
pub mod psd;
mod selection;
pub mod template;
use super::{
    AssetProject, Channel,
    evaluator::{EvaluatedSet, GpuEvaluator},
};
use crate::{gpu::GpuContext, jobs::JobControl, pixels::Pixels};
pub use selection::{ExportSelection, OutputMap, PlannedOutput, PlannedSet, SetOverride};
use serde_json::json;
use std::{collections::BTreeMap, io::Write, path::Path};

pub struct EncodedMaps {
    pub files: BTreeMap<String, Vec<u8>>,
    pub height_min_metres: f32,
    pub height_max_metres: f32,
    pub transparent: bool,
}

/// File packing is an output-boundary conversion. Authored maps are never changed.
pub fn encode_maps(set: &EvaluatedSet, flip_normal_y: bool) -> Result<EncodedMaps, String> {
    encode_maps_with_bit_depth(set, flip_normal_y, 8)
}

fn validate_bit_depth(bit_depth: u8) -> Result<(), String> {
    if !matches!(bit_depth, 8 | 16) {
        return Err("PNG export bit depth must be 8 or 16".into());
    }
    Ok(())
}

/// Retain evaluated precision until the chosen PNG encoding boundary.
/// Height always remains 16-bit, including legacy 8-bit material exports.
pub fn encode_maps_with_bit_depth(
    set: &EvaluatedSet,
    flip_normal_y: bool,
    bit_depth: u8,
) -> Result<EncodedMaps, String> {
    encode_selected_maps(set, flip_normal_y, bit_depth, &OutputMap::ALL)
}

/// Encode only requested files. Packed outputs still read their source channels.
pub fn encode_selected_maps(
    set: &EvaluatedSet,
    flip_normal_y: bool,
    bit_depth: u8,
    maps: &[OutputMap],
) -> Result<EncodedMaps, String> {
    validate_bit_depth(bit_depth)?;
    selection::validate_maps(maps)?;
    let [width, height] = set.resolution.map(|v| v as usize);
    for channel in Channel::ALL {
        let map = set
            .maps
            .get(&channel)
            .ok_or("Material output is missing a channel")?;
        if map.width != width || map.height != height || map.channels != 4 {
            return Err("Evaluated material channels must be aligned RGBA maps".into());
        }
    }
    let mut files = BTreeMap::new();
    let samples = |channel: Channel, index: usize| -> &[f32] {
        &set.maps[&channel].data[index * 4..index * 4 + 4]
    };
    let height_map = &set.maps[&Channel::Height];
    let height_min = height_map
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| v[0])
        .fold(f32::INFINITY, f32::min);
    let height_max = height_map
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|v| v[0])
        .fold(f32::NEG_INFINITY, f32::max);
    let height_range = height_max - height_min;
    let transparent = set.maps[&Channel::Opacity]
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .any(|v| v[0] < 0.999);
    for channel in Channel::ALL {
        if !maps.iter().any(|map| map.key() == channel.key()) {
            continue;
        }
        let channels = match channel {
            Channel::BaseColor => 4,
            Channel::Normal | Channel::Emission => 3,
            _ => 1,
        };
        let mut data = Vec::with_capacity(width * height * channels);
        for index in 0..width * height {
            let value = samples(channel, index);
            match channel {
                Channel::BaseColor => data.extend_from_slice(&[
                    value[0],
                    value[1],
                    value[2],
                    samples(Channel::Opacity, index)[0],
                ]),
                Channel::Normal => data.extend_from_slice(&[
                    value[0],
                    if flip_normal_y {
                        1. - value[1]
                    } else {
                        value[1]
                    },
                    value[2],
                ]),
                Channel::Height => data.push(if height_range > 0. {
                    (value[0] - height_min) / height_range
                } else {
                    0.
                }),
                Channel::Emission => data.extend_from_slice(&value[..3]),
                _ => data.push(value[0]),
            }
        }
        let pixels = Pixels {
            width,
            height,
            channels,
            bits: if channel == Channel::Height {
                16
            } else {
                bit_depth
            },
            data,
        };
        files.insert(format!("{}.png", channel.key()), pixels.png()?);
    }
    if maps.contains(&OutputMap::MetallicSmoothness) {
        let mut packed = Vec::with_capacity(width * height * 4);
        for index in 0..width * height {
            packed.extend_from_slice(&[
                samples(Channel::Metallic, index)[0],
                0.,
                0.,
                1. - samples(Channel::Roughness, index)[0],
            ]);
        }
        files.insert(
            "metallic_smoothness.png".into(),
            Pixels {
                width,
                height,
                channels: 4,
                bits: bit_depth,
                data: packed,
            }
            .png()?,
        );
    }
    Ok(EncodedMaps {
        files,
        height_min_metres: height_min,
        height_max_metres: height_max,
        transparent,
    })
}

#[derive(Clone, Copy)]
pub struct ExportOptions<'a> {
    pub resolution: Option<[u32; 2]>,
    pub preset: &'a str,
    pub bit_depth: u8,
    pub selection: &'a ExportSelection,
}

impl ExportOptions<'_> {
    pub fn validate(&self) -> Result<(), String> {
        if !matches!(
            self.preset,
            "standard" | "unity_urp_lit" | "unity_urp_unlit"
        ) {
            return Err("Unknown material export preset".into());
        }
        validate_bit_depth(self.bit_depth)?;
        if let Some(size) = self.resolution {
            super::validate_resolution(size)?;
        }
        Ok(())
    }
}

pub fn export_project(
    project: &AssetProject,
    gpu: GpuContext,
    revision: u64,
    destination: &Path,
    resolution: Option<[u32; 2]>,
    preset: &str,
    control: &JobControl,
) -> Result<(), String> {
    export_project_with_options(
        project,
        gpu,
        revision,
        destination,
        ExportOptions {
            resolution,
            preset,
            bit_depth: 8,
            selection: &ExportSelection::default(),
        },
        control,
    )
}

pub fn export_project_with_options(
    project: &AssetProject,
    gpu: GpuContext,
    revision: u64,
    destination: &Path,
    options: ExportOptions<'_>,
    control: &JobControl,
) -> Result<(), String> {
    let plan = options.plan(project)?;
    let partial = plan.len() != project.texture_sets.len()
        || plan.iter().any(|set| !delivery::is_complete_material(set));
    let legacy_png = options.selection.template.is_none()
        && options.selection.format == template::OutputFormat::Png
        && options.selection.padding.mode == padding::PaddingMode::Disabled;
    super::archive::publish_directory(destination, |staging| {
        control.check()?;
        let mut evaluator = GpuEvaluator::new(gpu)?;
        let mut materials = Vec::new();
        for item in &plan {
            let set = item.set;
            control.check()?;
            let evaluated = evaluator
                .evaluate_set(project, set.id, item.resolution, &|| control.cancelled())?;
            let directory = format!("set_{}", set.id);
            let folder = staging.join(&directory);
            std::fs::create_dir(&folder).map_err(|e| e.to_string())?;
            let written =
                delivery::write_set(project, evaluated, item, &folder, legacy_png, control)?;
            materials.push(json!({
                "texture_set_id":set.id, "material_index":set.material,
                "name":set.name, "mesh_material":format!("material_{}",set.material),
                "directory":directory, "resolution":item.resolution,
                "bit_depth":item.bit_depth,
                "transparent":written.transparent,
                "height_min_metres":written.height_min_metres,
                "height_max_metres":written.height_max_metres,
                "maps":written.files,"map_bit_depths":written.map_bit_depths,
                "outputs":written.outputs,"container":item.container,"padding":item.padding
            }));
        }
        write_mesh(project, &plan, staging, control)?;
        let manifest = json!({
            "format":"texture-workshop-materials", "version":1,
            "source_revision":revision, "mesh_hash":project.mesh.sha256,
            "mesh":"asset.obj", "preset":options.preset, "normal_convention":"+Y",
            "bit_depth":options.bit_depth, "partial":partial,
            "height_encoding":"normalized_16bit_with_metres_range",
            "color_space":{"base_color":"sRGB","emission":"sRGB","data":"linear"},
            "materials":materials
        });
        write_file(
            &staging.join("texture-workshop.json"),
            &serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
        )?;
        control.check()
    })
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    file.write_all(bytes)
        .and_then(|_| file.sync_all())
        .map_err(|e| e.to_string())
}

pub(crate) fn write_live_mesh(project: &AssetProject, folder: &Path, control: &JobControl) -> Result<(), String> {
    write_mesh(project, &[], folder, control)
}

fn write_mesh(
    project: &AssetProject,
    plan: &[PlannedSet<'_>],
    folder: &Path,
    control: &JobControl,
) -> Result<(), String> {
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(folder.join("asset.obj"))
        .map_err(|e| e.to_string())?;
    let mut file = std::io::BufWriter::new(file);
    writeln!(file, "# Seamstress mesh in metres\nmtllib asset.mtl")
        .map_err(|e| e.to_string())?;
    for vertex in &project.mesh.vertices {
        control.check()?;
        writeln!(
            file,
            "v {} {} {}\nvt {} {}\nvn {} {} {}",
            vertex.position[0],
            vertex.position[1],
            vertex.position[2],
            vertex.uv[0],
            vertex.uv[1],
            vertex.normal[0],
            vertex.normal[1],
            vertex.normal[2]
        )
        .map_err(|e| e.to_string())?;
    }
    let mut binding = None;
    for triangle in &project.mesh.triangles {
        control.check()?;
        let next = (triangle.part, triangle.material);
        if binding != Some(next) {
            writeln!(
                file,
                "g part_{}\nusemtl material_{}",
                triangle.part, triangle.material
            )
            .map_err(|e| e.to_string())?;
            binding = Some(next);
        }
        let [a, b, c] = triangle.vertices.map(|v| v + 1);
        writeln!(file, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}").map_err(|e| e.to_string())?;
    }
    file.flush()
        .and_then(|_| file.get_ref().sync_all())
        .map_err(|e| e.to_string())?;
    let mut materials = String::new();
    for set in &project.texture_sets {
        materials.push_str(&format!("newmtl material_{}\nKd 1 1 1\n", set.material));
        if let Some(output) = plan
            .iter()
            .find(|p| p.set.id == set.id && p.container.is_none())
            .and_then(|p| {
                p.outputs
                    .iter()
                    .find(|o| o.definition.binding == Some(OutputMap::BaseColor))
            })
        {
            materials.push_str(&format!("map_Kd set_{}/{}\n", set.id, output.filename));
        }
        materials.push('\n');
    }
    write_file(&folder.join("asset.mtl"), materials.as_bytes())
}
