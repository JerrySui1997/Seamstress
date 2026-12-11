//! Export-only packing, padding, metadata and file publication inside staging.
use super::{
    super::{AssetProject, evaluator::EvaluatedSet},
    OutputMap, PlannedSet,
    template::{Component, OutputFormat, OutputSemantic, SourceSampler, pack_output},
};
use crate::jobs::JobControl;
use serde::Serialize;
use std::{collections::BTreeMap, io::Write, path::Path};

#[derive(Serialize)]
pub struct OutputRecord {
    pub id: String,
    pub label: String,
    pub file: String,
    pub format: OutputFormat,
    pub bit_depth: u8,
    pub semantic: OutputSemantic,
    pub channels: Vec<Component>,
    pub binding: Option<OutputMap>,
    pub normal_convention: Option<&'static str>,
    pub height_range_metres: Option<[f32; 2]>,
    pub layer: Option<String>,
}

pub struct WrittenSet {
    pub files: Vec<String>,
    pub map_bit_depths: BTreeMap<String, u8>,
    pub outputs: Vec<OutputRecord>,
    pub transparent: bool,
    pub height_min_metres: f32,
    pub height_max_metres: f32,
}

fn metadata(
    set: &EvaluatedSet,
    plan: &PlannedSet<'_>,
    control: &JobControl,
) -> Result<WrittenSet, String> {
    use super::super::Channel;
    let mut low = f32::INFINITY;
    let mut high = f32::NEG_INFINITY;
    let mut transparent = false;
    let [w, h] = set.resolution.map(|v| v as usize);
    for channel in Channel::ALL {
        let map = set
            .maps
            .get(&channel)
            .ok_or("Material output is missing a channel")?;
        if (map.width, map.height, map.channels, map.data.len()) != (w, h, 4, w * h * 4) {
            return Err("Material output maps must be aligned RGBA".into());
        }
    }
    for y in 0..h {
        control.check()?;
        for x in 0..w {
            let i = (y * w + x) * 4;
            let height = set.maps[&Channel::Height].data[i];
            let opacity = set.maps[&Channel::Opacity].data[i];
            if !height.is_finite() || !opacity.is_finite() {
                return Err("Material output contains non-finite height or opacity".into());
            }
            low = low.min(height);
            high = high.max(height);
            transparent |= opacity < 0.999;
        }
    }
    let mut files = BTreeMap::new();
    let mut outputs = Vec::new();
    for output in &plan.outputs {
        control.check()?;
        let source = SourceSampler::new(set, &output.definition, &|| control.cancelled())?;
        if output.definition.binding == Some(OutputMap::BaseColor) {
            transparent = false;
            if output.definition.channels.len() == 4 {
                for y in 0..set.resolution[1] as usize {
                    control.check()?;
                    for x in 0..set.resolution[0] as usize {
                        transparent |=
                            source.sample(y * set.resolution[0] as usize + x, 3)? < 0.999;
                    }
                }
            }
        }
        files.insert(output.filename.clone(), output.bit_depth);
        outputs.push(OutputRecord {
            id: output.definition.id.clone(),
            label: output.definition.label.clone(),
            file: output.filename.clone(),
            format: output.format,
            bit_depth: output.bit_depth,
            semantic: output.definition.semantic,
            channels: output.definition.channels.clone(),
            binding: output.definition.binding,
            normal_convention: source.normal_convention(),
            height_range_metres: source.height_range,
            layer: plan.container.as_ref().map(|_| {
                if output.definition.label.is_empty() {
                    output.definition.id.clone()
                } else {
                    output.definition.label.clone()
                }
            }),
        });
    }
    Ok(WrittenSet {
        files: files.keys().cloned().collect(),
        map_bit_depths: files,
        outputs,
        transparent,
        height_min_metres: low,
        height_max_metres: high,
    })
}

pub fn write_set(
    project: &AssetProject,
    mut evaluated: EvaluatedSet,
    plan: &PlannedSet<'_>,
    folder: &Path,
    legacy_png: bool,
    control: &JobControl,
) -> Result<WrittenSet, String> {
    use super::padding::{PaddingMode, apply_padding, nearest_sources, uv_coverage};
    if plan.padding.mode != PaddingMode::Disabled {
        let covered = uv_coverage(project, plan.set.id, plan.resolution, &|| {
            control.cancelled()
        })?;
        if !covered.iter().any(|v| *v) {
            return Err(
                "No covered UV texels for padding; increase resolution or disable padding".into(),
            );
        }
        let field = nearest_sources(plan.resolution, &covered, plan.padding, &|| {
            control.cancelled()
        })?;
        apply_padding(&mut evaluated, &field, &|| control.cancelled())?;
    }
    let metadata = metadata(&evaluated, plan, control)?;
    if let Some(container) = &plan.container {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(folder.join(container))
            .map_err(|e| e.to_string())?;
        let mut writer = std::io::BufWriter::new(file);
        let definitions = plan
            .outputs
            .iter()
            .map(|o| o.definition.clone())
            .collect::<Vec<_>>();
        super::psd::write_psd(
            &mut writer,
            &evaluated,
            &definitions,
            plan.bit_depth,
            &|| control.cancelled(),
        )?;
        writer
            .flush()
            .and_then(|_| writer.get_ref().sync_all())
            .map_err(|e| e.to_string())?;
    } else if legacy_png {
        let maps = plan
            .maps
            .iter()
            .map(|key| {
                OutputMap::ALL
                    .into_iter()
                    .find(|map| map.key() == key)
                    .ok_or_else(|| format!("Unknown default output map: {key}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let encoded = super::encode_selected_maps(&evaluated, false, plan.bit_depth, &maps)?;
        for (name, bytes) in encoded.files {
            control.check()?;
            super::write_file(&folder.join(name), &bytes)?;
        }
    } else {
        for output in &plan.outputs {
            control.check()?;
            let mut packed =
                pack_output(&evaluated, &output.definition, output.bit_depth, &|| {
                    control.cancelled()
                })?;
            packed.pixels.bits = output.bit_depth;
            let bytes = super::codecs::encode_raster(
                &packed.pixels,
                output.format,
                plan.jpeg_quality,
                &|| control.cancelled(),
            )?;
            control.check()?;
            super::write_file(&folder.join(&output.filename), &bytes)?;
        }
    }
    control.check()?;
    Ok(metadata)
}

pub fn is_complete_material(plan: &PlannedSet<'_>) -> bool {
    plan.container.is_none()
        && OutputMap::ALL.iter().all(|map| {
            plan.outputs
                .iter()
                .any(|o| o.definition.binding == Some(*map))
        })
}
